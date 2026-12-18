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
