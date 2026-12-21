use crate::{
    automation::{points, redeem},
    model::{config::Config, points::Snapshot},
    now,
    store::{account_dir, account_id, load, log, save},
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, FixedOffset};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{File, TryLockError},
    sync::Mutex,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AiStatus {
    Disabled,
    #[default]
    Waiting,
    Pending,
    Completed,
    Failed,
}

#[derive(Default, Deserialize, Serialize)]
struct Runtime {
    account_id: String,
    last_sync: Option<DateTime<FixedOffset>>,
    sync_failures: u32,
    keepalive_mode: String,
    last_keepalive: Option<DateTime<FixedOffset>>,
    keepalive_failures: u32,
    #[serde(default)]
    ai_status: AiStatus,
    last_ai_error: Option<String>,
    redeem_error: Option<String>,
}

pub(crate) struct Monitor<'a> {
    cfg: &'a Config,
    state: Mutex<Runtime>,
}

impl<'a> Monitor<'a> {
    pub fn start(cfg: &'a Config) -> Result<Self> {
        let state = Runtime {
            account_id: account_id(cfg),
            ai_status: if cfg.ai.enabled {
                AiStatus::Waiting
            } else {
                AiStatus::Disabled
            },
            keepalive_mode: if cfg.keepalive.enabled {
                "connecting"
            } else {
                "disabled"
            }
            .into(),
            ..Runtime::default()
        };
        save(&cfg.data_dir.join("runtime.json"), &state)?;
        Ok(Self {
            cfg,
            state: Mutex::new(state),
        })
    }

    fn update(&self, change: impl FnOnce(&mut Runtime)) {
        let mut state = self.state.lock().unwrap();
        change(&mut state);
        if let Err(err) = save(&self.cfg.data_dir.join("runtime.json"), &*state) {
            log(self.cfg, format_args!("更新运行状态失败。{err}"));
        }
    }

    pub fn synced(&self, success: bool) -> DateTime<FixedOffset> {
        let time = now();
        self.update(|state| {
            if success {
                state.last_sync = Some(time);
                state.sync_failures = 0;
            } else {
                state.sync_failures = state.sync_failures.saturating_add(1);
            }
        });
        time
    }

    // 可选任务的结果随本轮 synced 一起写盘，相同故障只在首次出现时告警。
    pub fn ai(&self, result: &Result<AiStatus>) {
        let mut state = self.state.lock().unwrap();
        match result {
            Ok(status) => state.ai_status = *status,
            Err(err) => {
                let message = err.to_string();
                let changed = state.ai_status != AiStatus::Failed
                    || state.last_ai_error.as_ref() != Some(&message);
                state.ai_status = AiStatus::Failed;
                state.last_ai_error = Some(message);
                drop(state);
                if changed {
                    log(self.cfg, format_args!("AI 对话任务失败。{err}"));
                }
            }
        }
    }

    pub fn redeem(&self, result: &Result<()>) {
        let error = result.as_ref().err().map(ToString::to_string);
        let mut state = self.state.lock().unwrap();
        if state.redeem_error != error {
            state.redeem_error = error;
            drop(state);
            if let Err(err) = result {
                log(self.cfg, format_args!("自动兑换暂停。{err}"));
            }
        }
    }

    pub fn connected(&self, formal: bool) {
        self.update(|state| {
            state.keepalive_mode = if formal { "timed" } else { "lightweight" }.into();
            state.last_keepalive = Some(now());
            state.keepalive_failures = 0;
        });
    }

    pub fn disconnected(&self) {
        self.update(|state| {
            state.keepalive_mode = "retrying".into();
            state.keepalive_failures = state.keepalive_failures.saturating_add(1);
        });
    }
}

impl Runtime {
    fn fresh(
        &self,
        cfg: &Config,
        time: DateTime<FixedOffset>,
        last_points: Option<DateTime<FixedOffset>>,
    ) -> bool {
        let Some(sync) = self.last_sync else {
            return false;
        };
        let recent = |last: DateTime<FixedOffset>, delay| {
            last <= time && time - last <= Duration::from_std(delay).unwrap() + Duration::minutes(3)
        };
        let interval = cfg.points_delay(sync.time());
        self.sync_failures < 3
            && recent(sync, interval)
            && last_points.is_some_and(|t| recent(t, interval))
            && (!cfg.keepalive.enabled
                || (self.keepalive_failures < 3
                    && self.last_keepalive.is_some_and(|last| {
                        let delay = match cfg.cycle(last.time()) {
                            (false, interval) if self.keepalive_mode != "timed" => interval,
                            _ => std::time::Duration::ZERO,
                        };
                        recent(last, delay)
                    })))
    }
}

pub(crate) fn check(cfg: &Config) -> Result<()> {
    let mut state: Runtime = load(&cfg.data_dir.join("runtime.json"))?.context("后台尚未启动")?;
    ensure!(
        state.account_id == account_id(cfg),
        "后台运行记录属于其他账号"
    );
    let running = match File::open(cfg.data_dir.join("run.lock"))?.try_lock_shared() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(e)) => return Err(e.into()),
    };
    let last_points =
        load::<Snapshot>(&account_dir(cfg).join("status.json"))?.map(|s| s.updated_at);
    let time = now();
    let core_healthy = running && state.fresh(cfg, time, last_points);
    if cfg.ai.enabled
        && let Err(err) = points::last_ai_attempt(cfg, time.date_naive())
    {
        state.ai_status = AiStatus::Failed;
        state.last_ai_error = Some(err.to_string());
    }
    let pending = match redeem::history(cfg) {
        Ok(history) => Some(history.is_some_and(|h| h.pending.is_some())),
        Err(err) => {
            state.redeem_error = Some(err.to_string());
            None
        }
    };
    let healthy = core_healthy
        && pending == Some(false)
        && (!cfg.ai.enabled || state.ai_status != AiStatus::Failed)
        && (!cfg.redeem.enabled || state.redeem_error.is_none());
    println!(
        "{}",
        json!({
            "healthy": healthy, "core_healthy": core_healthy, "running": running, "runtime": state,
            "last_points_success": last_points, "redeem_pending": pending
        })
    );
    ensure!(healthy, "请检查后台运行状态、AI 任务、最近日志和待确认订单");
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/health.rs"]
mod tests;
