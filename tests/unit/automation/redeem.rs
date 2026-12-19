use super::*;

fn plan() -> Redeem {
    Redeem {
        enabled: true,
        desktop_id: 13,
        product_id: 101,
        product_type: "time".into(),
        cost_points: 30,
        max_quantity: 2,
        interval_days: 2,
        monthly_days: vec![],
    }
}

#[test]
fn monthly_interval_and_price_guards() {
    let mut p = plan();
    let day = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
    let history = History {
        last_success: day.pred_opt(),
        ..History::default()
    };
    assert!(!due(&p, &history, day));
    assert!(due(&p, &history, day.succ_opt().unwrap()));
    p.monthly_days = vec![-1];
    assert!(due(&p, &history, day));
    assert!(!due(&p, &history, day.succ_opt().unwrap()));
    let mut item = json!({"product_id":101,"product_type":"time","cost_points":30,"status":2,
        "effective":"2024-01-01 00:00:00","expires":"2028-03-01T12:00:00+08:00"});
    let t = DateTime::parse_from_rfc3339("2028-02-29T12:00:00+08:00").unwrap();
    verify(&p, &item, t).unwrap();
    item["cost_points"] = json!(31);
    assert!(verify(&p, &item, t).is_err());
    item["cost_points"] = json!(30);
    item["expires"] = json!("unknown");
    assert!(verify(&p, &item, t).is_err());
    assert_eq!(order(&p, 100)["points"], 60);
    assert_eq!(order(&p, 31)["sku"][0]["attrs"][0]["attrVal"], 13);
}

#[test]
fn catalog_dates_distinguish_missing_invalid_and_explicitly_unbounded() {
    let time = DateTime::parse_from_rfc3339("2028-02-29T12:00:00+08:00").unwrap();
    let raw = json!({"prodId":"101","prodType":"time","costPoints":"30","prodStatus":2,
        "effDate":null,"expireDate":null});
    verify(&plan(), &product(&raw), time).unwrap();
    for key in ["effDate", "expireDate"] {
        let mut sku = raw.clone();
        sku.as_object_mut().unwrap().remove(key);
        assert!(verify(&plan(), &product(&sku), time).is_err());
        for invalid in [json!(""), json!(" "), json!(0), json!("unknown")] {
            sku[key] = invalid;
            assert!(verify(&plan(), &product(&sku), time).is_err());
        }
    }
    let mut sku = raw;
    sku["effDate"] = json!("2028-02-29 12:00:01");
    assert!(verify(&plan(), &product(&sku), time).is_err());
    sku["effDate"] = json!("2028-02-29 12:00:00");
    sku["expireDate"] = json!("2028-02-29T04:00:00Z");
    verify(&plan(), &product(&sku), time).unwrap();
    sku["expireDate"] = json!("2028-02-29T03:59:59Z");
    assert!(verify(&plan(), &product(&sku), time).is_err());
}

#[test]
fn uncertain_order_remains_blocked_after_restart() {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let day = now().date_naive();
    let body = order(&plan(), 90);
    let result = submit(&path, History::default(), day, body, |request| {
        let persisted: History = load(&path)?.unwrap();
        assert_eq!(persisted.pending.as_ref(), Some(request));
        anyhow::bail!("timeout")
    });
    assert!(result.is_err());
    let persisted: History = load(&path).unwrap().unwrap();
    assert!(!due(&plan(), &persisted, day.succ_opt().unwrap()));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn history_rejects_incomplete_and_inconsistent_records_without_overwriting() -> Result<()> {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../../config.example.yaml"))?;
    cfg.account = "test-account".into();
    cfg.data_dir = root.join("data");
    cfg.log_dir = root.join("logs");
    crate::store::prepare(&cfg)?;
    let path = account_dir(&cfg).join("redeem.json");
    assert!(history(&cfg)?.is_none());

    for invalid in [
        json!({}),
        json!({"last_attempt":"2026-12-19","last_success":null}),
        json!({"last_attempt":"2026-12-19","last_success":null,"pending":null,"order":{}}),
        json!({"last_attempt":null,"last_success":null,"pending":null}),
        json!({"last_attempt":null,"last_success":"2026-12-19","pending":null}),
        json!({"last_attempt":"2026-12-19","last_success":"2026-12-20","pending":null}),
        json!({"last_attempt":"2026-12-19","last_success":null,"pending":{}}),
        json!({"last_attempt":"2026-12-19","last_success":null,"pending":42}),
        json!({"last_attempt":null,"last_success":null,"pending":order(&plan(), 90)}),
        json!({"last_attempt":"2026-12-19","last_success":"2026-12-19","pending":order(&plan(), 90)}),
    ] {
        let original = serde_json::to_vec(&invalid)?;
        std::fs::write(&path, &original)?;
        assert!(history(&cfg).is_err(), "accepted {invalid}");
        assert!(resolve(&cfg, true).is_err(), "resolved {invalid}");
        assert_eq!(std::fs::read(&path)?, original);
    }

    let original =
        json!({"last_attempt":"2026-12-19","last_success":null,"pending":order(&plan(), 90)});
    std::fs::write(&path, serde_json::to_vec(&original)?)?;
    assert!(history(&cfg)?.unwrap().pending.is_some());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn cross_day_submission_and_confirmation_conservatively_block_retries() -> Result<()> {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let attempt = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let completed = attempt.succ_opt().unwrap();
    submit(
        &path,
        History::default(),
        attempt,
        order(&plan(), 90),
        |_| Ok(completed),
    )?;
    let saved: History = load(&path)?.unwrap();
    assert_eq!(saved.last_attempt, Some(completed));
    assert_eq!(saved.last_success, Some(completed));
    assert!(!due(&plan(), &saved, completed));
    std::fs::remove_file(path)?;

    for success in [false, true] {
        let mut saved = History {
            last_attempt: Some(attempt),
            last_success: attempt.pred_opt(),
            pending: Some(order(&plan(), 90)),
        };
        confirm(&mut saved, success, completed)?;
        assert_eq!(saved.last_attempt, Some(completed));
        assert_eq!(
            saved.last_success,
            if success {
                Some(completed)
            } else {
                attempt.pred_opt()
            }
        );
        assert!(saved.pending.is_none());
        assert!(!due(&plan(), &saved, completed));
    }
    Ok(())
}
