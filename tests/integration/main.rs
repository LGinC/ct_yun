use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use uuid::Uuid;

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ct-yun-cli-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn command(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ct-yun"));
    command.current_dir(dir).env_remove("CT_YUN_PASSWORD");
    command
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed ({})\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn help_works_without_a_config_file() {
    let working_dir = TestDir::new();
    let output = command(working_dir.path())
        .arg("--help")
        .output()
        .expect("run --help");

    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ct-yun"));
    assert!(stdout.contains("check"));
    assert!(stdout.contains("health"));
    assert!(!working_dir.path().join("data").exists());
    assert!(!working_dir.path().join("logs").exists());
}

#[test]
fn check_resolves_relative_directories_from_config_location() {
    let temp = TestDir::new();
    let config_dir = temp.path().join("config");
    let working_dir = temp.path().join("working");
    fs::create_dir(&config_dir).expect("create config directory");
    fs::create_dir(&working_dir).expect("create working directory");
    let config_file = config_dir.join("config.yaml");
    let example = include_str!("../../config.example.yaml");
    assert!(example.contains("替换为天翼账号"));
    let config = example.replace("替换为天翼账号", "test-user");
    fs::write(&config_file, config).expect("write config");

    let output = command(&working_dir)
        .arg("check")
        .arg("--config")
        .arg(&config_file)
        .output()
        .expect("run check");

    assert_success(&output);
    assert!(config_dir.join("data").is_dir());
    assert!(config_dir.join("logs").is_dir());
    assert!(!working_dir.join("data").exists());
    assert!(!working_dir.join("logs").exists());
}

#[test]
fn check_reports_an_unusable_account_directory() {
    let temp = TestDir::new();
    let config = include_str!("../../config.example.yaml").replace("替换为天翼账号", "test-user");
    fs::write(temp.path().join("config.yaml"), config).expect("write config");
    assert_success(&command(temp.path()).arg("check").output().unwrap());
    let accounts: Vec<_> = fs::read_dir(temp.path().join("data"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(accounts.len(), 1);
    fs::remove_dir(&accounts[0]).unwrap();
    fs::write(&accounts[0], b"unchanged").unwrap();

    let output = command(temp.path()).arg("check").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("账号目录"));
    assert_eq!(fs::read(&accounts[0]).unwrap(), b"unchanged");
}

#[test]
fn check_validates_day_and_night_intervals() {
    let temp = TestDir::new();
    let config = include_str!("../../config.example.yaml").replace("替换为天翼账号", "test-user");
    let check = |original: &str, replacement: &str, expected| {
        assert!(config.contains(original), "missing {original}");
        fs::write(
            temp.path().join("config.yaml"),
            config.replace(original, replacement),
        )
        .unwrap();
        let output = command(temp.path()).arg("check").output().unwrap();
        assert_eq!(
            output.status.success(),
            expected,
            "{original} -> {replacement}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    for (field, default, maximum) in [
        ("light_interval_minutes", 17, 55),
        ("light_interval_minutes", 28, 55),
        ("points_interval_minutes", 120, 1440),
        ("points_interval_minutes", 240, 1440),
    ] {
        let original = format!("{field}: {default}");
        for (value, expected) in [(1, true), (maximum, true), (0, false), (maximum + 1, false)] {
            check(&original, &format!("{field}: {value}"), expected);
        }
    }
    for (window, expected) in [
        (r#"["08:02", "23:01"]"#, true),
        (r#"["23:01", "23:01"]"#, false),
        (r#"["24:00", "08:02"]"#, false),
        (r#"["23:01", "08:60"]"#, false),
        (r#"["invalid", "08:02"]"#, false),
    ] {
        check(r#"["23:01", "08:02"]"#, window, expected);
    }
}

#[cfg(unix)]
struct ChildGuard(std::process::Child);

#[cfg(unix)]
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
fn run_stops_after_signal(signal: &str) {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let temp = TestDir::new();
    let example = include_str!("../../config.example.yaml");
    fs::write(
        temp.path().join("config.yaml"),
        example.replace("替换为天翼账号", "test-user"),
    )
    .expect("write config");
    let mut child = ChildGuard(
        command(temp.path())
            .arg("run")
            .spawn()
            .expect("start run command"),
    );
    let log_file = temp.path().join("logs/ct-yun.log");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let log = fs::read_to_string(&log_file).unwrap_or_default();
        if log.contains("同步失败")
            && log.contains("需要人工登录")
            && log.contains("[保活] 连接中断")
        {
            break;
        }
        if let Some(status) = child.0.try_wait().expect("check run command") {
            panic!("run exited before waiting ({status}); log: {log}");
        }
        assert!(
            Instant::now() < deadline,
            "run did not start waiting; log: {log}"
        );
        thread::sleep(Duration::from_millis(25));
    }

    let output = command(temp.path()).arg("health").output().unwrap();
    assert!(!output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["running"], true);
    assert_eq!(report["runtime"]["keepalive_mode"], "retrying");
    assert_eq!(report["redeem_pending"], false);

    let output = Command::new("kill")
        .arg(format!("-{signal}"))
        .arg(child.0.id().to_string())
        .output()
        .expect("send signal with kill");
    assert_success(&output);

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.0.try_wait().expect("check shutdown") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "run did not stop within five seconds after SIG{signal}; log: {}",
            fs::read_to_string(&log_file).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(25));
    };
    let log = fs::read_to_string(&log_file).unwrap_or_default();
    assert!(
        status.success(),
        "run exited with {status} after SIG{signal}; log: {log}"
    );
    assert!(
        log.contains("后台服务已停止"),
        "missing shutdown log: {log}"
    );
}

#[cfg(unix)]
#[test]
fn run_stops_cleanly_on_sigterm() {
    run_stops_after_signal("TERM");
}

#[cfg(unix)]
#[test]
fn run_stops_cleanly_on_sigint() {
    run_stops_after_signal("INT");
}
