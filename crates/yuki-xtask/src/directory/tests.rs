use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;

use super::{replace_directory_with_files, replace_locked, validate_names};
use crate::tools::Staging;

fn files(name: &str, contents: &[u8]) -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([(name.to_owned(), contents.to_vec())])
}

#[test]
fn replaces_the_complete_file_set() -> Result<(), Box<dyn Error>> {
    let fixture = Staging::create(&std::env::temp_dir(), "yuki-directory-test")?;
    let target = fixture.path().join("output");
    fs::create_dir(&target)?;
    fs::write(target.join("stale.txt"), b"old")?;
    let files = BTreeMap::from([
        ("fresh.txt".to_owned(), b"new".to_vec()),
        ("second.txt".to_owned(), b"also new".to_vec()),
    ]);

    replace_directory_with_files(&target, &files)?;

    assert!(!target.join("stale.txt").exists());
    assert_eq!(fs::read(target.join("fresh.txt"))?, b"new");
    assert_eq!(fs::read(target.join("second.txt"))?, b"also new");
    Ok(())
}

#[test]
fn rejects_invalid_file_names_without_touching_the_previous_directory() -> Result<(), Box<dyn Error>>
{
    let fixture = Staging::create(&std::env::temp_dir(), "yuki-directory-invalid-name-test")?;
    let target = fixture.path().join("output");
    fs::create_dir(&target)?;
    fs::write(target.join("existing.txt"), b"previous")?;

    assert!(replace_directory_with_files(&target, &files("../outside.txt", b"invalid")).is_err());
    assert_eq!(fs::read(target.join("existing.txt"))?, b"previous");
    assert!(!fixture.path().join("outside.txt").exists());
    Ok(())
}

#[test]
fn rejects_empty_unsafe_and_aliased_file_sets() {
    assert!(validate_names(&BTreeMap::new()).is_err());
    for name in [
        "../outside",
        "a/b",
        "a\\b",
        "file:stream",
        "CON.txt",
        "CONIN$.vtu",
        "Lpt9",
        "invalid?.txt",
        "trail.",
        "trail ",
    ] {
        assert!(validate_names(&files(name, b"x")).is_err(), "{name:?}");
    }
    assert!(
        validate_names(&BTreeMap::from([
            ("Name.txt".to_owned(), vec![]),
            ("name.TXT".to_owned(), vec![]),
        ]))
        .is_err()
    );
}

#[test]
fn rejects_the_reserved_lock_directory_as_a_target() -> Result<(), Box<dyn Error>> {
    let fixture = Staging::create(&std::env::temp_dir(), "yuki-directory-lock-name-test")?;
    let target = fixture.path().join(".yuki-xtask-locks");
    assert!(replace_directory_with_files(&target, &files("new", b"new")).is_err());
    assert!(!target.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_symlink_targets_without_touching_the_link() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let fixture = Staging::create(&std::env::temp_dir(), "yuki-directory-link-test")?;
    let real = fixture.path().join("real");
    fs::create_dir(&real)?;
    fs::write(real.join("old"), b"old")?;
    let target = fixture.path().join("target");
    symlink(&real, &target)?;

    assert!(replace_directory_with_files(&target, &files("new", b"new")).is_err());
    assert_eq!(fs::read(real.join("old"))?, b"old");
    assert!(target.is_symlink());
    Ok(())
}

#[test]
fn restores_previous_directory_when_publishing_fails() -> Result<(), Box<dyn Error>> {
    let fixture = Staging::create(&std::env::temp_dir(), "yuki-directory-restore-test")?;
    let target = fixture.path().join("output");
    fs::create_dir(&target)?;
    fs::write(target.join("old.txt"), b"old")?;
    let mut failed_publish = false;
    let mut rename = |from: &Path, to: &Path| {
        if from
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(".staging."))
        {
            failed_publish = true;
            return Err(io::Error::other("injected publish failure"));
        }
        fs::rename(from, to)
    };

    assert!(replace_locked(&target, &files("new.txt", b"new"), &mut rename).is_err());
    assert!(failed_publish);
    assert_eq!(fs::read(target.join("old.txt"))?, b"old");
    assert!(!target.join("new.txt").exists());
    Ok(())
}

#[test]
fn preserves_backup_when_publish_and_restore_both_fail() -> Result<(), Box<dyn Error>> {
    let fixture = Staging::create(&std::env::temp_dir(), "yuki-directory-backup-test")?;
    let target = fixture.path().join("output");
    fs::create_dir(&target)?;
    fs::write(target.join("old.txt"), b"old")?;
    let mut rename_count = 0;
    let mut rename = |from: &Path, to: &Path| {
        rename_count += 1;
        if rename_count > 1 {
            return Err(io::Error::other("injected rename failure"));
        }
        fs::rename(from, to)
    };

    let error = match replace_locked(&target, &files("new.txt", b"new"), &mut rename) {
        Ok(()) => return Err("injected publish and restore failures were not reported".into()),
        Err(error) => error,
    };
    let message = error.to_string();
    let backup = match message.split("旧目录已保全在 ").nth(1) {
        Some(path) => path,
        None => return Err("error omitted preserved backup path".into()),
    };
    assert_eq!(fs::read(Path::new(backup).join("old.txt"))?, b"old");
    assert!(!target.exists());
    Ok(())
}
