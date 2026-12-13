//! 最小第三方插件 —— 只写业务，不碰宿主。
//!
//! # 它证明什么
//!
//! 一个「用户」（不是宿主作者）想写插件时，**只需要 `kit-plugin` 这一个依赖**：
//! 里面有 C ABI 的函数签名、按协议写缓冲区的 `write_out`、信封 `InvokeEnvelope`。
//! 他不需要 `host-core`、不需要 tauri、不需要 rusqlite —— 因为那些是宿主内部，
//! 而插件与宿主之间只有 ABI v3 这一份契约（D068 / D118）。
//!
//! # 它不做什么
//!
//! 不反向调宿主（`host_call`）。真实插件可以调，但最小样本刻意不调 —— 那会把
//! 「能不能只写插件跑起来」这件事和「跨端 host_call 通不通」搅在一起。
//! 这里只回答一个问题：**只依赖契约，能不能编出宿主认的 cdylib。**
//!
//! # 它怎么用
//!
//! ```text
//! cargo build                 # 出 hello_plugin.dll（cdylib）
//! manifest.json 声明它        # 平台 / 入口 / 导出的方法
//! 放进宿主的 plugins 目录     # 宿主 load → invoke
//! ```

use std::ffi::CStr;
use std::os::raw::{c_char, c_int, c_void};
use std::sync::Mutex;

// 这三样就是「插件作者需要的全部契约」，都来自 kit-plugin。
use kit_plugin::abi::{write_out, HostCallFn, InvokeEnvelope};

/// 插件运行期状态：宿主给的数据目录 + 反向调用桥。
/// 最小样本不用数据目录，但契约要求 `plugin_init_v3` 接住它 —— 接住即符合 ABI。
struct Ctx {
    #[allow(dead_code)]
    data_dir: String,
    /// 保留宿主给的 (ctx, host_call)：本样本不调，但契约要求接住。
    #[allow(dead_code)]
    bridge: (usize, HostCallFn),
}

static CTX: Mutex<Option<Ctx>> = Mutex::new(None);

fn to_json(env: InvokeEnvelope) -> String {
    serde_json::to_string(&env).unwrap_or_else(|_| r#"{"ok":false,"error":{"code":"SERIALIZE","message":"信封序列化失败"}}"#.to_string())
}

/// ABI v3 初始化。返回 0 = 成功。
#[no_mangle]
pub extern "C" fn plugin_init_v3(
    ctx: *mut c_void,
    host_call: HostCallFn,
    data_dir: *const c_char,
    _config_json: *const c_char,
) -> c_int {
    let dir = if data_dir.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(data_dir) }.to_string_lossy().into_owned()
    };
    if let Ok(mut g) = CTX.lock() {
        *g = Some(Ctx { data_dir: dir, bridge: (ctx as usize, host_call) });
    }
    0
}

fn dispatch(method: &str, params: &str) -> String {
    match method {
        // 回显参数：验「参数真的从宿主走到了插件」。
        "hello.echo" => {
            let v: serde_json::Value =
                serde_json::from_str(params).unwrap_or(serde_json::Value::Null);
            to_json(InvokeEnvelope::ok(serde_json::json!({ "echo": v })))
        }
        // 一个不依赖任何宿主的纯函数：验「插件独立跑得起来」。
        "hello.greet" => {
            let name = serde_json::from_str::<serde_json::Value>(params)
                .ok()
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(String::from))
                .unwrap_or_else(|| "world".to_string());
            to_json(InvokeEnvelope::ok(serde_json::json!({
                "greeting": format!("你好，{name}")
            })))
        }
        other => to_json(InvokeEnvelope::err("NO_METHOD", format!("未知方法: {other}"))),
    }
}

/// ABI v3 调用入口：方法名 + 参数 JSON 进，响应 JSON 出。
#[no_mangle]
pub extern "C" fn plugin_invoke(
    method: *const c_char,
    params: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> usize {
    let method = if method.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(method) }.to_string_lossy().into_owned()
    };
    let params = if params.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(params) }.to_string_lossy().into_owned()
    };
    // 没初始化就报错，而不是假装能工作（与 note-plugin 同一条纪律）。
    if CTX.lock().map(|g| g.is_none()).unwrap_or(true) {
        let reply = to_json(InvokeEnvelope::err("NOT_INITIALIZED", "还没有 plugin_init_v3"));
        return unsafe { write_out(out, out_len, &reply) };
    }
    let reply = dispatch(&method, &params);
    unsafe { write_out(out, out_len, &reply) }
}

#[no_mangle]
pub extern "C" fn plugin_dispose() -> c_int {
    if let Ok(mut g) = CTX.lock() {
        *g = None;
    }
    0
}

// ---------------------------------------------------------------------------
// 本 crate 自己的测试：不依赖宿主，直接调本 crate 的 ABI 函数。
// 这就是「插件作者只写插件、也能自测」的样子 —— 不需要先起一个宿主。
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn init() {
        let dir = std::ffi::CString::new(".").unwrap();
        unsafe extern "C" fn fake_host(
            _ctx: *mut c_void,
            _m: *const c_char,
            _p: *const c_char,
            _o: *mut c_char,
            _l: usize,
        ) -> usize {
            0
        }
        let rc = plugin_init_v3(std::ptr::null_mut(), fake_host, dir.as_ptr(), std::ptr::null());
        assert_eq!(rc, 0);
    }

    fn call(method: &str, params: &str) -> String {
        let cm = std::ffi::CString::new(method).unwrap();
        let cp = std::ffi::CString::new(params).unwrap();
        let mut buf = vec![0u8; 4096];
        let n = plugin_invoke(
            cm.as_ptr(),
            cp.as_ptr(),
            buf.as_mut_ptr() as *mut c_char,
            buf.len(),
        );
        let end = if buf[n - 1] == 0 { n - 1 } else { n };
        String::from_utf8(buf[..end].to_vec()).unwrap()
    }

    #[test]
    fn echo_roundtrips_params() {
        init();
        let out = call("hello.echo", r#"{"x":42}"#);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["data"]["echo"]["x"], 42);
    }

    #[test]
    fn greet_uses_param_and_handles_utf8() {
        init();
        let out = call("hello.greet", r#"{"name":"世界"}"#);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["data"]["greeting"], "你好，世界");
    }

    #[test]
    fn unknown_method_is_error_envelope() {
        init();
        let out = call("hello.nope", "{}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], "NO_METHOD");
    }

    #[test]
    fn call_without_init_is_not_initialized() {
        // 复位 ctx（其它测试可能已 init）
        plugin_dispose();
        let out = call("hello.echo", "{}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], "NOT_INITIALIZED");
    }
}
