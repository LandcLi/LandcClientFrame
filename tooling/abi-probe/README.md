# abi-probe —— D068 判据的可复现证据

**不参与任何构建。** 独立 workspace，不进 `rust/` 的 members，CI 不跑它。
它存在的唯一理由是：让 `LandcPlan/04-decisions.md` D069 里那个「12% 薄壳成本」不是一句话，
而是一个能重跑的东西。

## 它在验什么

D068 写下一条判据：*`LandcClientFrame` 的每个能力都要能被 `extern "C"` 薄壳包住而不改实现。*
这句话当时是读源码推的，一行没验。本目录把它变成可执行的事实：

- `src/lib.rs`：24 个 `extern "C"` 函数，覆盖 4 个 crate 的代表能力
- `run_probe.py`：泛型具体化后的持久化 / `WriteLock` 显式 release / `ReadBounds` 按名查 / 错误码
- `run_http_probe.py`：真 chunked 报文解析（含百分号解码、`Content-Length` 回归、no-len 反向）
- `ffi_probe.dart`：**Dart 侧**能不能加载 cdylib、能不能被 Rust 回调（甲方 2026-12-06
  拍定「移动端用 Flutter、两端 UI 分开、核心用 Rust」后的技术前提）

## 怎么跑

```sh
# 1. 编出 cdylib（产物落在本目录的 target/，已在 .gitignore 里）
cargo build --offline

# 2. 用 ctypes 当外部调用方（只认 C ABI，不认 Rust）
python run_probe.py
python run_http_probe.py

# 3. 用 Dart 当外部调用方（模拟 Flutter 宿主）
#    Windows 上 dart 在 Flutter SDK 里：$FLUTTER_ROOT/bin/cache/dart-sdk/bin/dart.exe
dart run ffi_probe.dart
```

Windows 上产物是 `target/debug/abi_probe.dll`；Python 脚本与 Dart 脚本都按本目录相对定位，
不需要改路径。

**注意**：`dart run ffi_probe.dart | tail` 拿到的是 `tail` 的退出码。要看真实结果，
用重定向：`dart run ffi_probe.dart > log 2>&1; echo $?`。这个坑踩过一次 —— 在 CI 里
用管道会把「失败」显示成 0。

## 结论（详见 D069 / D070）

**能包住，只有一格包不住：错误码。** kit 目前没有 `DenyReason::code()` / `CoreError::code()`，
薄壳只能自己 `match` 6 个变体 —— 见 `src/lib.rs` 里
`frame_denied_kind_borrowed_from_shell` 的注释：那不是「包住了」，是**把语义权威复制了一份**。
**该缺口当轮已补**（码按域分段，见 D069 续），现在薄壳是一行转发。

## Dart 侧验出了什么（D070）

`ffi_probe.dart` 14 条断言，全过：

| 验的 | 结果 |
|---|---|
| `DynamicLibrary.open` 加载 cdylib | ok（Dart 侧不知道它是 Rust） |
| 调 C ABI 做真落盘（count 0 → push×3 → count 3） | ok，46 字节 |
| `WriteLock` 显式 release 后可重入 | ok |
| 错误码过边界（按数字分支，不解析字符串） | ok，拿到 202 |
| **Rust 回调 Dart**（`frame_call_back`） | ok，7 → 21 |
| 回调带 UTF-8 字符串（4 汉字 = 12 字节） | ok |
| UTF-8 往返无损（内容比对，不只长度） | ok |

三条 Dart 硬约束（写移动端宿主时会再遇到）：

1. `NativeCallable.isolateLocal` 的回调必须是**顶层或静态函数、不捕获上下文**；
2. 返回 `int` 时**必须给 `exceptionalReturn` 哨兵**（Dart 3.14 强制），否则编译报
   "Expected an exceptional return value"；
3. `String.length` 是 UTF-16 代码单元数，**不是字节数** —— 用它验 UTF-8 边界会
   两边都过而什么都没测到（「boom」和「磁盘坏了」都得 4）。

## 别把这个当 ABI 草案

它刻意只验证「包得住」，不考虑：
- 谁 free（`frame_*_free` 只是示意）
- 线程安全（`*mut c_void` 裸传）
- 版本协商、符号前缀统一

真做模块导出形态时**要重设计**，本目录只回答「会不会返工」。
