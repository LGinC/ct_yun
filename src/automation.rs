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

pub(super) fn run(cfg: &Config) -> Result<()> {
    let _lock = store::lock(&cfg.data_dir.join("run.lock"))?;
    shutdown::listen()?;
    let monitor = Monitor::start(cfg)?;
    log(
        cfg,
        format_args!(
            "后台服务启动 | 北京时间 | 积分查询间隔 {} 分钟 | {}",
            cfg.points_interval_minutes,
            cfg.keepalive.plan_at(crate::now().time())?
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
                points::tick(api, cfg, &mut previous_usage)
            });
            monitor.synced(result.is_ok());
            let mut wait = cfg.points_interval_minutes * 60;
            if let Err(err) = result {
                log(cfg, format_args!("同步失败。{err}"));
                wait = wait.min(60);
            }
            shutdown::wait(Duration::from_secs(wait));
        }
    });
    log(cfg, "后台服务已停止");
    Ok(())
}
