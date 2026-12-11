use super::CompileCommand;
use std::path::{Path, PathBuf};

#[cfg(not(miri))]
use super::{read, write};
#[cfg(not(miri))]
use crate::tools::Staging;

#[cfg(not(miri))]
fn temporary_directory() -> Result<Staging, String> {
    Staging::create(&std::env::temp_dir(), "yuki-compile-database")
        .map_err(|error| error.to_string())
}

fn command() -> CompileCommand {
    CompileCommand {
        directory: PathBuf::from("/workspace/build"),
        file: PathBuf::from("../src/main.cpp"),
        arguments: Some(vec!["/opt/clang++".into(), "-c".into(), "main.cpp".into()]),
        command: Some("\"/opt/clang++\" -c main.cpp".into()),
        output: Some("main.o".into()),
    }
}

#[cfg(not(miri))]
#[test]
fn reads_and_writes_both_command_forms_and_optional_output() -> Result<(), String> {
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    let expected = vec![command()];

    write(&path, &expected)?;
    let actual = read(&path)?;
    assert_eq!(actual, expected);

    let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    assert!(json.contains("\"arguments\""));
    assert!(json.contains("\"command\""));
    assert!(json.contains("\"output\""));
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn reads_entries_without_optional_fields() -> Result<(), String> {
    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    std::fs::write(
        &path,
        r#"[{"directory":"build","file":"main.cpp","arguments":["clang++","-c"]}]"#,
    )
    .map_err(|error| error.to_string())?;

    let commands = read(&path)?;
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].command, None);
    assert_eq!(commands[0].output, None);
    Ok(())
}

#[cfg(not(miri))]
#[test]
fn reports_read_parse_and_write_errors() -> Result<(), String> {
    let root = temporary_directory()?;
    assert!(read(&root.path().join("missing.json")).is_err());
    let malformed = root.path().join("malformed.json");
    std::fs::write(&malformed, "not json").map_err(|error| error.to_string())?;
    assert!(read(&malformed).is_err());
    assert!(write(&root.path().join("missing-parent/out.json"), &[command()]).is_err());
    Ok(())
}

#[test]
fn resolves_source_and_prefers_arguments_for_compiler() {
    let mut entry = command();
    assert_eq!(
        entry.source(Path::new("")),
        Path::new("/workspace/build/../src/main.cpp")
    );
    entry.command = Some("\"/different/compiler path\" -c main.cpp".into());
    assert_eq!(
        entry
            .compiler(Path::new(""))
            .unwrap_or_else(|error| panic!("{error}")),
        Path::new("/opt/clang++")
    );
    entry.arguments = None;
    assert_eq!(
        entry
            .compiler(Path::new(""))
            .unwrap_or_else(|error| panic!("{error}")),
        Path::new("/different/compiler path")
    );
}

#[test]
fn parses_quoted_windows_compiler_without_unescaping_backslashes() {
    let entry = CompileCommand {
        directory: PathBuf::from("build"),
        file: PathBuf::from("main.cpp"),
        arguments: None,
        command: Some(r#""C:\Program Files\LLVM\bin\clang++.exe" -c main.cpp"#.into()),
        output: None,
    };
    let compiler = entry
        .compiler(Path::new(""))
        .unwrap_or_else(|error| panic!("{error}"));
    #[cfg(windows)]
    assert!(compiler.is_absolute());
    assert_eq!(
        compiler,
        Path::new(r#"C:\Program Files\LLVM\bin\clang++.exe"#)
    );
}

#[test]
fn rejects_missing_or_malformed_compiler_executables() {
    let mut entry = command();
    entry.arguments = None;
    entry.command = None;
    assert!(entry.compiler(Path::new("")).is_err());

    entry.command = Some("   ".into());
    assert!(entry.compiler(Path::new("")).is_err());
    entry.command = Some("\"/tools/compiler".into());
    assert!(entry.compiler(Path::new("")).is_err());
    entry.command = Some("\"\" -c file.cpp".into());
    assert!(entry.compiler(Path::new("")).is_err());
    entry.command = Some("\"/tools/compiler\"suffix -c".into());
    assert!(entry.compiler(Path::new("")).is_err());

    entry.command = None;
    entry.arguments = Some(vec!["".into()]);
    assert!(entry.compiler(Path::new("")).is_err());
}

#[test]
fn keeps_path_search_names_and_joins_explicit_relative_paths() -> Result<(), String> {
    let mut entry = command();
    entry.arguments = Some(vec!["clang++".into()]);
    assert_eq!(entry.compiler(Path::new(""))?, Path::new("clang++"));
    entry.arguments = Some(vec!["./clang++".into()]);
    assert_eq!(
        entry.compiler(Path::new(""))?,
        entry.directory.join("./clang++")
    );
    entry.arguments = None;
    entry.command = Some("clang++ -c main.cpp".into());
    assert_eq!(entry.compiler(Path::new(""))?, Path::new("clang++"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_unsupported_posix_escapes_in_compiler_path() {
    let mut entry = command();
    entry.arguments = None;
    for command in [
        r"/opt/LLVM\ tools/clang++ -c main.cpp",
        r#""/opt/LLVM\\tools/clang++" -c main.cpp"#,
        r#""/opt/compiler\" name" -c main.cpp"#,
    ] {
        entry.command = Some(command.into());
        assert!(entry.compiler(Path::new("")).is_err(), "{command}");
    }
}

#[test]
fn resolves_relative_directory_against_database_location() -> Result<(), String> {
    let mut entry = command();
    entry.directory = PathBuf::from("build");
    entry.file = PathBuf::from("../src/main.cpp");
    entry.arguments = Some(vec!["tools/clang++".into()]);
    let database_dir = Path::new("external/build-db");
    assert_eq!(
        entry.source(database_dir),
        database_dir.join("build/../src/main.cpp")
    );
    assert_eq!(
        entry.compiler(database_dir)?,
        database_dir.join("build/tools/clang++")
    );
    Ok(())
}

#[cfg(all(unix, not(miri)))]
#[test]
fn failed_serialization_preserves_previous_database() -> Result<(), String> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let root = temporary_directory()?;
    let path = root.path().join("compile_commands.json");
    let original = command();
    write(&path, std::slice::from_ref(&original))?;

    let mut invalid = command();
    invalid.file = PathBuf::from(OsString::from_vec(vec![0xff]));
    assert!(write(&path, &[command(), invalid]).is_err());
    assert_eq!(read(&path)?, [original]);

    let mut replacement = command();
    replacement.output = Some("new.o".into());
    write(&path, std::slice::from_ref(&replacement))?;
    assert_eq!(read(&path)?, [replacement]);
    Ok(())
}
