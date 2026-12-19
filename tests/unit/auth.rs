use super::*;

#[test]
fn only_recognized_login_failures_require_manual_verification() {
    for code in [30060, 51010, 51030, 51031, 51032, 51040] {
        assert!(needs_login(code));
    }
    for code in [40010, 50000, 50300] {
        assert!(!needs_login(code));
    }
}

#[test]
fn optional_task_errors_preserve_session_invalidation_through_context() {
    for code in [40010, 30060, 51030, 51031, 51032, 51040] {
        let error = anyhow::Error::new(api::ApiError(code)).context("获取 EAI 登录票据失败");
        assert_eq!(session_error(&error), Some(code));
    }
    assert_eq!(
        session_error(&anyhow::Error::new(api::ApiError(50300))),
        None
    );
    assert_eq!(session_error(&anyhow::anyhow!("上次兑换结果未确认")), None);
}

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
    invalidate(&cfg, &old, &anyhow::Error::new(api::ApiError(50300)))?;
    assert_eq!(session(&cfg, NATIVE)?.profile()?.secret_key, "old");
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
