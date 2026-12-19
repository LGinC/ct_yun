use crate::model::auth::{CLINK, Identity, Profile};
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use md5::Md5;
use rand::distr::{Alphanumeric, SampleString};
use reqwest::{
    Method,
    blocking::{Client, RequestBuilder, Response},
    redirect::Policy,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::{BufReader, Read},
    sync::{
        OnceLock,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};
use uuid::Uuid;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
static HTTP: OnceLock<Client> = OnceLock::new();

#[derive(Debug)]
pub struct ApiError(pub i64);

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "天翼接口返回错误码 {}", self.0)
    }
}
impl std::error::Error for ApiError {}

pub fn code(err: &anyhow::Error) -> Option<i64> {
    err.downcast_ref::<ApiError>().map(|err| err.0)
}

pub fn sha(value: &str) -> String {
    hex::encode(Sha256::digest(value))
}

pub fn random(n: usize) -> String {
    Alphanumeric.sample_string(&mut rand::rng(), n)
}

pub fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

pub fn required<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("响应缺少 {key}"))
}

pub fn send(request: RequestBuilder) -> Result<Response> {
    let res = request.send().map_err(|e| e.without_url())?;
    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        bail!(ApiError(40010));
    }
    ensure!(
        res.status().as_u16() == 200,
        "天翼接口 HTTP {}",
        res.status()
    );
    ensure!(
        !res.headers().contains_key("CTG-RSPDATA-ETYPE"),
        "暂不支持加密响应"
    );
    Ok(res)
}

fn server_message(envelope: &Value, secrets: &[&str]) -> Option<String> {
    let message = ["msg", "message"]
        .iter()
        .filter_map(|key| envelope[key].as_str())
        .find(|text| !text.trim().is_empty())?;
    if message.len() > 1024 || message.chars().any(char::is_control) {
        return None;
    }
    let mut text = String::new();
    let mut end = 0;
    // 从原文的每个字符边界匹配，重叠的敏感字段合并遮盖。
    for (start, _) in message.char_indices() {
        for &secret in secrets {
            if secret.is_empty() || !message[start..].starts_with(secret) {
                continue;
            }
            if start >= end {
                text.push_str(&message[end..start]);
                text.push_str("***");
            }
            end = end.max(start + secret.len());
        }
    }
    text.push_str(&message[end..]);
    Some(text.trim().to_owned())
}

fn decode_response(res: impl Read, redact: Option<&[&str]>) -> Result<Value> {
    let mut envelope: Value = serde_json::from_reader(BufReader::new(res.take(8 * 1024 * 1024)))
        .map_err(|_| anyhow::anyhow!("天翼接口未返回有效 JSON"))?;
    let code = number(&envelope["code"]).context("天翼响应缺少 code")?;
    if code != 0 {
        // 仅交互登录允许显示脱敏后的提示，后台日志和其他接口只保留错误码。
        if let Some(secrets) = redact
            && let Some(message) = server_message(&envelope, secrets)
        {
            return Err(ApiError(code)).context(format!("天翼提示「{message}」"));
        }
        bail!(ApiError(code));
    }
    Ok(envelope["data"].take())
}

pub fn decode(res: Response) -> Result<Value> {
    decode_response(res, None)
}

pub fn data(request: RequestBuilder) -> Result<Value> {
    data_with_message(request, None)
}

pub fn data_with_message(request: RequestBuilder, redact: Option<&[&str]>) -> Result<Value> {
    crate::shutdown::check()?;
    decode_response(send(request)?, redact)
}

pub struct Api {
    http: &'static Client,
    pub identity: Identity,
    pub device: String,
    pub profile: Option<Profile>,
}

impl Api {
    pub fn new(identity: Identity, device: String) -> Result<Self> {
        let http = if let Some(http) = HTTP.get() {
            http
        } else {
            let http = Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .redirect(Policy::none())
                .retry(reqwest::retry::never())
                .build()?;
            HTTP.get_or_init(|| http)
        };
        Ok(Self {
            http,
            identity,
            device,
            profile: None,
        })
    }

    pub fn profile(&self) -> Result<&Profile> {
        self.profile.as_ref().context("尚未登录")
    }

    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.signed(method, path, None)
    }

    pub fn signed(&self, method: Method, path: &str, node: Option<&str>) -> RequestBuilder {
        static TICK: AtomicI64 = AtomicI64::new(0);
        let points = path.starts_with("/selforder/");
        let origin = if points {
            "https://desk.ctyun.cn"
        } else {
            "https://desk.ctyun.cn:8810"
        };
        let id = self.identity;
        let mut req = self
            .http
            .request(method, format!("{origin}{path}"))
            .timeout(REQUEST_TIMEOUT)
            .header("CTG-DEVICECODE", &self.device)
            .header("CTG-DEVICETYPE", id.kind)
            .header("CTG-VERSION", id.version);
        let now = Utc::now().timestamp_millis();
        if id == CLINK {
            req = req.header("Referer", "https://pc.ctyun.cn/")
                .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/137.0.0.0 Safari/537.36");
            if let Some(p) = &self.profile {
                let sig = format!(
                    "60{now}{}{now}{}{}{}",
                    p.tenant_id, p.user_id, id.version, p.secret_key
                );
                req = req
                    .header("CTG-USERID", p.user_id)
                    .header("CTG-TENANTID", p.tenant_id)
                    .header("CTG-TIMESTAMP", now)
                    .header("CTG-REQUESTID", now)
                    .header("CTG-SIGNATURESTR", hex::encode(Md5::digest(sig)));
            }
            return req;
        }
        let request_id = now + TICK.fetch_add(1, Ordering::Relaxed) + 1;
        let ts = now.saturating_sub(self.profile.as_ref().map_or(0, |p| p.offset_time));
        req = req
            .header("CTG-TIMESTAMP", ts)
            .header("CTG-REQUESTID", request_id)
            .header("CTG-APPMODEL", "2")
            .header("CTG-APPCHANNEL", "1020400")
            .header("CTG-DEVICE-MODEL", id.model)
            .header("x-random", random(8))
            .header("x-product-id", "7")
            .header("x-client-trace-id", Uuid::new_v4().to_string());
        if let Some(p) = &self.profile {
            req = req
                .header("CTG-TENANTID", p.tenant_id)
                .header("CTG-COMMON-DATA", &p.common_login_req_header);
            if let Some(node) = node {
                let sig = format!(
                    "25{request_id}{ts}{}{}{node}{path}{}",
                    p.user_eid, id.version, p.secret_key
                );
                req = req
                    .header("CTG-SERVERNODE", node)
                    .header("CTG-USEREID", &p.user_eid)
                    .header("CTG-SIGNATURE", sha(&sig).to_uppercase());
            } else {
                let sig = format!(
                    "25{request_id}{}{ts}{}{}{}",
                    p.tenant_id, p.user_id, id.version, p.secret_key
                );
                req = req
                    .header("CTG-USERID", p.user_id)
                    .header("CTG-SIGNATURESTR", sha(&sig).to_uppercase());
            }
        }
        if points {
            req = req
                .header("Cache-Control", "no-cache")
                .header("Pragma", "no-cache")
                .header("Content-Type", "application/json")
                .header("From", "App-web")
                .header("x-lang", "zh-CN");
        }
        req
    }

    pub fn ticket(&self, service: &str) -> Result<String> {
        let v = data(
            self.request(Method::GET, "/api/auth/client/getTicket")
                .query(&[("service", service)]),
        )?;
        Ok(required(&v, "ticket")?.into())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ctyun/api.rs"]
mod tests;
