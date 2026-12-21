use crate::{
    auth::with_session,
    ctyun::{api::Api, clink, desktop},
    health::Monitor,
    model::{auth::CLINK, config::Config},
    now, shutdown,
    store::log,
};
use anyhow::Result;
use std::time::{Duration, Instant};

fn maintain(cfg: &Config, api: &Api, monitor: &Monitor<'_>) -> Result<()> {
    let profile = api.profile()?;
    let route = desktop::connect(api, cfg.keepalive.desktop_id)?;
    let mut mode = None;
    while !shutdown::requested() {
        let start = Instant::now();
        let (formal, interval) = cfg.cycle(now().time());
        if mode.is_some_and(|last| last != formal) {
            return Ok(());
        }
        let duration = if formal {
            interval
        } else {
            interval.min(Duration::from_secs(60))
        };
        let mut connected = false;
        clink::cycle(
            &route,
            profile.user_id,
            &profile.user_name,
            &api.device,
            formal,
            start + duration,
            || {
                connected = true;
                monitor.connected(formal);
                if mode.is_none() {
                    mode = Some(formal);
                    log(
                        cfg,
                        if formal {
                            "[保活] 计时会话已连接，开始发送心跳，累计时长以天翼记录为准"
                        } else {
                            "[保活] 轻量保活已连接，当前不发送计时心跳"
                        },
                    );
                }
            },
        )?;
        if !formal && connected {
            shutdown::wait(interval.saturating_sub(start.elapsed()));
        }
    }
    Ok(())
}

pub(super) fn run(cfg: &Config, monitor: &Monitor<'_>) {
    let mut delay = 5;
    while !shutdown::requested() {
        let start = Instant::now();
        let result = with_session(cfg, CLINK, |api| maintain(cfg, api, monitor));
        if shutdown::requested() {
            break;
        }
        if start.elapsed() > Duration::from_secs(60) || result.is_ok() {
            delay = 5;
        }
        if let Err(err) = result {
            monitor.disconnected();
            log(
                cfg,
                format_args!("[保活] 连接中断，{delay} 秒后重新获取连接信息。{err}"),
            );
            shutdown::wait(Duration::from_secs(delay));
            delay = (delay * 2).min(120);
        }
    }
}
