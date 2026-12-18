use anyhow::{Result, ensure};
use std::{
    sync::{Condvar, Mutex},
    time::Duration,
};

static STOP: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();

pub fn listen() -> Result<()> {
    ctrlc::set_handler(|| {
        *STOP.lock().unwrap() = true;
        WAKE.notify_all();
    })?;
    Ok(())
}

pub fn requested() -> bool {
    *STOP.lock().unwrap()
}

pub fn check() -> Result<()> {
    ensure!(!requested(), "后台服务正在停止");
    Ok(())
}

pub fn wait(duration: Duration) {
    let _ = WAKE
        .wait_timeout_while(STOP.lock().unwrap(), duration, |stop| !*stop)
        .unwrap();
}
