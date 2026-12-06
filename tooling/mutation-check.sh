#!/usr/bin/env bash
# LandcClientFrame 自己的变异验证：把库改坏，**只跑 kit 自己的测试**，必须变红。
#
# 为什么 kit 要单独有一套：
# `LandcBookmark/tooling/mutation-check.sh` 也变异这三处，但它守的是**应用侧断言**
# 能不能抓住 —— 那证明「库被用上了」。它证明不了「kit 单独可用」：一个只想用
# 数据平面、不写界面的项目，clone 下来跑 `cargo test` 应该也能测出问题。
#
# 判据同 D058：**基线绿证明不了检查器有效，只有「注入错误仍然绿」才暴露漏检。**
#
# 用法：bash tooling/mutation-check.sh [只跑前 n 条：把 n 设进 MUT_ONLY]
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [ -f "/z/software/conding/project/.workbuddy/skills/local-toolchain/scripts/toolchain-env.sh" ]; then
  set +u
  # shellcheck disable=SC1091
  source "/z/software/conding/project/.workbuddy/skills/local-toolchain/scripts/toolchain-env.sh" >/dev/null 2>&1
  set -u
fi
cd "$ROOT" || exit 1

PASS=0; FAIL=0
ok() { PASS=$((PASS+1)); printf '  PASS  %s\n' "$1"; }
no() { FAIL=$((FAIL+1)); printf '  FAIL  %s\n' "$1"; }

BACKUP="$(mktemp -d "${TMPDIR:-/tmp}/kit_mut_XXXXXX")" || { echo "建临时备份目录失败"; exit 2; }

restore() {
  local i=0
  [ -f "$BACKUP/MAP" ] || return 0
  while IFS= read -r target; do
    i=$((i+1))
    [ -f "$BACKUP/$i" ] || continue
    cp "$BACKUP/$i" "$target"
  done < "$BACKUP/MAP"
}
trap 'restore; rm -rf "$BACKUP" 2>/dev/null || true' EXIT

BASE_HASH=""
TOUCHED=""

# mutate <描述> <文件> <旧串> <新串>
mutate() {
  if [ "${MUT_ONLY:-0}" -gt 0 ] && [ $((PASS + FAIL)) -ge "${MUT_ONLY:-0}" ]; then
    return 0
  fi
  local desc="$1" file="$2" old="$3" new="$4"
  if [ -z "$BASE_HASH" ]; then
    BASE_HASH="$(git hash-object -- "$file" 2>/dev/null)"
    TOUCHED="$file"
  fi
  local n; n=$(($(grep -c . "$BACKUP/MAP" 2>/dev/null || echo 0) + 1))
  cp "$ROOT/$file" "$BACKUP/$n"
  printf '%s\n' "$ROOT/$file" >> "$BACKUP/MAP"

  if ! python - "$file" "$old" "$new" <<'PY'
import sys
p, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
s = open(p, encoding="utf-8").read()
if old not in s:
    print("ANCHOR_MISSING", file=sys.stderr)
    sys.exit(3)
open(p, "w", encoding="utf-8", newline="\n").write(s.replace(old, new, 1))
PY
  then
    no "$desc（锚点没找到，变异没生效 —— 这不是通过，是脚本失效）"
    restore; return
  fi
  if ( cd "$ROOT/rust" && cargo test --offline >/tmp/kit_mut.log 2>&1 ); then
    no "$desc（变异后仍然绿 —— 断言没量到这块行为）"
  else
    ok "$desc（变异后变红）"
  fi
  restore
}

T() { ( cd "$ROOT/rust" && cargo test --offline "$@" >/dev/null 2>&1 ); }

echo "== 基线自检（变异前）"
if ! T; then
  echo "基线就不绿，别在这上面跑变异"; exit 2
fi
printf '  基线 OK（kit 自带测试全绿）\n'
echo

echo "== 变异 1：chunked 解码被砍掉（只剩 Content-Length）"
# 这正是 D063 的缺陷形态：curl 打得通，Dart 客户端打不通。
mutate "不认 Transfer-Encoding: chunked → 真 TCP 那条必须红" \
  "rust/kit-http/src/lib.rs" \
  '    let body = if is_chunked(&headers) {
        read_chunked(reader)?
    } else {' \
  '    let body = if false {
        read_chunked(reader)?
    } else {'

echo "== 变异 2：落盘不轮换备份（损坏后无法恢复）"
mutate "去掉 rotate_backup → 备份那条必须红" \
  "rust/kit-store/src/persist.rs" \
  '        if healthy {
            rotate_backup(path, &backup);
        } else {' \
  '        if healthy {
            // MUTATION: 不轮换备份
        } else {'

echo "== 变异 3：票没覆盖的资源被当成全权（D021 那个真洞）"
mutate "from_caps 对未覆盖资源返回 All → 隔离那条必须红" \
  "rust/kit-ticket/src/ticket.rs" \
  '        self.scopes
            .iter()
            .find(|(r, _)| r == &resource)
            .map(|(_, s)| *s)
            .unwrap_or(ReadScope::Denied)' \
  '        self.scopes
            .iter()
            .find(|(r, _)| r == &resource)
            .map(|(_, s)| *s)
            .unwrap_or(ReadScope::All)'

echo "== 变异 4：资源名的线上格式被改（旧票会全部作废）"
# 注意：去掉 `#[serde(transparent)]` **不是**有效变异 —— newtype struct 的默认行为
# 就是序列化成内层值，删掉它照样是 `"bookmark"`。第一版这么写、变异「没红」，
# 差点被记成「断言不灵」。真正会改线上格式的是往名字里加前缀。
mutate "资源名加上前缀 → 线上格式那条必须红" \
  "rust/kit-ticket/src/ticket.rs" \
  '        Resource(name.into())' \
  '        Resource(format!("res:{}", name.into()))'

echo
echo "== 收尾对账"
now="$(git hash-object -- "$TOUCHED" 2>/dev/null)"
if [ "$now" != "$BASE_HASH" ]; then
  no "还原后 $TOUCHED 与变异前不一致（restore 写坏了）"
fi

echo
echo "结果：PASS=$PASS FAIL=$FAIL（PASS = 变异后被抓住）"
[ "$FAIL" -eq 0 ] || exit 1
