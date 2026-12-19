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
