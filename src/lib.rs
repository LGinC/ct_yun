mod auth;
mod automation;
mod config;
mod ctyun;
mod health;
mod model;
mod shutdown;
mod store;

use anyhow::{Result, bail};
use auth::with_session;
use automation::{points, redeem};
use chrono::{DateTime, FixedOffset, Utc};
use model::auth::NATIVE;
use std::path::Path;

fn now() -> DateTime<FixedOffset> {
    Utc::now().with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap())
}

/// 使用指定的 YAML 配置执行命令。默认的 run 命令会持续运行。
pub fn execute(command: &str, config_path: &Path) -> Result<()> {
    let cfg = config::load(config_path)?;
    if command == "health" {
        return health::check(&cfg);
    }
    store::prepare(&cfg)?;
    match command {
        "check" => {
            store::check_writable(&cfg)?;
            println!(
                "配置有效，数据目录 {}，日志目录 {}",
                cfg.data_dir.display(),
                cfg.log_dir.display()
            );
            Ok(())
        }
        "login" => auth::login(&cfg),
        "status" => with_session(&cfg, NATIVE, |api| {
            let snapshot = points::refresh(api, &cfg)?;
            println!("{}", snapshot.summary(None));
            println!("{}", serde_json::to_string_pretty(&snapshot)?);
            Ok(())
        }),
        "catalog" => with_session(&cfg, NATIVE, redeem::catalog),
        "resolve-success" => redeem::resolve(&cfg, true),
        "resolve-failed" => redeem::resolve(&cfg, false),
        "run" => automation::run(&cfg),
        _ => bail!("未知命令，参见 --help"),
    }
}
