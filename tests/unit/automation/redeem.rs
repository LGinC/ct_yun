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
