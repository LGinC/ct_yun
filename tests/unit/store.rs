use super::*;

#[test]
fn log_rotation_keeps_two_backups_and_the_current_file() -> Result<()> {
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir)?;
    for line in ["a", "b", "c", "d", "e", "f", "g"] {
        append_log(&dir, line, 4)?;
    }
    assert_eq!(fs::read_to_string(dir.join("ct-yun.log"))?, "g\n");
    assert_eq!(fs::read_to_string(dir.join("ct-yun.log.1"))?, "e\nf\n");
    assert_eq!(fs::read_to_string(dir.join("ct-yun.log.2"))?, "c\nd\n");
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn lock_and_atomic_replacement() -> Result<()> {
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir)?;
    let path = dir.join("test.json");
    let guard = lock(&dir.join("lock"))?;
    assert!(lock(&dir.join("lock")).is_err());
    assert_eq!(load::<i32>(&path)?, None);
    save(&path, &1)?;
    save(&path, &2)?;
    assert_eq!(load::<i32>(&path)?, Some(2));
    fs::write(&path, b"{")?;
    assert!(load::<i32>(&path).is_err());
    drop(guard);
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn storage_checks_clean_up_without_touching_existing_files() -> Result<()> {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut cfg: Config = serde_yaml_ng::from_str(include_str!("../../config.example.yaml"))?;
    cfg.account = "test-account".into();
    cfg.data_dir = root.join("data");
    cfg.log_dir = root.join("logs");
    prepare(&cfg)?;
    for dir in [&cfg.data_dir, &account_dir(&cfg), &cfg.log_dir] {
        fs::write(dir.join("existing"), b"unchanged")?;
    }
    check_writable(&cfg)?;
    for dir in [&cfg.data_dir, &account_dir(&cfg), &cfg.log_dir] {
        assert_eq!(fs::read(dir.join("existing"))?, b"unchanged");
        assert!(fs::read_dir(dir)?.all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".ct-yun-check-")
        }));
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn storage_check_reports_unusable_directory() -> Result<()> {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&root)?;
    let file = root.join("not-a-directory");
    fs::write(&file, b"unchanged")?;
    let error = check_directory(&file).unwrap_err();
    assert!(format!("{error:#}").contains(&file.display().to_string()));
    assert_eq!(fs::read(&file)?, b"unchanged");
    fs::remove_dir_all(root)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn storage_check_rejects_read_only_directory_when_permissions_apply() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir)?;
    let original = fs::metadata(&dir)?.permissions();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500))?;
    let can_write = fs::write(dir.join("privileged-test"), b"test").is_ok();
    let result = check_directory(&dir);
    fs::set_permissions(&dir, original)?;
    if can_write {
        fs::remove_file(dir.join("privileged-test"))?;
    } else {
        assert!(result.is_err());
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
