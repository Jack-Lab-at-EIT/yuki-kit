//! 隔离 CI 的 Release 消费程序。仅使用固定测试服务和合成条目，错误不回显输入。
use std::process::ExitCode;
use yuki_platform::credentials::{CredentialError, delete_password, read_password, set_password};

const SERVICE: &str = "yuki-platform-cost-ci";

fn probe(args: &[String]) -> bool {
    let id = format!("runner-{}-临时", std::process::id());
    let account = args.get(1).map_or(id.as_str(), String::as_str);
    if !account.starts_with("runner-") {
        return false;
    }
    let read = || read_password(SERVICE, account);
    let write = |value: &str| set_password(SERVICE, account, value);
    let delete = || delete_password(SERVICE, account);
    let missing = || matches!(read(), Err(CredentialError::Missing));
    match args.first().map(String::as_str) {
        Some("cycle") if missing() => {
            let success = write("first").is_ok()
                && read().is_ok_and(|value| value == "first")
                && write("替换🦀").is_ok()
                && read().is_ok_and(|value| value == "替换🦀");
            delete().is_ok() && missing() && success
        }
        Some("missing-service") => matches!(read(), Err(CredentialError::Unavailable)),
        Some("invalid") => {
            let invalid = read_password(SERVICE, "bad.account");
            matches!(invalid, Err(CredentialError::InvalidIdentifier))
                && missing()
                && matches!(write(&"x".repeat(8192)), Err(CredentialError::Unavailable))
                && missing()
        }
        Some("write") => args.get(2).is_some_and(|v| write(v).is_ok()),
        Some("read") => args.get(2).is_some_and(|v| read().is_ok_and(|s| &s == v)),
        Some("delete") => delete().is_ok(),
        Some("missing") => missing(),
        _ => false,
    }
}

fn main() -> ExitCode {
    if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("COST_RUNNER").as_deref() == Ok("github-hosted")
        && probe(&std::env::args().skip(1).collect::<Vec<_>>())
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
