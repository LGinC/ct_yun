use anyhow::{Context, Result, ensure};
use chrono::{NaiveTime, Timelike};
use serde::Deserialize;
use std::{path::PathBuf, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub(crate) account: String,
    #[serde(default)]
    pub(crate) password: String,
    pub(crate) data_dir: PathBuf,
    pub(crate) log_dir: PathBuf,
    pub(crate) keepalive: Keepalive,
    pub(crate) points_interval_minutes: u64,
    pub(crate) ai: Ai,
    #[serde(default)]
    pub(crate) redeem: Redeem,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Keepalive {
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) desktop_id: u64,
    usage_window: Option<[String; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ai {
    pub(crate) enabled: bool,
    pub(crate) message: String,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Redeem {
    pub(crate) enabled: bool,
    pub(crate) desktop_id: u64,
    pub(crate) product_id: u64,
    pub(crate) product_type: String,
    pub(crate) cost_points: u64,
    pub(crate) max_quantity: u16,
    pub(crate) interval_days: u32,
    pub(crate) monthly_days: Vec<i8>,
}

impl Config {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            !self.account.trim().is_empty() && self.account != "替换为天翼账号",
            "请填写天翼账号 account"
        );
        ensure!(
            self.data_dir != self.log_dir,
            "data_dir 和 log_dir 必须分开"
        );
        ensure!(
            (1..=1440).contains(&self.points_interval_minutes),
            "积分刷新间隔范围为 1 到 1440 分钟"
        );
        ensure!(
            !self.ai.enabled || !self.ai.message.trim().is_empty(),
            "AI 消息不能为空"
        );
        self.keepalive.window()?;
        let r = &self.redeem;
        if r.enabled {
            ensure!(
                r.desktop_id > 0
                    && r.product_id > 0
                    && !r.product_type.trim().is_empty()
                    && r.cost_points > 0
                    && r.max_quantity > 0,
                "自动兑换需指定云电脑、商品、类型、单价和数量上限"
            );
            ensure!(
                r.interval_days > 0 || !r.monthly_days.is_empty(),
                "请填写兑换间隔天数或每月兑换日"
            );
            ensure!(
                r.monthly_days
                    .iter()
                    .all(|d| *d == -1 || (1..=31).contains(d)),
                "每月兑换日必须为 1 到 31 或 -1"
            );
        }
        Ok(())
    }
}

impl Keepalive {
    pub(crate) fn plan_at(&self, now: NaiveTime) -> Result<String> {
        if !self.enabled {
            return Ok("保活已关闭".into());
        }
        let Some([start, end]) = self.window()? else {
            return Ok("全天轻量保活".into());
        };
        let window = format!("{}–{}", start.format("%H:%M"), end.format("%H:%M"));
        Ok(if Self::in_window(now, start, end) {
            format!("计时窗口内（{window}）")
        } else {
            format!("轻量保活时段（计时窗口 {window}）")
        })
    }

    fn window(&self) -> Result<Option<[NaiveTime; 2]>> {
        let Some([start, end]) = &self.usage_window else {
            return Ok(None);
        };
        let parse =
            |s: &str| NaiveTime::parse_from_str(s, "%H:%M").context("usage_window 格式应为 HH:MM");
        let window = [parse(start)?, parse(end)?];
        ensure!(window[0] != window[1], "保活时段起止时间不能相同");
        Ok(Some(window))
    }

    fn in_window(now: NaiveTime, start: NaiveTime, end: NaiveTime) -> bool {
        if start < end {
            (start..end).contains(&now)
        } else {
            now >= start || now < end
        }
    }

    pub(crate) fn cycle(&self, now: NaiveTime) -> Result<(bool, Duration)> {
        let Some([start, end]) = self.window()? else {
            return Ok((false, Duration::from_secs(60)));
        };
        let formal = Self::in_window(now, start, end);
        let boundary = if formal { end } else { start };
        let left = (boundary.num_seconds_from_midnight() + 86400 - now.num_seconds_from_midnight())
            % 86400;
        let left = Duration::from_secs(u64::from(left))
            .saturating_sub(Duration::from_nanos(u64::from(now.nanosecond())));
        Ok((
            formal,
            left.min(Duration::from_secs(if formal { 4800 } else { 60 })),
        ))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/config.rs"]
mod tests;
