//! `kit-plugin` 的契约测试。
//!
//! 这些断言钉的是「宿主与插件共享的那份协议」，不是实现细节：
//! 缓冲区写入的两种分支（够 / 不够）、多字节 UTF-8 按**字节**而非字符、
//! 信封的两种形状、manifest 校验的几条硬规则。

use crate::abi::{write_out, HostErrorCode, InvokeEnvelope};
use crate::manifest::{validate_manifest, Permissions};

/// 缓冲区够大：写满内容 + 结尾 NUL，返回值是**含 NUL 的字节数**。
#[test]
fn write_out_fits_appends_nul_and_returns_byte_len() {
    let s = "hello";
    let mut buf = [0u8; 16];
    let n = unsafe { write_out(buf.as_mut_ptr() as *mut std::os::raw::c_char, buf.len(), s) };
    assert_eq!(n, 6, "hello(5) + NUL = 6");
    assert_eq!(&buf[..5], b"hello");
    assert_eq!(buf[5], 0, "第 6 字节必须是 NUL");
}

/// 缓冲区不够：**不写内容**，只返回所需字节数（宿主据此扩容重试）。
#[test]
fn write_out_too_small_returns_needed_without_writing() {
    let s = "hello";
    let mut buf = [0xAAu8; 4]; // 小于 need=6
    let n = unsafe { write_out(buf.as_mut_ptr() as *mut std::os::raw::c_char, buf.len(), s) };
    assert_eq!(n, 6, "不够时返回所需字节数");
    assert_eq!(buf, [0xAAu8; 4], "不够时必须一个字节都不写");
}

/// **D074 的坑**：ASCII 下字符数==字节数，中文才露馅。
/// 返回值必须是 UTF-8 **字节数**（含 NUL），不是 `chars().count()`。
#[test]
fn write_out_counts_utf8_bytes_not_chars() {
    let s = "笔记"; // 2 个字符，6 个 UTF-8 字节
    let mut buf = [0u8; 32];
    let n = unsafe { write_out(buf.as_mut_ptr() as *mut std::os::raw::c_char, buf.len(), s) };
    assert_eq!(n, 7, "2 汉字 = 6 字节 + NUL = 7（若按字符数会算成 3）");
    assert_eq!(&buf[..6], "笔记".as_bytes());
    assert_eq!(buf[6], 0);
}

/// 空字符串也要写一个 NUL（need=1），否则宿主会判成 EMPTY_RESULT。
#[test]
fn write_out_empty_writes_single_nul() {
    let mut buf = [0xAAu8; 4];
    let n = unsafe { write_out(buf.as_mut_ptr() as *mut std::os::raw::c_char, buf.len(), "") };
    assert_eq!(n, 1);
    assert_eq!(buf[0], 0);
}

/// 恰好够（need == out_len）：必须写成功，不能因为 `>=` 写成 `>` 而误判不够。
#[test]
fn write_out_exact_fit_succeeds() {
    let s = "abc"; // need = 4
    let mut buf = [0u8; 4];
    let n = unsafe { write_out(buf.as_mut_ptr() as *mut std::os::raw::c_char, buf.len(), s) };
    assert_eq!(n, 4);
    assert_eq!(&buf[..3], b"abc");
    assert_eq!(buf[3], 0);
}

/// 信封两种形状的序列化字段名必须是 camelCase（跨语言时 Dart/JS 按 camelCase 读）。
#[test]
fn envelope_serializes_camel_case() {
    let ok = InvokeEnvelope::ok(serde_json::json!({"x": 1}));
    let s = serde_json::to_string(&ok).unwrap();
    assert!(s.contains("\"ok\":true"), "{s}");
    assert!(s.contains("\"data\""), "{s}");
    assert!(!s.contains("error"), "成功信封不带 error 字段: {s}");

    let e = InvokeEnvelope::err("BAD_PARAMS", "坏参数");
    let s = serde_json::to_string(&e).unwrap();
    assert!(s.contains("\"ok\":false"), "{s}");
    assert!(s.contains("\"error\""), "{s}");
    assert!(!s.contains("\"data\""), "失败信封不带 data 字段: {s}");
}

/// 错误码是稳定的数字，`as_str` 只给人看。
#[test]
fn host_error_codes_are_stable_numbers() {
    assert_eq!(HostErrorCode::DlopenFailed.code(), 301);
    assert_eq!(HostErrorCode::BadEnvelope.code(), 310);
    assert_eq!(HostErrorCode::ManifestRejected.code(), 311);
    assert_eq!(HostErrorCode::BadEnvelope.as_str(), "BAD_ENVELOPE");
}

/// 一个最小合法 manifest 能过校验，权限正确解析。
#[test]
fn minimal_manifest_validates() {
    let raw = serde_json::json!({
        "id": "landc.demo",
        "name": "Demo",
        "version": "1.0.0",
        "platforms": ["win32", "darwin", "linux", "android", "ios"],
        "entry": "demo.dll",
        "binary": { "win32": "demo.dll", "darwin": "libdemo.dylib", "linux": "libdemo.so",
                    "android": "libdemo.so", "ios": "libdemo.dylib" },
        "permissions": { "fs": ["own"] }
    });
    let m = validate_manifest(&raw, "0.1.0").expect("应当通过校验");
    assert_eq!(m.id, "landc.demo");
    assert!(m.permissions.allows("fs", "read"), "fs:own 应覆盖 read");
}

/// 非法 id 必须被拒（这条规则属于契约，插件作者写错了要尽早知道）。
#[test]
fn invalid_id_rejected() {
    let raw = serde_json::json!({
        "id": "Bad_ID",
        "name": "X", "version": "1.0.0",
        "platforms": ["win32"], "entry": "x", "binary": {"win32":"x"}
    });
    assert!(validate_manifest(&raw, "0.1.0").is_err(), "大写/下划线 id 应被拒");
}

/// http 白名单按域名匹配，不能按字符串前缀（防 `api.github.com.evil.com`）。
#[test]
fn http_allowed_rejects_suffix_trick() {
    let pats = vec!["https://api.github.com".to_string()];
    assert!(crate::manifest::http_allowed(&pats, "https://api.github.com/user"));
    assert!(
        !crate::manifest::http_allowed(&pats, "https://api.github.com.evil.com/x"),
        "必须按域名相等，不能按前缀放过 evil 域"
    );
}

/// Permissions 分组顺序固定、只含非空组（安装确认框靠它显示）。
#[test]
fn permissions_groups_only_non_empty_in_fixed_order() {
    let p: Permissions = serde_json::from_value(serde_json::json!({
        "fs": ["read"], "ui": ["statusBar"]
    }))
    .unwrap();
    let g: Vec<&str> = p.groups().into_iter().map(|(ns, _)| ns).collect();
    assert_eq!(g, vec!["fs", "ui"], "只含非空组且顺序固定");
}

// ---------------- 呈现形态（D125） ----------------
// 这三条钉的是「白标由谁决定」：缺省不许白标、显式 app 才白标、拼错必须报错。
// 第三条尤其重要 —— 静默退回 hosted 会让「我写了 app」变成「产物还是完整宿主」，
// 而且没有任何提示，只有发布出去才被发现。

fn manifest_with(presentation: Option<&str>) -> serde_json::Value {
    let mut v = serde_json::json!({
        "id": "landc.demo",
        "name": "Demo",
        "version": "1.0.0",
        "platforms": ["win32"],
        "entry": "webui/index.html",
        "binary": { "win32": "demo.dll" }
    });
    if let Some(p) = presentation {
        v["presentation"] = serde_json::Value::String(p.to_string());
    }
    v
}

#[test]
fn presentation_defaults_to_hosted() {
    let m = validate_manifest(&manifest_with(None), "0.1.0").expect("应当通过校验");
    assert_eq!(
        m.presentation,
        crate::manifest::Presentation::Hosted,
        "不声明就白标会把别人的宿主变成某个插件的应用"
    );
}

#[test]
fn presentation_app_is_parsed() {
    let m = validate_manifest(&manifest_with(Some("app")), "0.1.0").expect("应当通过校验");
    assert_eq!(m.presentation, crate::manifest::Presentation::App);
}

#[test]
fn presentation_typo_is_rejected_not_silently_hosted() {
    let e = validate_manifest(&manifest_with(Some("App")), "0.1.0")
        .expect_err("大写 App 不是合法值，必须报错而不是静默退回 hosted");
    assert!(
        e.to_string().contains("presentation"),
        "报错要点名是哪个字段：{e}"
    );
}

// ---------------- 窗口尺寸（D127 体检） ----------------
// 只在「装的时候就报错」有意义：太小画不出可用窗口，太大在 1366×768 的笔记本上
// 直接超出屏幕 —— 这两种都要在安装阶段挡住，而不是开窗时才发现。

#[test]
fn window_size_is_optional_and_validated() {
    // 不声明 → None（宿主退回历史默认 1024×720）
    let m = validate_manifest(&manifest_with(None), "0.1.0").expect("应当通过校验");
    assert!(m.window.is_none());

    // 声明合法尺寸 → 原样保留
    let mut v = manifest_with(None);
    v["window"] = serde_json::json!({ "width": 1280, "height": 820 });
    let m = validate_manifest(&v, "0.1.0").expect("1280×820 应当通过");
    let w = m.window.expect("应当解析出 window");
    assert_eq!((w.width, w.height), (1280.0, 820.0));

    // 太窄 → 拒
    let mut bad = manifest_with(None);
    bad["window"] = serde_json::json!({ "width": 200, "height": 600 });
    let e = validate_manifest(&bad, "0.1.0").expect_err("200 宽必须被拒");
    assert!(e.to_string().contains("width"), "要点名是哪个字段：{e}");

    // 太高 → 拒
    let mut tall = manifest_with(None);
    tall["window"] = serde_json::json!({ "width": 800, "height": 9000 });
    assert!(validate_manifest(&tall, "0.1.0").is_err());
}

/// D139：select 的选项可以来自 `optionsFrom`（动态）—— 静态 options 可省；
/// 两者都没有必须拒；两者都有时静态是兜底、default 仍按静态校。
#[test]
fn select_options_from_is_accepted_and_required_when_no_static_options() {
    let mut ok = manifest_with(None);
    ok["settings"] = serde_json::json!([{
        "key": "defaultNotebook", "title": "默认笔记本", "type": "select",
        "optionsFrom": "note.notebook.options"
    }]);
    let m = validate_manifest(&ok, "0.1.0").expect("只有 optionsFrom 应合法");
    let s = &m.settings[0];
    assert_eq!(s.options_from.as_deref(), Some("note.notebook.options"));
    assert!(s.options.is_empty());

    // 两者都空 → 拒
    let mut bad = manifest_with(None);
    bad["settings"] = serde_json::json!([{ "key": "x", "title": "X", "type": "select" }]);
    let e = validate_manifest(&bad, "0.1.0").expect_err("无 options/optionsFrom 必须拒");
    assert!(
        e.message.contains("optionsFrom"),
        "错误应提到 optionsFrom：{}",
        e.message
    );

    // 静态 + 动态（兜底）→ 合法，default 仍在静态里校
    let mut both = manifest_with(None);
    both["settings"] = serde_json::json!([{
        "key": "y", "title": "Y", "type": "select",
        "default": "a", "options": [{ "value": "a", "label": "A" }],
        "optionsFrom": "note.notebook.options"
    }]);
    validate_manifest(&both, "0.1.0").expect("静态+动态应合法");
}
