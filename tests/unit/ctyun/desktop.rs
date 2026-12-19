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

#[test]
fn keepalive_stops_when_target_is_found() -> Result<()> {
    for (wanted, expected_calls, expected_id) in [
        (0, vec![20], 1),
        (1, vec![20], 1),
        (21, vec![20, 40], 21),
        (41, vec![20, 40, 80], 41),
    ] {
        let mut calls = Vec::new();
        let page = list_until(
            20,
            |count| {
                calls.push(count);
                let devices: Vec<_> = (1..=count.min(41))
                    .map(|id| json!({"desktopId": id, "useStatus": 25}))
                    .collect();
                Ok(json!({"desktopList": devices, "totalCnt": 41}))
            },
            |page| select(page, wanted).is_some(),
        )?;
        assert_eq!(calls, expected_calls);
        assert_eq!(select(&page, wanted), Some(expected_id));
    }

    let mut calls = Vec::new();
    let capped_page = json!({"desktopList":[{"desktopId": 1, "useStatus": 25}], "totalCnt":2});
    let page = list_until(
        1,
        |count| {
            calls.push(count);
            Ok(capped_page.clone())
        },
        |page| select(page, 1).is_some(),
    )?;
    assert_eq!(calls, [1]);
    assert_eq!(select(&page, 1), Some(1));
    assert!(
        list_until(
            1,
            |_| Ok(capped_page.clone()),
            |page| select(page, 2).is_some()
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn connection_info_requires_the_selected_desktop_id() {
    for id in [json!(7), json!("7")] {
        let mut response = json!({"desktopInfo": {"desktopId": id, "host": "example"}});
        assert_eq!(
            connection_info(&mut response, 7).unwrap()["host"],
            "example"
        );
    }

    for info in [
        json!(null),
        json!([]),
        json!({}),
        json!({"objId": 7}),
        json!({"desktopId": "invalid"}),
        json!({"desktopId": 0}),
        json!({"desktopId": -7}),
        json!({"desktopId": 8}),
    ] {
        let mut response = json!({"desktopInfo": info});
        assert!(connection_info(&mut response, 7).is_err());
    }
    assert!(connection_info(&mut json!({}), 7).is_err());
}
