//! `kit-plugin` —— 插件与宿主之间的**契约**，插件作者唯一需要依赖的那一层。
//!
//! # 它解决什么
//!
//! 「用户只写插件代码，一条命令导出成插件 / 独立应用 / 模块导出」（D068）。
//! 要让它成立，用户必须有一份**可依赖的契约**，而不是反过来读宿主内部代码去猜。
//! 这一层就是那份契约：C ABI 函数签名、缓冲区协议、信封、错误码、manifest 结构。
//!
//! # 它不做什么
//!
//! - **不含** dlopen / 安装 zip / 授权落盘 —— 那是宿主运行时，Frame 不替宿主做。
//! - **不含平台专属字段**：一旦出现 `windowsOnly` 之类，说明它不再是零平台依赖，
//!   应拆成 core + 各端适配（见 D118 推翻条件）。
//!
//! # 两半
//!
//! - [`abi`]：宿主 ↔ 插件唯一的字节级协议（函数签名 / 缓冲区 / 信封 / 错误码）。
//! - [`manifest`]：manifest 的形状、校验、权限解析（纯 serde，无平台依赖）。

pub mod abi;
pub mod manifest;

pub use abi::{
    write_out, FnDispose, FnInitV2, FnInitV3, FnInvoke, HostBridge, HostCallFn, HostErrorCode,
    InvokeEnvelope, InvokeError, StaticAbi, INITIAL_BUF, MAX_BUF,
};
pub use manifest::{
    current_platform, validate_manifest, HostedUiEntry, HostedUiKind, HostedUiMode,
    HostedUiPlacement, ManifestError, ManifestPanel, ManifestSidebarView, Permissions,
    PluginManifest,
};

#[cfg(test)]
mod tests;
