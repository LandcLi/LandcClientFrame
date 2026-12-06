//! `kit-err` 的码契约。
//!
//! 这四个数字是对外 ABI 的一部分（D069）：C 侧只认数字，不认 `Debug` 输出。

use kit_err::CoreError;

#[test]
fn 四个码稳定_互不相同_且在_1xx_段() {
    let all = [
        (CoreError::NotFound("x".into()), 101u32),
        (CoreError::Invalid("x".into()), 102),
        (CoreError::Io("x".into()), 103),
        (CoreError::Decode("x".into()), 104),
    ];

    let mut seen = std::collections::HashSet::new();
    for (e, expected) in &all {
        assert_eq!(e.code(), *expected, "码被改了：{e:?}");
        assert!(seen.insert(*expected), "码重复：{expected}");
        assert!((100..200).contains(expected), "core 的码必须在 1xx 段");
    }
}

#[test]
fn 从_io_和_json_转换来的错误码不丢() {
    // 转换会丢掉原始错误类型，只剩字符串 —— 但**码必须还是 Io / Decode**。
    // 薄壳在 C 侧只靠码分支，丢了这个就没法区分「盘坏了」和「数据坏了」。
    let io: CoreError = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied").into();
    assert_eq!(io.code(), 103);

    let decode: CoreError = serde_json::from_str::<serde_json::Value>("{oops").unwrap_err().into();
    assert_eq!(decode.code(), 104);
}
