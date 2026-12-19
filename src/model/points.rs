use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::{Deserialize, Serialize};

pub(crate) const TASKS: [&str; 3] = ["登录AI云电脑", "使用1小时", "与AI对话1次"];

#[derive(Deserialize, Serialize)]
pub(crate) struct Snapshot {
    pub(crate) updated_at: DateTime<FixedOffset>,
    pub(crate) points: u64,
    pub(crate) tasks: Vec<Task>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Task {
    pub(crate) name: String,
    pub(crate) status: Option<i64>,
    pub(crate) progress: Option<i64>,
}

fn duration(seconds: i64) -> String {
    if seconds < 60 {
        format!("{seconds}秒")
    } else {
        format!("{}分{:02}秒", seconds / 60, seconds % 60)
    }
}

impl Snapshot {
    pub(crate) fn usage(&self) -> Option<(NaiveDate, i64)> {
        let task = self.tasks.iter().find(|t| t.name == TASKS[1])?;
        task.status?;
        let seconds = task.progress.filter(|value| *value >= 0)?;
        Some((self.updated_at.date_naive(), seconds))
    }

    fn usage_state(&self, previous: Option<(NaiveDate, i64)>) -> String {
        let Some((today, seconds)) = self.usage() else {
            return "时长异常".into();
        };
        let change = match previous {
            Some((day, last)) if day == today => match seconds - last {
                0 => "，较上次查询无变化".into(),
                delta if delta > 0 => format!("，较上次查询增加 {}", duration(delta)),
                _ => "，较上次查询减少".into(),
            },
            _ => String::new(),
        };
        let state = if seconds >= 3600 {
            "待天翼确认"
        } else {
            "进行中"
        };
        format!("{state}（天翼累计 {}{change}）", duration(seconds))
    }

    pub(crate) fn summary(&self, previous_usage: Option<(NaiveDate, i64)>) -> String {
        let mut line = format!("通用积分 {}", self.points);
        for t in self.tasks.iter().take(TASKS.len()) {
            let state = match t.status {
                Some(2) => "已完成".into(),
                None => "未返回".into(),
                _ if t.name == TASKS[1] && t.progress.is_none() => "时长未返回".into(),
                _ if t.name == TASKS[1] => self.usage_state(previous_usage),
                _ => match t.progress {
                    Some(n) if n > 0 => format!("进行中 {n}"),
                    _ => "待完成".into(),
                },
            };
            line.push_str(&format!(" | {} {state}", t.name));
        }
        line
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/points.rs"]
mod tests;
