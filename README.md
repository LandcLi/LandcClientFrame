# LandcClientFrame

Landc 生态共享的**三语言**底座：Rust 内核库、Flutter UI 包、Web UI 包。
不含任何应用、不含任何页面。

```
contracts/   跨语言唯一共享物（只有 JSON，没有代码）
rust/        kit-err · kit-store · kit-ticket · kit-http · kit-mcp · kit-plugin
examples/    hello-plugin —— 最小第三方插件（只依赖 kit-plugin）
dart/        landc_kit_ui —— 语义 token / 整主题 / 8 个结构组件
web/         @landc/kit-ui —— 同一组组件的框架无关实现（纯 spec + CSS）
tooling/     生成器 · 隔离检查器 · 变异 · 消费方对账 · 三形态构建
```

## 语言隔离（这是这个仓库存在的技术前提）

三种语言**互不依赖构建**。不是「尽量别依赖」，是有脚本拦：

| 语言 | 构建入口 | 允许依赖 | 禁止 |
|---|---|---|---|
| Rust | `rust/Cargo.toml` | crates.io | 引用 dart / web |
| Dart | `dart/pubspec.yaml` | 只有 `flutter` sdk | path 指向 `../rust`、任何跨语言包 |
| Web | `web/package.json` | **零依赖** | React/Vue/任何运行时 |

跨语言只经 `contracts/*.json`，方向单一（contracts → 语言）。任何语言都**不 import**
`contracts/`，也不 import 另一种语言的源码 —— 数据由生成器注入。

`node tooling/check-isolation.mjs` 断言这七条，`node tooling/mutation-ui.mjs` 证明
这七条**都能失败**（9 条变异，全部变红且指对地方）。

## 抽什么，不抽什么

**判据换过一次，旧的那条是错的。**

> 旧说法：「色值是契约，控件树是骨架，所以只抽 token，组件越界。」
> 错在把「页面」和「组件」混成一件：**页面**（控件树怎么排、哪个页放哪块）确实是
> 应用的骨架，抽了就得让所有应用按同一套布局改写内部结构；但**组件**（一个列表项
> 长什么样、选中态怎么画、空态留白多少）不是骨架 —— 它是「同一套设计系统」的具体
> 兑现。两个应用各写一遍，写出来必然不一样，那时候「同值」就只剩色号相同了。

新判据，两问都要过：

1. 两个应用**要不要长得一样**？要 → 抽。各自排布 → 不抽。
2. 抽了之后，应用是**换依赖**还是**改内部结构**？换依赖 → 合法。改结构 → 越界。

按这条：

| 抽 | 不抽 |
|---|---|
| 语义 token（11 色 × 2 模式 + 尺度 + 排版） | 页面 / 路由 / 导航结构 |
| 整主题构建（`ThemeData` / `:root`） | 业务实体、状态管理 |
| 8 个结构组件：Surface · ListTile · EmptyState · SectionHeader · FieldRow · StatusDot · Toolbar · Badge | 具体业务卡片（「笔记条目」「书签行」）—— 那些是应用的 |
| 组件形态规则（选中态左竖条、空态不用色块、顶栏不用投影） | 布局、断点、页面级间距节奏 |

组件清单写在 `contracts/components.json`。**新增组件先改表，再写两种语言** ——
检查器会对账：表里有而实现缺 → 红；实现了而表里没有 → 也红。

## Rust 侧六块

| crate | 装什么 | 不装什么 |
|---|---|---|
| `kit-plugin` | **插件契约**：C ABI 签名（v2/v3）· 缓冲区协议（64 KiB 起 / 256 MiB 上限 / 含 NUL 字节数）· 信封 · 错误码 3xx · manifest 表 | 加载器、安装、权限、任何平台依赖（tauri / sqlite / http） |
| `kit-store` | 原子写 / `.bak` 单代轮换 / 损坏恢复 / 写锁 / 三向合并 | 应用的实体 CRUD、搜索、视图 |
| `kit-ticket` | 票结构 / 验签 / 能力 / 读范围 / 六种拒因 / 撤销表 / `AuthContext` | **签发器**（各应用一份）、读写视图 |
| `kit-http` | 请求解析（含 chunked）/ query 解码 / 响应 / `serve` 与可停止的 `serve_controlled` | 路由与 handler |
| `kit-mcp` | JSON-RPC 2.0 信封 / `initialize`·`tools/list`·`tools/call` 形状 / Streamable HTTP 无状态适配 | 端点与注册表、工具转发 |
| `kit-err` | 43 行的公共错误类型 | — |

`kit-plugin` 是**插件作者唯一需要依赖的东西**：他拿到的是契约，不是宿主内部。
凡「插件 ABI 长什么样」的规则，只允许在这一个 crate 里出现一次（D118）。

`kit` 源码里**不出现应用实体名**（`bookmark` / `note` / `item`），测试数据除外。
出现就是切错了边界。`Resource` 是开放名（`Resource::new("bookmark")`），
kit 不认识任何应用。

## 插件：一条命令出三种形态

D068 的验收标准不是「能打包」，是「用户只写插件代码，却能拿到三种产物」。
这里就是那条命令（对**任意**插件成立，不认具体业务）：

```bash
bash tooling/build-artifacts.sh examples/hello-plugin
```

| 形态 | 怎么来 | 判据（脚本每次真跑） |
|---|---|---|
| ① 插件包 `.zip` | `cdylib` + manifest + 面板 | 包内条目与 manifest 逐项对账（4 条变异都能让它红） |
| ② 独立桌面程序 | 同一个 crate 链进宿主（`--features embed-external`） | 磁盘上**没有**插件二进制 + 声明的导出都路由得到 + 有一个真的执行成功 + 未声明方法被拒 |
| ③ 独立程序 + 模块导出 | 同一个 crate 当 `rlib` 编进普通 exe | `invoke.module.same_as_abi` 必须为真（两个出口看到同一结果） |

三个生成器各管一段，都不认识任何具体业务：`pack-plugin.sh`（读 `cargo metadata` 与
manifest，不猜名字和版本）、`gen-standalone.sh`（按 `exports` 生成驱动器，插件作者不用写
第二个程序）、`gen-embed.sh`（把插件写进宿主的内嵌位；宿主对「你是谁」一无所知）。

**没出 ② 就不许叫三形态**：`--no-host` 或找不到宿主时脚本以退出码 **3** 结束，
而不是 0 —— 「缺一项但退出码 0」是最容易被下游当成成功的那种谎。

## 为什么有这个仓库

`LandcBookmark` 当初是「第二个应用」，为了复用底座**复制了 1646 行**（改 68 行）。
第 3 个应用来临之前，真机验收抓出一条更硬的证据：手写的 `serve` 只认
`Content-Length`，而 Dart 客户端走 chunked —— 复制品会把同一个缺陷再带一遍。

判据不是「代码搬过来了」，是**「改一处只改一个文件」**：
改 kit 里的一处行为，应用侧 `git status` 必须是零条。

## 跑一遍

```bash
node tooling/gen-tokens.mjs          # contracts → dart tokens.g.dart + web tokens.css
node tooling/gen-tokens.mjs --check  # 只比对，漂移则 exit 1
node tooling/check-isolation.mjs     # 七条隔离/对账断言
node tooling/mutation-ui.mjs         # 9 条变异，证明上面那个不是摆设
node tooling/check-consumers.mjs     # 消费方有没有自己偷偷写 token

cd rust && cargo test --offline       # kit 契约，21 条
cd dart && flutter test               # UI 包，33 条
cd web  && npm test                   # Web 包，11 条（node --test，零依赖）
```

## 消费方现状（2026-12-12）

| 消费方 | 形态 | 状态 |
|---|---|---|
| `LandcNote` Flutter | `app_tokens.dart` 只转发 `landc_kit_ui` | **已迁**，47 条测试全绿，色值逐字不变 |
| `LandcNote` 桌面（单文件 HTML） | 不参与构建，`:root` 由断言锁死 | **已锁**，11 项 × 2 模式与 contracts 同值 |
| `LandcBookmark` 移动 | 仍自带 16 个色值 | **未迁**（私有验证仓，排在主产品之后） |
| `LandcXiAnHost` 桌面（React + vite） | 不参与本项目构建，`styles.css` 的 `:root` 由断言锁死 | **已锁**（2026-12-12 换水墨，D115）：11 项 × 2 模式同值；`:root` 外零裸色值、零旧变量 |

**注意「锁色值」不等于「用组件」**：`LandcXiAnHost` 现在和水墨同一套**色**，
但它的界面是 React 组件树，没有消费 `@landc/kit-ui` 的 8 个 DOM 构造器。
`web/` 的组件目前只有 `LandcBookmark` 之外的一个真实尽早消费者都没有 —— 这一点是
D114 留下的缺口，换主题没有把它补上。

依赖状态：应用以 **path 依赖**消费（`../LandcClientFrame/dart`、
`../LandcClientFrame/rust/kit-*`）。这意味着**本仓库还不能单独 clone 后构建应用**。
条件② 打勾前必须换 git 依赖或 vendor（D064）。
