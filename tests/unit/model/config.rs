use super::*;

fn config() -> Config {
    serde_yaml_ng::from_str(
        "account: test
data_dir: data
log_dir: logs
keepalive: {enabled: true}
ai: {enabled: false, message: ''}",
    )
    .unwrap()
}

#[test]
fn example_and_preflight() {
    let mut c: Config =
        serde_yaml_ng::from_str(include_str!("../../../config.example.yaml")).unwrap();
    assert!(c.validate().is_err());
    c.account = "test".into();
    c.validate().unwrap();
    let defaults = config();
    for clock in ["12:00:00", "01:00:00"] {
        let now = clock.parse().unwrap();
        assert_eq!(c.cycle(now), defaults.cycle(now));
        assert_eq!(c.points_delay(now), defaults.points_delay(now));
    }
    c.redeem.enabled = true;
    assert!(c.validate().is_err());
}

#[test]
fn day_and_night_intervals_account_for_elapsed_time_at_boundaries() {
    let cfg = config();
    cfg.validate().unwrap();
    for (clock, light, points) in [
        ("08:02:00", 17, 120),
        ("23:01:00", 28, 240),
        ("00:00:00", 28, 240),
        ("22:43:00", 17, 240),
        ("22:44:00", 28, 240),
        ("05:00:00", 28, 182),
        ("07:40:00", 22, 120),
        ("07:59:00", 17, 120),
    ] {
        let now = clock.parse().unwrap();
        assert_eq!(
            cfg.cycle(now),
            (false, Duration::from_secs(light * 60)),
            "{clock}"
        );
        assert_eq!(
            cfg.points_delay(now),
            Duration::from_secs(points * 60),
            "{clock}"
        );
    }
}

#[test]
fn custom_window_and_intervals_work_across_multiple_transitions() {
    let mut cfg = config();
    cfg.night.window = ["12:00".into(), "13:00".into()].try_into().unwrap();
    cfg.keepalive.light_interval_minutes = 1;
    cfg.night.light_interval_minutes = 55;
    cfg.points_interval_minutes = 1440;
    cfg.night.points_interval_minutes = 1400;
    cfg.validate().unwrap();
    assert_eq!(
        cfg.cycle("12:00:00".parse().unwrap()),
        (false, Duration::from_secs(3300))
    );
    assert_eq!(
        cfg.cycle("13:00:00".parse().unwrap()),
        (false, Duration::from_secs(60))
    );
    assert_eq!(
        cfg.points_delay("11:00:00".parse().unwrap()),
        Duration::from_secs(86400)
    );
}

#[test]
fn overnight_window_switches_at_boundary() {
    let mut cfg = config();
    cfg.keepalive.usage_window = Some(["23:00".into(), "01:00".into()].try_into().unwrap());
    assert_eq!(
        cfg.cycle("00:59:59.750".parse().unwrap()),
        (true, Duration::from_millis(250))
    );
    for (clock, formal, seconds) in [
        ("22:59:59", false, 1),
        ("23:00:00", true, 4800),
        ("00:59:00", true, 60),
        ("01:00:00", false, 1680),
    ] {
        assert_eq!(
            cfg.cycle(clock.parse().unwrap()),
            (formal, Duration::from_secs(seconds))
        );
    }
}

#[test]
fn plan_reports_disabled_and_all_day_lightweight() {
    let mut keepalive = config().keepalive;
    keepalive.enabled = false;
    let now = "08:45:00".parse().unwrap();
    assert_eq!(keepalive.plan_at(now), "保活已关闭");
    keepalive.enabled = true;
    assert_eq!(keepalive.plan_at(now), "全天轻量保活");
}

#[test]
fn plan_reports_daytime_and_overnight_window_boundaries() {
    let mut keepalive = config().keepalive;
    keepalive.usage_window = Some(["08:31".into(), "09:01".into()].try_into().unwrap());
    for (clock, expected) in [
        ("08:30:59", "轻量保活时段（计时窗口 08:31–09:01）"),
        ("08:31:00", "计时窗口内（08:31–09:01）"),
        ("09:00:59", "计时窗口内（08:31–09:01）"),
        ("09:01:00", "轻量保活时段（计时窗口 08:31–09:01）"),
    ] {
        assert_eq!(keepalive.plan_at(clock.parse().unwrap()), expected);
    }
    keepalive.usage_window = Some(["23:00".into(), "01:00".into()].try_into().unwrap());
    for (clock, expected) in [
        ("22:59:59", "轻量保活时段（计时窗口 23:00–01:00）"),
        ("23:00:00", "计时窗口内（23:00–01:00）"),
        ("00:59:59", "计时窗口内（23:00–01:00）"),
        ("01:00:00", "轻量保活时段（计时窗口 23:00–01:00）"),
    ] {
        assert_eq!(keepalive.plan_at(clock.parse().unwrap()), expected);
    }
}
