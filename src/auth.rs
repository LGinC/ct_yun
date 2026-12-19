mod captcha;

use crate::{
    ctyun::api::{self, Api, data, required, send, sha},
    model::{
        auth::{CLINK, Identity, NATIVE, Profile},
        config::Config,
    },
    store::{account_dir, load, lock, log, save},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use reqwest::{Method, blocking::Response};
use serde_json::json;
use std::{fs, io::Read, path::PathBuf, sync::Mutex};

const LOGIN_HINT: &str = "需要人工登录，请执行 docker compose run --rm login";

fn profile_path(cfg: &Config, id: Identity) -> PathBuf {
    account_dir(cfg).join(if id == CLINK {
        "clink.json"
    } else {
        "native.json"
    })
}

fn device(cfg: &Config) -> Result<String> {
    let path = cfg.data_dir.join("device.json");
    if let Some(code) = load::<String>(&path)? {
        ensure!(
            code.starts_with("ctyun_") && code.len() == 38,
            "设备标识损坏"
        );
        return Ok(code);
    }
    let code = format!("ctyun_{}", api::random(32));
    save(&path, &code)?;
    Ok(code)
}

pub fn login(cfg: &Config) -> Result<()> {
    let _lock = lock(&cfg.data_dir.join("auth.lock"))?;
    let password = if cfg.password.is_empty() {
        rpassword::prompt_password("天翼账号密码（仅本次使用）> ")?
    } else {
        cfg.password.clone()
    };
    ensure!(!password.is_empty(), "密码不能为空");
    let mut native = Api::new(NATIVE, device(cfg)?)?;
    authenticate(cfg, &mut native, &password, true)?;
    println!("天翼账号登录成功，当前设备已绑定");
    if cfg.keepalive.enabled {
        let mut clink = Api::new(CLINK, native.device)?;
        authenticate(cfg, &mut clink, &password, true).context("保活会话登录失败")?;
        println!("已保存独立保活会话");
    }
    Ok(())
}

pub fn with_session<T>(
    cfg: &Config,
    id: Identity,
    action: impl FnOnce(&Api) -> Result<T>,
) -> Result<T> {
    let api = session(cfg, id)?;
    let result = action(&api);
    if let Err(err) = &result
        && let Err(cleanup) = invalidate(cfg, &api, err)
    {
        log(cfg, format_args!("更新失效会话失败。{cleanup}"));
    }
    result
}

fn session(cfg: &Config, id: Identity) -> Result<Api> {
    // 两个后台线程同时启动时在进程内排队，独立的交互登录仍通过文件锁互斥。
    static SESSION: Mutex<()> = Mutex::new(());
    let _guard = SESSION.lock().unwrap();
    let _lock = lock(&cfg.data_dir.join("auth.lock"))?;
    let mut api = Api::new(id, device(cfg)?)?;
    match load::<Option<Profile>>(&profile_path(cfg, id))? {
        Some(Some(p)) => {
            p.validate()?;
            ensure!(id == CLINK || p.bonded_device, "{LOGIN_HINT}");
            api.profile = Some(p);
        }
        Some(None) => bail!(LOGIN_HINT),
        None => {
            ensure!(!cfg.password.is_empty(), "{LOGIN_HINT}");
            authenticate(cfg, &mut api, &cfg.password, false)?;
        }
    }
    Ok(api)
}

fn needs_login(code: i64) -> bool {
    matches!(code, 30060 | 51010 | 51030..=51032 | 51040)
}

pub(crate) fn session_error(err: &anyhow::Error) -> Option<i64> {
    api::code(err).filter(|code| matches!(code, 40010 | 30060 | 51030..=51032 | 51040))
}

fn invalidate(cfg: &Config, api: &Api, err: &anyhow::Error) -> Result<()> {
    let Some(code) = session_error(err) else {
        return Ok(());
    };
    let _lock = lock(&cfg.data_dir.join("auth.lock"))?;
    let path = profile_path(cfg, api.identity);
    if let Some(Some(current)) = load::<Option<Profile>>(&path)?
        && current.secret_key == api.profile()?.secret_key
    {
        if code == 40010 {
            fs::remove_file(path)?;
        } else {
            save(&path, &None::<Profile>)?;
        }
    }
    Ok(())
}

fn authenticate(cfg: &Config, api: &mut Api, password: &str, interactive: bool) -> Result<()> {
    let path = profile_path(cfg, api.identity);
    let mut answer = None;
    loop {
        match sign_in(api, &cfg.account, password, answer.as_ref(), interactive) {
            Ok(profile) => {
                api.profile = Some(profile);
                break;
            }
            Err(err) if interactive && matches!(api::code(&err), Some(51030..=51032 | 51040)) => {
                let time = Utc::now().timestamp_millis().to_string();
                let res = send(
                    api.request(Method::GET, "/api/auth/client/captcha")
                        .query(&[
                            ("width", "100"),
                            ("height", "40"),
                            ("userInfo", &cfg.account),
                            ("_t", &time),
                        ]),
                )?;
                answer = Some(captcha_answer(cfg, res)?);
            }
            Err(err) => {
                if api::code(&err).is_some_and(needs_login) {
                    if !path.try_exists()? {
                        save(&path, &None::<Profile>)?;
                    }
                    if !interactive {
                        bail!("{err:#}，{LOGIN_HINT}");
                    }
                }
                return Err(err);
            }
        }
    }
    if api.identity == NATIVE && !api.profile()?.bonded_device {
        if !interactive {
            save(&path, &None::<Profile>)?;
            bail!(LOGIN_HINT);
        }
        bind(cfg, api).context("设备绑定失败")?;
        api.profile.as_mut().unwrap().bonded_device = true;
    }
    save(&path, api.profile()?)
}

fn sign_in(
    api: &Api,
    account: &str,
    password: &str,
    captcha: Option<&(String, String)>,
    interactive: bool,
) -> Result<Profile> {
    let challenge = api::data_with_message(
        api.request(Method::POST, "/api/auth/client/genChallengeData")
            .json(&json!({})),
        interactive.then_some(&[account, password, &api.device]),
    )
    .context("获取登录挑战失败")?;
    let salt = required(&challenge, "challengeCode")?;
    let challenge_id = required(&challenge, "challengeId")?;
    let double = sha(&format!("{}{salt}", sha(password)));
    let single = sha(&format!("{password}{salt}"));
    let mut form = api.identity.form(&api.device);
    form.extend([("userAccount", account), ("challengeId", challenge_id)]);
    if api.identity == CLINK {
        form.extend([
            ("password", single.as_str()),
            ("sha256Password", double.as_str()),
        ]);
    } else {
        form.push(("password", &double));
    }
    let mut secrets = vec![
        account,
        password,
        api.device.as_str(),
        salt,
        challenge_id,
        double.as_str(),
        single.as_str(),
    ];
    if let Some((code, key)) = captcha {
        form.push(("captchaCode", code));
        form.push(("captchaCodeKey", key));
        secrets.extend([key.as_str(), code.as_str()]);
    }
    let value = api::data_with_message(
        api.request(Method::POST, "/api/auth/client/login")
            .form(&form),
        interactive.then_some(&secrets),
    )
    .context(if captcha.is_some() {
        "提交图形验证码后登录失败"
    } else {
        "账号登录失败"
    })?;
    let mut p: Profile =
        serde_json::from_value(value).map_err(|_| anyhow::anyhow!("无法解析登录结果"))?;
    p.validate()?;
    if p.offset_time == 0 && p.timestamp != 0 {
        p.offset_time = Utc::now().timestamp_millis().saturating_sub(p.timestamp);
    }
    Ok(p)
}

fn header(res: &Response, key: &str) -> Result<String> {
    res.headers()
        .get(key)
        .and_then(|h| h.to_str().ok())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .with_context(|| format!("响应缺少 {key}"))
}

fn captcha_answer(cfg: &Config, res: Response) -> Result<(String, String)> {
    let key = header(&res, "CTG-CAPTCHA-KEY")?;
    let mut image = Vec::new();
    res.take(2 * 1024 * 1024 + 1).read_to_end(&mut image)?;
    Ok((captcha::prompt_image(&cfg.data_dir, &image)?, key))
}

fn bind(cfg: &Config, api: &Api) -> Result<()> {
    let phone = &api.profile()?.mobilephone;
    ensure!(!phone.is_empty(), "账号未返回可绑定手机号");
    let node = data(api.request(Method::GET, "/api/cdserv/client/getServData"))?;
    let node = required(&node, "serverNodeId")?;
    println!("首次绑定设备，图形验证通过后将向账号绑定手机发送短信");
    let image = send(
        api.signed(
            Method::GET,
            "/api/auth/client/validateCode/captcha",
            Some(node),
        )
        .query(&[
            ("width", "100"),
            ("height", "50"),
            ("_t", &Utc::now().timestamp_millis().to_string()),
        ]),
    )?;
    let (answer, key) = captcha_answer(cfg, image)?;
    let sms = send(
        api.signed(
            Method::GET,
            "/api/cdserv/client/device/getSmsCode",
            Some(node),
        )
        .query(&[
            ("mobilePhone", phone),
            ("captchaCode", &answer),
            ("captchaCodeKey", &key),
        ]),
    )?;
    let sms_key = header(&sms, "CTG-SMS-KEY");
    api::decode(sms)?;
    let sms_key = sms_key?;
    let code = captcha::prompt_sms()?;
    let form = [
        ("verificationCode", code.as_str()),
        ("smsCodeKey", &sms_key),
        ("deviceName", NATIVE.name),
        ("deviceCode", &api.device),
        ("deviceModel", NATIVE.model),
        ("sysVersion", NATIVE.system),
        ("appVersion", NATIVE.app),
        ("hostName", NATIVE.name),
        ("deviceInfo", NATIVE.model),
        ("snCode", ""),
    ];
    data(
        api.signed(
            Method::POST,
            "/api/cdserv/client/device/binding",
            Some(node),
        )
        .form(&form),
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/auth.rs"]
mod tests;
