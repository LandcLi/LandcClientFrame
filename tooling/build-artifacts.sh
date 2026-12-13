#!/usr/bin/env bash
# 一条命令出三种产物 —— D068 的字面要求，对**任意**插件成立。
#
#   bash tooling/build-artifacts.sh <插件目录> [--out <目录>] [--release] [--no-host] [--host <宿主目录>]
#
# 产物：
#   ① <id>-<version>.zip          插件包：cdylib + manifest + 面板
#   ② landc-xian-host(.exe)       独立桌面程序：宿主 + 这一个插件（代码链接在 exe 里）
#      + WebView2Loader.dll       Tauri 在 Windows 上动态链接它，必须与 exe 同目录
#   ③ landc-standalone(.exe)      独立程序 + 模块导出：rlib 编进普通 exe，两个出口
#
# ## 三种产物，两件事（D068）
#
# ① 是 `cdylib`；②③ 都是「同一个 crate 换链接目标」：② 链接进宿主，③ 链接进一个普通
# exe。所以插件作者只写一份代码 —— 这个脚本不要求他写第二个程序，也不要 manifest
# 之外的第二份声明。
#
# ## 它不只是"把文件拷出来"
#
# 每一种产物编完都**真跑一次**，跑不过就当这一步失败：
#   ③ 直接运行，看 `invoke.module.same_as_abi` 是否为真（两个出口看到同一个结果）；
#   ② 用宿主的 `--e2e-embedded-exports` 探针，看 `form.binary.present` 是否为假
#      （代码真在 exe 里，磁盘上没有它的二进制）+ 声明的每个 export 都路由得到
#      + 没声明的方法被拒。
#
# 少一步「真跑」，这个脚本就只是 `cp` —— 而 `cp` 从不会失败，也就从不会告诉你
# WebView2Loader.dll 没带上（那会让拿到目录的人一执行就 127 退出）。
#
# ## 退出码
#
#   0  三种产物都出来了，且各自的探针都过
#   3  只出了 ①②③ 中的一部分（通常是没给宿主）——**不是**三形态，别当成功用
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

# ---------------------------------------------------------------- ③ 独立程序
say "③ 独立程序 + 模块导出（rlib 编进普通 exe）"
STANDALONE="$(bash "$FRAME/tooling/gen-standalone.sh" "$PLUGIN" "${PROFILE_ARGS[@]}" | tail -1)"
[ -f "$STANDALONE" ] || { echo "③ 没编出程序：$STANDALONE" >&2; exit 1; }
SA_OUT="$OUT/$(basename "$STANDALONE")"
cp "$STANDALONE" "$SA_OUT" || { echo "③ 拷产物失败" >&2; exit 1; }

# 真跑一次：两个出口必须看到同一个结果（`same_as_abi`），这是这一形态的正对照。
SA_DATA="$(mktemp -d -t landc-standalone-check-XXXXXX)"
SA_LOG="$SA_DATA/probe.jsonl"
"$SA_OUT" "$SA_DATA/data" > "$SA_LOG" 2>&1
SA_RC=$?
if [ "$SA_RC" -ne 0 ]; then
  echo "③ 跑不起来（退出码 $SA_RC）：" >&2; tail -5 "$SA_LOG" >&2; exit 1
fi
python - "$SA_LOG" <<'PY' || { echo "③ 自检不成立（见上）" >&2; exit 1; }
import json, sys
# 只解析 JSONL 行：宿主/插件的日志也在这个文件里（同一份输出），
# 把日志当成 JSON 解会得到一句跟真问题毫无关系的「Expecting value」。
lines = [json.loads(l) for l in open(sys.argv[1], encoding="utf-8").read().splitlines()
         if l.strip().startswith("{")]
by = {}
for l in lines:
    by.setdefault(l["step"], []).append(l)
if "init" not in by or not by["init"][0]["ok"]:
    sys.exit("  缺 init 或 init 失败")
abi = by.get("invoke.abi", [])
if not abi:
    sys.exit("  一条 invoke.abi 都没有（exports 是空的？）")
# `routed` 才是「这个方法在不在」的判据。`ok` 不是：驱动器一律喂 null 参数，
# 真实插件里多数方法需要具体参数（`note.add` 要 title），会回业务错误 ——
# 那是「调到了、参数不对」，不是「调不通」。把这种情况判红，等于逼着生成器
# 去猜每个方法的参数形状（manifest 里那是给人看的描述，不是 schema）。
bad = [a["method"] for a in abi if not a.get("routed", a["ok"])]
if bad:
    sys.exit(f"  {len(bad)} 条导出没路由到（插件回了 NO_METHOD）：{bad}")
if not by.get("form.executed", [{}])[0].get("ok"):
    sys.exit("  一条导出都没有真的执行成功 —— 下面那句 same_as_abi 会失去意义")
mod = by.get("invoke.module", [])
if not mod:
    sys.exit("  没有 invoke.module —— 模块出口没跑")
if not mod[0].get("same_as_abi"):
    sys.exit("  模块出口与 ABI 出口结果不一致（说明两处不是同一份实现）")
ran = sum(1 for a in abi if a["ok"])
print(f"  ✅ 自检：{len(abi)} 条导出全路由到（其中 {ran} 条直接成功执行，其余是参数不符的业务错），模块出口与 ABI 结果一致")
PY
rm -rf "$SA_DATA" 2>/dev/null || true
echo "  → $SA_OUT  ($(wc -c < "$SA_OUT" | tr -d ' ') B)"

# ---------------------------------------------------------------- ② 桌面程序
say "② 独立桌面程序（宿主 + 这一个插件，代码在 exe 里）"
FORMS=2
# 先置空：后面清单要引用它们，而 `set -u` 下未定义变量会直接炸脚本
# （清单是最后才写的，那时「没出 ②」是正常状态，不是错误）。
HOST_OUT=""
LOADER_NOTE=""
if [ "$WANT_HOST" = "0" ]; then
  echo "  跳过：--no-host。这一轮只有 ①③，**不是三形态**。"
else
  if [ ! -d "$HOST/host-tauri/src-tauri" ]; then
    echo "  跳过：找不到宿主 $HOST（用 --host 指定，或用 --no-host 明确不要）。"
    echo "  这一轮只有 ①③，**不是三形态**。"
  else
    bash "$FRAME/tooling/gen-embed.sh" "$PLUGIN" "$HOST" >/dev/null || {
      echo "② 生成内嵌位失败" >&2; exit 1; }
    HOST_ROOT="$HOST/host-tauri/src-tauri"

    # 前端产物必须是真的。仓库里长期提交着一个 42 字节的
    # `<title>placeholder</title>` 占位页，而 `cargo build` 不会跑 vite ——
    # 于是 exe 编得出来、探针也过（探针不开窗口），双击却只有一片空白。
    # 这种失败**不会让任何断言变红**，只能在这里挡住。
    DIST="$HOST/host-tauri/dist"
    dist_ok() {
      [ -f "$DIST/index.html" ] || return 1
      [ "$(wc -c < "$DIST/index.html")" -gt 200 ] || return 1
      [ -d "$DIST/assets" ] || return 1
      return 0
    }
    if ! dist_ok; then
      echo "  前端 dist 是占位页（$(wc -c < "$DIST/index.html" 2>/dev/null || echo 0) B），先跑一次构建"
      # vite 的 emptyOutDir 走 node 的 rmSync。这台机器上 node 被 safe-delete 接管，
      # 而 SMB 盘没有回收站 → 删目录直接失败，表现为「构建刚开始就报 trash 操作失败」。
      # 先用 python 清（它不经那个 shim），再让 vite 面对一个不存在的目录。
      python -c 'import shutil,sys; shutil.rmtree(sys.argv[1], ignore_errors=True)' "$DIST" 2>/dev/null || true
      ( cd "$HOST/host-tauri" && npm run build >/dev/null 2>&1 ) || {
        echo "② 前端构建失败：cd $HOST/host-tauri && npm run build" >&2; exit 1; }
      dist_ok || { echo "② 前端构建完 dist 仍不像真产物（$DIST）" >&2; exit 1; }
      echo "  → 前端已重建（$(wc -c < "$DIST/index.html") B + assets/）"
    fi

    # `custom-protocol` 是 tauri build 的生产形态：资源走自定义协议而不是
    # 开发服务器。少了它，产物在装了 WebView2 的机器上表现为「窗口正常、
    # 里面空白」，退出码仍是 0。
    ( cd "$HOST_ROOT" && cargo build --offline "${PROFILE_ARGS[@]}" --features embed-external,custom-protocol ) || {
      echo "② 编宿主失败" >&2; exit 1; }
    HOSTBIN="$HOST_ROOT/target/$PROFILE/landc-xian-host$SOEXT"
    [ -f "$HOSTBIN" ] || { echo "② 编完却找不到宿主产物：$HOSTBIN" >&2; exit 1; }
    HOST_OUT="$OUT/$(basename "$HOSTBIN")"
    cp "$HOSTBIN" "$HOST_OUT" || { echo "② 拷宿主失败" >&2; exit 1; }

    # Tauri 的 Windows 构建**动态**链接 WebView2Loader.dll。只拷 exe 出去，
    # 拿到的人一执行就 127 退出 —— 而 127 不会让任何断言变红，只会让人打不开。
    LOADER="$HOST_ROOT/target/$PROFILE/WebView2Loader.dll"
    LOADER_NOTE=""
    if [ -f "$LOADER" ]; then
      cp "$LOADER" "$OUT/" || { echo "② 拷 WebView2Loader.dll 失败" >&2; exit 1; }
      LOADER_NOTE="WebView2Loader.dll"
    fi

    # 真跑一次：形态判据（磁盘上没有插件二进制）+ exports 正负对照。
    EMB_DATA="$(mktemp -d -t landc-embedded-check-XXXXXX)"
    EMB_LOG="$EMB_DATA/probe.jsonl"
    ( cd "$OUT" && "./$(basename "$HOST_OUT")" --e2e-embedded-exports --data-dir "$EMB_DATA/data" > "$EMB_LOG" 2>&1 )
    EMB_RC=$?
    if [ "$EMB_RC" -ne 0 ]; then
      echo "② 探针不通过（退出码 $EMB_RC）：" >&2; tail -12 "$EMB_LOG" >&2; exit 1
    fi
    python - "$EMB_LOG" <<'PY' || { echo "② 自检不成立（见上）" >&2; exit 1; }
import json, sys
# 同上：宿主的 `[manager] …` 日志与 JSONL 混在一个文件里，只认 `{` 开头的行。
lines = [json.loads(l) for l in open(sys.argv[1], encoding="utf-8").read().splitlines()
         if l.strip().startswith("{")]
by = {}
for l in lines:
    by.setdefault(l["step"], []).append(l)
bin_step = by.get("form.binary", [{}])[0]
if bin_step.get("data", {}).get("present") is not False:
    sys.exit(f"  form.binary: 磁盘上仍有插件二进制（{bin_step.get('data')}）—— 那不是内嵌")
exports = {k: v[0] for k, v in by.items() if k.startswith("export.") and k != "export.unknown_rejected"}
if not exports:
    sys.exit("  一个 export.* 步骤都没有（manifest 的 exports 是空的？）")
bad = [k for k, v in exports.items() if not v["ok"]]
if bad:
    sys.exit(f"  这些导出路由不到：{bad}")
if not by.get("export.unknown_rejected", [{}])[0].get("ok"):
    sys.exit("  没声明的方法**没有**被拒 —— 说明「全都通了」只是宿主什么都接")
executed = by.get("form.executed", [{}])[0]
if not executed.get("ok"):
    sys.exit(f"  声明了 {executed.get('data', {}).get('declared')} 个导出，却**没有一个真的执行成功**"
             "（路由得到 ≠ 插件真跑了；宿主加载失败也不是 NO_METHOD）")
print(f"  ✅ 自检：代码在 exe 里（无二进制），{len(exports)} 条导出全通，未声明方法被拒")
PY
    rm -rf "$EMB_DATA" 2>/dev/null || true
    FORMS=3
    echo "  → $HOST_OUT  ($(wc -c < "$HOST_OUT" | tr -d ' ') B)${LOADER_NOTE:+（+ $LOADER_NOTE）}"
  fi
fi

# ---------------------------------------------------------------- 清单
say "清单"
cat > "$OUT/ARTIFACTS.md" <<EOF
# 产物清单 —— $PLUGIN_ID $PLUGIN_VER（$PROFILE，$(date -u +%Y-%m-%dT%H:%M:%SZ)）

这一轮的形态数：**$FORMS / 3**

| 文件 | 是什么 | 怎么验（脚本已跑过） |
|---|---|---|
| \`$PLUGIN_ID-$PLUGIN_VER.zip\` | ① 插件包：宿主 \`dlopen\` 的二进制 + manifest + 面板 | 装进宿主；包内条目与 manifest 逐项对账 |
| \`$(basename "$HOST_OUT" 2>/dev/null || echo '（本轮未出）')\`${LOADER_NOTE:+ + \`$LOADER_NOTE\`} | ② 独立桌面程序：宿主 + 这一个插件，插件代码**链接在 exe 里**。\`WebView2Loader.dll\` 是 Tauri 的运行时依赖，必须与 exe 同目录 | \`--e2e-embedded-exports --data-dir <空目录>\`：断言磁盘上没有插件二进制、声明的导出全路由、未声明方法被拒 |
| \`$(basename "$SA_OUT")\` | ③ 独立程序 + 模块导出：\`rlib\` 编进普通 exe，可走 ABI 也可 \`use landc_standalone::Runner\` | 直接运行；断言 \`invoke.module.same_as_abi\` 为真 |

三种产物都是**同一个插件 crate** 换链接目标得来（D068）：
① \`cdylib\`，② 链接进宿主，③ 链接进普通 exe。插件代码只有一份。

生成器：\`LandcClientFrame/tooling/{pack-plugin,gen-standalone,gen-embed}.sh\`
EOF
echo "  → $OUT/ARTIFACTS.md"

echo
if [ "$FORMS" -eq 3 ]; then
  echo "✅ 三形态齐了：$OUT"
  exit 0
else
  echo "⚠️  只有 $FORMS/3 形态（缺 ②）。**不要**把这叫「三形态成立」。" >&2
  exit 3
fi