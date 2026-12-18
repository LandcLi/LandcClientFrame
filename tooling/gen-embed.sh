#!/usr/bin/env bash
# 把「你要编成应用的那个插件」生成到宿主的生成位上 —— 应用壳与内嵌产物共用这一步。
#
# 用法：
#   bash tooling/gen-embed.sh <插件目录> [宿主目录] [--dep <id>=<插件目录>]...
#
#   宿主目录默认 ../LandcXiAnHost（可用环境变量 LANDCXIANHOST 覆盖）。
#
# ## 它改宿主的什么（一个生成目录）
#
#   <宿主>/host-tauri/src-tauri/embed/plugin/Cargo.toml   ← 依赖哪些插件（主插件 + 依赖插件）
#   <宿主>/host-tauri/src-tauri/embed/plugin/src/lib.rs   ← ABI 入口 + manifest + 面板 + all()
#
# 宿主那边**没有任何插件名字**：它只知道这个固定路径和几个名字。于是
# 「编译成插件 / 编译成应用」对任意插件成立，而不是给某一个应用开的后门。
#
# ## 依赖插件一并编译（D152 / 用户第 6 点）
#
# manifest.dependencies 里列出的插件会一起被链进生成物（`all()` 返回多项），
# 这样产物自带依赖插件的功能，目标机器不用另装。依赖源码目录的解析：
#   1) 显式 `--dep id=目录`
#   2) 自动在仓库根（repos/）下扫 `*/rust/*/manifest.json` 与 `*/examples/*/manifest.json` 找 id
# 递归解析传递依赖；找不到就报错，不静默跳过。
#
# ## 为什么这两个文件是"生成物"
#
# 它们里面必须有 `path = "...你的插件"` —— 那是**机器上的位置**，不该进版本库。
# 仓库里留的是占位版（一句 compile_error! 告诉你先跑本脚本），本脚本覆写它。
# 生成完工作区会脏；那是正常的，改完插件重跑一次即可。
#
# ## 一个必须留在生成物里的约定
#
# 插件 crate 必须同时声明 `rlib`，否则宿主 `use` 不到它的 ABI 函数
# （`cdylib` 只能被 dlopen）。这里先检查再生成，报「缺 rlib」比让链接器说话好读。

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRAME="$(cd "$HERE/.." && pwd)"

PLUGIN=""
HOST="${LANDCXIANHOST:-$FRAME/../LandcXiAnHost}"
DEP_ARGS=()

while [ $# -gt 0 ]; do
  case "$1" in
    --dep)
      [ $# -ge 2 ] || { echo "--dep 需要 id=目录" >&2; exit 2; }
      DEP_ARGS+=("$2"); shift 2 ;;
    -h|--help) sed -n '2,34p' "$0"; exit 0 ;;
    -*) echo "未知参数：$1" >&2; exit 2 ;;
    *)
      if [ -z "$PLUGIN" ]; then PLUGIN="$1"; shift
      else HOST="$1"; shift
      fi ;;
  esac
done

[ -n "$PLUGIN" ] || { echo "用法：bash tooling/gen-embed.sh <插件目录> [宿主目录] [--dep id=目录]" >&2; exit 2; }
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
python - "$PLUGIN" "$EMBED" "$HOST" "${DEP_ARGS[@]}" <<'PY'
import glob, io, json, os, re, sys

args = sys.argv[1:]
plugin, embed, host = args[0], args[1], args[2]
explicit = {}
for a in args[3:]:
    if "=" not in a:
        sys.exit(f"--dep 要是 id=目录：{a}")
    k, v = a.split("=", 1)
    explicit[k] = os.path.abspath(v)

def crate_of(pdir):
    cargo = io.open(os.path.join(pdir, "Cargo.toml"), encoding="utf-8").read()
    pkg = re.search(r"^\[package\](.*?)(?=^\[|\Z)", cargo, re.M | re.S)
    if not pkg:
        sys.exit(f"插件的 Cargo.toml 没有 [package]：{pdir}")
    crate = re.search(r'^name\s*=\s*"([^"]+)"', pkg.group(1), re.M)
    if not crate:
        sys.exit(f"插件的 Cargo.toml 没有 name：{pdir}")
    lib = re.search(r"^\[lib\](.*?)(?=^\[|\Z)", cargo, re.M | re.S)
    ct = re.search(r"crate-type\s*=\s*\[(.*?)\]", lib.group(1), re.S) if lib else None
    if not ct or "rlib" not in ct.group(1):
        sys.exit(f"插件 crate-type 缺 rlib（现在是 {ct.group(1).strip() if ct else '没写 [lib]'}）：{pdir} —— 内嵌要用 rlib")
    return crate.group(1)

def manifest_of(pdir):
    with io.open(os.path.join(pdir, "manifest.json"), encoding="utf-8") as f:
        return json.load(f)

# 仓库根：从插件目录向上找（LandcNote/rust/note-plugin → repos）
repos_root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(plugin))))

def find_dep(dep_id):
    if dep_id in explicit:
        return explicit[dep_id]
    cands = []
    for pat in ("*/rust/*/manifest.json", "*/examples/*/manifest.json", "rust/*/manifest.json"):
        cands += glob.glob(os.path.join(repos_root, pat))
    for c in cands:
        try:
            with io.open(c, encoding="utf-8") as f:
                if json.load(f).get("id") == dep_id:
                    return os.path.dirname(c)
        except Exception:
            continue
    sys.exit(f"依赖插件 {dep_id} 找不到源码目录 —— 加 `--dep {dep_id}=<插件目录>` 再试")

# 主插件 + 递归依赖（去重、保持稳定顺序）
order, seen = [], set()
def add(pdir, is_main=False):
    pid = manifest_of(pdir).get("id", "unnamed")
    if pid in seen:
        return
    seen.add(pid)
    m = manifest_of(pdir)
    for dep_id in (m.get("dependencies") or {}).keys():
        add(find_dep(dep_id))
    order.append((pid, os.path.abspath(pdir), is_main and pid == manifest_of(plugin).get("id", "unnamed")))

add(plugin, True)

def files_of(pdir, m):
    rels = set()
    for p in m.get("panels", []):
        rels.add(p["entry"])
    for v in m.get("sidebarViews", []) or []:
        if isinstance(v, dict) and v.get("entry"):
            rels.add(v["entry"])
    webui = os.path.join(pdir, "webui")
    if os.path.isdir(webui):
        for root, _d, files in os.walk(webui):
            for n in files:
                rels.add(os.path.relpath(os.path.join(root, n), pdir).replace("\\", "/"))
    return sorted(rels)

# 每个插件：crate 名、相对路径、资源表
items = []
for i, (pid, pdir, _m) in enumerate(order):
    m = manifest_of(pdir)
    items.append({
        "idx": i,
        "id": pid,
        "dir": pdir,
        "crate": crate_of(pdir),
        "rel": os.path.relpath(pdir, embed).replace("\\", "/"),
        "manifest_abs": os.path.join(pdir, "manifest.json").replace("\\", "/"),
        "files": files_of(pdir, m),
    })

host_core_rel = os.path.relpath(os.path.join(host, "rust", "host-core"), embed).replace("\\", "/")
main = items[0]

# ---------------- Cargo.toml ----------------
deps = [f'host-core = {{ path = "{host_core_rel}" }}']
for it in items:
    alias = "plugin" if it["idx"] == 0 else f"dep{it['idx']}"
    it["alias"] = alias
    deps.append(f'{alias} = {{ package = "{it["crate"]}", path = "{it["rel"]}" }}')

with io.open(os.path.join(embed, "Cargo.toml"), "w", encoding="utf-8", newline="\n") as f:
    f.write('# 由 LandcClientFrame/tooling/gen-embed.sh 生成 —— 不要手改，重跑生成器即可。\n')
    f.write('# 内嵌的是：' + "、".join(f'{it["id"]}（crate {it["crate"]}）' for it in items) + '\n')
    f.write('''[package]
name = "embed-plugin"
version = "0.0.0"
edition = "2021"
publish = false

[dependencies]
''')
    f.write("\n".join(deps) + "\n")

# ---------------- src/lib.rs ----------------
lines = [
    '//! 内嵌插件位的生成物 —— 由 `LandcClientFrame/tooling/gen-embed.sh` 写，不要手改。',
    '//!',
    '//! 内嵌的是：' + "、".join(f'`{it["id"]}`' for it in items) + '。',
    '//! 宿主对「你是谁」一无所知：它只认 `all()` 里的 manifest / 资源 / ABI 三项。',
    '',
    '#![allow(unused_unsafe)]',
    '',
    'pub use plugin::{plugin_dispose, plugin_init_v3, plugin_invoke};',
    '',
    '/// 主插件 manifest 的**原文**（宿主按它建安装记录、读 exports 与 permissions）。',
    'pub const MANIFEST_JSON: &str = include_str!("%s");' % main["manifest_abs"],
    '',
    '/// 主插件随包资源：与 zip 里装的**同一份文件**。',
    'pub const FILES: &[(&str, &str)] = &[',
]
for r in main["files"]:
    abs_p = os.path.join(main["dir"], r).replace("\\", "/")
    lines.append('    ("%s", include_str!("%s")),' % (r, abs_p))
lines.append('];')
lines.append('')
lines.append('/// 全部内嵌插件（主插件在前，其次是传递依赖）—— D152：依赖插件一并编译进来。')
lines.append('pub fn all() -> Vec<host_core::EmbeddedPlugin> {')
lines.append('    vec![')
for it in items:
    lines.append('        host_core::EmbeddedPlugin {')
    lines.append('            manifest_json: include_str!("%s"),' % it["manifest_abs"])
    lines.append('            files: &[')
    for r in it["files"]:
        abs_p = os.path.join(it["dir"], r).replace("\\", "/")
        lines.append('                ("%s", include_str!("%s")),' % (r, abs_p))
    lines.append('            ],')
    lines.append('            abi: host_core::StaticAbi::v3(')
    lines.append('                %s::plugin_init_v3,' % it["alias"])
    lines.append('                %s::plugin_invoke,' % it["alias"])
    lines.append('                %s::plugin_dispose,' % it["alias"])
    lines.append('            ),')
    lines.append('        },')
lines.append('    ]')
lines.append('}')
lines.append('')

open(os.path.join(embed, "src", "lib.rs"), "w", encoding="utf-8", newline="\n").write("\n".join(lines))
print("  内嵌：" + "、".join(f'{it["id"]}({it["crate"]})' for it in items))
PY
RC=$?
[ "$RC" -eq 0 ] || { echo "生成失败" >&2; exit 2; }

echo
echo "下一步：bash tooling/gen-app.sh <插件目录> [宿主目录]  ← 生成应用身份并编译应用"
echo
echo "注意：embed/plugin 现在是生成态，工作区会脏。不要提交它 ——"
echo "      仓库里该留的是占位版（$EMBED 被覆写前的样子）。"
echo "      改完插件重跑本脚本；想还原占位：git -C $HOST checkout -- host-tauri/src-tauri/embed/plugin"
