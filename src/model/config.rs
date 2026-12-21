use anyhow::{Result, ensure};
use chrono::NaiveTime;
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
    #[serde(default = "default_points_interval")]
    pub(crate) points_interval_minutes: u64,
    #[serde(default)]
    pub(crate) night: Night,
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
    usage_window: Option<Window>,
    #[serde(default = "default_light_interval")]
    pub(crate) light_interval_minutes: u64,
}

fn default_light_interval() -> u64 {
    17
}

fn default_points_interval() -> u64 {
    120
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Night {
    window: Window,
    pub(crate) light_interval_minutes: u64,
    pub(crate) points_interval_minutes: u64,
}

impl Default for Night {
    fn default() -> Self {
        Self {
            window: Window {
                start: NaiveTime::from_hms_opt(23, 1, 0).unwrap(),
                end: NaiveTime::from_hms_opt(8, 2, 0).unwrap(),
            },
            light_interval_minutes: 28,
            points_interval_minutes: 240,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "[String; 2]")]
struct Window {
    start: NaiveTime,
    end: NaiveTime,
}

impl TryFrom<[String; 2]> for Window {
    type Error = anyhow::Error;

    fn try_from([start, end]: [String; 2]) -> Result<Self> {
        let start = NaiveTime::parse_from_str(&start, "%H:%M")?;
        let end = NaiveTime::parse_from_str(&end, "%H:%M")?;
        ensure!(start != end, "时段起止时间不能相同");
        Ok(Self { start, end })
    }
}

impl Window {
    fn at(self, now: NaiveTime) -> (bool, Duration) {
        let active = if self.start < self.end {
            (self.start..self.end).contains(&now)
        } else {
            now >= self.start || now < self.end
        };
        let boundary = if active { self.end } else { self.start };
        let mut left = boundary - now;
        if boundary < now {
            left += chrono::Duration::days(1);
        }
        (active, left.to_std().unwrap())
    }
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
        for (period, light, points) in [
            (
                "非夜间",
                self.keepalive.light_interval_minutes,
                self.points_interval_minutes,
            ),
            (
                "夜间",
                self.night.light_interval_minutes,
                self.night.points_interval_minutes,
            ),
        ] {
            ensure!(
                (1..=55).contains(&light),
                "{period}轻量保活间隔范围为 1 到 55 分钟"
            );
            ensure!(
                (1..=1440).contains(&points),
                "{period}积分刷新间隔范围为 1 到 1440 分钟"
            );
        }
        ensure!(
            !self.ai.enabled || !self.ai.message.trim().is_empty(),
            "AI 消息不能为空"
        );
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

    pub(crate) fn points_delay(&self, now: NaiveTime) -> Duration {
        self.night.delay(
            now,
            self.points_interval_minutes,
            self.night.points_interval_minutes,
        )
    }

    pub(crate) fn cycle(&self, now: NaiveTime) -> (bool, Duration) {
        let (formal, left) = self
            .keepalive
            .usage_window
            .map_or((false, Duration::MAX), |window| window.at(now));
        let interval = if formal {
            Duration::from_secs(4800)
        } else {
            self.night.delay(
                now,
                self.keepalive.light_interval_minutes,
                self.night.light_interval_minutes,
            )
        };
        (formal, left.min(interval))
    }
}

impl Night {
    fn delay(&self, start: NaiveTime, day_minutes: u64, night_minutes: u64) -> Duration {
        // 跨时段时按新间隔重新判断，保留本轮已经等待的时间。
        let mut elapsed = Duration::ZERO;
        loop {
            let (night, left) = self.window.at(start + elapsed);
            let minutes = if night { night_minutes } else { day_minutes };
            let interval = Duration::from_secs(minutes * 60);
            if interval < elapsed + left {
                return elapsed.max(interval);
            }
            elapsed += left;
        }
    }
}

impl Keepalive {
    pub(crate) fn plan_at(&self, now: NaiveTime) -> String {
        if !self.enabled {
            return "保活已关闭".into();
        }
        let Some(window) = self.usage_window else {
            return "全天轻量保活".into();
        };
        let times = format!(
            "{}–{}",
            window.start.format("%H:%M"),
            window.end.format("%H:%M")
        );
        if window.at(now).0 {
            format!("计时窗口内（{times}）")
        } else {
            format!("轻量保活时段（计时窗口 {times}）")
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/config.rs"]
mod tests;
