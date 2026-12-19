use super::*;

#[test]
fn example_and_preflight() {
    let mut c: Config =
        serde_yaml_ng::from_str(include_str!("../../../config.example.yaml")).unwrap();
    assert!(c.validate().is_err());
    c.account = "test".into();
    c.validate().unwrap();
    c.redeem.enabled = true;
    assert!(c.validate().is_err());
}

#[test]
fn overnight_window_switches_at_boundary() {
    let k = Keepalive {
        enabled: true,
        desktop_id: 0,
        usage_window: Some(["23:00".into(), "01:00".into()]),
    };
    assert_eq!(
        k.cycle("00:59:59.750".parse().unwrap()).unwrap(),
        (true, Duration::from_millis(250))
    );
    for (clock, formal, seconds) in [
        ("22:59:59", false, 1),
        ("23:00:00", true, 4800),
        ("00:59:00", true, 60),
        ("01:00:00", false, 60),
    ] {
        assert_eq!(
            k.cycle(clock.parse().unwrap()).unwrap(),
            (formal, Duration::from_secs(seconds))
        );
    }
}

#[test]
fn plan_reports_disabled_and_all_day_lightweight() {
    let mut keepalive = Keepalive {
        enabled: false,
        desktop_id: 0,
        usage_window: Some(["08:31".into(), "09:01".into()]),
    };
    let now = "08:45:00".parse().unwrap();
    assert_eq!(keepalive.plan_at(now).unwrap(), "保活已关闭");
    keepalive.enabled = true;
    keepalive.usage_window = None;
    assert_eq!(keepalive.plan_at(now).unwrap(), "全天轻量保活");
}

#[test]
fn plan_reports_daytime_and_overnight_window_boundaries() {
    let mut keepalive = Keepalive {
        enabled: true,
        desktop_id: 0,
        usage_window: Some(["08:31".into(), "09:01".into()]),
    };
    for (clock, expected) in [
        ("08:30:59", "轻量保活时段（计时窗口 08:31–09:01）"),
        ("08:31:00", "计时窗口内（08:31–09:01）"),
        ("09:00:59", "计时窗口内（08:31–09:01）"),
        ("09:01:00", "轻量保活时段（计时窗口 08:31–09:01）"),
    ] {
        assert_eq!(keepalive.plan_at(clock.parse().unwrap()).unwrap(), expected);
    }
    keepalive.usage_window = Some(["23:00".into(), "01:00".into()]);
    for (clock, expected) in [
        ("22:59:59", "轻量保活时段（计时窗口 23:00–01:00）"),
        ("23:00:00", "计时窗口内（23:00–01:00）"),
        ("00:59:59", "计时窗口内（23:00–01:00）"),
        ("01:00:00", "轻量保活时段（计时窗口 23:00–01:00）"),
    ] {
        assert_eq!(keepalive.plan_at(clock.parse().unwrap()).unwrap(), expected);
    }
}
