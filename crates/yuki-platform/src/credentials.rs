//! 当前登录用户的系统凭据。后端可能等待用户解锁，应从后台线程调用。

use keyring_core::Entry;

#[cfg(target_os = "macos")]
use apple_native_keyring_store::keychain::Store;
#[cfg(target_os = "windows")]
use windows_native_keyring_store::Store;
#[cfg(target_os = "linux")]
use zbus_secret_service_keyring_store::Store;

// 使用显式后端，避免依赖或改变宿主的进程级默认存储。
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn entry(service: &str, account: &str) -> keyring_core::Result<Entry> {
    let store: std::sync::Arc<keyring_core::CredentialStore> = Store::new()?;
    Entry::new_in_store(&store, service, account)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn entry(_: &str, _: &str) -> keyring_core::Result<Entry> {
    Err(keyring_core::Error::NoDefaultStore)
}

/// 不暴露账户、后端诊断或非 UTF-8 密钥内容。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    /// 服务或账户为空、含 NUL，或账户含 Windows 目标分隔符点号。
    InvalidIdentifier,
    /// 凭据不存在。
    Missing,
    /// 凭据库不可用、访问被拒绝或内容不可解码。
    Unavailable,
}

/// 按服务与账户读取密码，不写入磁盘或回退到其他来源。
/// 调用方负责授权、保管返回值和避免记录明文。
pub fn read_password(service: &str, account: &str) -> Result<String, ReadError> {
    read(service, account, || entry(service, account)?.get_password())
}

fn read(
    service: &str,
    account: &str,
    load: impl FnOnce() -> keyring_core::Result<String>,
) -> Result<String, ReadError> {
    if account.contains('.')
        || [service, account]
            .iter()
            .any(|s| s.trim().is_empty() || s.contains('\0'))
    {
        return Err(ReadError::InvalidIdentifier);
    }
    load().map_err(|error| match error {
        keyring_core::Error::NoEntry => ReadError::Missing,
        _ => ReadError::Unavailable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_identifiers_never_touch_store() {
        for (service, account) in [
            ("s", "a.b"),
            ("", "a"),
            ("s", " "),
            ("s\0x", "a"),
            ("s", "a\0"),
        ] {
            assert_eq!(
                read(service, account, || panic!()),
                Err(ReadError::InvalidIdentifier)
            );
        }
    }

    #[test]
    fn backend_details_are_private() {
        assert_eq!(read("s", "a", || Ok("sample".into())), Ok("sample".into()));
        assert_eq!(
            read("s", "a", || Err(keyring_core::Error::NoEntry)),
            Err(ReadError::Missing)
        );
        assert_eq!(
            read("s", "a", || Err(keyring_core::Error::Invalid(
                "key".into(),
                "private".into()
            ))),
            Err(ReadError::Unavailable)
        );
    }

    #[test]
    #[ignore = "only on a disposable CI runner with a system credential store"]
    fn temporary_system_entry() {
        let account = format!(
            "runner-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let service = "yuki-platform-ci";
        let Ok(entry) = entry(service, &account) else {
            panic!("store unavailable")
        };
        assert!(matches!(
            read_password(service, &account),
            Err(ReadError::Missing)
        ));
        assert!(entry.set_password("temporary-test-value").is_ok());
        let matches = read_password(service, &account).is_ok_and(|v| v == "temporary-test-value");
        assert!(entry.delete_credential().is_ok());
        assert!(matches);
        assert!(matches!(
            read_password(service, &account),
            Err(ReadError::Missing)
        ));
    }
}
