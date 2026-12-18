use super::*;

#[test]
fn stale_error_cannot_delete_new_login_or_other_profile() -> Result<()> {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../config.example.yaml"))?;
    cfg.data_dir = dir.join("data");
    cfg.log_dir = dir.join("logs");
    crate::store::prepare(&cfg)?;
    let mut profile = json!({"userId":1,"userEid":"a","tenantId":2,"secretKey":"old",
        "commonLoginReqHeader":"h","bondedDevice":true});
    save(&profile_path(&cfg, NATIVE), &profile)?;
    save(&profile_path(&cfg, CLINK), &profile)?;
    let old = session(&cfg, NATIVE)?;
    profile["secretKey"] = json!("new");
    save(&profile_path(&cfg, NATIVE), &profile)?;
    let expired = anyhow::Error::new(api::ApiError(40010));
    invalidate(&cfg, &old, &expired)?;
    let new = session(&cfg, NATIVE)?;
    assert_eq!(new.profile()?.secret_key, "new");
    assert_eq!(new.device, old.device);
    invalidate(&cfg, &new, &expired)?;
    assert!(session(&cfg, NATIVE).is_err());
    assert_eq!(session(&cfg, CLINK)?.profile()?.secret_key, "old");
    fs::remove_dir_all(dir)?;
    Ok(())
}
