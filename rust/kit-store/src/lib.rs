//! `kit-store` —— 应用无关的那一半数据平面。
//!
//! 三块：
//!
//! - [`persist`]：原子写、`.bak` 单代轮换、损坏恢复、写锁。全部泛型在
//!   [`persist::PersistStore`] 上，只要「整个库能序列化成一份 JSON」就能用。
//! - [`merge`]：三向合并（基准 / 内存 / 磁盘）。字段级裁决，删除优先。
//! - [`merge_stores`]：合并入口，`T` 是应用自己的整库类型。
//!
//! # 这一层不知道「书签」「笔记」「待办」
//!
//! 判据：kit 源码里出现应用实体名（除测试数据外）就是切错了边界。
//! 应用该写的是自己的 model + `store.rs`（业务方法），**不该再写一份**这里的任何东西。

pub mod merge;
pub mod persist;

pub use merge::{merge_stores, Conflict, ConflictKind, MergeReport, Side};
pub use persist::{
    file_stamp, load_or_bootstrap, lock_file, read_snapshot, save, trace, trace_ids, unlock_file,
    write_atomic, write_text_atomic, write_text_atomic_backup, FileStamp, PersistStore, WriteLock,
};
