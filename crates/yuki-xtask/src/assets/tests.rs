use super::{Archive, ArchiveKind, Target, profile_identity};

#[test]
fn cache_identity_covers_all_installation_inputs() {
    let archive = Archive {
        url: "https://example.invalid/archive.tar.xz",
        sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        destination: "",
        kind: ArchiveKind::Tar,
    };
    let original = profile_identity("1.0.0", Target::MacosArm64, &[archive]);
    for candidate in [
        Archive {
            destination: "lib",
            ..archive
        },
        Archive {
            kind: ArchiveKind::SevenZip,
            ..archive
        },
        Archive {
            url: "https://example.invalid/other.tar.xz",
            ..archive
        },
        Archive {
            sha256: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            ..archive
        },
    ] {
        assert_ne!(
            original,
            profile_identity("1.0.0", Target::MacosArm64, &[candidate])
        );
    }
    assert_ne!(
        original,
        profile_identity("1.0.1", Target::MacosArm64, &[archive])
    );
    assert_ne!(
        original,
        profile_identity("1.0.0", Target::LinuxX64, &[archive])
    );
}

#[cfg(all(unix, not(miri)))]
#[test]
fn installs_verified_local_archive_and_repairs_missing_payload() -> crate::Result {
    use super::{Project, Staging, command, install_profile};
    use crate::tools::sha256_file;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    let fixture = Staging::create(&std::env::temp_dir(), "asset-test")?;
    let project = Project::from_root(fixture.path().to_path_buf())?;
    let path = fixture.path().join("fixture.tar");
    fs::write(fixture.path().join("payload"), "verified")?;
    command::run(
        Command::new("tar")
            .arg("-cf")
            .arg(&path)
            .arg("-C")
            .arg(fixture.path())
            .arg("payload"),
    )?;
    // 文件 URL 由夹具生成，不访问网络。
    let url = format!("file://{}", std::path::absolute(&path)?.display());
    let digest = sha256_file(&path)?;
    let archive = Archive {
        url: &url,
        sha256: &digest,
        destination: "lib",
        kind: ArchiveKind::Tar,
    };
    let valid = |root: &Path| root.join("lib/payload").is_file();
    let install = || {
        install_profile(
            &project,
            "fixture",
            "1.0.0",
            Target::MacosArm64,
            &[archive],
            None,
            valid,
        )
    };
    let dir = install()?;
    let payload = dir.join("lib/payload");
    assert_eq!(fs::read_to_string(&payload)?, "verified");
    assert_eq!(install()?, dir);
    fs::remove_file(&payload)?;
    assert_eq!(install()?, dir);
    assert_eq!(fs::read_to_string(&payload)?, "verified");

    fs::write(&path, "corrupt")?;
    fs::remove_file(&payload)?;
    assert!(install().is_err());
    Ok(())
}
