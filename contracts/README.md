# contracts/ — 跨语言唯一共享物

这个目录**只有 JSON**，没有代码、没有构建、没有 import。

## 为什么要有它

`LandcClientFrame` 同时供三种语言消费：Rust（`rust/`）、Dart/Flutter（`dart/`）、
TS/Web（`web/`）。三种语言**互不依赖构建**，但必须共用同一组语义。

共享的方式不是「互相引用」，而是**都读同一份数据**：

```
contracts/tokens.json      ──gen──▶  dart/lib/src/tokens.g.dart
                           ──gen──▶  web/src/tokens.css
contracts/components.json  ──check─▶  两种语言的组件集合必须一一对应
```

方向单一：`contracts → 语言`。任何语言都**不许反向写这个目录**，
也不许在这里放 `if (language == ...)` 这类分支。

## 三条纪律

1. **只放数据**。出现函数、构建配置、语言专属字段就是越界。
2. **生成物禁止手改**。改色改尺度只改 `tokens.json`，然后跑
   `node tooling/gen-tokens.mjs`。`check-isolation.mjs` 会断言生成物与源一致，
   手改过的生成物直接变红。
3. **组件表只声明语义**，不写实现细节（不写 px 布局、不写类继承链）。
   两种语言的实现可以完全不同，但**组件名、变体名、依赖的 token 名**必须相同。

## 谁在读它

| 读者 | 读什么 | 怎么读 |
|---|---|---|
| `tooling/gen-tokens.mjs` | `tokens.json` | 生成两种语言的 token 文件 |
| `tooling/check-isolation.mjs` | `tokens.json` + `components.json` | 对账：生成物是否漂移、组件是否齐、语言是否互相污染 |
| 人 | 两者 | 想知道「这个色叫什么、这个组件允许哪些变体」时唯一要翻的地方 |

应用代码**不读**这个目录。应用只依赖自己语言的包（`landc_kit_ui` / `@landc/kit-ui`）。
