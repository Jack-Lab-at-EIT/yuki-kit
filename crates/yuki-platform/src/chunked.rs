//! 在已打开的输入上分块访问数据，区分字节限额与完整性检查。

use std::fmt;
use std::io::{self, Read};

/// 读满限额或期望长度时是否允许额外读取一个字节。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// 消费至多一个额外字节来确认 EOF，不把它交给访问器。
    Allow,
    /// 严格停止，报告 EOF 未确认。
    Forbid,
}

/// 单次访问的读取约束。
#[derive(Clone, Copy, Debug)]
pub struct ReadBudget {
    /// 允许交给访问器的字节总数。
    pub max_bytes: u64,
    /// 可选的精确长度，不能大于限额。预分配提示不应传入此字段。
    pub expected_bytes: Option<u64>,
    /// 到达边界后的探测策略。
    pub probe: Probe,
}

/// 分块访问中止的原因。任何错误都意味着访问结果不可当作完整输入发布。
#[derive(Debug)]
pub enum ReadError {
    /// 期望长度大于限额，未读取。
    InvalidBudget,
    /// 取消检查返回真。
    Cancelled,
    /// 读取输入失败。
    Input(io::Error),
    /// 访问器拒绝当前块。
    Visitor(io::Error),
    /// 输入在期望长度之前结束，携带实际长度。
    Short(u64),
    /// 输入超过期望长度，即使期望长度恰好等于限额。
    Grew,
    /// 未指定期望长度，输入超过限额。
    LimitExceeded,
    /// 已达边界且禁止探测，无法确认输入结束。
    EofUnconfirmed,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBudget => f.write_str("expected length exceeds read limit"),
            Self::Cancelled => f.write_str("read cancelled"),
            Self::Input(error) => write!(f, "read failed: {error}"),
            Self::Visitor(error) => write!(f, "chunk visitor failed: {error}"),
            Self::Short(actual) => write!(f, "unexpected EOF after {actual} bytes"),
            Self::Grew => f.write_str("input exceeds expected length"),
            Self::LimitExceeded => f.write_str("input exceeds read limit"),
            Self::EofUnconfirmed => f.write_str("read boundary reached without confirming EOF"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Input(error) | Self::Visitor(error) => Some(error),
            _ => None,
        }
    }
}

/// 从当前位置按顺序访问非空块，仅在输入返回 EOF 且满足长度约束时返回总字节数。
///
/// 每次读取（包括探测和重试）前检查取消，无法打断阻塞中的读取或访问器。
/// 非零短读继续，输入的 [io::ErrorKind::Interrupted] 会重试。EOF 只针对传入的
/// reader；需要核对底层输入时不要用 [Read::take] 限制该 reader。
///
/// # Errors
/// 约束冲突、取消、读取或访问失败、长度不符及 EOF 未确认均返回 [ReadError]。
/// 已消费的输入和访问器副作用不会回滚，调用方应仅在成功后提交累积结果。
pub fn visit(
    input: &mut (impl Read + ?Sized),
    budget: ReadBudget,
    mut cancelled: impl FnMut() -> bool,
    mut visitor: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<u64, ReadError> {
    let boundary = budget.expected_bytes.unwrap_or(budget.max_bytes);
    if boundary > budget.max_bytes {
        return Err(ReadError::InvalidBudget);
    }
    let mut buffer = [0; 16 * 1024];
    let mut total = 0;
    loop {
        if cancelled() {
            return Err(ReadError::Cancelled);
        }
        let probing = total == boundary;
        let size = if probing {
            if budget.probe == Probe::Forbid {
                return Err(ReadError::EofUnconfirmed);
            }
            1
        } else {
            (boundary - total).min(buffer.len() as u64) as usize
        };
        match input.read(&mut buffer[..size]) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(ReadError::Input(error)),
            Ok(count) if count > size => {
                return Err(ReadError::Input(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "reader reported more bytes than requested",
                )));
            }
            Ok(0) if budget.expected_bytes.is_some() && !probing => {
                return Err(ReadError::Short(total));
            }
            Ok(0) => return Ok(total),
            Ok(_) if probing && budget.expected_bytes.is_some() => return Err(ReadError::Grew),
            Ok(_) if probing => return Err(ReadError::LimitExceeded),
            Ok(count) => {
                visitor(&buffer[..count]).map_err(ReadError::Visitor)?;
                total += count as u64;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const LIMIT: ReadBudget = ReadBudget {
        max_bytes: 5,
        expected_bytes: None,
        probe: Probe::Allow,
    };

    #[derive(Default)]
    struct Segments {
        bytes: &'static [u8],
        requests: Vec<usize>,
        failure: Option<io::ErrorKind>,
    }

    impl Read for Segments {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            self.requests.push(output.len());
            if let Some(kind) = self.failure.take() {
                return Err(kind.into());
            }
            let size = output.len().min(2);
            self.bytes.read(&mut output[..size])
        }
    }

    #[test]
    fn short_reads_and_probe_obey_both_boundaries() {
        for expected_bytes in [None, Some(5)] {
            let budget = ReadBudget {
                expected_bytes,
                ..LIMIT
            };
            for len in 4..=6 {
                let bytes = &b"abcdef"[..len];
                let mut input = Segments {
                    bytes,
                    ..Segments::default()
                };
                let mut seen = Vec::new();
                let result = visit(
                    &mut input,
                    budget,
                    || false,
                    |chunk| {
                        seen.extend_from_slice(chunk);
                        Ok(())
                    },
                );
                assert_eq!(seen, &bytes[..len.min(5)]);
                if len >= 5 {
                    assert_eq!(input.requests, [5, 3, 1, 1]);
                }
                match (len, expected_bytes) {
                    (4, Some(_)) => assert!(matches!(result, Err(ReadError::Short(4)))),
                    (6, Some(_)) => assert!(matches!(result, Err(ReadError::Grew))),
                    (6, None) => assert!(matches!(result, Err(ReadError::LimitExceeded))),
                    _ => assert!(matches!(result, Ok(n) if n == len as u64)),
                }
            }
        }
    }

    #[test]
    fn strict_budget_never_infers_eof() {
        for expected_bytes in [Some(0), Some(2), None] {
            let budget = ReadBudget {
                expected_bytes,
                probe: Probe::Forbid,
                ..LIMIT
            };
            let mut input = &b"abcdef"[..];
            assert!(matches!(
                visit(&mut input, budget, || false, |_| Ok(())),
                Err(ReadError::EofUnconfirmed)
            ));
            assert_eq!(input, &b"abcdef"[expected_bytes.unwrap_or(5) as usize..]);
        }
    }

    #[test]
    fn cancellation_prevents_probe_and_interrupted_retry() {
        let cancelled = Cell::new(false);
        let mut input = Segments {
            bytes: b"abcdef",
            ..Segments::default()
        };
        let result = visit(
            &mut input,
            LIMIT,
            || cancelled.get(),
            |chunk| {
                cancelled.set(chunk == b"e");
                Ok(())
            },
        );
        assert!(matches!(result, Err(ReadError::Cancelled)));
        assert_eq!(input.bytes, b"f");
        assert_eq!(input.requests, [5, 3, 1]);

        let mut input = Segments {
            failure: Some(io::ErrorKind::Interrupted),
            ..Segments::default()
        };
        cancelled.set(false);
        let result = visit(&mut input, LIMIT, || cancelled.replace(true), |_| Ok(()));
        assert!(matches!(result, Err(ReadError::Cancelled)));
        assert_eq!(input.requests, [5]);
    }

    #[test]
    fn invalid_count_cannot_bypass_limit() {
        struct InvalidCount;
        impl Read for InvalidCount {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                Ok(output.len() + 1)
            }
        }
        let result = visit(
            &mut InvalidCount,
            LIMIT,
            || false,
            |_| panic!("invalid chunk"),
        );
        assert!(
            matches!(result, Err(ReadError::Input(e)) if e.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn distinguishes_preflight_read_and_visitor_errors() {
        let mut input = Segments {
            bytes: b"abc",
            failure: Some(io::ErrorKind::PermissionDenied),
            ..Segments::default()
        };
        let invalid = ReadBudget {
            expected_bytes: Some(6),
            ..LIMIT
        };
        assert!(matches!(
            visit(&mut input, invalid, || false, |_| Ok(())),
            Err(ReadError::InvalidBudget)
        ));
        assert!(input.requests.is_empty());
        assert!(
            matches!(visit(&mut input, LIMIT, || false, |_| Ok(())), Err(ReadError::Input(e)) if e.kind() == io::ErrorKind::PermissionDenied)
        );
        input.failure = Some(io::ErrorKind::Interrupted);
        let result = visit(
            &mut input,
            LIMIT,
            || false,
            |_| Err(io::ErrorKind::Interrupted.into()),
        );
        assert!(matches!(result, Err(ReadError::Visitor(_))));
        assert_eq!(input.requests, [5, 5, 5]);
        assert_eq!(input.bytes, b"c");
    }
}
