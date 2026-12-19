use crate::{model::clink::Connection, shutdown};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand::{TryCryptoRng, rngs::SysRng};
use reqwest::Url;
use rsa::{BoxedUint, PublicKey, traits::PublicKeyParts};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::ServerName};
use serde_json::{Value, json};
use sha1::Sha1;
use std::{
    io::{ErrorKind, Read, Write},
    net::{IpAddr, TcpStream, ToSocketAddrs},
    sync::Arc,
    time::{Duration, Instant},
};
use tungstenite::{
    Error as WebSocketError, Message, WebSocket, client::IntoClientRequest,
    protocol::WebSocketConfig,
};

const INITIAL: &str = "UkVEUQIAAAACAAAAGgAAAAAAAAABAAEAAAABAAAAEgAAAAkAAAAECAAA";
const HEARTBEAT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

impl<'a> Connection<'a> {
    fn parse(info: &'a Value, formal: bool, device_code: &str) -> Result<Self> {
        let string = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or("");
        let desktop_id = super::api::number(&info["desktopId"])
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0);
        let authority = string("clinkLvsOutHost");
        let host = string("host");
        let port = string("port");
        ensure!(
            desktop_id != 0 && !authority.is_empty() && !host.is_empty() && !port.is_empty(),
            "Clink 路由信息不完整"
        );
        let endpoint = Url::parse(&format!("wss://{authority}/"))?;
        ensure!(
            endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.host().is_some()
                && endpoint.path() == "/"
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "Clink 路由地址无效"
        );
        let token = string("token");
        let account = string("tenantMemberAccount");
        ensure!(
            !formal || (!token.is_empty() && !account.is_empty() && !device_code.is_empty()),
            "Clink 正式连接所需凭据不完整"
        );
        Ok(Self {
            desktop_id,
            endpoint,
            host,
            port,
            ca: string("caCert"),
            cert: string("clientCert"),
            key: string("clientKey"),
            token,
            account,
        })
    }

    fn handshake(&self) -> Value {
        json!({
            "type": 1, "ssl": 1,
            "host": self.endpoint.host_str().unwrap_or_default().trim_matches(['[', ']']),
            "port": self.endpoint.port_or_known_default().unwrap_or(443).to_string(),
            "ca": self.ca, "cert": self.cert, "key": self.key,
            "servername": format!("{}:{}", self.host, self.port), "oqs": 0
        })
    }
}

pub fn cycle(
    info: &Value,
    user_id: i64,
    user_name: &str,
    device_code: &str,
    formal: bool,
    until: Instant,
    online: impl FnMut(),
) -> Result<()> {
    let info = Connection::parse(info, formal, device_code)?;
    let host = info
        .endpoint
        .host_str()
        .context("Clink 路由缺少主机名")?
        .trim_matches(['[', ']']);
    let port = info.endpoint.port_or_known_default().unwrap_or(443);
    let deadline = until.min(Instant::now() + HANDSHAKE_TIMEOUT);
    let mut tcp = None;
    for address in (host, port)
        .to_socket_addrs()
        .context("Clink 路由解析失败")?
    {
        shutdown::check()?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        if let Ok(stream) = TcpStream::connect_timeout(&address, remaining) {
            tcp = Some(stream);
            break;
        }
    }
    if Instant::now() >= until {
        return Ok(());
    }
    let tcp = tcp.context("Clink 连接失败")?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    ensure!(!remaining.is_zero(), "Clink 连接超时");
    tcp.set_read_timeout(Some(remaining))?;
    tcp.set_write_timeout(Some(remaining))?;
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[allow(
        deprecated,
        reason = "与 reqwest 共用 ring，Clink 协议未启用后量子密钥交换"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let verification_host = if host.parse::<IpAddr>().is_ok() {
        "clink.ctyun.cn"
    } else {
        host
    };
    let name =
        ServerName::try_from(verification_host.to_owned()).context("Clink TLS 主机名无效")?;
    let stream = StreamOwned::new(ClientConnection::new(Arc::new(config), name)?, tcp);
    let mut endpoint = info.endpoint.clone();
    endpoint.set_path(&format!("/clinkProxy/{}/MAIN", info.desktop_id));
    let mut request = endpoint.as_str().into_client_request()?;
    request
        .headers_mut()
        .insert("Origin", "https://pc.ctyun.cn".parse()?);
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", "binary".parse()?);
    let options = WebSocketConfig::default()
        .max_message_size(Some(16 << 20))
        .max_frame_size(Some(16 << 20));
    let handshake = tungstenite::client::client_with_config(request, stream, Some(options));
    if Instant::now() >= until {
        return Ok(());
    }
    let (mut socket, _) = handshake.map_err(|_| anyhow!("Clink TLS 或 WebSocket 握手失败"))?;
    socket
        .get_mut()
        .sock
        .set_read_timeout(Some(Duration::from_secs(1)))?;
    run(
        &mut socket,
        &info,
        (user_id, user_name, device_code),
        formal,
        until,
        online,
    )
}

fn run<S: Read + Write>(
    socket: &mut WebSocket<S>,
    info: &Connection<'_>,
    user: (i64, &str, &str),
    formal: bool,
    until: Instant,
    mut online: impl FnMut(),
) -> Result<()> {
    if Instant::now() >= until || shutdown::requested() {
        return Ok(());
    }
    let (user_id, user_name, device_code) = user;
    socket.send(Message::Text(info.handshake().to_string().into()))?;
    shutdown::wait(Duration::from_millis(500).min(until.saturating_duration_since(Instant::now())));
    if shutdown::requested() || Instant::now() >= until {
        let _ = socket.close(None);
        return Ok(());
    }
    socket.send(Message::Binary(STANDARD.decode(INITIAL)?.into()))?;
    let start = Instant::now();
    let mut login_sent = false;
    let mut reported = None;
    let mut next_heartbeat = start + HEARTBEAT;
    while !shutdown::requested() {
        let now = Instant::now();
        if now >= until {
            break;
        }
        ensure!(
            reported.is_some() || now.duration_since(start) < HANDSHAKE_TIMEOUT,
            "Clink 协议握手超时"
        );
        if formal
            && let Some(last) = reported
            && now >= next_heartbeat
        {
            socket.send(Message::Binary(frame(7, &[], false)?.into()))?;
            next_heartbeat = Instant::now() + HEARTBEAT;
            if now.duration_since(last) >= Duration::from_secs(60) {
                online();
                reported = Some(now);
            }
        }
        let data = match socket.read() {
            Ok(Message::Binary(data)) => data,
            Ok(Message::Close(_)) => bail!("Clink 服务端已断开连接"),
            Ok(_) => continue,
            Err(WebSocketError::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                continue;
            }
            Err(_) => bail!("Clink 读取连接失败"),
        };
        if Instant::now() >= until || shutdown::requested() {
            break;
        }
        if data.starts_with(b"REDQ") {
            socket.send(Message::Binary(redq_response(&data, &mut SysRng)?.into()))?;
            if !formal && reported.is_none() {
                online();
                reported = Some(Instant::now());
            }
            continue;
        }
        let mut offset = 0;
        while data.len().saturating_sub(offset) >= 6 {
            let kind = u16::from_le_bytes([data[offset], data[offset + 1]]);
            let size = u32::from_le_bytes(data[offset + 2..offset + 6].try_into()?) as usize;
            offset += 6;
            if size > data.len() - offset {
                break;
            }
            let payload = &data[offset..offset + size];
            offset += size;
            match kind {
                103 => {
                    let user = serde_json::to_vec(
                        &json!({"type": 1, "userName": user_name, "userInfo": "", "userId": user_id}),
                    )?;
                    socket.send(Message::Binary(frame(118, &user, true)?.into()))?;
                    if formal && !login_sent {
                        socket.send(Message::Binary(
                            login(info.desktop_id, info.token, device_code, info.account)?.into(),
                        ))?;
                        login_sent = true;
                    } else if !formal && reported.is_none() {
                        online();
                        reported = Some(Instant::now());
                    }
                }
                136 if formal => {
                    ensure!(login_sent, "Clink 在登录请求之前返回登录结果");
                    ensure!(payload.len() >= 4, "Clink 登录响应过短");
                    let result = u32::from_le_bytes(payload[..4].try_into()?);
                    ensure!(result == 0, "Clink 正式登录失败，错误码 {result}");
                    if reported.is_none() {
                        for kind in [113, 104, 116] {
                            socket.send(Message::Binary(frame(kind, &[], false)?.into()))?;
                        }
                        next_heartbeat = Instant::now() + HEARTBEAT;
                        online();
                        reported = Some(Instant::now());
                    }
                }
                _ => {}
            }
        }
    }
    let _ = socket.close(None);
    Ok(())
}

fn frame(kind: u16, payload: &[u8], extended: bool) -> Result<Vec<u8>> {
    let extra = if extended { 8 } else { 0 };
    let len = u32::try_from(payload.len()).context("Clink 报文过大")?;
    let size = len.checked_add(extra).context("Clink 报文过大")?;
    let mut bytes = Vec::with_capacity(6 + size as usize);
    bytes.extend_from_slice(&kind.to_le_bytes());
    bytes.extend_from_slice(&size.to_le_bytes());
    if extended {
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&8u32.to_le_bytes());
    }
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

fn login(desktop_id: u32, token: &str, device_code: &str, account: &str) -> Result<Vec<u8>> {
    let fields = [token, "60", device_code, account];
    let mut payload = vec![0; 36];
    payload[..4].copy_from_slice(&desktop_id.to_le_bytes());
    for (index, field) in fields.iter().enumerate() {
        ensure!(!field.contains('\0'), "Clink 登录字段包含无效字符");
        let offset = u32::try_from(payload.len())?;
        let length = u32::try_from(field.len())?
            .checked_add(1)
            .context("Clink 登录字段过长")?;
        let base = 4 + index * 8;
        payload[base..base + 4].copy_from_slice(&length.to_le_bytes());
        payload[base + 4..base + 8].copy_from_slice(&offset.to_le_bytes());
        payload.extend_from_slice(field.as_bytes());
        payload.push(0);
    }
    frame(112, &payload, false)
}

fn redq_response(challenge: &[u8], random: &mut impl TryCryptoRng) -> Result<Vec<u8>> {
    ensure!(
        challenge.starts_with(b"REDQ") && challenge.len() >= 182,
        "Clink REDQ 报文无效"
    );
    ensure!(challenge[48] == 0, "Clink REDQ 公钥长度无效");
    let modulus = BoxedUint::from_be_slice_vartime(&challenge[49..177]);
    let exponent = u32::from_be_bytes([0, challenge[179], challenge[180], challenge[181]]);
    let key = PublicKey::new(modulus, BoxedUint::from(exponent)).context("Clink REDQ 公钥无效")?;
    ensure!(key.size() == 128, "Clink REDQ 公钥长度无效");
    let cipher = key
        .oaep_encrypt_with_rng::<Sha1, _>(random, &[0])
        .context("Clink REDQ 加密失败")?;
    let mut response = vec![1, 0, 0, 0];
    response.extend_from_slice(&cipher);
    Ok(response)
}

#[cfg(test)]
#[path = "../../tests/unit/ctyun/clink.rs"]
mod tests;
