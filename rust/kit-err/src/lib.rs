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

    /// 稳定的数字码。**只增不改**：已发布的数字永不重用、永不重排。
    ///
    /// # 为什么在 1xx 段
    ///
    /// 码要**自带域信息**（D141：kit-ticket 已清；原 `DenyReason::code()` 在 2xx 段），
    /// 分段之后 C 侧拿到一个数字就知道该去问哪一层，不需要额外传 domain。
    /// 0 保留给成功。3xx 留给将来的宿主 / 加载器。
    ///
    /// # 为什么数字必须在这里，不在调用方
    ///
    /// 同 `DenyReason::code()` 的理由（D069）：薄壳自己 `match` 会编译得过、跑得对，
    /// 但**语义权威被复制到了薄壳里**，两份薄壳可以定出不同的数字。
    pub fn code(&self) -> u32 {
        match self {
            CoreError::NotFound(_) => 101,
            CoreError::Invalid(_) => 102,
            CoreError::Io(_) => 103,
            CoreError::Decode(_) => 104,
        }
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
