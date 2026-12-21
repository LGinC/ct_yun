use super::*;
use crate::{automation::finish_sync, health, model::auth::NATIVE, store};
use serde_json::json;
use std::{fs, time::Duration};

#[test]
fn paused_tasks_do_not_speed_up_polling_or_repeat_warnings() -> Result<()> {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../../config.example.yaml"))?;
    cfg.account = "offline-test".into();
    cfg.data_dir = root.join("data");
    cfg.log_dir = root.join("logs");
    cfg.keepalive.enabled = false;
    cfg.points_interval_minutes = 11;
    cfg.night.points_interval_minutes = 11;
    cfg.redeem.enabled = true;
    cfg.redeem.desktop_id = 13;
    cfg.redeem.product_id = 101;
    cfg.redeem.product_type = "time".into();
    cfg.redeem.cost_points = 30;
    cfg.validate()?;
    store::prepare(&cfg)?;
    let dir = account_dir(&cfg);
    let guard = store::lock(&cfg.data_dir.join("run.lock"))?;
    let monitor = Monitor::start(&cfg)?;
    let mut api = Api::new(NATIVE, "test-device".into())?;
    api.profile = Some(serde_json::from_value(json!({
        "userId":1, "userEid":"id", "tenantId":2, "secretKey":"test",
        "commonLoginReqHeader":"header", "bondedDevice":true
    }))?);
    let ai = dir.join("ai.json");
    let order = dir.join("redeem.json");
    let pending = json!({
        "last_attempt":now().date_naive(), "last_success":null,
        "pending":{"busiChannel":"010","orderType":1,"pointType":1,"points":30,
            "sku":[{"execSort":1,"prodId":101,"prodType":"time",
                "attrs":[{"attrKey":"bindDesktopId","attrVal":13}]}]}
    });
    fs::write(&ai, b"invalid")?;
    save(&order, &pending)?;

    let poll = |status| -> Result<Value> {
        let snapshot = Snapshot {
            updated_at: now(),
            points: 0,
            tasks: parse_tasks(&json!([{"taskDefName":TASKS[2],"status":status}]))?,
        };
        save(&dir.join("status.json"), &snapshot)?;
        let result = run_tasks(&api, &cfg, snapshot, &monitor);
        assert_eq!(
            finish_sync(&cfg, &monitor, result),
            Duration::from_secs(660)
        );
        let state: Value = load(&cfg.data_dir.join("runtime.json"))?.unwrap();
        assert_eq!(state["sync_failures"], 0);
        assert!(state["last_sync"].is_string());
        Ok(state)
    };
    for _ in 0..3 {
        let state = poll(1)?;
        assert_eq!(state["ai_status"], "failed");
        assert!(state["last_ai_error"].as_str().unwrap().contains("ai.json"));
        assert!(state["redeem_error"].as_str().unwrap().contains("未确认"));
        assert!(health::check(&cfg).is_err());
    }
    let log = fs::read_to_string(cfg.log_dir.join("ct-yun.log"))?;
    assert_eq!(log.matches("AI 对话任务失败").count(), 1);
    assert_eq!(log.matches("自动兑换暂停").count(), 1);
    assert_eq!(fs::read(&ai)?, b"invalid");
    assert_eq!(load::<Value>(&order)?.unwrap(), pending);
    redeem::resolve(&cfg, false)?;
    fs::write(&order, b"{}")?;
    assert!(poll(1)?["redeem_error"].is_string());
    assert_eq!(fs::read(&order)?, b"{}");
    save(
        &order,
        &json!({"last_attempt":now().date_naive(), "last_success":null, "pending":null}),
    )?;
    save(&ai, &now().date_naive())?;
    let state = poll(1)?;
    assert_eq!(state["ai_status"], "pending");
    assert!(state["redeem_error"].is_null());
    assert_eq!(poll(2)?["ai_status"], "completed");
    health::check(&cfg)?;

    let offline = Err(anyhow::anyhow!("网络中断"));
    assert_eq!(
        finish_sync(&cfg, &monitor, offline),
        Duration::from_secs(60)
    );
    let state: Value = load(&cfg.data_dir.join("runtime.json"))?.unwrap();
    assert_eq!(state["sync_failures"], 1);
    drop(guard);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn missing_usage_breaks_the_comparison_without_claiming_zero() {
    let now = now();
    let mut snapshot = Snapshot {
        updated_at: now,
        points: 0,
        tasks: parse_tasks(&json!([{"taskDefName":"使用1小时","status":1}])).unwrap(),
    };
    let line = snapshot.summary(Some((now.date_naive(), 90)));
    assert!(line.contains("时长未返回"));
    assert!(!line.contains("减少"));
    assert_eq!(snapshot.usage(), None);
    snapshot.tasks[1].progress = Some(0);
    assert_eq!(snapshot.usage(), Some((now.date_naive(), 0)));
}

#[test]
fn only_general_points_and_confirmed_tasks_count() {
    assert_eq!(
        total(
            &json!([{"pointType":1,"points":20},{"pointType":2,"points":100},
        {"pointType":"1","points":"5"}])
        )
        .unwrap(),
        25
    );
    let today = now().date_naive();
    let mut tasks =
        parse_tasks(&json!([{"taskDefName":"使用1小时","status":1,"currentProgress":3600}]))
            .unwrap();
    assert_eq!(tasks[1].status, Some(1));
    assert!(!should_chat(today, None, &tasks));
    tasks[2].status = Some(1);
    assert!(should_chat(today, None, &tasks));
    assert!(!should_chat(today, Some(today), &tasks));
    tasks[2].status = Some(2);
    assert!(!should_chat(today, None, &tasks));
}
