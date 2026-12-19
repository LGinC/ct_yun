use crate::{
    ctyun::{
        api::{Api, data, decode, number, send},
        desktop,
    },
    model::{
        config::{Config, Redeem},
        redeem::History,
    },
    now, shutdown,
    store::{account_dir, load, lock, log, save},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use reqwest::Method;
use serde_json::{Value, json};
use std::path::Path;

fn due(plan: &Redeem, history: &History, day: NaiveDate) -> bool {
    if !plan.enabled
        || history.pending.is_some()
        || history.last_attempt.is_some_and(|last| last >= day)
    {
        return false;
    }
    if plan.monthly_days.is_empty() {
        return history
            .last_success
            .is_none_or(|last| (day - last).num_days() >= i64::from(plan.interval_days));
    }
    plan.monthly_days.contains(&(day.day() as i8))
        || (plan.monthly_days.contains(&-1) && day.succ_opt().is_some_and(|d| d.day() == 1))
}

fn desktops(api: &Api) -> Result<Vec<Value>> {
    let page = desktop::list(30, |count| {
        data(
            api.request(Method::POST, "/selforder/api/desktop/client/pageDesktop")
                .json(&json!({"getCnt":count})),
        )
    })?;
    let mut items = Vec::new();
    for key in desktop::LISTS {
        for item in page[key].as_array().into_iter().flatten() {
            if let Some(id) = desktop::desktop_id(item) {
                let name = item["desktopName"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| item["objName"].as_str());
                items.push(json!({"desktop_id":id, "name":name}));
            }
        }
    }
    Ok(items)
}

fn product(sku: &Value) -> Value {
    let mut item = json!({
        "product_id":number(&sku["prodId"]), "name":sku["prodName"], "product_type":sku["prodType"],
        "cost_points":number(&sku["costPoints"]), "status":number(&sku["prodStatus"])
    });
    // 只有显式的 null 表示该端没有期限，缺失字段必须保留为缺失。
    for (source, target) in [("effDate", "effective"), ("expireDate", "expires")] {
        if let Some(value) = sku.get(source) {
            item[target] = value.clone();
        }
    }
    item
}

fn products(api: &Api) -> Result<Vec<Value>> {
    let malls = data(
        api.request(Method::GET, "/selforder/api/selforder/prod/get")
            .query(&[("prodId", "17000000"), ("prodCode", "POINTS")]),
    )?;
    let mut items = Vec::new();
    for mall in malls.as_array().context("积分商城响应错误")? {
        for series in mall["series"].as_array().into_iter().flatten() {
            for sku in series["sku"].as_array().into_iter().flatten() {
                items.push(product(sku));
            }
        }
    }
    Ok(items)
}

pub fn catalog(api: &Api) -> Result<()> {
    let items = json!({"desktops":desktops(api)?, "products":products(api)?});
    println!("{}", serde_json::to_string_pretty(&items)?);
    Ok(())
}

fn parse_time(v: Option<&Value>, zone: &FixedOffset) -> Result<Option<DateTime<FixedOffset>>> {
    let v = v.context("商品缺少有效期字段，暂停兑换")?;
    if v.is_null() {
        return Ok(None);
    }
    let s = v.as_str().context("商品时间格式错误")?.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Ok(Some(t));
    }
    let local = NaiveDateTime::parse_from_str(&s.replace('T', " "), "%F %T%.f")
        .context("无法确认商品有效期")?;
    Ok(Some(
        zone.from_local_datetime(&local)
            .single()
            .context("无法确认商品有效期")?,
    ))
}

fn verify(plan: &Redeem, sku: &Value, time: DateTime<FixedOffset>) -> Result<()> {
    ensure!(
        sku["product_id"] == plan.product_id && sku["product_type"] == plan.product_type,
        "商品不匹配"
    );
    ensure!(
        sku["cost_points"] == plan.cost_points,
        "商品积分单价发生变化，暂停兑换"
    );
    ensure!(
        matches!(number(&sku["status"]), Some(0 | 2)),
        "商品当前不可兑换"
    );
    ensure!(
        parse_time(sku.get("effective"), time.offset())?.is_none_or(|t| time >= t)
            && parse_time(sku.get("expires"), time.offset())?.is_none_or(|t| time <= t),
        "商品不在有效期内"
    );
    Ok(())
}

fn order(plan: &Redeem, balance: u64) -> Value {
    let count = (balance / plan.cost_points).min(u64::from(plan.max_quantity));
    let sku: Vec<_> = (1..=count)
        .map(|i| {
            json!({
                "execSort":i, "prodId":plan.product_id, "prodType":plan.product_type,
                "attrs":[{"attrKey":"bindDesktopId","attrVal":plan.desktop_id}]
            })
        })
        .collect();
    json!({"busiChannel":"010","orderType":1,"pointType":1,"points":count * plan.cost_points,"sku":sku})
}

pub(crate) fn history(cfg: &Config) -> Result<Option<History>> {
    let history: Option<History> = load(&account_dir(cfg).join("redeem.json"))?;
    if let Some(history) = &history {
        history.validate()?;
    }
    Ok(history)
}

fn submit(
    path: &Path,
    mut history: History,
    day: NaiveDate,
    order: Value,
    send: impl FnOnce(&Value) -> Result<NaiveDate>,
) -> Result<()> {
    history.last_attempt = Some(day);
    history.pending = Some(order);
    save(path, &history)?;
    let completed = send(history.pending.as_ref().unwrap())
        .context("兑换结果未确认，已停止自动兑换，请核对订单")?;
    history.pending = None;
    history.last_attempt = Some(day.max(completed));
    history.last_success = history.last_attempt;
    save(path, &history).context("服务端已确认兑换，本地状态保存失败，请核对订单")
}

pub(super) fn run(api: &Api, cfg: &Config, balance: u64) -> Result<()> {
    let dir = account_dir(cfg);
    let _lock = lock(&dir.join("redeem.lock"))?;
    let path = dir.join("redeem.json");
    let history = history(cfg)?.unwrap_or_default();
    ensure!(
        history.pending.is_none(),
        "上次兑换结果未确认，自动兑换已暂停，请核对 redeem.json"
    );
    let plan = &cfg.redeem;
    let day = now().date_naive();
    if !due(plan, &history, day) || balance < plan.cost_points {
        return Ok(());
    }
    ensure!(
        desktops(api)?
            .iter()
            .any(|item| item["desktop_id"] == plan.desktop_id),
        "未找到配置的兑换目标云电脑"
    );
    let items = products(api)?;
    let sku = items
        .iter()
        .find(|sku| {
            sku["product_id"] == plan.product_id && sku["product_type"] == plan.product_type
        })
        .context("未找到配置的积分商品")?;
    let time = now();
    ensure!(time.date_naive() == day, "跨日，稍后重新检查兑换计划");
    verify(plan, sku, time)?;
    let body = order(plan, balance);
    let cost = body["points"].clone();
    // 一旦持久化待确认订单，就要继续提交并记录结果。
    shutdown::check()?;
    submit(&path, history, day, body, |request| {
        decode(send(
            api.request(Method::POST, "/selforder/api/selforder/paas/placeOrder")
                .json(request),
        )?)?;
        Ok(now().date_naive())
    })?;
    log(
        cfg,
        format_args!("兑换成功，消耗 {cost} 积分，绑定云电脑可能重启"),
    );
    Ok(())
}

fn confirm(history: &mut History, success: bool, day: NaiveDate) -> Result<()> {
    let attempt = history.last_attempt.context("兑换记录缺少提交日期")?;
    ensure!(history.pending.take().is_some(), "没有待核对的兑换");
    history.last_attempt = Some(attempt.max(day));
    if success {
        history.last_success = history.last_attempt;
    }
    Ok(())
}

pub fn resolve(cfg: &Config, success: bool) -> Result<()> {
    let dir = account_dir(cfg);
    let _lock = lock(&dir.join("redeem.lock"))?;
    let path = dir.join("redeem.json");
    let mut history = history(cfg)?.context("没有兑换记录")?;
    confirm(&mut history, success, now().date_naive())?;
    save(&path, &history)?;
    log(
        cfg,
        if success {
            "已人工确认兑换成功"
        } else {
            "已人工确认兑换失败"
        },
    );
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/automation/redeem.rs"]
mod tests;
