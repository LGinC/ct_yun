use super::redeem;
use crate::{
    auth::session_error,
    ctyun::{
        api::{Api, data, number, required},
        eai,
    },
    health::{AiStatus, Monitor},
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

pub(crate) fn last_ai_attempt(cfg: &Config, today: NaiveDate) -> Result<Option<NaiveDate>> {
    let day = load(&account_dir(cfg).join("ai.json"))?;
    ensure!(
        day.is_none_or(|day| day <= today),
        "AI 记录日期晚于今天，已暂停发送"
    );
    Ok(day)
}

fn ai(api: &Api, cfg: &Config, snapshot: &mut Snapshot) -> Result<AiStatus> {
    let today = snapshot.updated_at.date_naive();
    let last = last_ai_attempt(cfg, today)?;
    if !should_chat(today, last, &snapshot.tasks) {
        return Ok(if snapshot.tasks[2].status == Some(2) {
            AiStatus::Completed
        } else if last == Some(today) {
            AiStatus::Pending
        } else {
            AiStatus::Waiting
        });
    }
    eai::chat(api, &cfg.ai.message, || {
        ensure!(now().date_naive() == today, "跨日，稍后重新检查 AI 任务");
        save(&account_dir(cfg).join("ai.json"), &today)
    })?;
    if shutdown::requested() {
        log(cfg, "已发送 AI 对话，停止前不再刷新积分");
        return Ok(AiStatus::Pending);
    }
    *snapshot = refresh(api, cfg)?;
    if snapshot.updated_at.date_naive() != today {
        return Ok(AiStatus::Waiting);
    }
    if snapshot.tasks[2].status == Some(2) {
        log(cfg, "AI 对话任务已确认完成");
        Ok(AiStatus::Completed)
    } else {
        log(cfg, "已发送 AI 对话，等待积分接口确认，今日不再重复发送");
        Ok(AiStatus::Pending)
    }
}

pub(super) fn tick(
    api: &Api,
    cfg: &Config,
    previous_usage: &mut Option<(NaiveDate, i64)>,
    monitor: &Monitor<'_>,
) -> Result<()> {
    let snapshot = refresh(api, cfg)?;
    log(
        cfg,
        format_args!(
            "[积分查询] {} | {}",
            snapshot.summary(*previous_usage),
            cfg.keepalive.plan_at(snapshot.updated_at.time())?
        ),
    );
    *previous_usage = snapshot.usage();
    run_tasks(api, cfg, snapshot, monitor)
}

fn run_tasks(api: &Api, cfg: &Config, mut snapshot: Snapshot, monitor: &Monitor<'_>) -> Result<()> {
    if !shutdown::requested() && cfg.ai.enabled {
        let result = ai(api, cfg, &mut snapshot);
        monitor.ai(&result);
        if let Err(err) = result
            && session_error(&err).is_some()
        {
            return Err(err);
        }
    }
    if !shutdown::requested() && cfg.redeem.enabled {
        ensure!(
            snapshot.updated_at.date_naive() == now().date_naive(),
            "跨日，稍后重新检查积分余额"
        );
        ensure!(api.profile()?.bonded_device, "未绑定设备，无法兑换");
        let result = redeem::run(api, cfg, snapshot.points);
        monitor.redeem(&result);
        if let Err(err) = result
            && session_error(&err).is_some()
        {
            return Err(err);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/automation/points.rs"]
mod tests;
