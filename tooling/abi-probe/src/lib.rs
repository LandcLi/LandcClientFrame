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
use kit_ticket::{
    ed25519, Action, AuthContext, Denied, DenyReason, ReadBounds, ReadScope, Resource,
    RevocationList,
};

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

// ---------- 1. 验签：trait 对象 → 函数指针适配 ----------

struct CRevocations {
    f: extern "C" fn(*const c_char) -> c_int,
}

impl RevocationList for CRevocations {
    fn is_revoked(&self, nonce: &str) -> Result<bool, String> {
        let c = CString::new(nonce).map_err(|e| e.to_string())?;
        match (self.f)(c.as_ptr()) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("撤销表不可达".into()),
        }
    }
}

/// 验签 + 撤销 → opaque `AuthContext`。null = 失败。
///
/// # 包住了，但代价要写明
/// - `&dyn RevocationList` 用函数指针适配，**不改 kit**；✅
/// - 返回 `Box::into_raw`，caller 必须 `frame_auth_free`；⚠️ 忘了就泄漏
/// - 失败只能给「null」，**给不出原因** → 见第 6 节
#[no_mangle]
pub extern "C" fn frame_auth_from_ticket(
    raw: *const c_char,
    pubkey_hex: *const c_char,
    now_secs: i64,
    is_revoked_fn: extern "C" fn(*const c_char) -> c_int,
) -> *mut c_void {
    let (Some(raw), Some(pk)) = (unsafe { cstr(raw) }, unsafe { cstr(pubkey_hex) }) else {
        return std::ptr::null_mut();
    };
    let Ok(verifier) = ed25519::Verifier::from_hex(pk) else {
        return std::ptr::null_mut();
    };
    let Ok(ticket) = kit_ticket::verify_ticket(raw, &verifier, now_secs) else {
        return std::ptr::null_mut();
    };
    let rev = CRevocations { f: is_revoked_fn };
    match AuthContext::from_ticket(ticket, &rev) {
        Ok(ctx) => Box::into_raw(Box::new(ctx)) as *mut c_void,
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn frame_auth_free(p: *mut c_void) {
    if !p.is_null() {
        unsafe { drop(Box::from_raw(p as *mut AuthContext)) }
    }
}

/// `subject_id(&self) -> &str`：借用 → owned。✅ 能包住。
#[no_mangle]
pub extern "C" fn frame_auth_subject_id(p: *const c_void) -> *mut c_char {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let ctx = unsafe { &*(p as *const AuthContext) };
    out_str(ctx.subject_id())
}

/// `owner()` 同理。**注意语义**：这是「数据归谁」，与 `subject_id` 不是一回事。
#[no_mangle]
pub extern "C" fn frame_auth_owner(p: *const c_void) -> *mut c_char {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let ctx = unsafe { &*(p as *const AuthContext) };
    out_str(ctx.owner())
}

/// `allows(resource, action)`：0 = 允许，1 = 拒绝，-1 = 参数错。
///
/// 这里曾经有一份 `fn parse_action` 抄了 3 个分支 —— D069 把它记成「第二份定义」的
/// 典型样本（编译得过、跑得对、kit 加变体时它不知道）。现在 `Action::from_str`
/// 由 kit 提供，这一份已删。
#[no_mangle]
pub extern "C" fn frame_auth_allows(
    p: *const c_void,
    resource: *const c_char,
    action: *const c_char,
) -> c_int {
    if p.is_null() {
        return -1;
    }
    let ctx = unsafe { &*(p as *const AuthContext) };
    let (Some(res), Some(act)) = (unsafe { cstr(resource) }, unsafe { cstr(action) }) else {
        return -1;
    };
    let Some(action) = Action::from_str(act) else { return -1 };
    match ctx.allows(Resource::new(res), action) {
        Ok(()) => 0,
        Err(_) => 1,
    }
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

/// 查一个资源的可见范围。`out_scope`：0=Denied 1=All 2=Since；`out_days` 仅 2 有效。
#[no_mangle]
pub extern "C" fn frame_bounds_scope(
    p: *const c_void,
    resource: *const c_char,
    out_scope: *mut u8,
    out_days: *mut u32,
) -> c_int {
    if p.is_null() || out_scope.is_null() {
        return -1;
    }
    let Some(name) = (unsafe { cstr(resource) }) else { return -1 };
    let b = unsafe { &*(p as *const ReadBounds) };
    unsafe {
        match b.scope(Resource::new(name)) {
            ReadScope::Denied => *out_scope = 0,
            ReadScope::All => *out_scope = 1,
            ReadScope::Since { days, .. } => {
                *out_scope = 2;
                if !out_days.is_null() {
                    *out_days = days;
                }
            }
        }
    }
    0
}

/// 手写范围：`manual(impl IntoIterator<Item = (Resource, ReadScope)>)` 是泛型入参，
/// C 侧要「加一条」只能走这个「先建空表再逐条加」的薄壳。✅ 能包住。
#[no_mangle]
pub extern "C" fn frame_bounds_manual_one(
    resource: *const c_char,
    scope_kind: u8,
    days: u32,
) -> *mut c_void {
    let Some(name) = (unsafe { cstr(resource) }) else { return std::ptr::null_mut() };
    let scope = match scope_kind {
        0 => ReadScope::Denied,
        1 => ReadScope::All,
        _ => ReadScope::Since { floor: 0, days },
    };
    let b = ReadBounds::manual(vec![(Resource::new(name), scope)]);
    Box::into_raw(Box::new(b)) as *mut c_void
}

#[no_mangle]
pub extern "C" fn frame_bounds_free(p: *mut c_void) {
    if !p.is_null() {
        unsafe { drop(Box::from_raw(p as *mut ReadBounds)) }
    }
}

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

/// 反面样本：只能把错误降级成人话字符串，C 侧拿到的是文本而不是可分支的码。
#[no_mangle]
pub extern "C" fn frame_denied_message(d: *const c_void) -> *mut c_char {
    if d.is_null() {
        return std::ptr::null_mut();
    }
    let d = unsafe { &*(d as *const Denied) };
    out_str(&d.to_string())
}

/// 反面样本：C 侧想按「能不能重试」分支，只能靠 kit 已有的 `retryable` 字段 —— 这一格可以包。
#[no_mangle]
pub extern "C" fn frame_denied_retryable(d: *const c_void) -> c_int {
    if d.is_null() {
        return -1;
    }
    let d = unsafe { &*(d as *const Denied) };
    d.retryable as c_int
}

/// **历史证据**：补 `DenyReason::code()` 之前，薄壳只能把 6 个变体抄一遍。
///
/// 这个函数保留下来，不是为了用，是为了让「为什么数字必须在 kit 里」有个物证 ——
/// 它编译得过、跑得对，`1..6` 看起来也很自然。问题不在代码，在**权威**：
/// 换个人写另一份薄壳，完全可以把 `Expired` 定成 5、把 `NotCovered` 定成 2，
/// 同一张票在两种 ABI 上报不同的码，而两边都不算「错」。
///
/// 现在 kit 有了 `code()`，新代码只该用下面的 `frame_denied_code`。
#[no_mangle]
pub extern "C" fn frame_denied_kind_borrowed_from_shell(d: *const c_void) -> u8 {
    if d.is_null() {
        return 0;
    }
    let d = unsafe { &*(d as *const Denied) };
    match &d.reason {
        DenyReason::Malformed { .. } => 1,
        DenyReason::Expired => 2,
        DenyReason::Revoked => 3,
        DenyReason::SubjectMismatch => 4,
        DenyReason::NotCovered { .. } => 5,
        DenyReason::Unavailable { .. } => 6,
    }
}

/// 补齐 `code()` 之后的正确形态：**一行转发**。数字语义在 kit，薄壳不持有一份。
#[no_mangle]
pub extern "C" fn frame_denied_code(d: *const c_void) -> u32 {
    if d.is_null() {
        return 0;
    }
    let d = unsafe { &*(d as *const Denied) };
    d.code()
}

/// C 侧拿不到 `Denied` 的构造方式（它是 Rust 类型），所以给一个取样口：
/// 返回 `Denied::new(Expired).code()`，用来验证「码真的过得了 ABI」。
#[no_mangle]
pub extern "C" fn frame_probe_expired_code() -> u32 {
    Denied::new(DenyReason::Expired).code()
}

/// 同一个取样口的另一头：`Unavailable` 必须可重试，且码不同。
#[no_mangle]
pub extern "C" fn frame_probe_unavailable_is_retryable() -> c_int {
    let d = Denied::new(DenyReason::Unavailable { detail: "down".into() });
    assert_eq!(d.code(), 206);
    d.retryable as c_int
}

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

/// 签一张票，把 `pubkey_hex` 与 `ticket` 两段字符串交给调用方（用 `frame_str_free` 释放）。
///
/// 返回 0 成功；-1 参数错；-2 参数不认识（action 不在 kit 的枚举里）；-3 序列化失败。
///
/// **注意**：这里签名用的是探针自带的 `ed25519-dalek`，不是 kit 的能力。
/// 这一格恰好说明了一条边界 —— 签发在控制平面，验签在数据平面，kit 只承担后者。
#[no_mangle]
pub extern "C" fn frame_probe_mint_ticket(
    subject_id: *const c_char,
    resource: *const c_char,
    action: *const c_char,
    out_pubkey_hex: *mut *mut c_char,
    out_ticket: *mut *mut c_char,
) -> c_int {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use kit_ticket::{Capability, Subject, SubjectKind, Ticket};

    if out_pubkey_hex.is_null() || out_ticket.is_null() {
        return -1;
    }
    let (Some(subject_id), Some(resource), Some(action)) = (
        unsafe { cstr(subject_id) },
        unsafe { cstr(resource) },
        unsafe { cstr(action) },
    ) else {
        return -1;
    };
    let Some(action) = Action::from_str(action) else { return -2 };

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let ticket = Ticket {
        subject: Subject {
            kind: SubjectKind::User,
            id: subject_id.to_string(),
            on_behalf_of: None,
        },
        capabilities: vec![Capability {
            resource: Resource::new(resource),
            actions: vec![action],
            constraints: None,
        }],
        issued_at: now,
        expires_at: Some(now + 3600),
        nonce: "probe-nonce-1".to_string(),
    };

    let payload = match serde_json::to_vec(&ticket) {
        Ok(v) => v,
        Err(_) => return -3,
    };
    let key = SigningKey::from_bytes(&[7u8; 32]);
    let sig = key.sign(&payload);
    let raw = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(&payload),
        URL_SAFE_NO_PAD.encode(sig.to_bytes()),
    );

    unsafe {
        *out_pubkey_hex = out_str(&hex32(key.verifying_key().as_bytes()));
        *out_ticket = out_str(&raw);
    }
    0
}

/// 与 `frame_auth_from_ticket` 同一件事，但**失败时给得出原因**。
///
/// 原来那个只返回 null，C 侧无法区分「票过期（该重签）」「不覆盖（该申请权限）」
/// 「撤销表挂了（该重试）」—— 三种处置完全相反。补上 `code()` 之后，薄壳不需要
/// 自己 `match` 变体，一行转发即可，数字的语义权威留在 kit。
///
/// `out_code`：0 = 成功；否则是 `Denied::code()`（2xx 段）。
/// `out_msg`：可读原因，caller 用 `frame_str_free` 释放。
#[no_mangle]
pub extern "C" fn frame_auth_from_ticket_coded(
    raw: *const c_char,
    pubkey_hex: *const c_char,
    now_secs: i64,
    is_revoked_fn: extern "C" fn(*const c_char) -> c_int,
    out_code: *mut u32,
    out_msg: *mut *mut c_char,
) -> *mut c_void {
    let set_fail = |code: u32, msg: String| {
        if !out_code.is_null() {
            unsafe { *out_code = code };
        }
        if !out_msg.is_null() {
            unsafe { *out_msg = out_str(&msg) };
        }
        std::ptr::null_mut()
    };

    if out_code.is_null() {
        return std::ptr::null_mut();
    }
    let (Some(raw), Some(pk)) = (unsafe { cstr(raw) }, unsafe { cstr(pubkey_hex) }) else {
        return set_fail(201, "参数为空或不是 UTF-8".into());
    };
    let Ok(verifier) = ed25519::Verifier::from_hex(pk) else {
        return set_fail(201, "公钥不是 32 字节 hex".into());
    };
    let ticket = match kit_ticket::verify_ticket(raw, &verifier, now_secs) {
        Ok(t) => t,
        Err(d) => return set_fail(d.code(), d.to_string()),
    };
    let rev = CRevocations { f: is_revoked_fn };
    match AuthContext::from_ticket(ticket, &rev) {
        Ok(ctx) => {
            if !out_code.is_null() {
                unsafe { *out_code = 0 };
            }
            Box::into_raw(Box::new(ctx)) as *mut c_void
        }
        Err(d) => set_fail(d.code(), d.to_string()),
    }
}

/// 钉住上面那个反面样本，**不许它与 kit 的码漂移**。
///
/// 反面样本手写了 6 个数字。它的注释原本只说「kit 加第 7 个变体时这里会缺分支、
/// 编译会红」—— 那只覆盖**加变体**。如果有人把 kit 里 `Expired` 从 202 改成 299
/// （不改变体、只改数字），这里不会缺分支、编译全绿，但**两份定义已经分叉**：
/// 同一张票，物证报 2、正式路径报 299。
///
/// 所以这里逐个构造 6 种拒因，比较「抄来的数字」与 `code()` 的低 8 位是否一致。
/// 返回 1 一致、0 有漂移。
///
/// `code()` 在 2xx 段，直接塞 `u8` 会截断，所以比的是 `code() - 200`。
#[no_mangle]
pub extern "C" fn frame_probe_borrowed_matches_code() -> c_int {
    let cases = [
        DenyReason::Malformed { detail: "x".into() },
        DenyReason::Expired,
        DenyReason::Revoked,
        DenyReason::SubjectMismatch,
        DenyReason::NotCovered { resource: Resource::new("bookmark"), action: Action::Read },
        DenyReason::Unavailable { detail: "x".into() },
    ];
    for reason in cases {
        let d = Denied::new(reason);
        let expected = (d.code() - 200) as u8;
        let borrowed = frame_denied_kind_borrowed_from_shell(&d as *const Denied as *const c_void);
        if borrowed != expected {
            return 0;
        }
    }
    1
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

/// 完全复刻 `HostCallFn` 的签名，把调用转发给宿主侧传进来的实现。
#[no_mangle]
pub extern "C" fn frame_simulate_host_call(
    cb: Option<
        extern "C" fn(
            ctx: *mut c_void,
            method: *const c_char,
            params: *const c_char,
            out: *mut c_char,
            out_len: usize,
        ) -> usize,
    >,
    ctx: *mut c_void,
    method: *const c_char,
    params: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> usize {
    match cb {
        Some(f) => f(ctx, method, params, out, out_len),
        None => usize::MAX,
    }
}
