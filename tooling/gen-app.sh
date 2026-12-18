#!/usr/bin/env bash
# 把「一个插件」编译成**它自己的桌面应用**（D152）—— 不是宿主内嵌插件。
#
# 用法：
#   bash tooling/gen-app.sh <插件目录> [宿主目录] [--dep <id>=<插件目录>]...
#
#   宿主目录默认 ../LandcXiAnHost（可用环境变量 LANDCXIANHOST 覆盖）。
#
# 做两件事：
#   1) 调 gen-embed.sh 生成内嵌位（主插件 + manifest.dependencies 一并链进去）
#   2) 按 manifest 生成应用身份（<宿主>/host-app/）：
#        tauri.conf.json  productName / identifier / version / frontendDist / icon / 主窗口
#        dist/           插件 entry 所在目录的副本 + 注入 __landc_boot.js
#                        （window.host 桥 + 托管 UI = 插件形态没有、应用形态才有的那段）
#
# 产物编译（下一步，不在本脚本里）：
#   cd <宿主>/host-app && cargo build --release --offline --features custom-protocol
#   产物 target/release/landc-app(.exe) 再按 manifest.id 改名为 <id>.exe（如 landc-note.exe）
#
# 身份全部来自 manifest：改名/换图标/改窗口尺寸只改 manifest 再跑这两个脚本，不动代码。

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRAME="$(cd "$HERE/.." && pwd)"

PLUGIN=""
HOST="${LANDCXIANHOST:-$FRAME/../LandcXiAnHost}"
DEP_ARGS=()

while [ $# -gt 0 ]; do
  case "$1" in
    --dep) [ $# -ge 2 ] || { echo "--dep 需要 id=目录" >&2; exit 2; }; DEP_ARGS+=("$2"); shift 2 ;;
    -h|--help) sed -n '2,26p' "$0"; exit 0 ;;
    -*) echo "未知参数：$1" >&2; exit 2 ;;
    *)
      if [ -z "$PLUGIN" ]; then PLUGIN="$1"; shift
      else HOST="$1"; shift
      fi ;;
  esac
done

[ -n "$PLUGIN" ] || { echo "用法：bash tooling/gen-app.sh <插件目录> [宿主目录] [--dep id=目录]" >&2; exit 2; }
[ -d "$PLUGIN" ] || { echo "插件目录不存在：$PLUGIN" >&2; exit 2; }
[ -d "$HOST" ] || { echo "宿主目录不存在：$HOST" >&2; exit 2; }
PLUGIN="$(cd "$PLUGIN" && pwd)"
HOST="$(cd "$HOST" && pwd)"
APP_DIR="$HOST/host-app"
[ -d "$APP_DIR/src" ] || { echo "宿主里找不到应用壳：$APP_DIR（先确认 host-app 存在）" >&2; exit 2; }

# 1) 内嵌位（主插件 + 依赖插件）
bash "$HERE/gen-embed.sh" "$PLUGIN" "$HOST" "${DEP_ARGS[@]}" || exit 2

# 2) 应用身份（tauri.conf.json + dist/）
echo "== 生成应用身份：$APP_DIR =="
python - "$PLUGIN" "$HOST" "$APP_DIR" <<'PY'
import io, json, os, re, shutil, sys

plugin, host, app_dir = sys.argv[1], sys.argv[2], sys.argv[3]
with io.open(os.path.join(plugin, "manifest.json"), encoding="utf-8") as f:
    m = json.load(f)

pid = m.get("id", "")
name = m.get("name", "")
version = m.get("version", "0.0.0")
entry = m.get("entry", "")
if not pid or not name or not entry:
    sys.exit("manifest 缺 id / name / entry")

# dist：entry 所在目录的整体副本（保留子资源相对路径；窗口加载的就是这份）
entry_dir = os.path.dirname(os.path.join(plugin, entry))
if not os.path.isdir(entry_dir):
    sys.exit(f"entry 所在目录不存在：{entry_dir}")
dist = os.path.join(app_dir, "dist")

def clear_files(d):
    # 不用 shutil.rmtree / os.rmdir：这台机器的 python 被 safe-delete 接管，SMB 盘没有回收站
    # → 删目录会直接失败。只删文件（unlink 不走 trash 路径），目录留着覆盖写。
    for root, _dirs, files in os.walk(d):
        for name in files:
            os.unlink(os.path.join(root, name))

if os.path.isdir(dist):
    clear_files(dist)
os.makedirs(dist, exist_ok=True)
shutil.copytree(entry_dir, dist, dirs_exist_ok=True)
entry_name = os.path.basename(entry)

# 注入 bootstrap（__landc_boot.js）：window.host 桥（与宿主运行时同一份模板）
# + 托管 UI 脚本（host-app/src/hosted_ui.js）。插件被装进宿主时没有这两段 ——
# 所以「应用形态才显示」的托管 UI 与桥，不需要插件作者写任何形态判断代码。
bridge_tpl = os.path.join(host, "rust", "host-runtime", "src", "plugin_bridge.js")
hosted_ui = os.path.join(app_dir, "src", "hosted_ui.js")
for f in (bridge_tpl, hosted_ui):
    if not os.path.isfile(f):
        sys.exit(f"缺注入脚本来源：{f}")
with io.open(bridge_tpl, encoding="utf-8") as f:
    bridge_js = f.read()
bridge_js = bridge_js.replace("__PLUGIN_ID_JSON__", json.dumps(pid)).replace("__PLUGIN_ID__", pid)
with io.open(hosted_ui, encoding="utf-8") as f:
    hosted_js = f.read()
with io.open(os.path.join(dist, "__landc_boot.js"), "w", encoding="utf-8", newline="\n") as f:
    f.write(bridge_js.rstrip() + "\n" + hosted_js)

entry_path = os.path.join(dist, entry_name)
if not os.path.isfile(entry_path):
    sys.exit(f"entry 文件不在 dist 根部：{entry_path}")
html = io.open(entry_path, encoding="utf-8").read()
tag = '<script src="__landc_boot.js"></script>'
if tag not in html:
    hm = re.search(r"<head[^>]*>", html, re.I)
    if hm:
        html = html[:hm.end()] + "\n" + tag + html[hm.end():]
    else:
        html = tag + "\n" + html
    io.open(entry_path, "w", encoding="utf-8", newline="\n").write(html)
print(f"  dist ← {entry_dir}（{sum(len(fs) for _, _, fs in os.walk(dist))} 个文件）；已注入 __landc_boot.js + {entry_name}")

# 图标：manifest.icon（文件路径，相对插件目录）优先；否则用宿主图标兜底
icon_field = m.get("icon")
icon_conf = "../host-tauri/src-tauri/icons/icon.ico"
if isinstance(icon_field, str) and icon_field.strip():
    src = os.path.join(plugin, icon_field)
    if os.path.isfile(src) and src.lower().endswith(".ico"):
        icons = os.path.join(app_dir, "icons")
        os.makedirs(icons, exist_ok=True)
        shutil.copyfile(src, os.path.join(icons, "app.ico"))
        icon_conf = "icons/app.ico"
        print(f"  icon ← {src}")
    else:
        print(f"  警告：manifest.icon={icon_field!r} 不是可用的 .ico（或文件不存在），用宿主图标兜底")

conf = {
    "$schema": "https://schema.tauri.app/config/2",
    "productName": name,
    "version": version,
    "identifier": pid,
    "build": {
        "frontendDist": "dist",
        "beforeDevCommand": "",
        "beforeBuildCommand": ""
    },
    "app": {
        # 主窗口：标题/尺寸/入口都来自 manifest（窗口由 Tauri 按配置建，与宿主主窗口同路）
        "windows": [{
            "label": "main",
            "title": name,
            "url": entry_name,
            "width": (m.get("window") or {}).get("width", 1024),
            "height": (m.get("window") or {}).get("height", 720),
            "resizable": True,
            "center": True
        }],
        "security": {
            "csp": None,
            "assetProtocol": {"enable": False, "scope": []}
        }
    },
    "bundle": {
        "active": True,
        "targets": "all",
        "icon": [icon_conf]
    }
}
with io.open(os.path.join(app_dir, "tauri.conf.json"), "w", encoding="utf-8", newline="\n") as f:
    json.dump(conf, f, ensure_ascii=False, indent=2)
    f.write("\n")
print(f"  tauri.conf.json：productName={name}  identifier={pid}  version={version}  window={entry_name}")

# 产物文件名（给调用方：<id 的 . 换 -> .exe）
out_base = pid.replace(".", "-")
print(f"  OUT_BASE={out_base}")
PY
RC=$?
[ "$RC" -eq 0 ] || { echo "生成应用身份失败" >&2; exit 2; }

echo
echo "下一步（编译应用）："
echo "  cd $APP_DIR && cargo build --release --offline --features custom-protocol"
echo "  产物：$APP_DIR/target/release/landc-app(.exe)"
