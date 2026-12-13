#!/usr/bin/env bash
# 为**任意**插件生成「独立程序 + 模块导出」这一形态 —— 用户不需要写第二个程序。
#
# 用法：
#   bash tooling/gen-standalone.sh <插件目录>                   # 生成 + 编译，打印产物路径
#   bash tooling/gen-standalone.sh <插件目录> --release
#   bash tooling/gen-standalone.sh <插件目录> --gen-only        # 只生成源码，不编译
#   bash tooling/gen-standalone.sh <插件目录> --online
#
# ## 它解决的是「第二条」而不是「第二份代码」
#
# D068 说三种产物本质是两件事：插件是 `cdylib`，独立程序是**同一个 crate 当 `rlib`**
# 编进一个普通 exe。所以这里不要求插件作者再写一个 main ——那样「只写插件代码」
# 就不成立了。工具按 manifest 生成一个驱动器：
#
#   data_dir ──► plugin_init_v3 ──► 逐条 invoke(manifest.exports) ──► JSONL
#                                  └─► 同一个 exe 里再经 Rust 模块调一次（无 C 字符串/缓冲区）
#
# ## 「模块导出」在这里是什么
#
# 生成的 `src/lib.rs` 是一个**可被别的 Rust 代码 use 的模块**：`Runner::invoke(name, json)`
# 直接吃 `&str`、吐 `serde_json::Value`，不出现 `*mut c_char` / 64 KiB 缓冲区。
# 插件若自己还写了 typed API（如 LandcNote 的 `NoteApi`），那是它的加成；
# 这一层是**任何插件都能拿到的地板**。
#
# ## 一处硬前提
#
# 插件 crate 必须同时声明 `rlib`（`crate-type = ["cdylib", "rlib"]`）。只有 `cdylib` 的
# crate 不能被另一个 Rust 程序 `use`。这里在生成前先读 Cargo.toml 检查，
# 报「crate-type 缺 rlib」而不是让 cargo 抛一个看不懂的 linking 错误。

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRAME="$(cd "$HERE/.." && pwd)"

PLUGIN=""
PROFILE="debug"
OFFLINE=1
GEN_ONLY=0

while [ $# -gt 0 ]; do
  case "$1" in
    --release) PROFILE="release"; shift ;;
    --online) OFFLINE=0; shift ;;
    --gen-only) GEN_ONLY=1; shift ;;
    -h|--help) sed -n '2,30p' "$0"; exit 0 ;;
    -*) echo "未知参数：$1" >&2; exit 2 ;;
    *) PLUGIN="$1"; shift ;;
  esac
done

[ -n "$PLUGIN" ] || { echo "用法：bash tooling/gen-standalone.sh <插件目录> [--release] [--gen-only]" >&2; exit 2; }
[ -d "$PLUGIN" ] || { echo "插件目录不存在：$PLUGIN" >&2; exit 2; }
PLUGIN="$(cd "$PLUGIN" && pwd)"
[ -f "$PLUGIN/Cargo.toml" ] || { echo "不是插件工程（缺 Cargo.toml）：$PLUGIN" >&2; exit 2; }
[ -f "$PLUGIN/manifest.json" ] || { echo "插件缺 manifest.json：$PLUGIN" >&2; exit 2; }

if ! command -v cargo >/dev/null 2>&1; then
  ENV_SH="$FRAME/../.workbuddy/skills/local-toolchain/scripts/toolchain-env.sh"
  [ -f "$ENV_SH" ] && . "$ENV_SH"
fi
command -v cargo >/dev/null 2>&1 || { echo "找不到 cargo" >&2; exit 2; }
command -v python >/dev/null 2>&1 || { echo "找不到 python" >&2; exit 2; }

# --- 硬前提：crate-type 里有 rlib ---
CRATE_TYPE="$(python - "$PLUGIN/Cargo.toml" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r"^\[lib\](.*?)(?=^\[|\Z)", text, re.M | re.S)
if not m:
    print("(no [lib])"); raise SystemExit(0)
k = re.search(r"crate-type\s*=\s*\[(.*?)\]", m.group(1), re.S)
print(k.group(1).strip() if k else "")
PY
)"
case "$CRATE_TYPE" in
  *rlib*) ;;
  *) echo "插件 crate-type 缺 rlib：$PLUGIN/Cargo.toml 的 [lib] crate-type=${CRATE_TYPE:-（没有）}" >&2
     echo "  「独立程序」要靠同一个 crate 当 rlib 编进 exe，加上 rlib 再来。" >&2
     exit 2 ;;
esac

# 生成目录：不进仓库正文（target 已在 .gitignore 里）。
# 按插件 id 分开，两个插件互不覆盖对方的生成物。
PLUGIN_ID="$(python -c 'import json,sys;print(json.load(open(sys.argv[1],encoding="utf-8"))["id"])' "$PLUGIN/manifest.json")"
GEN="$FRAME/target/standalone/$PLUGIN_ID"
# 不 rm -rf 旧目录：Z: 盘（SMB）的删除走 safe-delete，回收站不可用时 fail-closed 拒绝，
# 而「删不掉」在这里只会变成一句看不出所以然的报错。三份源码每次全量覆写，
# 残留的多余文件不影响结果。
mkdir -p "$GEN/src"

echo "== 1/3 按 manifest 生成驱动器（$GEN） =="
# 用 python 生成三份源码：里面有 JSON 里的字符串，shell 插值容易在中文/引号上翻车。
python - "$PLUGIN" "$GEN" <<'PY'
import io, json, os, sys

plugin_dir, gen = sys.argv[1], sys.argv[2]
with io.open(os.path.join(plugin_dir, "manifest.json"), encoding="utf-8") as f:
    m = json.load(f)

def cargo_toml():
    s = open(os.path.join(plugin_dir, "Cargo.toml"), encoding="utf-8").read()
    return s

# crate 名从 Cargo.toml 读（不看目录名：目录叫 hello-plugin 而 crate 叫 hello 是合法的）。
import re
pkg = re.search(r'^\[package\](.*?)(?=^\[|\Z)', cargo_toml(), re.M | re.S).group(1)
crate = re.search(r'^name\s*=\s*"([^"]+)"', pkg, re.M).group(1)

exports = [e["name"] for e in m.get("exports", [])]
# manifest 的 id 是宿主的身份键；生成物里它既是常量也用来给 data_dir 起名。
pid = m.get("id", "unnamed")
# 路径进 TOML 要用正斜杠：Windows 的反斜杠在 TOML 里是转义符。
plugin_path = plugin_dir.replace("\\", "/")

open(os.path.join(gen, "Cargo.toml"), "w", encoding="utf-8", newline="\n").write(f'''# 由 LandcClientFrame/tooling/gen-standalone.sh 生成 —— 不要手改，改生成器。
[package]
name = "landc-standalone"
version = "0.0.0"
edition = "2021"
publish = false

[lib]
name = "landc_standalone"
path = "src/lib.rs"

[[bin]]
name = "landc-standalone"
path = "src/main.rs"

[dependencies]
# 插件的**同一个 crate**，换个链接目标（rlib 而不是 cdylib）。D068 的第三条产物。
plugin = {{ package = "{crate}", path = "{plugin_path}" }}
serde_json = "1"

[workspace]
''')

exports_rs = ",\n    ".join('"%s"' % e for e in exports)

open(os.path.join(gen, "src", "lib.rs"), "w", encoding="utf-8", newline="\n").write(f'''//! 「模块导出」：把插件包装成一个**可被别的 Rust 代码 use** 的模块。
//!
//! 由 gen-standalone.sh 生成。它的全部意义是把 ABI 的粗糙边角收起来：
//! 调用方写 `Runner::invoke("hello.greet", r#"{{"name":"x"}}"#)` 就够，
//! 不用自己造 64 KiB 缓冲区、不用管 NUL 结尾、不用 `CString`。
//!
//! 这正是「同一个 exe 的第二个出口」：插件走 C ABI 进得来，别的 Rust 代码
//! 也能不经 ABI 直接 use 这里。两条路调的是**同一份**实现（都是 `plugin_invoke`），
//! 所以它们不会分叉 —— 分叉的话说明有一边偷偷另写了逻辑。

// 契约里的规范类型是 `unsafe extern "C" fn`，但插件作者既可以写
// `pub extern "C" fn`（如 hello-plugin / note-plugin）也可以写 `unsafe` 版本 ——
// 两者都能 coerce 成那个类型。生成器不猜作者用的是哪一种，所以调一律包 unsafe，
// 并在「作者写的是安全版」时不要为此报警。
#![allow(unused_unsafe)]

use std::ffi::CString;
use std::os::raw::{{c_char, c_void}};
use std::path::Path;

use serde_json::Value;

pub use plugin::{{plugin_dispose, plugin_init_v3, plugin_invoke}};

/// 宿主的身份键（manifest.id）。
pub const PLUGIN_ID: &str = "{pid}";

/// manifest 里声明的导出方法，按声明顺序。
pub const EXPORTS: &[&str] = &[
    {exports_rs}
];

/// 最小宿主桥：本形态没有宿主代管，插件反向调一律拒绝。
/// 真实插件若在 init 阶段就调 `host_call`，这里会拿到 0（失败），
/// 所以生成的驱动器**不假装有宿主** —— 它只证明「插件自身能被驱动」。
unsafe extern "C" fn no_bridge(
    _ctx: *mut c_void,
    _method: *const c_char,
    _params: *const c_char,
    _out: *mut c_char,
    _out_len: usize,
) -> usize {{
    0
}}

/// 一个已初始化的插件实例。
pub struct Runner {{
    _dir: std::path::PathBuf,
}}

impl Runner {{
    /// 以 `dir` 作为数据目录初始化插件。
    pub fn new(dir: &Path) -> Result<Self, String> {{
        let dir = dir.to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|e| format!("建数据目录失败: {{e}}"))?;
        let c = CString::new(dir.to_string_lossy().as_bytes())
            .map_err(|e| format!("数据目录含 NUL 字节: {{e}}"))?;
        let rc = unsafe {{
            plugin_init_v3(std::ptr::null_mut(), no_bridge, c.as_ptr(), std::ptr::null())
        }};
        if rc != 0 {{
            return Err(format!("plugin_init_v3 返回 {{rc}}"));
        }}
        Ok(Self {{ _dir: dir }})
    }}

    /// 调一个导出方法。`params` 是 JSON 文本，返回解析后的信封。
    pub fn invoke(&self, method: &str, params: &str) -> Result<Value, String> {{
        let cm = CString::new(method).map_err(|e| format!("方法名含 NUL 字节: {{e}}"))?;
        let cp = CString::new(params).map_err(|e| format!("参数含 NUL 字节: {{e}}"))?;
        // 缓冲区按 ABI v3 的起点申请（64 KiB）。真实插件可能回更大的东西，
        // 这里只问「能不能调到」，不做动态扩容 —— 那是宿主的事。
        let mut buf = vec![0u8; 64 * 1024];
        let n = unsafe {{
            plugin_invoke(cm.as_ptr(), cp.as_ptr(), buf.as_mut_ptr() as *mut c_char, buf.len())
        }};
        if n == 0 {{
            return Err("plugin_invoke 写回 0 字节".to_string());
        }}
        if n > buf.len() {{
            return Err(format!("写回长度 {{n}} 超过缓冲区 {{}} —— 这是 ABI 违约", buf.len()));
        }}
        // 协议是「含 NUL 的字节数」：长度里那个 0 不属于 JSON。
        let end = if buf[n - 1] == 0 {{ n - 1 }} else {{ n }};
        serde_json::from_slice(&buf[..end]).map_err(|e| format!("插件回的不是合法 JSON: {{e}}"))
    }}

    /// 同一件事的 Rust 侧长相：吃 `&str`、吐 `serde_json::Value`。
    /// 「模块导出」指的就是这个方法 —— 别的 Rust 代码 `use landc_standalone::Runner`
    /// 之后直接调它，不必碰 C 字符串与缓冲区。
    pub fn invoke_value(&self, method: &str, params: &str) -> Value {{
        self.invoke(method, params).unwrap_or_else(|e| {{
            serde_json::json!({{"ok": false, "error": {{"code": "DRIVER", "message": e}}}})
        }})
    }}
}}

impl Drop for Runner {{
    fn drop(&mut self) {{
        unsafe {{ plugin_dispose() }};
    }}
}}
''')

open(os.path.join(gen, "src", "main.rs"), "w", encoding="utf-8", newline="\n").write(f'''//! 生成的驱动器：把一个插件当独立程序跑起来。
//!
//! 用法：
//!   landc-standalone <data_dir>                      # 逐条跑 manifest 里的导出
//!   landc-standalone <data_dir> <method> <params>    # 只跑一条
//!
//! 输出 JSONL，每行一个步骤。**没有**为任何具体插件写死的业务步骤 ——
//! 步骤表来自 manifest，换一个插件不需要改这个文件（它本身也是生成的）。

use serde_json::{{json, Value}};

fn main() {{
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {{
        eprintln!("用法: landc-standalone <data_dir> [method] [params_json]");
        std::process::exit(2);
    }}
    let dir = std::path::Path::new(&args[1]);

    // ---- 出口 1：C ABI（插件被别的宿主 dlopen 时走的就是这条路） ----
    let runner = match landc_standalone::Runner::new(dir) {{
        Ok(r) => r,
        Err(e) => {{
            println!("{{}}", json!({{"step":"init","ok":false,"error":e}}));
            std::process::exit(1);
        }}
    }};
    println!(
        "{{}}",
        json!({{"step":"init","ok":true,"data":{{"plugin": landc_standalone::PLUGIN_ID, "exports": landc_standalone::EXPORTS}}}})
    );

    if args.len() >= 3 {{
        let params = args.get(3).cloned().unwrap_or_else(|| "null".to_string());
        // 走 `invoke_value`：模块导出那一层的形状（吃 &str、吐 Value），
        // 不再把 `Result` 序列化成 `{{"Ok":…}}` 那种谁都不想读的东西。
        let v = runner.invoke_value(&args[2], &params);
        println!("{{}}", json!({{"step":"invoke","method":args[2],"ok":v["ok"] == true,"result":v}}));
        return;
    }}

    // 出口 1：C ABI。宿主 dlopen 之后拿到的就是这个形状 ——
    // 造缓冲区、按「含 NUL 的字节数」读回长度、自己解析信封。
    //
    // 注意这里报的 `ok` 与 `routed` 是**两件事**：驱动器给每条导出都喂 `null`
    // 参数，而真实插件里多数方法需要具体参数（`note.add` 要 title），
    // 它们会回业务错误 —— 那不是「调不通」，是「调到了、但参数不对」。
    // `routed` 才是「这个方法存在吗」的判据（插件自己回 `NO_METHOD` 才是没路由到）。
    let mut abi_results: Vec<Value> = Vec::new();
    let mut any_ok = false;
    for method in landc_standalone::EXPORTS {{
        let v = runner.invoke_value(method, "null");
        let ok = v["ok"] == true;
        let code = v["error"]["code"].as_str().unwrap_or("");
        let routed = code != "NO_METHOD";
        any_ok |= ok;
        println!(
            "{{}}",
            json!({{"step":"invoke.abi","method":method,"ok":ok,"routed":routed,"result":v}})
        );
        abi_results.push(v);
    }}
    // 「都路由到了」不等于「插件真的跑起来了」：一条都没成功执行时（比如宿主加载失败、
    // 或所有方法都需要参数），要显式说出来，否则下面那句 same_as_abi 可能在两个
    // 都没跑起来的结果之间比较出「一致」。
    println!(
        "{{}}",
        json!({{"step":"form.executed","ok":any_ok,"data":{{"anyExportRan":any_ok,"declared":landc_standalone::EXPORTS.len()}}}})
    );

    // 出口 2：模块导出（不经 C ABI）。同一个 exe、同一个方法名，但调用方是 Rust ——
    // 没有 CString、没有 64 KiB 缓冲区，拿到的是 `serde_json::Value`。
    //
    // `same_as_abi` 是这一段的**正对照**：只验「模块出口自己 ok」是不够的，
    // 那在两个出口各自跑了一遍不同逻辑时也会绿。必须验它们**看到同一个结果**。
    if let Some(first) = landc_standalone::EXPORTS.first() {{
        let via_module = runner.invoke_value(first, "null");
        let same = abi_results.first().map(|a| a == &via_module).unwrap_or(false);
        println!(
            "{{}}",
            json!({{"step":"invoke.module","method":first,"ok":via_module["ok"] == true,"same_as_abi":same,"result":via_module}})
        );
    }}
}}
''')
print(f"  crate={crate}  id={pid}  exports={exports}")
PY
[ $? -eq 0 ] || { echo "生成失败" >&2; exit 2; }

if [ "$GEN_ONLY" = "1" ]; then
  echo "== 2/3 跳过编译（--gen-only） =="
  echo "== 3/3 生成物：$GEN =="
  exit 0
fi

echo "== 2/3 编译（$PROFILE） =="
# 复用插件自己的 target 目录：依赖（kit-plugin / serde_json）在它那儿已经编过，
# 换一个 target 目录会白编一遍。
BUILD_ARGS=(--manifest-path "$GEN/Cargo.toml")
[ "$OFFLINE" = "1" ] && BUILD_ARGS=(--offline "${BUILD_ARGS[@]}")
[ "$PROFILE" = "release" ] && BUILD_ARGS+=(--release)
( export CARGO_TARGET_DIR="$PLUGIN/target"; cargo build "${BUILD_ARGS[@]}" ) || { echo "编译失败" >&2; exit 1; }

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) BIN="landc-standalone.exe" ;;
  *) BIN="landc-standalone" ;;
esac
OUTBN="$PLUGIN/target/$PROFILE/$BIN"
[ -f "$OUTBN" ] || { echo "编完却没找到 $OUTBN" >&2; exit 1; }

echo "== 3/3 产物 =="
echo "$OUTBN"