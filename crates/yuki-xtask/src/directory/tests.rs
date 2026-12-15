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

fn interrupt(target: &Path, step: &str) -> crate::Result {
    let status = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "directory::tests::interrupted_publisher",
            "--ignored",
        ])
        .env("YUKI_PUBLISH_TARGET", target)
        .env("YUKI_PUBLISH_STEP", step)
        .status()?;
    assert_eq!(status.code(), Some(73));
    Ok(())
}

#[test]
#[ignore = "父测试通过退出码确认中断点"]
fn interrupted_publisher() -> crate::Result {
    let target = std::path::PathBuf::from(std::env::var_os("YUKI_PUBLISH_TARGET").ok_or("target")?);
    let step = std::env::var("YUKI_PUBLISH_STEP")?;
    let locks = target.parent().ok_or("parent")?.join(".yuki-xtask-locks");
    let _lock = crate::tools::install_lock_in(&locks, "directory-publish")?;
    replace_locked(&target, &files("first", b"first"), &mut |from, to| {
        if step == "registered" && from == target {
            std::process::exit(73);
        }
        fs::rename(from, to)?;
        if (step == "backup" && from == target) || (step == "publish" && to == target) {
            std::process::exit(73);
        }
        Ok(())
    })
}

#[test]
fn interrupted_switch_recovers_before_a_failing_retry() -> crate::Result {
    for (step, expected) in [("backup", "old"), ("publish", "first")] {
        let root = Staging::create(&std::env::temp_dir(), "recovery")?;
        let target = root.path().join("output");
        fs::create_dir(&target)?;
        fs::write(target.join("old"), b"old")?;
        let unrelated = root.path().join(".output.backup.123.4");
        fs::create_dir(&unrelated)?;
        interrupt(&target, step)?;
        let locks = root.path().join(".yuki-xtask-locks");
        let transaction = locks.join("directory-v1/output");
        assert_eq!(fs::read(transaction.join("old/old"))?, b"old");
        assert_eq!(target.exists(), step == "publish");
        {
            let _lock = crate::tools::install_lock_in(&locks, "directory-publish")?;
            let result = replace_locked(&target, &files("next", b"next"), &mut |from, to| {
                if from.ends_with("new.staging.tree") {
                    return Err(io::Error::other("retry failed"));
                }
                fs::rename(from, to)
            });
            assert!(
                result
                    .err()
                    .ok_or("expected failure")?
                    .to_string()
                    .contains("retry failed")
            );
        }
        assert_eq!(fs::read(target.join(expected))?, expected.as_bytes());
        assert!(!transaction.exists());
        interrupt(&target, step)?;
        fs::create_dir(root.path().join("alias"))?;
        replace_directory_with_files(
            &root.path().join("alias/../output"),
            &files("next", b"next"),
        )?;
        assert_eq!(fs::read(target.join("next"))?, b"next");
        assert!(!transaction.exists());
        assert!(unrelated.is_dir());
    }
    Ok(())
}

#[test]
fn ambiguous_target_and_wrong_owner_preserve_backup() -> crate::Result {
    let root = Staging::create(&std::env::temp_dir(), "ambiguous")?;
    let target = root.path().join("output");
    fs::create_dir(&target)?;
    fs::write(target.join("old"), b"old")?;
    interrupt(&target, "backup")?;
    let transaction = root.path().join(".yuki-xtask-locks/directory-v1/output");
    fs::create_dir(&target)?;
    let next = files("next", b"next");
    let error = replace_directory_with_files(&target, &next)
        .err()
        .ok_or("expected failure")?
        .to_string();
    assert!(error.contains("directory-v1"));
    assert!(!target.join("next").exists());
    fs::remove_dir(&target)?;
    fs::write(transaction.join("owner"), "different")?;
    assert!(replace_directory_with_files(&target, &next).is_err());
    assert_eq!(fs::read(transaction.join("old/old"))?, b"old");
    assert!(!target.exists());
    Ok(())
}

#[test]
fn cooperating_writers_recover_one_complete_tree() -> crate::Result {
    let root = Staging::create(&std::env::temp_dir(), "writers")?;
    let target = root.path().join("output");
    fs::create_dir(&target)?;
    interrupt(&target, "backup")?;
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let write = |value: u8| {
            barrier.wait();
            let data = BTreeMap::from([("a".into(), vec![value]), ("b".into(), vec![value])]);
            assert!(replace_directory_with_files(&target, &data).is_ok());
        };
        scope.spawn(move || write(1));
        write(2);
    });
    let a = fs::read(target.join("a"))?;
    assert!(a == [1] || a == [2]);
    assert_eq!(a, fs::read(target.join("b"))?);
    assert!(
        !root
            .path()
            .join(".yuki-xtask-locks/directory-v1/output")
            .exists()
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_a_different_tree_after_registration() -> crate::Result {
    let root = Staging::create(&std::env::temp_dir(), "registered")?;
    let target = root.path().join("output");
    fs::create_dir(&target)?;
    interrupt(&target, "registered")?;
    fs::rename(&target, root.path().join("original"))?;
    fs::create_dir(&target)?;
    fs::write(target.join("foreign"), b"keep")?;
    assert!(replace_directory_with_files(&target, &files("next", b"next")).is_err());
    assert_eq!(fs::read(target.join("foreign"))?, b"keep");
    assert!(
        root.path()
            .join(".yuki-xtask-locks/directory-v1/output/owner")
            .is_file()
    );
    Ok(())
}
