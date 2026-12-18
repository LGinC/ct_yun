use super::*;
use crate::model::auth::NATIVE;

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
