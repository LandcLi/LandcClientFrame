use std::fmt;

/// core 层错误。FFI 边界统一转成可读字符串，避免把 Rust 枚举泄漏到 Dart/TS。
#[derive(Debug, Clone, PartialEq)]
pub enum CoreError {
    NotFound(String),
    Invalid(String),
    Io(String),
    Decode(String),
}

impl CoreError {
    pub fn not_found(what: &str, id: &str) -> Self {
        CoreError::NotFound(format!("{what} 不存在: {id}"))
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::NotFound(m) => write!(f, "未找到：{m}"),
            CoreError::Invalid(m) => write!(f, "参数错误：{m}"),
            CoreError::Io(m) => write!(f, "读写失败：{m}"),
            CoreError::Decode(m) => write!(f, "数据解析失败：{m}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e.to_string())
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Decode(e.to_string())
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
