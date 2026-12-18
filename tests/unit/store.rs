use super::*;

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
