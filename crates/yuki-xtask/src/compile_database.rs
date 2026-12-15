//! Clang 编译数据库的通用解析与序列化。

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use crate::tools::Staging;

/// `compile_commands.json` 中的一条编译命令。
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct CompileCommand {
    /// 调用编译器时使用的工作目录。
    pub directory: PathBuf,
    /// 源文件路径，可以是绝对路径或相对于 `directory` 的路径。
    pub file: PathBuf,
    /// 生成器提供时使用的参数数组形式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Vec<String>>,
    /// 生成器提供时使用的命令字符串形式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// 可选的编译器输出路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

impl CompileCommand {
    /// 解析源文件路径。相对的 `directory` 以数据库所在目录为基准。
    /// 保留可能经过符号链接的 `..` 路径段。
    #[must_use]
    pub fn source(&self, database_dir: &Path) -> PathBuf {
        database_dir.join(&self.directory).join(&self.file)
    }

    /// 按宿主平台的路径语义解析编译器可执行文件路径。
    ///
    /// 存在 `arguments` 时优先使用它。`command` 字符串只解析首个可执行文件 token，
    /// 不执行或解释其余内容；仅支持可执行文件路径外层的一对单引号或双引号，不处理
    /// shell 转义。需要完整、可移植的参数引用语义时应使用 `arguments`。反斜杠会原样
    /// 保留，避免破坏带引号的 Windows 路径。单独的可执行文件名保持原名，实际搜索
    /// 路径由调用方提供。显式相对路径以编译工作目录为基准，解析方式与源文件一致。
    ///
    /// # Errors
    /// 当两种表示都不存在、可执行文件为空或缺失，或引号格式错误时返回错误。
    pub fn compiler(&self, database_dir: &Path) -> Result<PathBuf, String> {
        let executable = if let Some(arguments) = &self.arguments {
            arguments
                .first()
                .map(String::as_str)
                .ok_or_else(|| "compile command arguments are empty".to_owned())?
        } else {
            let command = self
                .command
                .as_deref()
                .ok_or_else(|| "compile command has neither arguments nor command".to_owned())?;
            parse_command_executable(command)?
        };

        if executable.trim().is_empty() || executable.contains('\0') {
            return Err("compile command has an empty or malformed compiler executable".into());
        }
        let path = Path::new(executable);
        if path
            .file_name()
            .is_some_and(|name| name == path.as_os_str())
        {
            return Ok(path.to_path_buf());
        }
        Ok(database_dir.join(&self.directory).join(path))
    }
}

/// 原样反序列化编译数据库，保留相对工作目录。合并或异地写回前使用 [read_bound]。
///
/// # Errors
/// 文件无法读取或 JSON 无效时返回带路径上下文的错误。
pub fn read(path: &Path) -> Result<Vec<CompileCommand>, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("parsing {}: {error}", path.display()))
}

/// 将相对工作目录绑定到输入数据库所在目录，供调用方逐库读取后合并。
///
/// 相对输入路径以当前工作目录为基准。数据库本身是符号链接时以链接所在位置为准，
/// 不解析链接或折叠 Unix 路径中的 `..`。绝对工作目录、其他字段和同源多配置均保留。
///
/// # Errors
/// 除 [read] 的错误外，无法定位数据库父目录或工作目录仍依赖 Windows
/// 盘符当前目录（例如 `C:work`）时返回带数据库路径的错误。
pub fn read_bound(path: &Path) -> Result<Vec<CompileCommand>, String> {
    let absolute = std::path::absolute(path)
        .map_err(|error| format!("locating {}: {error}", path.display()))?;
    let base = absolute
        .parent()
        .ok_or_else(|| format!("missing parent for {}", path.display()))?;
    let mut commands = read(&absolute)?;
    for command in &mut commands {
        if command.directory.is_relative() {
            let bound = base.join(&command.directory);
            if !bound.is_absolute() {
                return Err(format!(
                    "cannot bind directory {} in {}",
                    command.directory.display(),
                    path.display()
                ));
            }
            command.directory = bound;
        }
    }
    Ok(commands)
}

/// 将缩进 JSON 暂存于目标目录，写入完成后再重命名发布。
///
/// # Errors
/// 父目录必须存在。序列化、写入或发布失败时返回带目标路径的错误，已有数据库保持可读。
pub fn write(path: &Path, commands: &[CompileCommand]) -> Result<(), String> {
    write_staged(path, commands).map_err(|error| format!("writing {}: {error}", path.display()))
}

fn write_staged(path: &Path, commands: &[CompileCommand]) -> io::Result<()> {
    let parent = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    let parent = parent.unwrap_or_else(|| Path::new("."));
    fs::metadata(parent)?;
    let staging = Staging::create(parent, "compile-database")?;
    let candidate = staging.path().join("compile_commands.json");
    let mut output = BufWriter::new(File::create(&candidate)?);
    serde_json::to_writer_pretty(&mut output, commands).map_err(io::Error::other)?;
    output.flush()?;
    drop(output);
    fs::rename(candidate, path)
}

fn parse_command_executable(command: &str) -> Result<&str, String> {
    let command = command.trim_start();
    if command.is_empty() {
        return Err("compile command is empty".into());
    }

    let first = command.as_bytes()[0];
    if first == b'"' || first == b'\'' {
        let quote = char::from(first);
        let quoted = &command[1..];
        let end = quoted
            .find(quote)
            .ok_or_else(|| "compiler executable has an unclosed quote".to_owned())?;
        if cfg!(unix)
            && quote == '"'
            && quoted.as_bytes()[..=end].windows(2).any(|pair| {
                pair[0] == b'\\' && matches!(pair[1], b'\\' | b'"' | b'$' | b'`' | b'\n')
            })
        {
            return Err("compiler executable uses unsupported escaping".into());
        }
        let executable = &quoted[..end];
        let remainder = &quoted[end + quote.len_utf8()..];
        if remainder
            .chars()
            .next()
            .is_some_and(|character| !character.is_whitespace())
        {
            return Err("compiler executable quote is not followed by whitespace".into());
        }
        if executable.is_empty() {
            return Err("compiler executable is empty".into());
        }
        Ok(executable)
    } else {
        let executable = command
            .split_whitespace()
            .next()
            .ok_or_else(|| "compile command has no compiler executable".to_owned())?;
        if executable.contains(['"', '\'']) || (cfg!(unix) && executable.contains('\\')) {
            return Err("compiler executable uses unsupported quoting or escaping".into());
        }
        Ok(executable)
    }
}

#[cfg(test)]
mod tests;
