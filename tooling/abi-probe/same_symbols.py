#!/usr/bin/env python3
"""断言 Windows 的 .dll 与 Android 的 .so 导出**同一组** frame_* 符号。

为什么需要这个脚本：D068/D070 说「核心一份跑两端」。说「两边都编过了」不算 ——
两边都能编过、但导出面不一样，同样是假的：Dart 宿主在 Android 上 lookup 到一半发现
某个函数没有，就是「同契约」不成立。

判据（可失败）：
  1. 两个产物里 frame_* 的符号集合**完全相等**（不是包含关系）
  2. 集合不能为空（否则「都没导出」也能通过 —— 空集是这类断言最常见的假绿）
  3. 两个集合都等于 `expected_symbols.txt` 的**快照**

第 3 条是补第 1 条的盲区：只比「两端相等」时，如果两边**同时少了一个符号**
（比如某人删了一个 `#[no_mangle]` 并重编了两端），第 1 条照样绿。
那才是最难发现的退化 —— 契约少了一格，但没有任何一端「不一致」。

改 `expected_symbols.txt` 等于改对外契约，要在 `LandcPlan` 记一条。

跑法：
  cargo build --offline
  cargo build --target aarch64-linux-android --release --offline
  python same_symbols.py

NDK 路径默认取本机登记的那个，可用 ANDROID_NDK_HOME 覆盖。
"""

import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).parent
WIN_DLL = HERE / "target" / "debug" / "abi_probe.dll"
AND_SO = HERE / "target" / "aarch64-linux-android" / "release" / "libabi_probe.so"
EXPECTED = HERE / "expected_symbols.txt"


def read_expected():
    if not EXPECTED.exists():
        sys.exit(f"缺快照：{EXPECTED}")
    names = set()
    for line in EXPECTED.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            names.add(line)
    return names


def find_readobj():
    ndk = os.environ.get("ANDROID_NDK_HOME") or "Z:/software/conding/tools/sdk/android/ndk/28.2.13676358"
    cands = sorted(pathlib.Path(ndk).glob("toolchains/llvm/prebuilt/*/bin/llvm-readobj*"))
    if not cands:
        sys.exit(f"找不到 llvm-readobj，NDK 路径：{ndk}")
    return str(cands[0])


def exported(readobj, flag, path):
    out = subprocess.run([readobj, flag, str(path)], capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit(f"读不出符号：{path}\n{out.stderr[:300]}")
    names = set()
    for line in out.stdout.splitlines():
        m = re.search(r"Name: (\S+)", line)
        if m and m.group(1).startswith("frame_"):
            names.add(m.group(1))
    return names


def main():
    readobj = find_readobj()
    for p in (WIN_DLL, AND_SO):
        if not p.exists():
            sys.exit(f"产物不存在：{p}\n先按 README 编译两个目标。")

    win = exported(readobj, "--coff-exports", WIN_DLL)
    andr = exported(readobj, "--dyn-symbols", AND_SO)
    expected = read_expected()

    ok = True

    # 判据 2 先做：空集必须红。两个都没导出时，下面的「相等」会通过。
    if not win or not andr:
        print(f"FAIL  导出集为空：windows={len(win)} android={len(andr)} —— 这不是通过")
        ok = False
    if not expected:
        print("FAIL  快照是空的 —— 改快照不能是「清空它」")
        ok = False

    only_win = sorted(win - andr)
    only_and = sorted(andr - win)

    print(f"windows  frame_* = {len(win)}")
    print(f"android  frame_* = {len(andr)}")
    print(f"expected frame_* = {len(expected)}")
    if only_win:
        print(f"FAIL  只在 Windows 有：{only_win}")
        ok = False
    if only_and:
        print(f"FAIL  只在 Android 有：{only_and}")
        ok = False

    # 判据 3：共同缺失。两端同时少一个符号时，上面两条都绿 —— 只有这条会红。
    missing = sorted(expected - win)
    extra = sorted(win - expected)
    if missing:
        print(f"FAIL  快照里有、产物里没有（契约少了一格）：{missing}")
        ok = False
    if extra:
        print(f"FAIL  产物里有、快照里没有（未登记的导出）：{extra}")
        print("      新增导出请在 expected_symbols.txt 登记，并在 LandcPlan 记一条。")
        ok = False

    if ok:
        print(f"\n[通过] 两端导出同一组 {len(win)} 个符号，且与快照逐一相符")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
