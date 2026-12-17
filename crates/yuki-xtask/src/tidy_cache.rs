//! 仅为本地只读增量检查复用成功结果。无法重放预处理时仍运行 clang-tidy。

use crate::compile_database::CompileCommand;
use crate::tools::{sha256_bytes, sha256_file};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 针对同一次只读检查的本地缓存。每份缓存只用于可信构建树。
/// 工具、编译数据库和环境应在一次扫描期间保持稳定。
pub struct TidyCache {
    directory: PathBuf,
    compiler: PathBuf,
    inputs: Sha256,
    hits: AtomicUsize,
}

impl TidyCache {
    /// 使用绝对工具路径和调用方的检查参数标识初始化缓存。
    ///
    /// 仅用于无隐式驱动配置且前端和资源相同的固定 LLVM 安装。调用方必须将
    /// 检查选项、环境差异、外部配置与可独立更新的运行时依赖纳入 policy。
    /// 不支持 clang-cl。无法读取工具或创建目录时返回 None，记录写入失败不影响检查结果。
    pub fn new(directory: &Path, tool: &Path, compiler: &Path, policy: &[u8]) -> Option<Self> {
        if cfg!(windows)
            || !tool.is_absolute()
            || !compiler.is_absolute()
            || std::env::var_os("CCC_OVERRIDE_OPTIONS").is_some()
        {
            return None;
        }
        fs::create_dir_all(directory).ok()?;
        let mut inputs = Sha256::new();
        inputs.update(b"tidy-cache-v1");
        inputs.update(Sha256::digest(policy));
        for path in [tool, compiler] {
            inputs.update(Sha256::digest(path.as_os_str().as_encoded_bytes()));
            inputs.update(sha256_file(path).ok()?);
        }
        Some(Self {
            directory: directory.to_owned(),
            compiler: compiler.to_owned(),
            inputs,
            hits: AtomicUsize::new(0),
        })
    }

    fn fingerprint(&self, entry: &CompileCommand) -> Option<[u8; 32]> {
        if !entry.directory.is_absolute() {
            return None;
        }
        let args = preprocess_args(entry, &self.compiler)?;
        let mut hash = self.inputs.clone();
        hash.update(Sha256::digest(serde_json::to_vec(entry).ok()?));
        let file = entry.source(Path::new(""));
        for parent in file.parent()?.ancestors() {
            let config = parent.join(".clang-tidy");
            if config.try_exists().ok()? {
                hash.update(Sha256::digest(config.as_os_str().as_encoded_bytes()));
                hash.update(Sha256::digest(fs::read(config).ok()?));
            }
        }
        // 让同一编译器重新解析搜索顺序、条件包含和生成头。保留注释、
        // 宏及直接 include 的拼写，避免普通 -E 丢失 NOLINT 等检查输入。
        // 另核对宏展开后的文本，包括动态预定义宏及命令行宏的实际值。
        for mode in ["-frewrite-includes", "-Werror=date-time"] {
            let output = Command::new(&self.compiler)
                .args(&args)
                .arg(mode)
                .current_dir(&entry.directory)
                .output()
                .ok()?;
            if !output.status.success() || output.stdout.is_empty() || !output.stderr.is_empty() {
                return None;
            }
            hash.update(Sha256::digest(output.stdout));
        }
        Some(hash.finalize().into())
    }

    /// 仅当输入摘要匹配时跳过 scan。预处理失败、输入变化、记录损坏均回退到检查。
    /// 只接受可信的、已绑定工作目录的编译记录。scan 须按相同参数检查该单元。
    ///
    /// # Errors
    /// 原样返回 scan 失败，失败结果不写入缓存。
    pub fn run<E>(
        &self,
        entry: &CompileCommand,
        scan: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let file = entry.source(Path::new(""));
        let name = sha256_bytes(file.as_os_str().as_encoded_bytes());
        let path = self.directory.join(name);
        self.check(&path, || self.fingerprint(entry), scan)
    }

    fn check<E>(
        &self,
        path: &Path,
        key: impl Fn() -> Option<[u8; 32]>,
        scan: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(before) = key() else { return scan() };
        if fs::read(path).is_ok_and(|stored| stored == before) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        scan()?;
        // 扫描期间编辑过的文件不能以旧键发布新结果。每个源文件仅保留一条。
        if key() == Some(before) {
            let _ = fs::write(path, before);
        }
        Ok(())
    }

    /// 已复用的成功检查次数。
    #[must_use]
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::Relaxed)
    }
}

fn preprocess_args(entry: &CompileCommand, compiler: &Path) -> Option<Vec<String>> {
    let mut args = match &entry.arguments {
        Some(argv) => argv.clone(),
        None => shlex::split(entry.command.as_deref()?)?,
    }
    .into_iter();
    if Path::new(&args.next()?) != compiler {
        return None;
    }
    let mut result = Vec::new();
    let mut saw_source = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" => (),
            "-o" => {
                // 驱动先展开响应文件，再解析输出参数。
                if args.next()?.starts_with(['-', '@']) {
                    return None;
                }
            }
            "-isystem" | "-isysroot" | "-idirafter" | "-iframework" | "-arch" | "-x" | "-I"
            | "-F" | "-D" | "-U" => {
                let value = args.next()?;
                if value.starts_with(['-', '@']) {
                    return None;
                }
                result.extend([arg, value]);
            }
            "-g"
            | "-Wall"
            | "-Wextra"
            | "-Wpedantic"
            | "-Werror"
            | "-nostdinc++"
            | "-fPIC"
            | "-fPIE"
            | "-fdata-sections"
            | "-ffunction-sections"
            | "-fobjc-arc"
            | "-pthread" => result.push(arg),
            _ if [
                "-I",
                "-F",
                "-D",
                "-U",
                "-O",
                "-std=",
                "-isystem",
                "--target=",
                "-mmacosx-version-min=",
                "-Wno-",
            ]
            .iter()
            .any(|p| arg.starts_with(p)) =>
            {
                result.push(arg)
            }
            _ if !arg.starts_with(['-', '@']) && Path::new(&arg) == entry.file && !saw_source => {
                saw_source = true;
                result.push(arg);
            }
            // 未知参数可能另写诊断文件、加载插件或指向未纳入摘要的输入。
            _ => return None,
        }
    }
    if !saw_source {
        return None;
    }
    result.push("-E".to_owned());
    Some(result)
}

#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use std::cell::Cell;
    use yuki_platform::staging::Staging;

    #[test]
    fn only_stable_successes_are_reused() -> Result<(), Box<dyn std::error::Error>> {
        let temp = Staging::create(&std::env::temp_dir(), "tidy")?;
        let cache = TidyCache {
            directory: temp.path().into(),
            compiler: "clang++".into(),
            inputs: Sha256::new(),
            hits: AtomicUsize::new(0),
        };
        let path = temp.path().join("stamp");
        let key = Cell::new(Some([1; 32]));
        let check =
            |scan: &dyn Fn() -> Result<(), &'static str>| cache.check(&path, || key.get(), scan);
        assert!(check(&|| Err("diagnostic")).is_err());
        assert!(!path.exists());
        check(&|| {
            key.set(Some([2; 32]));
            Ok(())
        })?;
        assert!(!path.exists());
        check(&|| Ok(()))?;
        check(&|| Err("cache miss"))?;
        key.set(None);
        assert!(check(&|| Err("preprocessing unavailable")).is_err());
        key.set(Some([3; 32]));
        assert!(check(&|| Err("changed input")).is_err());
        fs::write(&path, b"bad")?;
        assert!(check(&|| Err("corrupt stamp")).is_err());
        assert_eq!(cache.hits(), 1);
        Ok(())
    }

    #[test]
    fn preprocessing_does_not_write_build_outputs() {
        let mut entry = CompileCommand {
            directory: "/build".into(),
            file: "a b.cpp".into(),
            arguments: None,
            output: None,
            command: Some("clang++ -I'inc dir' -c 'a b.cpp' -o file.o".into()),
        };
        let args = || preprocess_args(&entry, Path::new("clang++"));
        assert_eq!(
            args(),
            Some(["-Iinc dir", "a b.cpp", "-E"].map(String::from).to_vec())
        );
        for flag in [
            "@options",
            "-MD",
            "-ofoo.o",
            "-include-pch",
            "-Xclang",
            "-ftime-trace",
            "--serialize-diagnostics",
        ] {
            entry.arguments = Some(vec![
                "clang++".into(),
                "-c".into(),
                "a b.cpp".into(),
                flag.into(),
            ]);
            assert!(preprocess_args(&entry, Path::new("clang++")).is_none());
        }
        entry.arguments = Some(
            ["clang++", "-c", "a b.cpp", "-o", "@args.rsp"]
                .map(String::from)
                .to_vec(),
        );
        assert!(preprocess_args(&entry, Path::new("clang++")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn invalidates_compiler_config_command_and_transitive_inputs() -> crate::Result {
        use std::os::unix::fs::PermissionsExt;
        let temp = Staging::create(&std::env::temp_dir(), "tidy")?;
        let root = temp.path();
        let compiler = root.join("compiler");
        let tool = root.join("tidy");
        let directory = root.join("records");
        fs::write(&tool, "check")?;
        fs::write(&compiler, "#!/bin/sh\ncat input.cpp indirect.h\n")?;
        fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755))?;
        let mut entry = CompileCommand {
            directory: root.into(),
            file: "input.cpp".into(),
            output: None,
            command: None,
            arguments: Some(vec![
                compiler.to_str().ok_or("fixture path")?.into(),
                "-c".into(),
                "input.cpp".into(),
            ]),
        };
        let cache =
            |policy: &[u8]| TidyCache::new(&directory, &tool, &compiler, policy).ok_or("cache");
        let calls = Cell::new(0);
        let scan = || -> crate::Result {
            calls.set(calls.get() + 1);
            Ok(())
        };
        fs::write(root.join("input.cpp"), "#include \"indirect.h\"")?;
        fs::write(root.join("indirect.h"), "a")?;
        let first = cache(b"full")?;
        first.run(&entry, scan)?;
        first.run(&entry, scan)?;
        assert_eq!(first.hits(), 1);
        assert_eq!(calls.get(), 1);
        fs::write(root.join("indirect.h"), "b")?;
        first.run(&entry, scan)?;
        fs::write(root.join("input.cpp"), "// NOLINT")?;
        first.run(&entry, scan)?;
        fs::write(root.join(".clang-tidy"), "Checks: '*'")?;
        first.run(&entry, scan)?;
        entry
            .arguments
            .as_mut()
            .ok_or("argv")?
            .push("-DDEBUG".into());
        first.run(&entry, scan)?;
        cache(b"other")?.run(&entry, scan)?;
        fs::write(&tool, "check2")?;
        cache(b"other")?.run(&entry, scan)?;
        fs::write(
            &compiler,
            "#!/bin/sh\ncat input.cpp indirect.h\n# changed\n",
        )?;
        cache(b"other")?.run(&entry, scan)?;
        assert_eq!(calls.get(), 8);
        fs::remove_file(root.join("indirect.h"))?;
        cache(b"other")?.run(&entry, scan)?;
        assert_eq!(calls.get(), 9);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "需要 YUKI_TEST_CLANGXX 指向本机 Clang++"]
    fn real_clang_tracks_headers_and_rejects_clock_macros() -> crate::Result {
        let compiler =
            PathBuf::from(std::env::var_os("YUKI_TEST_CLANGXX").ok_or("missing clang++")?);
        let temp = Staging::create(&std::env::temp_dir(), "tidy-clang")?;
        let root = temp.path();
        let cache =
            TidyCache::new(&root.join("cache"), &compiler, &compiler, b"test").ok_or("cache")?;
        let entry = CompileCommand {
            directory: root.into(),
            file: "unit.cpp".into(),
            command: None,
            output: None,
            arguments: Some(vec![
                compiler.to_str().ok_or("compiler path")?.into(),
                "-c".into(),
                "unit.cpp".into(),
            ]),
        };
        fs::write(root.join("unit.cpp"), "#include \"input.h\"\n")?;
        let header = root.join("input.h");
        fs::write(&header, "int number;\n")?;
        let initial = cache.fingerprint(&entry).ok_or("preprocessing failed")?;
        fs::write(&header, "int number; // NOLINT\n")?;
        let changed = cache.fingerprint(&entry).ok_or("failed to read header")?;
        assert_ne!(initial, changed);
        fs::write(&header, "const char* clock_value = __TIME__;\n")?;
        assert!(cache.fingerprint(&entry).is_none());
        Ok(())
    }
}
