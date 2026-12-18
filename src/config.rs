use crate::model::config::Config;
use anyhow::{Context, Result, ensure};
use std::{env, fs, path::Path};

pub fn load(path: &Path) -> Result<Config> {
    let raw = fs::read(path).with_context(|| format!("读取配置文件 {} 失败", path.display()))?;
    let mut cfg: Config = serde_yaml_ng::from_slice(&raw).map_err(|e| {
        let pos = e
            .location()
            .map(|p| format!("第 {} 行第 {} 列", p.line(), p.column()))
            .unwrap_or_default();
        anyhow::anyhow!("YAML 配置错误 {pos}，请对照 config.example.yaml 检查字段和类型")
    })?;
    ensure!(
        !cfg.data_dir.as_os_str().is_empty() && !cfg.log_dir.as_os_str().is_empty(),
        "data_dir 和 log_dir 不能为空"
    );
    let base = path.parent().unwrap_or(Path::new("."));
    cfg.data_dir = base.join(cfg.data_dir);
    cfg.log_dir = base.join(cfg.log_dir);
    if let Ok(password) = env::var("CT_YUN_PASSWORD")
        && !password.is_empty()
    {
        cfg.password = password;
    }
    cfg.validate()?;
    Ok(cfg)
}
