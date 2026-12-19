use crate::{
    auth::with_session,
    ctyun::{api::Api, clink, desktop},
    model::{auth::CLINK, config::Config},
    now, shutdown,
    store::log,
};
use anyhow::Result;
use std::time::{Duration, Instant};

fn maintain(cfg: &Config, api: &Api) -> Result<()> {
    let profile = api.profile()?;
    let route = desktop::connect(api, cfg.keepalive.desktop_id)?;
    let mut mode = None;
    while !shutdown::requested() {
        let (formal, duration) = cfg.keepalive.cycle(now().time())?;
        if mode.is_some_and(|last| last != formal) {
            return Ok(());
        }
        clink::cycle(
            &route,
            profile.user_id,
            &profile.user_name,
            &api.device,
            formal,
            duration,
            || {
                if mode.is_none() {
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
        mode = Some(formal);
    }
    Ok(())
}

pub(super) fn run(cfg: &Config) {
    let mut delay = 5;
    while !shutdown::requested() {
        let start = Instant::now();
        let result = with_session(cfg, CLINK, |api| maintain(cfg, api));
        if shutdown::requested() {
            break;
        }
        if start.elapsed() > Duration::from_secs(60) || result.is_ok() {
            delay = 5;
        }
        if let Err(err) = result {
            log(
                cfg,
                format_args!("[保活] 连接中断，{delay} 秒后重新获取连接信息。{err}"),
            );
            shutdown::wait(Duration::from_secs(delay));
            delay = (delay * 2).min(120);
        }
    }
}
