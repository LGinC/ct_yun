use super::redeem;
use crate::{
    ctyun::{
        api::{Api, code, data, number, required},
        eai,
    },
    model::{
        config::Config,
        points::{Snapshot, TASKS, Task},
    },
    now, shutdown,
    store::{account_dir, load, log, save},
};
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use reqwest::Method;
use serde_json::Value;

fn parse_tasks(data: &Value) -> Result<Vec<Task>> {
    let mut tasks = TASKS
        .map(|name| Task {
            name: name.to_owned(),
            status: None,
            progress: None,
        })
        .into_iter()
        .collect::<Vec<_>>();
    for task in data.as_array().context("积分任务列表格式错误")? {
        let name = required(task, "taskDefName")?;
        let status = number(&task["status"]);
        let progress = number(&task["currentProgress"]);
        let item = Task {
            name: name.into(),
            status,
            progress,
        };
        if let Some(idx) = TASKS.iter().position(|&s| s == name) {
            tasks[idx] = item;
        } else {
            tasks.push(item);
        }
    }
    Ok(tasks)
}

fn total(data: &Value) -> Result<u64> {
    let mut points = 0i64;
    for item in data.as_array().context("积分余额格式错误")? {
        if number(&item["pointType"]) == Some(1) {
            let value = number(&item["points"]).context("积分值错误")?;
            points = points.checked_add(value).context("积分总数异常")?;
        }
    }
    points.try_into().context("积分余额为负数")
}

pub fn refresh(api: &Api, cfg: &Config) -> Result<Snapshot> {
    let day = now().date_naive();
    let tasks = parse_tasks(&data(api.request(
        Method::GET,
        "/selforder/api/marketing/userPoints/getTaskList",
    ))?)?;
    let points = total(&data(api.request(
        Method::GET,
        "/selforder/api/marketing/userPoints/getUserPoints",
    ))?)?;
    let snapshot = Snapshot {
        updated_at: now(),
        points,
        tasks,
    };
    ensure!(
        snapshot.updated_at.date_naive() == day,
        "跨日，稍后重新查询积分任务"
    );
    save(&account_dir(cfg).join("status.json"), &snapshot)?;
    Ok(snapshot)
}

fn should_chat(today: NaiveDate, last: Option<NaiveDate>, tasks: &[Task]) -> bool {
    last.is_none_or(|day| day < today)
        && tasks
            .iter()
            .any(|t| t.name == TASKS[2] && matches!(t.status, Some(0 | 1)))
}

fn ai(api: &Api, cfg: &Config, snapshot: &mut Snapshot) -> Result<()> {
    let path = account_dir(cfg).join("ai.json");
    let today = snapshot.updated_at.date_naive();
    if !should_chat(today, load(&path)?, &snapshot.tasks) {
        return Ok(());
    }
    eai::chat(api, &cfg.ai.message, || {
        ensure!(now().date_naive() == today, "跨日，稍后重新检查 AI 任务");
        save(&path, &today)
    })?;
    if shutdown::requested() {
        log(cfg, "已发送 AI 对话，停止前不再刷新积分");
        return Ok(());
    }
    *snapshot = refresh(api, cfg)?;
    if snapshot.tasks[2].status == Some(2) {
        log(cfg, "AI 对话任务已确认完成");
    } else {
        log(cfg, "已发送 AI 对话，等待积分接口确认，今日不再重复发送");
    }
    Ok(())
}

pub(super) fn tick(
    api: &Api,
    cfg: &Config,
    previous_usage: &mut Option<(NaiveDate, i64)>,
) -> Result<()> {
    let mut snapshot = refresh(api, cfg)?;
    log(
        cfg,
        format_args!(
            "[积分查询] {} | {}",
            snapshot.summary(*previous_usage),
            cfg.keepalive.plan_at(snapshot.updated_at.time())?
        ),
    );
    *previous_usage = snapshot.usage();
    if !shutdown::requested()
        && cfg.ai.enabled
        && let Err(err) = ai(api, cfg, &mut snapshot)
    {
        log(cfg, format_args!("AI 对话任务失败。{err}"));
        if code(&err).is_some() {
            return Err(err);
        }
    }
    if !shutdown::requested() && cfg.redeem.enabled {
        ensure!(
            snapshot.updated_at.date_naive() == now().date_naive(),
            "跨日，稍后重新检查积分余额"
        );
        ensure!(api.profile()?.bonded_device, "未绑定设备，无法兑换");
        redeem::run(api, cfg, snapshot.points)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/automation/points.rs"]
mod tests;
