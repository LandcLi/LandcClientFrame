#!/usr/bin/env bash
# 把**任意**插件工程打成可安装的 zip —— 一把通用尺子，不再为每个插件写一份。
#
# 用法：
#   bash tooling/pack-plugin.sh <插件目录>                  # debug，产物在 dist/<id>-<version>.zip
#   bash tooling/pack-plugin.sh <插件目录> --release
#   bash tooling/pack-plugin.sh <插件目录> --out /tmp/x.zip
#   bash tooling/pack-plugin.sh <插件目录> --online         # 允许 cargo 联网
#   bash tooling/pack-plugin.sh <插件目录> --mutate missing-panel   # 自检必须红
#   bash tooling/pack-plugin.sh <插件目录> --mutate bad-binary
#   bash tooling/pack-plugin.sh <插件目录> --mutate bad-version
#   bash tooling/pack-plugin.sh <插件目录> --platform android --abi arm64-v8a   # D149 并回：android 交叉编（cargo ndk）
#
# 退出码：0 成功（--mutate 时为「变异被抓住」）｜1 自检不成立｜2 环境/参数问题
#
# ## 为什么这个脚本在 Frame 而不是插件仓
#
# 「插件包长什么样」是**契约**，不是某个插件的私事：宿主按 manifest 找二进制、
# 按 platforms 判断能不能装、按 panels 找面板。这份规则只允许有一个实现 ——
# 它属于契约所在的仓（D118），插件作者不该各自抄一份、各自漂移。
#
# ## 相对 LandcNote 那份旧脚本，这里改掉了两个「猜」
#
# 1. **crate 名字不再猜**：旧脚本把 `note_plugin.dll` 写死在 case 分支里。
#    这里用 `cargo metadata` 读真实包名（连 `-` → `_` 的规则都交给 cargo 自己）。
# 2. **版本不再从 Cargo.toml 里手刮**：旧脚本要逐行扫 `[workspace.package]` 才拿到
#    `version.workspace = true` 背后的值。`cargo metadata` 直接给解析后的版本。
#    这两处「猜」都是同一类风险：插件的 manifest 与真实构建产物对不上，而没人发现。
#
# ## 它只做一件事
#
# 打出来的包**长得对**（条目与 manifest 说的是同一件事）。安装、加载、渲染在宿主仓。

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FRAME="$(cd "$HERE/.." && pwd)"

PLUGIN=""
OUT=""
PROFILE="debug"
OFFLINE=1
MUTATE=""
PLATFORM_ARG=""
ABI="arm64-v8a"

while [ $# -gt 0 ]; do
  case "$1" in
    --release) PROFILE="release"; shift ;;
    --online) OFFLINE=0; shift ;;
    --out) OUT="${2:?--out 需要路径}"; shift 2 ;;
    --mutate) MUTATE="${2:?--mutate 需要名字}"; shift 2 ;;
    --platform) PLATFORM_ARG="${2:?--platform 需要值}"; shift 2 ;;
    --abi) ABI="${2:?--abi 需要值}"; shift 2 ;;
    -h|--help) sed -n '2,40p' "$0"; exit 0 ;;
    -*) echo "未知参数：$1" >&2; exit 2 ;;
    *) PLUGIN="$1"; shift ;;
  esac
done

if [ -z "$PLUGIN" ]; then
  echo "用法：bash tooling/pack-plugin.sh <插件目录> [--release] [--out x.zip] [--online] [--mutate name] [--platform <win32|darwin|linux|android>] [--abi arm64-v8a|x86_64]" >&2
  exit 2
fi
[ -d "$PLUGIN" ] || { echo "插件目录不存在：$PLUGIN" >&2; exit 2; }
PLUGIN="$(cd "$PLUGIN" && pwd)"
[ -f "$PLUGIN/Cargo.toml" ] || { echo "不是插件工程（缺 Cargo.toml）：$PLUGIN" >&2; exit 2; }
[ -f "$PLUGIN/manifest.json" ] || {
  echo "插件缺 manifest.json：$PLUGIN" >&2
  echo "  宿主按 manifest 找二进制与面板，没有它这篇插件装不上。" >&2
  exit 2
}

# 工具链：cargo 不保证在 PATH 里（本机约定见 local-toolchain skill）
if ! command -v cargo >/dev/null 2>&1; then
  ENV_SH="$FRAME/../.workbuddy/skills/local-toolchain/scripts/toolchain-env.sh"
  [ -f "$ENV_SH" ] && . "$ENV_SH"
fi
command -v cargo >/dev/null 2>&1 || { echo "找不到 cargo" >&2; exit 2; }
command -v python >/dev/null 2>&1 || { echo "找不到 python" >&2; exit 2; }

if [ -n "$PLATFORM_ARG" ]; then
  PLATFORM="$PLATFORM_ARG"
else
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) PLATFORM="win32" ;;
    Darwin) PLATFORM="darwin" ;;
    Linux) PLATFORM="linux" ;;
    *) echo "不认识的平台：$(uname -s)" >&2; exit 2 ;;
  esac
fi
case "$PLATFORM" in
  win32|darwin|linux|android) ;;
  *) echo "不认识的 --platform：$PLATFORM（win32|darwin|linux|android）" >&2; exit 2 ;;
esac

echo "== 1/3 读工程（cargo metadata） =="
# 不猜名字、不猜版本：这两个值后面要拿去做双写核对，必须是 cargo 解析后的真值。
# 注意别写 `${OFFLINE:+--offline}`：OFFLINE=0 也是非空字符串，那样会**永远**离线。
META_ARGS=(--no-deps --format-version 1 --manifest-path "$PLUGIN/Cargo.toml")
[ "$OFFLINE" = "1" ] && META_ARGS=(--offline "${META_ARGS[@]}")
META="$(cargo metadata "${META_ARGS[@]}" 2>/dev/null)" || {
  echo "cargo metadata 失败（$PLUGIN）" >&2; exit 2; }
eval "$(printf '%s' "$META" | python -c '
import json,os,sys
# **不能取 packages[0]**：`cargo metadata --manifest-path` 会返回整个 workspace 的
# 包列表（LandcNote 的插件就是 workspace 成员），第一条未必是要打的那个 ——
# 那会让脚本拿别人的名字与版本去核对 manifest，报一句「版本不一致」，
# 而真正的原因跟版本毫无关系。按 manifest 路径精确挑。
want = os.path.normcase(os.path.abspath(sys.argv[1]))
m = json.load(sys.stdin)
p = next((pk for pk in m["packages"]
          if os.path.normcase(os.path.abspath(pk["manifest_path"])) == want), None)
if p is None:
    sys.exit("cargo metadata 里找不到 %s（--manifest-path 指错了？）" % sys.argv[1])
# 路径必须转成正斜杠再交给 shell：Windows 下 cargo 给的是 `Z:\\software\\...`，
# 而这里的输出要过 `eval` —— 反斜杠会被当成转义符吃掉，路径就变成
# `Z:softwareconding...` 这种既不存在也不报错的东西（排查一轮只会怀疑 crate-type）。
print("CRATE_NAME=%s" % p["name"])
print("CRATE_VERSION=%s" % p["version"])
print("TARGET_DIR=%s" % m["target_directory"].replace(chr(92), "/"))
' "$PLUGIN/Cargo.toml")"
echo "   crate=$CRATE_NAME  version=$CRATE_VERSION"

echo "== 2/3 构建（$PROFILE${PLATFORM_ARG:+，$PLATFORM，$ABI}） =="
# cdylib 的文件名规则由 cargo/平台决定，不在这里硬编码（旧脚本在这里列了三条 case）。
LIBSTEM="${CRATE_NAME//-/_}"
if [ "$PLATFORM" = "android" ]; then
  # D149 并回：Android 的 cdylib 走 cargo ndk 交叉编译（NDK + 对应 rust target），
  # 产物路径是 `-o <dir>/<abi>/lib<stem>.so`，不是 `target/<triple>/<profile>` 的默认布局。
  # 依赖 toolchain-env.sh 配好的 cargo-ndk 与 ANDROID_NDK_HOME（缺了给 2，别猜路径）。
  command -v cargo-ndk >/dev/null 2>&1 || { echo "找不到 cargo-ndk（先 source toolchain-env.sh）" >&2; exit 2; }
  [ -n "${ANDROID_NDK_HOME:-}" ] || { echo "ANDROID_NDK_HOME 没设（先 source toolchain-env.sh）" >&2; exit 2; }
  case "$ABI" in arm64-v8a|x86_64|armeabi-v7a|x86) ;; *) echo "不认识的 --abi：$ABI" >&2; exit 2 ;; esac
  NDK_OUT="$TARGET_DIR/ndk/plugin-pack"
  NDK_ARGS=(-t "$ABI" -o "$NDK_OUT")
  # cargo-ndk 自己先跑 `cargo metadata`（按 cwd）—— `--manifest-path` 架不住，
  # 所以这里 cd 进插件目录（属该 workspace 的成员包，build 的就是它）。
  NDK_BUILD_ARGS=()
  [ "$OFFLINE" = "1" ] && NDK_BUILD_ARGS+=(--offline)
  [ "$PROFILE" = "release" ] && NDK_BUILD_ARGS+=(--release)
  ( cd "$PLUGIN" && cargo ndk "${NDK_ARGS[@]}" build "${NDK_BUILD_ARGS[@]}" ) || { echo "cargo ndk 构建失败" >&2; exit 2; }
  BIN="$NDK_OUT/$ABI/lib$LIBSTEM.so"
else
  BUILD_ARGS=(--manifest-path "$PLUGIN/Cargo.toml")
  [ "$OFFLINE" = "1" ] && BUILD_ARGS=(--offline "${BUILD_ARGS[@]}")
  [ "$PROFILE" = "release" ] && BUILD_ARGS+=(--release)
  cargo build "${BUILD_ARGS[@]}" || { echo "构建失败" >&2; exit 2; }
  BIN_DIR="$TARGET_DIR/$PROFILE"
  case "$PLATFORM" in
    win32)  BIN_NAME="$LIBSTEM.dll" ;;
    darwin) BIN_NAME="lib$LIBSTEM.dylib" ;;
    linux)  BIN_NAME="lib$LIBSTEM.so" ;;
  esac
  BIN="$BIN_DIR/$BIN_NAME"
fi
[ -f "$BIN" ] || { echo "构建完却没找到 cdylib：$BIN（crate-type 里有没有 cdylib？）" >&2; exit 2; }

if [ -z "$OUT" ]; then
  mkdir -p "$FRAME/dist/plugin"
  # 文件名用 manifest 的 id（宿主的身份键），不是 crate 名：两者可以不同，
  # 而用户装完之后认的是 id。
  PLUGIN_ID="$(python -c 'import json,sys;print(json.load(open(sys.argv[1],encoding="utf-8"))["id"])' "$PLUGIN/manifest.json")"
  OUT="$FRAME/dist/plugin/$PLUGIN_ID-$CRATE_VERSION.zip"
fi
mkdir -p "$(dirname "$OUT")"

echo "== 3/3 按 manifest 组装 zip 并自检 =="
# 组装与自检放在同一段 python 里：**打完立刻重读一遍**，而不是相信变量。
# 自检回答的是「包里的东西和 manifest 说的是同一件事吗」——所以它重新打开文件、
# 重新解析 JSON，不读内存里的期望值。
python - "$PLUGIN/manifest.json" "$BIN" "$PLUGIN" "$OUT" "$PLATFORM" "$MUTATE" "$CRATE_VERSION" "$CRATE_NAME" <<'PY'
import io, json, os, sys, zipfile

manifest_path, bin_path, plugin_dir, out, platform, mutate, crate_version, crate_name = sys.argv[1:9]

with io.open(manifest_path, encoding="utf-8") as f:
    m = json.load(f)

def die(msg):
    sys.exit(msg)

# ---- 双写核对 1：manifest.version 与 cargo 解析出的版本是同一个事实 ----
# 这两份会在「只改一处」时悄悄分叉，而装出来的版本与编出来的版本不一致
# 只有到用户升级失败那天才看得见。
if m.get("version") != crate_version:
    die(f"manifest.version={m.get('version')} 与 cargo 版本={crate_version} 不一致")

# ---- 双写核对 2：manifest 声明的二进制名 == 实际编出来的文件名 ----
binary_rel = m.get("binary", {}).get(platform)
if not binary_rel:
    die(f"manifest.binary 没有 {platform}（platforms={m.get('platforms')}）")
if os.path.basename(bin_path) != binary_rel:
    die(f"manifest 写的是 {binary_rel}，编出来的却是 {os.path.basename(bin_path)}")

# ---- 期望条目：manifest + 当前平台二进制 + 面板文件 ----
expected = {"manifest.json", binary_rel}

panel_rels = []
webui = os.path.join(plugin_dir, "webui")
if os.path.isdir(webui):
    for root, _dirs, files in os.walk(webui):
        for name in files:
            rel = os.path.relpath(os.path.join(root, name), plugin_dir).replace(os.sep, "/")
            panel_rels.append(rel)
# manifest 声明的 entry 与目录里走出来的往往重复；重复写进 zip 会得到两条同名条目。
panel_rels = sorted(set(panel_rels))
expected.update(panel_rels)

# 变异：故意把某一类东西弄丢/弄错，自检必须红。
if mutate == "missing-panel":
    panel_rels = [r for r in panel_rels if not r.startswith("webui/")]
    expected = {"manifest.json", binary_rel}
    expected.update(panel_rels)
# 变异「名字不对」：包里放的二进制名与 manifest 声明的不同 —— 这正是「crate 改名了
# 但 manifest 没跟着改」的真实故障形状，而不是凭空往期望集里塞一个名字。
bad_binary_rel = binary_rel
if mutate == "bad-binary":
    stem = os.path.splitext(binary_rel)
    bad_binary_rel = stem[0] + "_wrong" + stem[1]

with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.write(manifest_path, "manifest.json")
    if mutate != "missing-binary":
        z.write(bin_path, bad_binary_rel)
    for rel in panel_rels:
        src = os.path.join(plugin_dir, rel)
        if os.path.isfile(src):
            z.write(src, rel)
    if mutate == "bad-version":
        z.writestr("manifest.json", json.dumps(dict(m, version="9.9.9"), ensure_ascii=False))

# ---- 自检：重新打开，不信上面的变量 ----
with zipfile.ZipFile(out) as z:
    names = set(z.namelist())
    if names != expected:
        die(f"包内条目与预期不符\n  缺: {sorted(expected - names)}\n  多: {sorted(names - expected)}")
    m2 = json.loads(z.read("manifest.json").decode("utf-8"))
    if m2.get("id") != m.get("id") or m2.get("version") != m.get("version"):
        die(f"包里的 manifest 与源文件不是同一份（包里 version={m2.get('version')}）")
    # 面板声明了就必须在包里
    for p in m2.get("panels", []):
        if p["entry"] not in names:
            die(f"panel {p['id']} 声明了 {p['entry']}，包里却没有")
    # 二进制必须是非空文件（0 字节的 dll 会被宿主当成损坏件，但 `[ -f ]` 看不出来）
    if binary_rel in names:
        raw = z.read(binary_rel)
        if len(raw) == 0:
            die(f"包里 {binary_rel} 是 0 字节")

size = os.path.getsize(out)
print(f"  ✅ {out}")
print(f"     {size:,} B，{len(expected)} 个条目：")
for n in sorted(expected):
    print(f"       - {n}")
PY
RC=$?

if [ "$RC" -ne 0 ]; then
  if [ -n "$MUTATE" ]; then
    echo "✅ 变异「$MUTATE」被自检抓住（包没有混过去）。"
    # 变异产物没意义，别留在 dist 里让人误以为能用。
    rm -f "$OUT"
    exit 0
  fi
  echo "❌ 自检不成立 —— 这个包不可信，别看它文件存在。" >&2
  rm -f "$OUT"
  exit 1
fi

if [ -n "$MUTATE" ]; then
  echo "❌ 变异「$MUTATE」**没有被抓住** —— 这个自检对这条错误是瞎的。" >&2
  rm -f "$OUT"
  exit 1
fi

echo "== 完成 =="
echo "包：$OUT"
echo "口径：这一步只证明「包长得对」。安装、加载、渲染在宿主仓。"
