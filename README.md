# LandcClientFrame

Landc 生态共享的 Rust 库。**不含任何应用、不含界面。**

三个应用（LandcNote / LandcBookmark / 以及下一个）共用这一份：
票的验签与归属、原子写与三向合并、HTTP 传输层。

## 为什么有这个仓库

`LandcBookmark` 当初是「第二个应用」，为了复用底座**复制了 1646 行**（改 68 行）。
第 3 个应用来临之前，真机验收又抓出一条更硬的证据：手写的 `serve` 只认
`Content-Length`，而 Dart 客户端走 chunked —— 复制品会把同一个缺陷再带一遍。

所以抽出这一份。判据不是「代码搬过来了」，是**「改一处只改一个文件」**：
改 kit 里的一处行为，应用侧 `git status` 必须是零条。

## 三块（不是四块）

| crate | 装什么 | 不装什么 |
|---|---|---|
| `kit-store` | 原子写 / `.bak` 单代轮换 / 损坏恢复 / 写锁 / 三向合并（`merge_stores::<T>`） | 应用的实体 CRUD、搜索、视图 |
| `kit-ticket` | 票结构 / 验签 / 能力 / 读范围 / 六种拒因 / 撤销表 / `AuthContext` | **签发器**（各应用一份）、读写视图 |
| `kit-http` | 请求解析（**含 chunked**）/ query 解码 / 响应 / 监听循环 | 路由与 handler |
| `kit-err` | 43 行的公共错误类型 | — |

`kit-err` 单独成 crate 只为一件小事：`kit-store` 要返回错误，`kit-ticket` 目前不需要，
但应用侧会把两者混用 —— 各写一份 `CoreError` 会让调用方在 `?` 上多做一次转换。

## 边界纪律

- **kit 源码里不出现应用实体名**（`bookmark` / `note` / `item`），测试数据除外。
  出现就是切错了边界：那是把应用搬进库。
- **`Resource` 是开放名**（`Resource::new("bookmark")`），线上格式仍是裸字符串。
  白名单在**签发器**：谁有权签什么，不属于「怎么验」。
- ~~**不抽界面脚手架**。移动端只有一个实例，量不出交集。~~
  **【2026-12-06 更正】** 这条理由是错的：`LandcNote` 本身就有 Flutter 端，第二个实例一直在。
  交集已实测 —— 两个 `app_tokens.dart` 深色 8 项逐值相同、浅色 7 项全部不同。
  所以该抽的是 **token 与 theme 构建**，但**不放进本仓**：Dart 包塞进 Rust workspace
  会把两种语言的构建绑死。见 `LandcPlan/04-decisions.md` D067。

## 跑一遍

```bash
cd rust
cargo test --offline       # kit 自己的契约，21 条
bash tooling/mutation-check.sh   # 变异：改坏了必须变红
```

> 依赖状态：现在由应用以 **path 依赖** 消费（`../LandcClientFrame/rust/kit-*`）。
> 这意味着**本仓库还不能单独 clone 后构建应用**；条件② 打勾前必须换成
> git 依赖或 vendor。这件事写在 `LandcPlan/04-decisions.md` D064 的「边界」里。
