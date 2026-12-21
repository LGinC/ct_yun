mod keepalive;
pub(super) mod points;
pub(super) mod redeem;

use crate::{
    auth::with_session,
    health::Monitor,
    model::{auth::NATIVE, config::Config},
    shutdown,
    store::{self, log},
};
use anyhow::Result;
use std::{thread, time::Duration};

fn finish_sync(cfg: &Config, monitor: &Monitor<'_>, result: Result<()>) -> Duration {
    let synced_at = monitor.synced(result.is_ok());
    if let Err(err) = result {
        log(cfg, format_args!("同步失败。{err}"));
        return Duration::from_secs(60);
    }
    cfg.points_delay(synced_at.time())
}

pub(super) fn run(cfg: &Config) -> Result<()> {
    let _lock = store::lock(&cfg.data_dir.join("run.lock"))?;
    shutdown::listen()?;
    let monitor = Monitor::start(cfg)?;
    log(
        cfg,
        format_args!(
            "后台服务启动 | 北京时间 | 积分查询间隔 非夜间 {} 分钟，夜间 {} 分钟 | {}",
            cfg.points_interval_minutes,
            cfg.night.points_interval_minutes,
            cfg.keepalive.plan_at(crate::now().time())
        ),
    );
    thread::scope(|scope| {
        if cfg.keepalive.enabled {
            scope.spawn(|| keepalive::run(cfg, &monitor));
        }
        let mut previous_usage = None;
        while !shutdown::requested() {
            let result = with_session(cfg, NATIVE, |api| {
                shutdown::check()?;
                points::tick(api, cfg, &mut previous_usage, &monitor)
            });
            shutdown::wait(finish_sync(cfg, &monitor, result));
        }
    });
    log(cfg, "后台服务已停止");
    Ok(())
}
