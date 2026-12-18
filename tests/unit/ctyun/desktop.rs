use super::*;

#[test]
fn selects_only_running_allowed_desktop() {
    let page = json!({"desktopList":[
        {"objId":"1","useStatus":25,"forbiddenConnect":true},
        {"desktopId":2,"useStatus":"20"},
        {"desktopId":"3","useStatusText":"运行中"},
        {"desktopId":"0","objId":4,"useStatus":"25"}
    ]});
    assert_eq!(select(&page, 0), Some(3));
    assert_eq!(select(&page, 1), None);
    assert_eq!(select(&page, 4), Some(4));
}
