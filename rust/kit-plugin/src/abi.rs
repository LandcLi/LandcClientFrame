//! 插件与宿主之间的 **C ABI 契约**：函数签名、缓冲区协议、信封、错误码。
//!
//! # 为什么这一层要在 Frame 里
//!
//! 「用户只写插件代码」的前提是：用户有一份**可依赖的契约**。而在此之前，
//! 这份契约的权威定义住在宿主的 `host-core` 里，插件作者看不到、只能反过来
//! 读宿主内部代码去猜 `plugin_init_v3` 长什么样；`note-plugin` 就因此在自己
//! 的 `lib.rs` 里手抄了一份 `HostCallFn`。三处逐字相同 = 三份会各自漂移的契约。
//!
//! 这里只放**纯数据 + 纯函数**（C ABI 类型、缓冲区写入、信封、错误码），
//! **不含** dlopen / 安装 / 授权 —— 那是宿主的事，Frame 不替宿主做运行时。
//!
//! # 两边共享同一份的意义
//!
//! 宿主与插件之间唯一的字节级协议就是「方法名 + 参数 JSON 进、响应 JSON 出，
//! 缓冲区不够就先返回所需长度」。这段规则抄错一个字，表现是**两边都跑得起来、
//! 但结果不对**（D074：ASCII 下 `String.length` 恰好等于字节数，中文才露馅）。

use std::os::raw::{c_char, c_int, c_void};

/// ABI v3 的反向调用签名：插件调宿主。
///
/// 必须与宿主侧注入的函数指针逐字一致。插件拿到它之后只当函数指针用。
pub type HostCallFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    method: *const c_char,
    params: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> usize;

/// 插件导出的 v3 初始化：`(ctx, host_call, data_dir, config) -> rc`。
/// 返回 0 表示成功，非 0 宿主按 `InitFailed` 处理。
pub type FnInitV3 = unsafe extern "C" fn(*mut c_void, HostCallFn, *const c_char, *const c_char) -> c_int;
/// 插件导出的 v2 初始化（无反向调用能力）：`(data_dir, config) -> rc`。
pub type FnInitV2 = unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
/// 插件导出的调用入口：`(method, params, out, out_len) -> 写入/所需字节数`。
pub type FnInvoke = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, usize) -> usize;
/// 插件导出的清理入口。
pub type FnDispose = unsafe extern "C" fn() -> c_int;

/// 初始缓冲区 64 KiB，上限 256 MiB（协议要求第二次结果尺寸必须稳定）。
pub const INITIAL_BUF: usize = 64 * 1024;
pub const MAX_BUF: usize = 256 * 1024 * 1024;

/// 宿主交给插件的那对身份：`(ctx, host_call)`。
///
/// `ctx` 用 `usize` 而不是裸指针：`usize` 是 `Send + Sync`，否则宿主持有它的
/// 结构无法塞进 `Mutex<HashMap<,_>>`。
#[derive(Clone, Copy)]
pub struct HostBridge {
    pub ctx: usize,
    pub call: HostCallFn,
}

/// 一个**编译期内嵌**插件的 ABI 面（第三种产物「独立程序 + 模块导出」需要）。
///
/// 三种产物在 D068 里是「同一份实现、换个链接目标」。换链接目标唯一改变的只有
/// 一件事：函数指针从哪儿来 —— dlopen 拿符号，静态链接拿 `plugin_init_v3 as FnInitV3`。
/// 拿到之后，缓冲区协议、信封解析、dispose 幂等全都该是同一份代码。
#[derive(Clone, Copy)]
pub struct StaticAbi {
    /// 2 或 3。写错比缺符号更危险：`abi=3` 却按 v2 调会把 `ctx` 当 `data_dir`。
    pub abi: u32,
    pub init_v3: Option<FnInitV3>,
    pub init_v2: Option<FnInitV2>,
    pub invoke: FnInvoke,
    pub dispose: FnDispose,
}

impl StaticAbi {
    /// v3 形态的便利构造：内嵌插件实际用的都是这个。
    pub fn v3(init: FnInitV3, invoke: FnInvoke, dispose: FnDispose) -> Self {
        Self { abi: 3, init_v3: Some(init), init_v2: None, invoke, dispose }
    }
}

/// 宿主侧错误码。3xx 段是留给宿主的（1xx 数据平面、2xx 控制平面）。
///
/// 为什么是数字：字符串消息会随措辞改，而调用方要能按码分支；只有数字稳定，
/// [`HostErrorCode::as_str`] 只给人看、进日志。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum HostErrorCode {
    DlopenFailed = 301,
    MissingInit = 302,
    MissingSymbol = 303,
    InitFailed = 304,
    BadCString = 305,
    ResultTooLarge = 306,
    UnstableSize = 307,
    EmptyResult = 308,
    BadUtf8 = 309,
    BadEnvelope = 310,
    /// manifest 校验没过。3xx 段是宿主侧错误，manifest 是宿主的判断，
    /// 所以放这里而不是 1xx（插件自己报的）或 2xx（票据拒绝）。
    ManifestRejected = 311,
}

impl HostErrorCode {
    pub fn code(self) -> u32 {
        self as u32
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::DlopenFailed => "DLOPEN_FAILED",
            Self::MissingInit => "MISSING_INIT",
            Self::MissingSymbol => "MISSING_SYMBOL",
            Self::InitFailed => "INIT_FAILED",
            Self::BadCString => "BAD_CSTRING",
            Self::ResultTooLarge => "RESULT_TOO_LARGE",
            Self::UnstableSize => "UNSTABLE_SIZE",
            Self::EmptyResult => "EMPTY_RESULT",
            Self::BadUtf8 => "BAD_UTF8",
            Self::BadEnvelope => "BAD_ENVELOPE",
            Self::ManifestRejected => "MANIFEST_REJECTED",
        }
    }
}

/// `plugin_invoke` 的业务信封。插件返回、宿主解析的就是它。
///
/// `ok` 是**业务层**的成败（与 postMessage 那种传输层的 ok 不是一回事 ——
/// 把它们混用会出现「界面画得出来、点按钮没反应」且不报错，见 D116）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvokeEnvelope {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<InvokeError>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvokeError {
    pub code: String,
    pub message: String,
}

impl InvokeEnvelope {
    /// 成功信封（插件侧便利构造）：`{ok:true, data}`。
    pub fn ok(data: serde_json::Value) -> Self {
        Self { ok: true, data: Some(data), error: None }
    }

    /// 失败信封：`{ok:false, error:{code,message}}`。
    pub fn err(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(InvokeError { code: code.into(), message: message.into() }),
        }
    }
}

/// 插件侧按协议写输出缓冲区。
///
/// 协议：够就写 + 结尾 NUL + 返回**含 NUL 的字节数**；不够就只返回所需字节数、
/// 不写内容（宿主据此扩容重试一次）。返回的永远是**字节数**，不是字符数
/// —— 这正是 D074 的教训：`String.length` 在 ASCII 下恰好等于 UTF-8 字节数，
/// 中文才露馅，而当时的测试数据全是 ASCII。
///
/// `s` 为空时也要写一个 NUL（`need = 1`），否则宿主会把「空结果」判成 `EMPTY_RESULT`。
///
/// # Safety
/// `out` 要么为空，要么指向至少 `out_len` 字节可写内存；`out_len` 由宿主保证。
pub unsafe fn write_out(out: *mut c_char, out_len: usize, s: &str) -> usize {
    let bytes = s.as_bytes();
    let need = bytes.len() + 1;
    if out.is_null() || out_len < need {
        return need;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
    *(out.add(bytes.len()) as *mut u8) = 0;
    need
}
