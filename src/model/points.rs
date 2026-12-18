use chrono::{DateTime, FixedOffset};
use serde::Serialize;
use std::fmt;

pub(crate) const TASKS: [&str; 3] = ["登录AI云电脑", "使用1小时", "与AI对话1次"];

#[derive(Serialize)]
pub(crate) struct Snapshot {
    pub(crate) updated_at: DateTime<FixedOffset>,
    pub(crate) points: u64,
    pub(crate) tasks: Vec<Task>,
}

#[derive(Serialize)]
pub(crate) struct Task {
    pub(crate) name: String,
    pub(crate) status: Option<i64>,
    pub(crate) progress: i64,
}

impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "通用积分 {}", self.points)?;
        for t in self.tasks.iter().take(TASKS.len()) {
            let state = match t.status {
                Some(2) => "已完成".into(),
                None => "未返回".into(),
                _ if t.name == TASKS[1] => format!("进行中 {}/60 分钟", t.progress / 60),
                _ if t.progress > 0 => format!("进行中 {}", t.progress),
                _ => "待完成".into(),
            };
            write!(f, " | {} {state}", t.name)?;
        }
        Ok(())
    }
}
