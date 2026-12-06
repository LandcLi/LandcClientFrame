# abi-probe —— D068 判据的可复现证据

**不参与任何构建。** 独立 workspace，不进 `rust/` 的 members，CI 不跑它。
它存在的唯一理由是：让 `LandcPlan/04-decisions.md` D069 里那个「12% 薄壳成本」不是一句话，
而是一个能重跑的东西。

## 它在验什么

D068 写下一条判据：*`LandcClientFrame` 的每个能力都要能被 `extern "C"` 薄壳包住而不改实现。*
这句话当时是读源码推的，一行没验。本目录把它变成可执行的事实：

- `src/lib.rs`：21 个 `extern "C"` 函数，覆盖 4 个 crate 的代表能力
- `run_probe.py`：泛型具体化后的持久化 / `WriteLock` 显式 release / `ReadBounds` 按名查
- `run_http_probe.py`：真 chunked 报文解析（含百分号解码、`Content-Length` 回归、no-len 反向）

## 怎么跑

```sh
# 1. 编出 cdylib（产物落在本目录的 target/，已在 .gitignore 里）
cargo build --offline

# 2. 用 ctypes 当外部调用方（只认 C ABI，不认 Rust）
python run_probe.py
python run_http_probe.py
```

Windows 上产物是 `target/debug/abi_probe.dll`；两个脚本里的路径按需改一行。

## 结论（详见 D069）

**能包住，只有一格包不住：错误码。** kit 目前没有 `DenyReason::code()` / `CoreError::code()`，
薄壳只能自己 `match` 6 个变体 —— 见 `src/lib.rs` 里
`frame_denied_kind_borrowed_from_shell` 的注释：那不是「包住了」，是**把语义权威复制了一份**。

## 别把这个当 ABI 草案

它刻意只验证「包得住」，不考虑：
- 谁 free（`frame_*_free` 只是示意）
- 线程安全（`*mut c_void` 裸传）
- 版本协商、符号前缀统一

真做模块导出形态时**要重设计**，本目录只回答「会不会返工」。
