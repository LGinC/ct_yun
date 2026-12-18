use super::api::{Api, random};
use crate::shutdown;
use aes::Aes128;
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use ecb::cipher::{BlockDecryptMut, KeyInit, block_padding::Pkcs7};
use md5::Md5;
use rand::rngs::OsRng;
use reqwest::blocking::{Client, RequestBuilder, Response};
use rsa::{Pkcs1v15Encrypt, RsaPublicKey, pkcs1::DecodeRsaPublicKey, pkcs8::DecodePublicKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const GATEWAY: &str = "https://gwyilian.ctyun.cn/server/eaiSysInfo";
const SERVICE: &str = "https://eaichat.ctyun.cn:443/chat/#/aichat";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/137.0.0.0 Safari/537.36";
const VERSION: &str = "202060305";
const MAX_RESPONSE: u64 = 4 * 1024 * 1024;

fn decrypt(value: &str, key: &[u8]) -> Result<Vec<u8>> {
    let encoded: String = value
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let mut ciphertext = STANDARD.decode(encoded).context("EAI 密文格式无效")?;
    let cipher =
        ecb::Decryptor::<Aes128>::new_from_slice(key).map_err(|_| anyhow!("EAI 密钥长度无效"))?;
    Ok(cipher
        .decrypt_padded_mut::<Pkcs7>(&mut ciphertext)
        .map_err(|_| anyhow!("EAI 密文或填充无效"))?
        .to_vec())
}

fn public_key(value: &str) -> Result<RsaPublicKey> {
    let encoded = value
        .lines()
        .filter(|line| !line.trim_start().starts_with("-----"))
        .flat_map(str::chars)
        .filter(|character| !character.is_whitespace())
        .collect::<String>();
    let key = STANDARD.decode(encoded).context("EAI 公钥格式无效")?;
    RsaPublicKey::from_public_key_der(&key)
        .or_else(|_| RsaPublicKey::from_pkcs1_der(&key))
        .map_err(|_| anyhow!("EAI RSA 公钥无效"))
}

fn origin(gateway: &Value) -> Result<String> {
    let endpoint = gateway
        .get("eai")
        .ok_or_else(|| anyhow!("EAI 网关缺少地址"))?;
    let private_host = endpoint
        .get("privateHost")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let address = if !private_host.is_empty() {
        private_host.to_owned()
    } else if let (Some(ip), Some(port)) = (
        endpoint
            .get("ip")
            .and_then(Value::as_str)
            .filter(|ip| !ip.is_empty()),
        endpoint
            .get("secuPort")
            .and_then(Value::as_str)
            .filter(|port| !port.is_empty()),
    ) {
        format!("https://{ip}:{port}")
    } else {
        "https://eaichat.ctyun.cn:443".to_owned()
    };
    let url = reqwest::Url::parse(&address).map_err(|_| anyhow!("EAI 地址无效"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("EAI 地址必须是 HTTPS 源地址");
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn read_response(response: Response) -> Result<Vec<u8>> {
    if !response.status().is_success() {
        bail!("EAI 请求失败，HTTP {}", response.status().as_u16());
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow!("读取 EAI 响应失败"))?;
    if bytes.len() as u64 > MAX_RESPONSE {
        bail!("EAI 响应超过大小限制");
    }
    Ok(bytes)
}

fn data(request: RequestBuilder) -> Result<Value> {
    shutdown::check()?;
    let response = send(request)?;
    let envelope: Value =
        serde_json::from_slice(&read_response(response)?).context("EAI 响应不是有效 JSON")?;
    let code = envelope.get("resultCode");
    if code != Some(&json!(0)) && code != Some(&json!("0")) {
        bail!("EAI 请求返回业务错误");
    }
    envelope
        .get("data")
        .cloned()
        .ok_or_else(|| anyhow!("EAI 响应缺少数据"))
}

fn send(request: RequestBuilder) -> Result<Response> {
    request.send().map_err(|_| anyhow!("EAI 网络请求失败"))
}

fn base_headers(request: RequestBuilder, xuid: &str) -> RequestBuilder {
    request
        .header("User-Agent", USER_AGENT)
        .header("x-client-trace-id", Uuid::new_v4().to_string())
        .header("x-eai-xuid", xuid)
        .header("x-eai-env", "pubWeb")
        .header("x-eai-version", VERSION)
        .header("x-user-agent", USER_AGENT)
        .header("x-eai-source", "web-eai")
        .header("YL-Main-Version", VERSION)
        .header("YL-Product-Id", "5")
}

fn signature(
    query: &[(&str, &str)],
    body: &[u8],
    key: &str,
    timestamp: &str,
    random: &str,
) -> String {
    let mut parameters = query.to_vec();
    parameters.sort_by_key(|parameter| parameter.0);
    let mut parts: Vec<String> = parameters
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    if !body.is_empty() {
        parts.push(hex::encode(Md5::digest(body)));
    }
    parts.extend([key.to_owned(), timestamp.to_owned(), random.to_owned()]);
    hex::encode(Sha256::digest(parts.join("&").as_bytes()))
}

fn signed(
    request: RequestBuilder,
    xuid: &str,
    key: &str,
    tenant: &str,
    query: &[(&str, &str)],
    body: &[u8],
) -> Result<RequestBuilder> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("系统时间无效")?
        .as_millis()
        .to_string();
    let random = random(8);
    let mut request = base_headers(request, xuid)
        .header(
            "Web-Signature",
            signature(query, body, key, &timestamp, &random),
        )
        .header("Web-Random", random)
        .header("Web-Timestamp", timestamp);
    if !tenant.is_empty() {
        request = request.header("x-eai-tenant-id", tenant);
    }
    Ok(request)
}

fn choose_model(models: &[Value]) -> Option<&str> {
    let valid = |model: &&Value| {
        model
            .get("keyModel")
            .and_then(Value::as_str)
            .is_some_and(|key| !key.is_empty())
    };
    let available = |model: &&Value| {
        model
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(|status| {
                status.eq_ignore_ascii_case("available") || status.eq_ignore_ascii_case("avaiable")
            })
    };
    let mut candidates: Vec<_> = models.iter().filter(valid).filter(available).collect();
    if candidates.is_empty() {
        candidates = models.iter().filter(valid).collect();
    }
    candidates
        .iter()
        .find(|model| {
            model
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| {
                    kind.eq_ignore_ascii_case("text") || kind.eq_ignore_ascii_case("chat")
                })
        })
        .or_else(|| candidates.first())?
        .get("keyModel")?
        .as_str()
}

fn validate_sse(bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes).context("EAI 对话响应不是 UTF-8")?;
    let mut events = 0;
    for line in text.lines() {
        if let Some(value) = line.trim().strip_prefix("data:")
            && let Ok(event) = serde_json::from_str::<Value>(value.trim())
        {
            if !event.is_object() {
                continue;
            }
            if event.get("error").is_some_and(|error| !error.is_null()) {
                bail!("EAI 对话返回业务错误");
            }
            events += 1;
        }
    }
    if events == 0 {
        bail!("EAI 对话未返回有效事件");
    }
    Ok(())
}

pub fn chat(api: &Api, message: &str, before_send: impl FnOnce() -> Result<()>) -> Result<()> {
    let client = Client::builder()
        .https_only(true)
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(150))
        .build()
        .context("初始化 EAI HTTP 客户端失败")?;
    let xuid = format!("pubweb_{}", Uuid::new_v4());
    let gateway = data(base_headers(client.get(GATEWAY), &xuid))?;
    let gateway = serde_json::from_slice::<Value>(&decrypt(
        gateway
            .as_str()
            .ok_or_else(|| anyhow!("EAI 网关响应缺少密文"))?,
        b"chinatelecom@cnn",
    )?)
    .context("EAI 网关配置无效")?;
    let host = origin(&gateway)?;
    let sso = gateway
        .get("sso")
        .ok_or_else(|| anyhow!("EAI 网关缺少 SSO 配置"))?;
    let key = public_key(
        sso.get("ssopk")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("EAI 网关缺少公钥"))?,
    )?;
    let key_id = sso
        .get("ssopkid")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow!("EAI 网关缺少公钥编号"))?;
    let client_key = random(16);
    let encrypted = key
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, client_key.as_bytes())
        .map_err(|_| anyhow!("EAI 公钥加密失败"))?;
    let ticket = api.ticket(SERVICE).context("获取 EAI 登录票据失败")?;
    let authorized = data(
        base_headers(
            client.post(format!("{host}/sso/login/v2/iam/ticketAuthorize")),
            &xuid,
        )
        .form(&[
            ("loginType", "iamTicket"),
            ("clientId", "eaiapp"),
            ("iamTicket", &ticket),
            ("redirectUri", SERVICE),
            ("clientKey", &hex::encode(encrypted)),
            ("clientKeyId", key_id),
        ]),
    )?;
    let session_key = decrypt(
        authorized
            .get("sessionKey")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("EAI 授权缺少会话密钥"))?,
        client_key.as_bytes(),
    )?;
    let session_key = std::str::from_utf8(&session_key).context("EAI 会话密钥无效")?;
    if session_key.is_empty() {
        bail!("EAI 会话密钥为空");
    }
    let tenants = data(signed(
        client.get(format!("{host}/ai/portal/wenc/v2/user/queryUserTenantInfo")),
        &xuid,
        session_key,
        "",
        &[],
        &[],
    )?)?;
    let tenants = tenants
        .as_array()
        .or_else(|| tenants.get("data").and_then(Value::as_array))
        .ok_or_else(|| anyhow!("EAI 租户响应无效"))?;
    let tenant = tenants.first().ok_or_else(|| anyhow!("EAI 账号没有租户"))?;
    let tenant_id = tenant
        .get("tenantId")
        .and_then(Value::as_i64)
        .filter(|id| *id != 0)
        .ok_or_else(|| anyhow!("EAI 租户编号无效"))?;
    let tenant_header = tenant
        .get("tenantIdStr")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| tenant_id.to_string());
    let query = [("type", "all")];
    let models = data(signed(
        client
            .get(format!("{host}/ai/portal/wenc/v2/openai/chat/queryModels"))
            .query(&query),
        &xuid,
        session_key,
        &tenant_header,
        &query,
        &[],
    )?)?;
    let model = choose_model(
        models
            .as_array()
            .ok_or_else(|| anyhow!("EAI 模型响应无效"))?,
    )
    .ok_or_else(|| anyhow!("EAI 没有可用模型"))?;
    let body = serde_json::to_vec(
        &json!({"key_model": model, "messages": [{"role": "user", "content": message}],
        "stream": true, "client_retry": false, "web_search": false, "tenantId": tenant_id, "enable_thinking": false}),
    )?;
    let request = client.post(format!("{host}/ai/portal/wenc/v3/openai/chat/completions"));
    let request = signed(request, &xuid, session_key, &tenant_header, &[], &body)?
        .header("Content-Type", "application/json")
        .body(body);
    shutdown::check()?;
    before_send()?;
    let response = send(request)?;
    validate_sse(&read_response(response)?)
}

#[cfg(test)]
#[path = "../../tests/unit/ctyun/eai.rs"]
mod tests;
