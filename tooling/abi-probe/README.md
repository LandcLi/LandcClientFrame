# abi-probe —— D068 判据的可复现证据

**不参与任何构建。** 独立 workspace，不进 `rust/` 的 members，CI 不跑它。
它存在的唯一理由是：让 `LandcPlan/04-decisions.md` D069 里那个「12% 薄壳成本」不是一句话，
而是一个能重跑的东西。

## 它在验什么

D068 写下一条判据：*`LandcClientFrame` 的每个能力都要能被 `extern "C"` 薄壳包住而不改实现。*
这句话当时是读源码推的，一行没验。本目录把它变成可执行的事实：

- `src/lib.rs`：28 个 `extern "C"` 函数，覆盖 4 个 crate 的代表能力
- `run_probe.py`：泛型具体化后的持久化 / `WriteLock` 显式 release / `ReadBounds` 按名查 / 错误码
- `run_http_probe.py`：真 chunked 报文解析（含百分号解码、`Content-Length` 回归、no-len 反向）
- `run_control_plane.py`：**造一张真票**再经 C ABI 验回来 —— 验签 / 撤销 / 归属 / 覆盖 / 四种拒因
- `ffi_probe.dart`：**Dart 侧**能不能加载 cdylib、能不能被 Rust 回调（甲方 2026-12-06
  拍定「移动端用 Flutter、两端 UI 分开、核心用 Rust」后的技术前提）
- `host_call_probe.dart`：**Dart 能不能当 ABI v3 的宿主** —— 照抄 `HostCallFn` 的签名，
  由 Dart 实现「按 method 分派、往 Rust 给的 buffer 写、返回写入长度」
- `same_symbols.py`：Windows `.dll` 与 Android `.so` 的导出面必须逐一对齐

## 怎么跑

```sh
# 1. 编出 cdylib（产物落在本目录的 target/，已在 .gitignore 里）
cargo build --offline

# 2. 用 ctypes 当外部调用方（只认 C ABI，不认 Rust）
python run_probe.py
python run_http_probe.py
python run_control_plane.py

# 3. 用 Dart 当外部调用方（模拟 Flutter 宿主）
#    Windows 上 dart 在 Flutter SDK 里：$FLUTTER_ROOT/bin/cache/dart-sdk/bin/dart.exe
dart run ffi_probe.dart
dart run host_call_probe.dart

# 4. 两端导出面一致（需要先编 Android 目标）
cargo build --target aarch64-linux-android --release --offline
python same_symbols.py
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

## 控制平面也跑了一遍（D071）

`run_control_plane.py` 21 条断言全过。做法是探针自己签一张票（kit 只验不签 ——
签发在控制平面，验签在数据平面），再让外部调用方经 C ABI 验回来：

| 验的 | 结果 |
|---|---|
| 验签通过 → 拿到 ctx，`subject_id = u-1` | ok |
| `allows(bookmark, read)` / `(bookmark, delete)` / `(folder, read)` | 0 / 1 / 1（不覆盖就是不给） |
| 已撤销 → 拒绝，码 `203` | ok |
| 撤销表不可达 → 拒绝，码 `206`（**fail-closed**） | ok |
| 把票的主体改成别人（合法 base64、签名不动）→ 拒绝，码 `201` | ok |
| 过期 → 拒绝，码 `202` | ok |
| 四种拒绝给出四个互不相同的码 | `{201,202,203,206}` |

**一条被变异逼出来的弱测试（而且是不确定的）**：第一版「篡改」是改票据最后一个字符。
跑跳过验签的变异（M4）时它**照样绿** —— base64 末字符只有部分位是有效位，改它可能
只动了填充位、解出的签名字节与原来完全相同。**结果取决于那一瞬间的票串，随机绿或红。**

改成两条确定性断言，各打一个机制：

| 断言 | 打的机制 | M4 下 |
|---|---|---|
| 重新编码合法 payload、把 `subject.id` 换成 `u-999`、签名不动 | 签名 | 红 |
| 改签名段第一个字符（有效位全变） | 签名 | 红 |
| 塞非 base64url 字符 `!` | 解码器 | 绿（与验签无关） |

第三条在 M4 下仍绿，是分类正确的证据。

## 别把这个当 ABI 草案

它刻意只验证「包得住」，不考虑：
- 谁 free（`frame_*_free` 只是示意）
- 线程安全（`*mut c_void` 裸传）
- 版本协商、符号前缀统一

真做模块导出形态时**要重设计**，本目录只回答「会不会返工」。
