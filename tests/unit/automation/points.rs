use super::*;
use serde_json::json;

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
