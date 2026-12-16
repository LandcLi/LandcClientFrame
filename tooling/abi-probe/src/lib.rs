//! D068 判据探针：把 `LandcClientFrame` 的能力用 `extern "C"` 薄壳包一遍。
//!
//! 目的**不是**产出可用的 ABI，而是回答一个问题：
//! 「不改 kit 实现，能不能包住？」包住一条，判据在那一格成立；
//! 包不住的地方，就是将来做模块导出形态要返工的清单。
//!
//! 编译通过 = 能包住。**能编过不等于设计对了**，所以每条都注明代价。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;

use kit_store::{load_or_bootstrap, save, PersistStore, WriteLock};

use serde::{Deserialize, Serialize};

// ---------- 通用：字符串出参 ----------
// 判据原文「不把 Rust 生命周期泄进签名」。kit 的 `fn subject_id(&self) -> &str` 是借用，
// C 侧拿不住。薄壳做法：复制成 owned `CString`，caller 必须调 `frame_str_free`。
// 代价：多一次分配 + 一条「谁 free」的约定（C ABI 的固有成本，不是 kit 的缺陷）。

#[no_mangle]
pub extern "C" fn frame_str_free(p: *mut c_char) {
    if !p.is_null() {
        unsafe { drop(CString::from_raw(p)) }
    }
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok()
}

fn out_str(s: &str) -> *mut c_char {
    CString::new(s).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}







// ---------- 2. ReadBounds：**这一格只能按名字查，遍历不了** ----------
//
// 实测：`ReadBounds { from_ticket, scopes: Vec<(Resource, ReadScope)> }`，
// `scopes` 私有，对外只有 `scope(Resource)` / `is_unbounded()` / `is_from_ticket()`。
// **没有任何「列出资源」的入口。**
//
// 结论：C 侧若想知道「这张票覆盖了哪几个资源」，必须自己带一张资源表逐个问。
// 这与 `Resource` 是开放名的设计**一致**（kit 不认识任何应用），
// 但意味着 ABI 上不能有「枚举读范围」的接口，只能有「查某一个」的接口。




// ---------- 3. 持久化：泛型 → 应用侧具体化 ----------
//
// `save<T: PersistStore>` / `load_or_bootstrap<T>` 是泛型的，C 侧没有 T。
// **这不是缺陷**：薄壳在应用侧为每个 store 类型生成一份，`T` 在这里具体化。
// 判据的「不改实现」成立 —— kit 保持泛型，具体化发生在薄壳层。
// 代价：每个应用、每种 store 各要一组 `frame_store_*`，这正好是「应用自己的类型」该承担的。

#[derive(Serialize, Deserialize, Default)]
struct ProbeStore {
    items: Vec<String>,
}

impl PersistStore for ProbeStore {
    fn bootstrap() -> Self {
        ProbeStore { items: Vec::new() }
    }
    fn normalize(&mut self) {}
    fn trace_summary(&self) -> String {
        format!("items={}", self.items.len())
    }
}

#[no_mangle]
pub extern "C" fn frame_store_count(path: *const c_char) -> c_int {
    let Some(p) = (unsafe { cstr(path) }) else { return -1 };
    match load_or_bootstrap::<ProbeStore>(Path::new(p)) {
        Ok(s) => s.items.len() as c_int,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn frame_store_push(path: *const c_char, item: *const c_char) -> c_int {
    let (Some(p), Some(it)) = (unsafe { cstr(path) }, unsafe { cstr(item) }) else {
        return -1;
    };
    let mut s = match load_or_bootstrap::<ProbeStore>(Path::new(p)) {
        Ok(s) => s,
        Err(_) => return -2,
    };
    s.items.push(it.to_string());
    match save(Path::new(p), &s) {
        Ok(()) => 0,
        Err(_) => -3,
    }
}

// ---------- 4. 写锁：RAII Drop → 显式 release ----------
// `WriteLock` 靠 `Drop` 释放。C 侧没有 RAII，必须给出显式 release。
// 能包住（`drop(Box::from_raw)` 就是 release），代价是**忘了调就占锁到 STALE_LOCK**。

#[no_mangle]
pub extern "C" fn frame_lock_acquire(path: *const c_char) -> *mut c_void {
    let Some(p) = (unsafe { cstr(path) }) else { return std::ptr::null_mut() };
    match WriteLock::acquire(Path::new(p)) {
        Ok(lock) => Box::into_raw(Box::new(lock)) as *mut c_void,
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn frame_lock_release(p: *mut c_void) {
    if !p.is_null() {
        unsafe { drop(Box::from_raw(p as *mut WriteLock)) }
    }
}

// ---------- 5. 错误码：**这一格包不住** ----------
//
// D068 判据要求「错误用 code + message」。kit 现在只有 message：
// `CoreError` 4 个变体、`DenyReason` 6 个变体，**都没有 `fn code()`**
// （`grep -rn "fn code" rust/` 为空 → 0 处）。
//
// 薄壳只有两条路，都不合格：
//   a) 在薄壳里自己 match 枚举 → 第二份定义，违反 D064「只有一份」。
//      kit 一加变体，薄壳 match 缺分支会编译错误 —— 看似安全，实际是
//      「薄壳要跟着改」，跨仓库耦合又回来了。
//   b) 返回固定 -1 → 语义全丢，C 侧分不清「过期」和「不覆盖」。
//
// 需要 kit 侧**纯新增**（不破坏现有 API）：
//     impl DenyReason { pub fn code(&self) -> u32 }   // 6 个稳定数字
//     impl CoreError  { pub fn code(&self) -> u32 }   // 4 个稳定数字







// ---------- 6. kit-http：泛型 `R: BufRead` 用 Cursor 具体化 ----------
//
// 我一开始以为 `serve<F>(closure)` 包不住，所以整个 crate 该豁免。
// **实测结论是能包**：`read_request<R: BufRead>` 在薄壳里用 `Cursor<&[u8]>` 具体化，
// 一行不用改 kit。所以判据不该按 crate 切分，只该按**成本**分档。
// 这条正好是 kit 最值钱的能力（chunked 解析），必须验到。

#[no_mangle]
pub extern "C" fn frame_parse_request(data: *const u8, len: usize) -> *mut c_void {
    if data.is_null() {
        return std::ptr::null_mut();
    }
    let slice = unsafe { std::slice::from_raw_parts(data, len) };
    let mut cur = std::io::Cursor::new(slice);
    match kit_http::read_request(&mut cur) {
        Ok(Some(req)) => Box::into_raw(Box::new(req)) as *mut c_void,
        _ => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn frame_request_free(p: *mut c_void) {
    if !p.is_null() {
        unsafe { drop(Box::from_raw(p as *mut kit_http::Request)) }
    }
}

#[no_mangle]
pub extern "C" fn frame_request_path(p: *const c_void) -> *mut c_char {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let r = unsafe { &*(p as *const kit_http::Request) };
    out_str(&r.path)
}

/// `query(&self) -> Option<&str>`：借用出参 → owned。
#[no_mangle]
pub extern "C" fn frame_request_query(p: *const c_void, key: *const c_char) -> *mut c_char {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let Some(k) = (unsafe { cstr(key) }) else { return std::ptr::null_mut() };
    let r = unsafe { &*(p as *const kit_http::Request) };
    match r.query(k) {
        Some(v) => out_str(v),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn frame_request_body(p: *const c_void) -> *mut c_char {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let r = unsafe { &*(p as *const kit_http::Request) };
    out_str(&r.body_str())
}

// ---------------- 反向调用：ABI v3 那个方向 ----------------
//
// `LandcXiAnHost` 的 ABI v3 是**插件反向调宿主**：插件不 link 底层库，全部经
// `host_call` 函数指针由宿主代转。桌面端那个方向好办（Rust 调 Rust）。**移动端不好办** ——
// 宿主的 UI 是 Flutter，宿主侧的 `host_call` 实现活在 Dart 里，于是 Rust 要回调的
// 是一个 **Dart 函数**。这条在 C 侧就是「传函数指针进来」。
//
// 这个导出存在的唯一目的：让 `tool/ffi_probe.dart` 证明 Dart 侧真能把回调递进来、
// Rust 真能调到、值真能回去。它不是生产代码，是**契约可行性的物证**。

/// Rust 调 Dart 传进来的回调，并把结果带出来。
///
/// 签名用 `Option<extern "C" fn>` 而不是裸指针：C 侧传 NULL 时返回负值，
/// 这样「没传回调」与「回调用错」在调用方就能分开。
#[no_mangle]
pub extern "C" fn frame_call_back(cb: Option<extern "C" fn(i32) -> i32>, n: i32) -> i32 {
    match cb {
        Some(f) => f(n),
        None => -1,
    }
}

/// 回调里带字符串参数：宿主侧错误上报是「码 + message」，message 得能过边界。
///
/// Dart 侧拿到的是一个 `Pointer<Utf8>`，要自己转成 String —— 这正是宿主侧
/// 「插件报错时，Flutter 要能拿到可读原因」那条路的最小复现。
#[no_mangle]
pub extern "C" fn frame_call_back_with_str(
    cb: Option<extern "C" fn(*const c_char) -> i32>,
    s: *const c_char,
) -> i32 {
    match cb {
        Some(f) => f(s),
        None => -1,
    }
}

// ---------------- 控制平面端到端：造一张真票，再走 C ABI 验回来 ----------------
//
// 上面那些 `frame_auth_*` 导出一直**没被调用过** —— 因为手上没有票，只有一串
// 「导出了但没跑过」的符号。这一节补上：探针自己签一张票（kit 只验不签，签发属于
// 宿主/控制平面），再由外部调用方（Python / Dart）经 C ABI 把票验回去。
//
// 密钥是**固定的种子**，只在探针进程内存里存在，不落盘、不是生产密钥。
// 固定是为了让输出可复现 —— 每次跑都拿到同一把公钥，出问题好对比。

fn hex32(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}




// ---------------- 照抄 ABI v3 的 host_call 形状 ----------------
//
// D072 只说「宿主传函数指针进插件、插件回调」这个大方向。但 `LandcXiAnHost` 的
// `host_call_fn` 有一个**具体形状**（host_api.rs:112）：
//
//     unsafe extern "C" fn(ctx: *mut c_void, method: *const c_char, params: *const c_char,
//                          out: *mut c_char, out_len: usize) -> usize
//
// 注意最后两个参数：**宿主往插件给的 buffer 里写，返回写进去的字节数**。
// 这跟「回调返回一个 int」是两件事 —— 它要求宿主侧能**写一块 Rust 给的裸内存**。
//
// 为什么必须单独验：D070 拍定移动端宿主用 Flutter，那么**宿主侧要由 Dart 实现这个函数**。
// 之前的 `frame_call_back` 只验了「Dart 返回 int」，`frame_call_back_with_str` 只验了
// 「Dart 读 Rust 传的字符串」—— 都**没有**验「Dart 往 out 里写」。缺的正是这一块。
//
// 还有一个契约细节：返回 0 是**合法的**（写了 0 字节），所以「没传回调」不能用 0 表示。
// 这里用 `usize::MAX`，并在文档里写清楚 —— 真接 ABI v3 时要跟 XiAnHost 核对它怎么表示错误。

