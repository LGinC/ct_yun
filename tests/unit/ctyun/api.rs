use super::*;
use crate::model::auth::NATIVE;

#[test]
fn login_errors_keep_the_code_and_only_show_redacted_messages_in_the_terminal() {
    let body = r#"{"code":"51010","msg":"账号 test-user 被拒绝 pass-123 capt-key aB12","data":{"secretKey":"never-print"}}"#;
    let secrets = ["test-user", "pass-123", "capt-key", "aB12"];
    let err = decode_response(body.as_bytes(), Some(&secrets))
        .context("提交图形验证码后登录失败")
        .unwrap_err();
    assert_eq!(code(&err), Some(51010));
    let detail = format!("{err:#}");
    assert!(detail.contains("账号 *** 被拒绝 *** *** ***"));
    assert!(detail.contains("51010"));
    assert!(!detail.contains("never-print"));

    let err = decode_response(body.as_bytes(), None).unwrap_err();
    assert_eq!(format!("{err:#}"), "天翼接口返回错误码 51010");
}

#[test]
fn redaction_masks_overlapping_and_adjacent_secrets_in_the_original_message() {
    let cases: &[(&str, &[&str], &str)] = &[
        (
            "test-alpha test-alpha-extra",
            &["test-alpha", "test-alpha-extra"],
            "*** ***",
        ),
        (
            "test-alpha test-alpha-extra",
            &["test-alpha-extra", "test-alpha"],
            "*** ***",
        ),
        ("xxabcdeyy", &["abc", "cde"], "xx***yy"),
        ("ABABA", &["ABA"], "***"),
        ("😀哈哈哈😃", &["哈哈"], "😀***😃"),
        ("账号甲账号", &["账号", "账号甲"], "******"),
        ("aabb", &["aa", "bb"], "******"),
        ("secret", &["secret", "*"], "***"),
        ("  拒绝 pass ", &["pass "], "拒绝 ***"),
        ("untouched", &["", "absent"], "untouched"),
    ];
    for (message, secrets, expected) in cases {
        let body = serde_json::json!({"code":51010, "msg":message}).to_string();
        let error = decode_response(body.as_bytes(), Some(secrets)).unwrap_err();
        assert_eq!(code(&error), Some(51010));
        assert_eq!(
            format!("{error:#}"),
            format!("天翼提示「{expected}」: 天翼接口返回错误码 51010")
        );
    }
}

#[test]
fn captcha_code_survives_message_fallback_and_unsafe_messages_are_omitted() {
    let body = r#"{"code":51030,"msg":"  ","message":"验证码错误"}"#;
    let err = decode_response(body.as_bytes(), Some(&[])).unwrap_err();
    assert_eq!(code(&err), Some(51030));
    assert!(format!("{err:#}").contains("验证码错误"));
    for msg in ["\x1b[2J", "a\nb", &"x".repeat(1025)] {
        let body = serde_json::json!({"code":51010, "msg":msg}).to_string();
        let err = decode_response(body.as_bytes(), Some(&[])).unwrap_err();
        assert_eq!(format!("{err:#}"), "天翼接口返回错误码 51010");
    }
}

#[test]
fn each_endpoint_has_its_own_signature() -> Result<()> {
    let mut api = Api::new(NATIVE, "dev".into())?;
    api.profile = Some(serde_json::from_value(serde_json::json!({
        "userId":123, "tenantId":456, "userEid":"eid", "secretKey":"secret",
        "commonLoginReqHeader":"common"
    }))?);
    let public = api.request(Method::GET, "/selforder/test").build()?;
    assert_eq!(public.timeout(), Some(&REQUEST_TIMEOUT));
    let h = public.headers();
    let id = h["ctg-requestid"].to_str()?;
    let ts = h["ctg-timestamp"].to_str()?;
    assert_eq!(
        h["ctg-signaturestr"],
        sha(&format!("25{id}456{ts}123204010005secret")).to_uppercase()
    );
    assert_eq!(public.url().port_or_known_default(), Some(443));
    let node = api
        .signed(Method::GET, "/api/test", Some("node"))
        .query(&[("a", "1")])
        .build()?;
    let h = node.headers();
    let id = h["ctg-requestid"].to_str()?;
    let ts = h["ctg-timestamp"].to_str()?;
    assert_eq!(
        h["ctg-signature"],
        sha(&format!("25{id}{ts}eid204010005node/api/testsecret")).to_uppercase()
    );
    assert_eq!(node.url().port(), Some(8810));
    api.identity = CLINK;
    let clink = api.request(Method::POST, "/api/test").build()?;
    assert_eq!(clink.timeout(), Some(&REQUEST_TIMEOUT));
    let h = clink.headers();
    let ts = h["ctg-timestamp"].to_str()?;
    assert_eq!(h["ctg-requestid"], ts);
    assert_eq!(
        h["ctg-signaturestr"],
        hex::encode(Md5::digest(format!("60{ts}456{ts}123103020001secret")))
    );
    assert!(!h.contains_key("ctg-common-data"));
    Ok(())
}

#[test]
fn response_reads_are_buffered_and_bounded() {
    struct CountingReader<'a> {
        bytes: &'a [u8],
        reads: usize,
    }
    impl Read for CountingReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            self.bytes.read(buffer)
        }
    }

    let body = serde_json::json!({"code": 0, "data": "x".repeat(65_536)}).to_string();
    let mut reader = CountingReader {
        bytes: body.as_bytes(),
        reads: 0,
    };
    assert_eq!(
        decode_response(&mut reader, None)
            .unwrap()
            .as_str()
            .unwrap()
            .len(),
        65_536
    );
    assert!(reader.reads < 20);
    let oversized = serde_json::json!({"code": 0, "data": "x".repeat(8 * 1024 * 1024)}).to_string();
    assert!(decode_response(oversized.as_bytes(), None).is_err());
}

#[test]
fn request_timeout_bounds_a_slow_response_body() -> Result<()> {
    use std::{
        io::{BufRead, Write},
        net::TcpListener,
        thread,
        time::Instant,
    };

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let server = thread::spawn(move || -> std::io::Result<()> {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        for line in BufReader::new(&mut stream).lines() {
            if line?.is_empty() {
                break;
            }
        }
        let body = b"{\"code\":0,\"data\":\"0123456789\"}";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )?;
        for byte in body {
            if stream.write_all(&[*byte]).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        Ok(())
    });
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()?;
    let start = Instant::now();
    let response = send(
        client
            .get(format!("http://{address}/"))
            .timeout(Duration::from_millis(250)),
    )?;
    assert!(decode(response).is_err());
    assert!(start.elapsed() < Duration::from_secs(3));
    server.join().unwrap()?;
    Ok(())
}

#[test]
fn api_instances_share_the_connection_pool() -> Result<()> {
    let native = Api::new(NATIVE, "device".into())?;
    let clink = Api::new(CLINK, "device".into())?;
    assert!(std::ptr::eq(native.http, clink.http));
    Ok(())
}
