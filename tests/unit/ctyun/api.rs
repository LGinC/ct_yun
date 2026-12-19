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
