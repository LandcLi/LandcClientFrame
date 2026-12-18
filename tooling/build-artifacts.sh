#!/usr/bin/env bash
# 一条命令出两种产物 —— 插件包 + 这个插件自己的应用（D068 / D152）。
#
#   bash tooling/build-artifacts.sh <插件目录> [--out <目录>] [--release] [--no-host] [--host <宿主目录>]
#
# 产物（**没有第三种形态**；旧的「宿主内嵌插件」「独立程序+模块导出」都已废弃）：
#   ① <id>-<version>.zip          插件包：cdylib + manifest + 面板（装进宿主 dlopen）
#   ② <id>.exe（如 landc-note.exe）  这个插件自己的应用：宿主壳 + 内嵌插件，
#      + WebView2Loader.dll      身份/窗口/入口来自 manifest，无宿主外壳；Windows 必须与 exe 同目录
#
# ## 它不只是"把文件拷出来"
#
# 每一种产物编完都**真跑一次**，跑不过就当这一步失败：
#   ② `--self-test --data-dir <空目录>`：加载内嵌主插件（+ 依赖），按 manifest.exports
#      逐条调用，断言全部路由到、入口已铺；不建窗口。
#
# 少一步「真跑」，这个脚本就只是 `cp` —— 而 `cp` 从不会失败，也就从不会告诉你
# WebView2Loader.dll 没带上（那会让拿到目录的人一执行就 127 退出）。
#
# ## 退出码
#
#   0  两种产物都出来了，且各自的自检都过
#   3  只出了 ① 中的一部分（没有出 ②：--no-host 或找不到应用壳）
#   1  某一步真失败了
#   2  参数/环境问题

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRAME="$(cd "$HERE/.." && pwd)"

PLUGIN=""
OUT=""
PROFILE="debug"
WANT_HOST=1
HOST="${LANDCXIANHOST:-$FRAME/../LandcXiAnHost}"

while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="${2:?--out 需要路径}"; shift 2 ;;
    --release) PROFILE="release"; shift ;;
    --host) HOST="${2:?--host 需要路径}"; shift 2 ;;
    --no-host) WANT_HOST=0; shift ;;
    -h|--help) sed -n '2,40p' "$0"; exit 0 ;;
    -*) echo "未知参数：$1" >&2; exit 2 ;;
    *) PLUGIN="$1"; shift ;;
  esac
done

[ -n "$PLUGIN" ] || { echo "用法：bash tooling/build-artifacts.sh <插件目录> [--out 目录] [--release] [--no-host]" >&2; exit 2; }
[ -d "$PLUGIN" ] || { echo "插件目录不存在：$PLUGIN" >&2; exit 2; }
PLUGIN="$(cd "$PLUGIN" && pwd)"

if ! command -v cargo >/dev/null 2>&1; then
  ENV_SH="$FRAME/../.workbuddy/skills/local-toolchain/scripts/toolchain-env.sh"
  [ -f "$ENV_SH" ] && . "$ENV_SH"
fi
command -v cargo >/dev/null 2>&1 || { echo "找不到 cargo" >&2; exit 2; }
command -v python >/dev/null 2>&1 || { echo "找不到 python" >&2; exit 2; }

PLUGIN_ID="$(python -c 'import json,sys;print(json.load(open(sys.argv[1],encoding="utf-8"))["id"])' "$PLUGIN/manifest.json")"
PLUGIN_VER="$(python -c 'import json,sys;print(json.load(open(sys.argv[1],encoding="utf-8"))["version"])' "$PLUGIN/manifest.json")"
OUT="${OUT:-$FRAME/dist/artifacts/$PLUGIN_ID}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) SOEXT=".exe" ;;
  *) SOEXT="" ;;
esac
PROFILE_ARGS=()
[ "$PROFILE" = "release" ] && PROFILE_ARGS+=(--release)

echo "############ $PLUGIN_ID $PLUGIN_VER（$PROFILE） ############"
echo "输出：$OUT"
echo

say() { printf '\n== %s ==\n' "$*"; }

# ---------------------------------------------------------------- ① 插件包
say "① 插件包（cdylib + manifest + 面板）"
ZIP="$OUT/$PLUGIN_ID-$PLUGIN_VER.zip"
bash "$FRAME/tooling/pack-plugin.sh" "$PLUGIN" --out "$ZIP" "${PROFILE_ARGS[@]}" | sed 's/^/  /' || {
  echo "① 打包失败" >&2; exit 1; }
ZIP_BYTES=$(wc -c < "$ZIP" | tr -d ' ')
[ "$ZIP_BYTES" -gt 0 ] || { echo "① 产物是 0 字节" >&2; exit 1; }
echo "  → $ZIP  ($ZIP_BYTES B)"

# ---------------------------------------------------------------- ② 桌面程序
say "② 独立应用（这个插件自己的应用：身份/窗口/入口来自 manifest，无宿主外壳）"
FORMS=1
# 先置空：后面清单要引用它们，而 `set -u` 下未定义变量会直接炸脚本
# （清单是最后才写的，那时「没出 ②」是正常状态，不是错误）。
HOST_OUT=""
LOADER_NOTE=""
if [ "$WANT_HOST" = "0" ]; then
  echo "  跳过：--no-host。这一轮只有 ①，**没有出 ② 插件应用**。"
else
  if [ ! -d "$HOST/host-app/src" ]; then
    echo "  跳过：找不到应用壳 $HOST/host-app（用 --host 指定，或用 --no-host 明确不要）。"
    echo "  这一轮只有 ①，**没有出 ② 插件应用**。"
  else
    # D152：② 是「把这个插件编成它自己的应用」——不是宿主内嵌插件。
    # gen-app 生成内嵌位（主插件 + manifest.dependencies）+ 应用身份
    # （tauri.conf.json：productName / identifier / version / frontendDist / icon）。
    GEN_LOG="$OUT/.gen-app.log"
    bash "$FRAME/tooling/gen-app.sh" "$PLUGIN" "$HOST" > "$GEN_LOG" 2>&1 || {
      echo "② 生成应用身份失败：" >&2; tail -12 "$GEN_LOG" >&2; exit 1; }
    APP_OUT_BASE="$(sed -n 's/.*OUT_BASE=//p' "$GEN_LOG" | tail -1 | tr -d '\r')"
    [ -n "$APP_OUT_BASE" ] || APP_OUT_BASE="$PLUGIN_ID"
    rm -f "$GEN_LOG"
    APP_BIN="$APP_OUT_BASE$SOEXT"
    APP_ROOT="$HOST/host-app"
    TARGET_DIR="$HOST/host-tauri/src-tauri/target"

    # custom-protocol：把生成的 dist（插件 entry 所在目录）编进 exe，
    # 否则窗口会去连开发服务器 —— 表现为窗口打开但一片空白，退出码还是 0。
    ( cd "$APP_ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --offline "${PROFILE_ARGS[@]}" --features custom-protocol ) || {
      echo "② 编译应用失败" >&2; exit 1; }
    BUILT="$TARGET_DIR/$PROFILE/landc-app$SOEXT"
    [ -f "$BUILT" ] || { echo "② 编完却找不到应用产物：$BUILT" >&2; exit 1; }
    HOST_OUT="$OUT/$APP_BIN"
    cp "$BUILT" "$HOST_OUT" || { echo "② 拷应用产物失败" >&2; exit 1; }

    # Tauri 的 Windows 构建动态链接 WebView2Loader.dll，必须与 exe 同目录。
    LOADER="$TARGET_DIR/$PROFILE/WebView2Loader.dll"
    LOADER_NOTE=""
    if [ -f "$LOADER" ]; then
      cp "$LOADER" "$OUT/" || { echo "② 拷 WebView2Loader.dll 失败" >&2; exit 1; }
      LOADER_NOTE="WebView2Loader.dll"
    fi

    # 真跑一次（不建窗口）：--self-test 加载应用内嵌的主插件，按 manifest.exports
    # 逐条调用，检查每条都路由到（NO_METHOD 算失败；参数不符的业务错不算）+ 入口已铺。
    APP_DATA="$(mktemp -d -t landc-app-check-XXXXXX)"
    TEST_LOG="$APP_DATA/self-test.json"
    ( cd "$OUT" && "./$APP_BIN" --self-test --data-dir "$APP_DATA/data" > "$TEST_LOG" 2>&1 )
    APP_RC=$?
    if [ "$APP_RC" -ne 0 ]; then
      echo "② 自检不通过（退出码 $APP_RC）：" >&2; tail -12 "$TEST_LOG" >&2; exit 1
    fi
    python - "$TEST_LOG" <<'PYCHECK' || { echo "② 自检不成立（见上）" >&2; exit 1; }
import json, sys
lines = [l for l in open(sys.argv[1], encoding="utf-8").read().splitlines()
         if l.strip().startswith("{")]
if not lines:
    sys.exit("  自检没有 JSON 输出")
r = json.loads(lines[-1])
if not r.get("ok"):
    sys.exit(f"  自检不成立：{r}")
if not r.get("entry"):
    sys.exit(f"  入口文件没铺到 plugins/<id>/<entry>：{r}")
if r.get("routed", 0) != r.get("exports", -1):
    sys.exit(f"  有导出没路由到：{r}")
print(f"  ✅ 自检：{r.get('plugin')} {r.get('version')} —— {r.get('exports')} 条导出全路由"
      f"（{r.get('okCalls')} 条直接成功），入口已铺，数据落 {r.get('dataDir')}")
PYCHECK
    rm -rf "$APP_DATA" 2>/dev/null || true
    FORMS=2
    echo "  → $HOST_OUT  ($(wc -c < "$HOST_OUT" | tr -d ' ') B)${LOADER_NOTE:+（+ $LOADER_NOTE）}"
  fi
fi

# ---------------------------------------------------------------- 清单
say "清单"
cat > "$OUT/ARTIFACTS.md" <<EOF
# 产物清单 —— $PLUGIN_ID $PLUGIN_VER（$PROFILE，$(date -u +%Y-%m-%dT%H:%M:%SZ)）

这一轮的形态数：**$FORMS / 2**

| 文件 | 是什么 | 怎么验（脚本已跑过） |
|---|---|---|
| \`$PLUGIN_ID-$PLUGIN_VER.zip\` | ① 插件包：宿主 \`dlopen\` 的二进制 + manifest + 面板 | 装进宿主；包内条目与 manifest 逐项对账 |
| \`$(basename "$HOST_OUT" 2>/dev/null || echo '（本轮未出）')\`${LOADER_NOTE:+ + \`$LOADER_NOTE\`} | ② 独立应用：**这个插件自己的应用**（身份/窗口/入口来自 manifest，无宿主外壳）。\`WebView2Loader.dll\` 是 Tauri 的运行时依赖，必须与 exe 同目录 | \`--self-test --data-dir <空目录>\`：加载内嵌主插件，按 manifest.exports 逐条调用 -- 断言全部路由到（NO_METHOD 算失败）+ 入口已铺 |

两种产物都来自**同一个插件工程**，插件代码只有一份：
① \`cdylib\` 插件包；② 这个插件自己的应用（\`landc-app\` 应用壳 + 内嵌主插件与依赖插件）。

生成器：\`LandcClientFrame/tooling/{pack-plugin,gen-embed,gen-app}.sh\`
EOF
echo "  → $OUT/ARTIFACTS.md"

echo
if [ "$FORMS" -eq 2 ]; then
  echo "✅ 两形态齐了（插件包 + 插件应用）：$OUT"
  exit 0
else
  echo "⚠️  只有 $FORMS/2 形态（缺 ② 插件应用）。" >&2
  exit 3
fi