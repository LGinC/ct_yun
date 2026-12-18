use super::api::{Api, data, number};
use crate::model::auth::CLINK;
use anyhow::{Context, Result};
use reqwest::Method;
use serde_json::{Value, json};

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
    let page = data(
        api.request(Method::POST, "/api/desktop/client/pageDesktop")
            .json(&json!({
                "getCnt":20, "desktopTypes":["1","2001","2002","2003"], "sortType":"createTimeV1"
            })),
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
    result
        .get_mut("desktopInfo")
        .filter(|v| v.is_object())
        .map(Value::take)
        .context("未获取到云电脑连接信息")
}

#[cfg(test)]
#[path = "../../tests/unit/ctyun/desktop.rs"]
mod tests;
