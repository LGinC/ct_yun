use super::*;

#[test]
fn fetches_beyond_first_batch_and_detects_truncated_lists() -> Result<()> {
    let mut sizes = Vec::new();
    let page = list(20, |count| {
        sizes.push(count);
        let devices: Vec<_> = (1..=count.min(41))
            .map(|id| json!({"desktopId":id,"useStatus":25}))
            .collect();
        Ok(json!({"desktopList":devices}))
    })?;
    assert_eq!(sizes, [20, 40, 80]);
    assert_eq!(select(&page, 41), Some(41));
    let page = json!({"desktopList":[{}], "desktopPoolList":[{}], "totalCnt":3});
    assert!(list(30, |_| Ok(page.clone())).is_err());
    let mut calls = 0;
    list(30, |_| {
        calls += 1;
        Ok(json!({"desktopList":[{}],"desktopPoolList":[{}],"totalCnt":2}))
    })?;
    assert_eq!(calls, 1);
    Ok(())
}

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
