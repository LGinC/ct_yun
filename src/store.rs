use crate::{model::config::Config, now};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{BufReader, ErrorKind, Write},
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
    let dir = account_dir(cfg);
    fs::create_dir_all(&dir).with_context(|| format!("无法创建账号目录 {}", dir.display()))?;
    Ok(())
}

pub fn check_writable(cfg: &Config) -> Result<()> {
    for dir in [&cfg.data_dir, &account_dir(cfg), &cfg.log_dir] {
        check_directory(dir)?;
    }
    Ok(())
}

fn check_directory(dir: &Path) -> Result<()> {
    let path = dir.join(format!(".ct-yun-check-{}", Uuid::new_v4()));
    let mut owned = false;
    let operation = (|| -> Result<()> {
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        owned = true;
        file.try_lock()?;
        let second = OpenOptions::new().read(true).write(true).open(&path)?;
        match second.try_lock() {
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(err)) => return Err(err.into()),
            Ok(()) => anyhow::bail!("文件锁未生效"),
        }
        drop(second);
        drop(file);
        save(&path, &"check")
    })();
    let mut result =
        operation.with_context(|| format!("检查目录 {} 的写入、文件锁或重命名失败", dir.display()));
    if owned && let Err(err) = fs::remove_file(&path) {
        let message = format!("无法清理检查文件 {}: {err}", path.display());
        result = match result {
            Ok(()) => Err(anyhow::anyhow!(message)),
            Err(error) => Err(error.context(message)),
        };
    }
    result
}

pub fn account_dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join(account_id(cfg))
}

pub fn account_id(cfg: &Config) -> String {
    hex::encode(Sha256::digest(cfg.account.as_bytes()))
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
        Ok(file) => Ok(Some(
            serde_json::from_reader(BufReader::new(file))
                .map_err(|_| anyhow::anyhow!("状态文件 {} 损坏，已停止相关操作", path.display()))?,
        )),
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
    if let Err(e) = append_log(&cfg.log_dir, &line, 10 * 1024 * 1024) {
        eprintln!("写日志失败 {e}");
    }
}

fn append_log(dir: &Path, line: &str, limit: u64) -> Result<()> {
    let guard = OpenOptions::new()
        .create(true)
        .append(true)
        .read(true)
        .open(dir.join("ct-yun.log.lock"))?;
    guard.lock()?;
    let path = dir.join("ct-yun.log");
    if path.try_exists()? && path.metadata()?.len() + line.len() as u64 + 1 > limit {
        let previous = dir.join("ct-yun.log.1");
        if previous.try_exists()? {
            fs::rename(&previous, dir.join("ct-yun.log.2"))?;
        }
        fs::rename(&path, previous)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/store.rs"]
mod tests;
