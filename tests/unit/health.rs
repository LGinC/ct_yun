use super::*;
use crate::store::{lock, prepare};
use std::fs;

#[test]
fn health_uses_the_scheduled_deadline_plus_three_minutes() -> Result<()> {
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../config.example.yaml"))?;
    for (clock, minutes) in [
        ("12:00", 20),
        ("00:00", 31),
        ("22:55", 31),
        ("07:40", 25),
        ("03:58", 5),
    ] {
        let last = DateTime::parse_from_rfc3339(&format!("2026-01-01T{clock}:00+08:00"))?;
        let state = Runtime {
            keepalive_mode: "lightweight".into(),
            last_keepalive: Some(last),
            last_sync: Some(last),
            ..Runtime::default()
        };
        let deadline = last + Duration::minutes(minutes);
        assert!(state.fresh(&cfg, deadline, Some(last)), "{clock}");
        assert!(
            !state.fresh(&cfg, deadline + Duration::seconds(1), Some(last)),
            "{clock}"
        );
    }
    cfg.keepalive.enabled = false;
    for (clock, minutes) in [("12:00", 123), ("23:30", 243), ("05:00", 185)] {
        let last = DateTime::parse_from_rfc3339(&format!("2026-01-01T{clock}:00+08:00"))?;
        let state = Runtime {
            last_sync: Some(last),
            ..Runtime::default()
        };
        let deadline = last + Duration::minutes(minutes);
        assert!(state.fresh(&cfg, deadline, Some(last)), "{clock}");
        assert!(
            !state.fresh(&cfg, deadline + Duration::seconds(1), Some(deadline)),
            "{clock}"
        );
    }
    Ok(())
}

#[test]
fn snapshot_must_be_recent_even_when_the_worker_just_synced() -> Result<()> {
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../config.example.yaml"))?;
    cfg.keepalive.enabled = false;
    cfg.points_interval_minutes = 11;
    cfg.night.points_interval_minutes = 11;
    let time = now();
    let state = Runtime {
        last_sync: Some(time),
        ..Runtime::default()
    };
    let boundary = time - Duration::minutes(14);
    assert!(state.fresh(&cfg, time, Some(boundary)));
    assert!(!state.fresh(&cfg, time, Some(boundary - Duration::seconds(1))));
    assert!(!state.fresh(&cfg, time, Some(time + Duration::seconds(1))));
    assert!(!state.fresh(&cfg, time, None));
    Ok(())
}

#[test]
fn health_checks_ai_history_without_modifying_it_or_requiring_it_when_disabled() -> Result<()> {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../config.example.yaml"))?;
    cfg.data_dir = dir.join("data");
    cfg.log_dir = dir.join("logs");
    cfg.keepalive.enabled = false;
    prepare(&cfg)?;
    let guard = lock(&cfg.data_dir.join("run.lock"))?;
    let monitor = Monitor::start(&cfg)?;
    save(
        &account_dir(&cfg).join("status.json"),
        &Snapshot {
            updated_at: now(),
            points: 10,
            tasks: vec![],
        },
    )?;
    monitor.synced(true);
    check(&cfg)?;
    monitor.ai(&Err(anyhow::anyhow!("EAI 没有可用模型")));
    monitor.synced(true);
    assert!(check(&cfg).is_err());
    monitor.ai(&Ok(AiStatus::Completed));
    monitor.synced(true);
    check(&cfg)?;
    let ai = account_dir(&cfg).join("ai.json");
    let runtime = cfg.data_dir.join("runtime.json");
    let original = fs::read(&runtime)?;
    save(&ai, &(now().date_naive() + Duration::days(7)))?;
    assert!(check(&cfg).is_err());
    fs::write(&ai, b"{")?;
    assert!(check(&cfg).is_err());
    assert_eq!(fs::read(&ai)?, b"{");
    assert_eq!(fs::read(&runtime)?, original);
    cfg.ai.enabled = false;
    check(&cfg)?;
    drop(guard);
    fs::remove_dir_all(dir)?;
    Ok(())
}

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
            .fresh(&cfg, now() + Duration::minutes(4), Some(now()))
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
