use super::*;

fn snapshot(progress: i64) -> Snapshot {
    Snapshot {
        updated_at: "2026-01-02T00:00:01+08:00".parse().unwrap(),
        points: 1000,
        tasks: TASKS
            .map(|name| Task {
                name: name.into(),
                status: Some(if name == TASKS[1] { 1 } else { 2 }),
                progress: Some(if name == TASKS[1] { progress } else { 1 }),
            })
            .into(),
    }
}

#[test]
fn usage_reports_seconds_and_compares_same_day_queries() {
    let current = snapshot(74);
    assert_eq!(
        current.summary(None),
        "通用积分 1000 | 登录AI云电脑 已完成 | 使用1小时 进行中（天翼累计 1分14秒） | 与AI对话1次 已完成"
    );
    assert!(
        current
            .summary(snapshot(70).usage())
            .contains("较上次查询增加 4秒")
    );
    assert!(
        current
            .summary(snapshot(74).usage())
            .contains("较上次查询无变化")
    );
    assert!(
        current
            .summary(snapshot(90).usage())
            .contains("较上次查询减少")
    );

    let mut yesterday = snapshot(74);
    yesterday.updated_at = "2026-01-01T23:59:59+08:00".parse().unwrap();
    assert_eq!(current.summary(yesterday.usage()), current.summary(None));
}

#[test]
fn usage_requires_a_reported_status_and_server_confirmation() {
    let mut current = snapshot(3600);
    assert!(
        current
            .summary(None)
            .contains("使用1小时 待天翼确认（天翼累计 60分00秒）")
    );
    current.tasks[1].status = Some(2);
    assert!(current.summary(None).contains("使用1小时 已完成"));
    current.tasks[1].status = None;
    assert!(current.summary(None).contains("使用1小时 未返回"));
    assert_eq!(current.usage(), None);
    assert_eq!(snapshot(-1).usage(), None);
    assert!(snapshot(-1).summary(None).contains("时长异常"));
    assert!(snapshot(0).summary(None).contains("天翼累计 0秒"));
}
