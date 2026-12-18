mod keepalive;
pub(super) mod points;
pub(super) mod redeem;

use crate::{
    auth::with_session,
    model::{auth::NATIVE, config::Config},
    shutdown,
    store::{self, log},
};
use anyhow::Result;
use std::{thread, time::Duration};

pub(super) fn run(cfg: &Config) -> Result<()> {
    let _lock = store::lock(&cfg.data_dir.join("run.lock"))?;
    shutdown::listen()?;
    log(cfg, "后台服务启动");
    thread::scope(|scope| {
        let mut started = false;
        while !shutdown::requested() {
            let result = with_session(cfg, NATIVE, |api| {
                shutdown::check()?;
                if cfg.keepalive.enabled && !started {
                    scope.spawn(|| keepalive::run(cfg));
                    started = true;
                }
                points::tick(api, cfg)
            });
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
