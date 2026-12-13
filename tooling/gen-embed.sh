#!/usr/bin/env bash
# 把「你要内嵌的那个插件」生成到宿主的内嵌位上 —— 「打包成桌面程序」的那一步。
#
# 用法：
#   bash tooling/gen-embed.sh <插件目录> [宿主目录]
#
#   宿主目录默认 ../LandcXiAnHost（可用环境变量 LANDCXIANHOST 覆盖）。
#
# ## 它改宿主的什么（就两处）
#
#   <宿主>/host-tauri/src-tauri/embed/plugin/Cargo.toml   ← 依赖哪个插件
#   <宿主>/host-tauri/src-tauri/embed/plugin/src/lib.rs   ← 三个 ABI 符号 + manifest + 面板
#
# 宿主那边**没有任何插件名字**：它只知道这个固定路径和四个名字
# （`MANIFEST_JSON` / `FILES` / `plugin_init_v3` / `plugin_invoke` / `plugin_dispose`）。
# 于是「打包成桌面程序」对任意插件成立，而不是给某一个应用开的后门。
#
# ## 为什么这两个文件是"生成物"
#
# 它们里面必须有 `path = "...你的插件"` —— 那是**机器上的位置**，不该进版本库。
# 仓库里留的是占位版（一句 compile_error! 告诉你先跑本脚本），本脚本覆写它。
# 生成完工作区会脏两条；那是正常的，改完插件重跑一次即可。
#
# ## 一个必须留在生成物里的约定
#
# 插件 crate 必须同时声明 `rlib`，否则宿主 `use` 不到它的 ABI 函数
# （`cdylib` 只能被 dlopen）。这里先检查再生成，报「缺 rlib」比让链接器说话好读。

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRAME="$(cd "$HERE/.." && pwd)"

PLUGIN="${1:-}"
HOST="${2:-${LANDCXIANHOST:-$FRAME/../LandcXiAnHost}}"

[ -n "$PLUGIN" ] || { echo "用法：bash tooling/gen-embed.sh <插件目录> [宿主目录]" >&2; exit 2; }
[ -d "$PLUGIN" ] || { echo "插件目录不存在：$PLUGIN" >&2; exit 2; }
[ -d "$HOST" ] || { echo "宿主目录不存在：$HOST（用第二个参数或 LANDCXIANHOST 指定）" >&2; exit 2; }
PLUGIN="$(cd "$PLUGIN" && pwd)"
HOST="$(cd "$HOST" && pwd)"

[ -f "$PLUGIN/Cargo.toml" ] || { echo "不是插件工程（缺 Cargo.toml）：$PLUGIN" >&2; exit 2; }
[ -f "$PLUGIN/manifest.json" ] || { echo "插件缺 manifest.json：$PLUGIN" >&2; exit 2; }
SIDE_CAR="$HOST/host-tauri/src-tauri"
[ -d "$SIDE_CAR" ] || { echo "宿主目录结构不对，找不到 $SIDE_CAR" >&2; exit 2; }

command -v python >/dev/null 2>&1 || { echo "找不到 python" >&2; exit 2; }

EMBED="$SIDE_CAR/embed/plugin"
mkdir -p "$EMBED/src"

echo "== 生成内嵌位：$EMBED =="
python - "$PLUGIN" "$EMBED" <<'PY'
import io, json, os, re, sys

plugin, embed = sys.argv[1], sys.argv[2]

cargo = io.open(os.path.join(plugin, "Cargo.toml"), encoding="utf-8").read()
pkg = re.search(r"^\[package\](.*?)(?=^\[|\Z)", cargo, re.M | re.S)
if not pkg:
    sys.exit("插件的 Cargo.toml 没有 [package]")
crate = re.search(r'^name\s*=\s*"([^"]+)"', pkg.group(1), re.M)
if not crate:
    sys.exit("插件的 Cargo.toml 没有 name")
crate = crate.group(1)

lib = re.search(r"^\[lib\](.*?)(?=^\[|\Z)", cargo, re.M | re.S)
ct = re.search(r"crate-type\s*=\s*\[(.*?)\]", lib.group(1), re.S) if lib else None
if not ct or "rlib" not in ct.group(1):
    sys.exit(f"插件 crate-type 缺 rlib（现在是 {ct.group(1).strip() if ct else '没写 [lib]'}）—— 内嵌要用 rlib")

with io.open(os.path.join(plugin, "manifest.json"), encoding="utf-8") as f:
    m = json.load(f)

# 相对路径：宿主与插件都在 repos/ 下，用相对路径就不写死盘符，
# 换一台机器只要是同样的仓库布局就能编。
rel = os.path.relpath(plugin, embed).replace("\\", "/")
pid = m.get("id", "unnamed")

# 面板文件：manifest 声明了哪些 entry 就带哪些；再把 webui/ 下的实际文件补上，
# 与 pack-plugin.sh 打 zip 时的条目集合保持同一份（否则「同一个插件工程」两处会分叉）。
rels = set()
for p in m.get("panels", []):
    rels.add(p["entry"])
webui = os.path.join(plugin, "webui")
if os.path.isdir(webui):
    for root, _d, files in os.walk(webui):
        for n in files:
            rels.add(os.path.relpath(os.path.join(root, n), plugin).replace("\\", "/"))
rels = sorted(rels)

with io.open(os.path.join(embed, "Cargo.toml"), "w", encoding="utf-8", newline="\n") as f:
    f.write(f'''# 由 LandcClientFrame/tooling/gen-embed.sh 生成 —— 不要手改，重跑生成器即可。
# 内嵌的是：{pid}（crate {crate}）
[package]
name = "embed-plugin"
version = "0.0.0"
edition = "2021"
publish = false

[dependencies]
plugin = {{ package = "{crate}", path = "{rel}" }}
''')

manifest_abs = os.path.join(plugin, "manifest.json").replace("\\", "/")
lines = [
    '//! 内嵌插件位的生成物 —— 由 `LandcClientFrame/tooling/gen-embed.sh` 写，不要手改。',
    '//!',
    f'//! 内嵌的是 `{pid}`。宿主对「你是谁」一无所知：它只认这个 crate 里的',
    '//! 三个 ABI 符号和两份常量，这正是 ABI v3 那句「插件不知道自己在哪种宿主里」的对称面。',
    '',
    '// 契约里的规范类型是 `unsafe extern "C" fn`，但插件作者可以写安全版（hello-plugin',
    '// 与 note-plugin 都是），两者都能 coerce。这里不猜作者写的是哪种。',
    '#![allow(unused_unsafe)]',
    '',
    'pub use plugin::{plugin_dispose, plugin_init_v3, plugin_invoke};',
    '',
    '/// 插件 manifest 的**原文**（宿主按它建安装记录、读 exports 与 permissions）。',
    'pub const MANIFEST_JSON: &str = include_str!("%s");' % manifest_abs,
    '',
    '/// 面板等随包资源：与 zip 里装的**同一份文件**。',
    'pub const FILES: &[(&str, &str)] = &[',
]
for r in rels:
    abs_p = os.path.join(plugin, r).replace("\\", "/")
    lines.append('    ("%s", include_str!("%s")),' % (r, abs_p))
lines.append('];')
lines.append('')

open(os.path.join(embed, "src", "lib.rs"), "w", encoding="utf-8", newline="\n").write("\n".join(lines))
print(f"  内嵌 {pid}  crate={crate}  资源={rels}")
PY
RC=$?
[ "$RC" -eq 0 ] || { echo "生成失败" >&2; exit 2; }

echo
echo "下一步（在宿主仓）："
echo "  cd $SIDE_CAR && cargo build --features embed-external"
echo "  $SIDE_CAR/target/debug/landc-xian-host.exe --e2e-embedded-exports --data-dir <空目录>"
echo
echo "注意：embed/plugin 现在是生成态，工作区会脏两条。不要提交它 ——"
echo "      仓库里该留的是占位版（$EMBED 被覆写前的样子）。"
echo "      改完插件重跑本脚本；想还原占位：git -C $HOST checkout -- host-tauri/src-tauri/embed/plugin"