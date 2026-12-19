use super::api::{Api, data, number};
use crate::model::auth::CLINK;
use anyhow::{Context, Result, ensure};
use reqwest::Method;
use serde_json::{Value, json};

pub const LISTS: [&str; 3] = ["desktopList", "desktopPoolList", "preemptionDesktopList"];

// 两个 pageDesktop 接口都支持 getCnt，取更大的完整列表以免拼接时重复设备。
pub fn list(count: usize, fetch: impl FnMut(usize) -> Result<Value>) -> Result<Value> {
    list_until(count, fetch, |_| false)
}

fn list_until(
    mut count: usize,
    mut fetch: impl FnMut(usize) -> Result<Value>,
    found: impl Fn(&Value) -> bool,
) -> Result<Value> {
    let mut previous = None;
    loop {
        let page = fetch(count)?;
        let received: usize = LISTS
            .iter()
            .filter_map(|key| page[*key].as_array())
            .map(Vec::len)
            .sum();
        let total = number(&page["totalCnt"])
            .or_else(|| number(&page["total"]))
            .and_then(|n| usize::try_from(n).ok());
        if found(&page) || total.map_or(received < count, |n| received >= n) {
            return Ok(page);
        }
        ensure!(
            previous.is_none_or(|n| received > n),
            "云电脑列表未返回全部设备"
        );
        previous = Some(received);
        count = count.checked_mul(2).context("云电脑数量异常")?;
    }
}

pub fn desktop_id(d: &Value) -> Option<u64> {
    ["desktopId", "objId"]
        .iter()
        .find_map(|k| number(&d[k]).filter(|n| *n > 0).map(|n| n as u64))
}

fn select(page: &Value, wanted: u64) -> Option<u64> {
    page["desktopList"]
        .as_array()?
        .iter()
        .filter(|d| {
            (d["forbiddenConnect"].is_null() || d["forbiddenConnect"] == false)
                && (number(&d["useStatus"]) == Some(25) || d["useStatusText"] == "运行中")
        })
        .filter_map(desktop_id)
        .find(|id| wanted == 0 || *id == wanted)
}

pub fn connect(api: &Api, wanted: u64) -> Result<Value> {
    let page = list_until(
        20,
        |count| {
            let body = json!({
                "getCnt": count,
                "desktopTypes": ["1", "2001", "2002", "2003"],
                "sortType": "createTimeV1"
            });
            data(
                api.request(Method::POST, "/api/desktop/client/pageDesktop")
                    .json(&body),
            )
        },
        |page| select(page, wanted).is_some(),
    )?;
    let id = select(&page, wanted).context("没有符合条件且运行中的云电脑")?;
    let target = id.to_string();
    let mut form = CLINK.form(&api.device);
    form.extend([
        ("objId", target.as_str()),
        ("objType", "0"),
        ("osType", "15"),
        ("deviceId", CLINK.kind),
        ("vdCommand", ""),
        ("ipAddress", ""),
        ("macAddress", ""),
    ]);
    let mut result = data(
        api.request(Method::POST, "/api/desktop/client/connect")
            .form(&form),
    )?;
    connection_info(&mut result, id)
}

fn connection_info(result: &mut Value, selected_id: u64) -> Result<Value> {
    let info = result
        .get_mut("desktopInfo")
        .filter(|v| v.is_object())
        .context("未获取到云电脑连接信息")?;
    ensure!(
        number(&info["desktopId"]).and_then(|id| u64::try_from(id).ok()) == Some(selected_id),
        "云电脑连接信息与选定设备不一致"
    );
    Ok(info.take())
}

#[cfg(test)]
#[path = "../../tests/unit/ctyun/desktop.rs"]
mod tests;
