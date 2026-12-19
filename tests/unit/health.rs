use super::*;
use crate::store::{lock, prepare};
use std::fs;

#[test]
fn health_tracks_independent_workers_and_rejects_stale_or_stopped_runs() -> Result<()> {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../config.example.yaml"))?;
    cfg.data_dir = dir.join("data");
    cfg.log_dir = dir.join("logs");
    prepare(&cfg)?;
    let guard = lock(&cfg.data_dir.join("run.lock"))?;
    let monitor = Monitor::start(&cfg)?;
    assert!(check(&cfg).is_err());
    save(
        &account_dir(&cfg).join("status.json"),
        &Snapshot {
            updated_at: now(),
            points: 10,
            tasks: vec![],
        },
    )?;
    monitor.synced(true);
    assert!(check(&cfg).is_err());
    monitor.connected(true);
    check(&cfg)?;
    assert!(
        !monitor
            .state
            .lock()
            .unwrap()
            .fresh(&cfg, now() + Duration::minutes(4))
    );
    for _ in 0..3 {
        monitor.disconnected();
    }
    assert!(check(&cfg).is_err());
    monitor.connected(false);
    check(&cfg)?;
    for _ in 0..3 {
        monitor.synced(false);
    }
    assert!(check(&cfg).is_err());
    monitor.synced(true);
    check(&cfg)?;
    let path = account_dir(&cfg).join("redeem.json");
    save(
        &path,
        &json!({
            "last_attempt":now().date_naive(), "last_success":null,
            "pending":{"busiChannel":"010", "orderType":1, "pointType":1, "points":10,
            "sku":[{"execSort":1,"prodId":1,"prodType":"time",
            "attrs":[{"attrKey":"bindDesktopId","attrVal":2}]}]}
        }),
    )?;
    assert!(check(&cfg).is_err());
    redeem::resolve(&cfg, false)?;
    check(&cfg)?;
    cfg.keepalive.enabled = false;
    let monitor = Monitor::start(&cfg)?;
    monitor.synced(true);
    check(&cfg)?;
    drop(guard);
    assert!(check(&cfg).is_err());
    cfg.account = "different-user".into();
    assert!(!account_dir(&cfg).join("status.json").exists());
    assert!(check(&cfg).unwrap_err().to_string().contains("其他账号"));
    fs::remove_dir_all(dir)?;
    Ok(())
}
