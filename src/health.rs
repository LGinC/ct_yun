use crate::{
    automation::redeem,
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

#[derive(Default, Deserialize, Serialize)]
struct Runtime {
    account_id: String,
    last_sync: Option<DateTime<FixedOffset>>,
    sync_failures: u32,
    keepalive_mode: String,
    last_keepalive: Option<DateTime<FixedOffset>>,
    keepalive_failures: u32,
}

pub(crate) struct Monitor<'a> {
    cfg: &'a Config,
    state: Mutex<Runtime>,
}

impl<'a> Monitor<'a> {
    pub fn start(cfg: &'a Config) -> Result<Self> {
        let state = Runtime {
            account_id: account_id(cfg),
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

    pub fn synced(&self, success: bool) {
        self.update(|state| {
            if success {
                state.last_sync = Some(now());
                state.sync_failures = 0;
            } else {
                state.sync_failures = state.sync_failures.saturating_add(1);
            }
        });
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
    fn fresh(&self, cfg: &Config, time: DateTime<FixedOffset>) -> bool {
        let recent = |last: Option<DateTime<FixedOffset>>, minutes| {
            last.is_some_and(|t| t <= time && time - t <= Duration::minutes(minutes))
        };
        self.sync_failures < 3
            && recent(self.last_sync, cfg.points_interval_minutes as i64 + 3)
            && (!cfg.keepalive.enabled
                || (self.keepalive_failures < 3 && recent(self.last_keepalive, 3)))
    }
}

pub(crate) fn check(cfg: &Config) -> Result<()> {
    let state: Runtime = load(&cfg.data_dir.join("runtime.json"))?.context("后台尚未启动")?;
    ensure!(
        state.account_id == account_id(cfg),
        "后台运行记录属于其他账号"
    );
    let running = match File::open(cfg.data_dir.join("run.lock"))?.try_lock_shared() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(e)) => return Err(e.into()),
    };
    let points = load::<Snapshot>(&account_dir(cfg).join("status.json"))?;
    let pending = redeem::history(cfg)?.is_some_and(|h| h.pending.is_some());
    let healthy = running && state.fresh(cfg, now()) && points.is_some() && !pending;
    println!(
        "{}",
        json!({
            "healthy": healthy, "running": running, "runtime": state,
            "last_points_success": points.map(|s| s.updated_at), "redeem_pending": pending
        })
    );
    ensure!(healthy, "请检查后台运行状态、最近日志和待确认订单");
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/health.rs"]
mod tests;
