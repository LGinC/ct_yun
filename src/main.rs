use anyhow::{Context, Result, ensure};
use std::{env, path::PathBuf};

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mut config = PathBuf::from("config.yaml");
    let mut command = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config = args.next().context("请指定 YAML 文件")?.into(),
            "--help" | "-h" => {
                println!(
                    "ct-yun [run|login|status|health|catalog|check|resolve-success|resolve-failed] [--config config.yaml]"
                );
                return Ok(());
            }
            _ => ensure!(command.replace(arg).is_none(), "命令参数错误，参见 --help"),
        }
    }
    ct_yun::execute(command.as_deref().unwrap_or("run"), &config)
}
