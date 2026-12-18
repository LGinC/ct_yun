use crate::{model::config::Config, now};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub fn prepare(cfg: &Config) -> Result<()> {
    for dir in [&cfg.data_dir, &cfg.log_dir] {
        fs::create_dir_all(dir).with_context(|| format!("无法创建目录 {}", dir.display()))?;
    }
    ensure!(
        cfg.data_dir.canonicalize()? != cfg.log_dir.canonicalize()?,
        "数据和日志目录不能相同"
    );
    fs::create_dir_all(account_dir(cfg))?;
    Ok(())
}

pub fn account_dir(cfg: &Config) -> PathBuf {
    cfg.data_dir
        .join(hex::encode(Sha256::digest(cfg.account.as_bytes())))
}

pub fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock()
        .with_context(|| format!("无法锁定 {}，请检查其他实例或挂载权限", path.display()))?;
    Ok(file)
}

pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match File::open(path) {
        Ok(file) => Ok(Some(serde_json::from_reader(file).map_err(|_| {
            anyhow::anyhow!("状态文件 {} 损坏，已停止相关操作", path.display())
        })?)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let result = (|| -> Result<()> {
        serde_json::to_writer_pretty(&mut file, value)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        File::open(path.parent().unwrap())?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn log(cfg: &Config, message: impl std::fmt::Display) {
    let line = format!("{} {message}", now().format("%F %T"));
    eprintln!("{line}");
    if let Err(e) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(cfg.log_dir.join("ct-yun.log"))
        .and_then(|mut f| writeln!(f, "{line}"))
    {
        eprintln!("写日志失败 {e}");
    }
}

#[cfg(test)]
#[path = "../tests/unit/store.rs"]
mod tests;
