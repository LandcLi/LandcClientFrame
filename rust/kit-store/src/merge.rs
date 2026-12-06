//! 三向合并（three-way merge）。
//!
//! ## 要解决的问题
//!
//! 桌面端（Tauri）和 CLI 可以同时打开同一份 `bookmark.json`。没有合并时，后写的一方拿
//! 自己内存里的整份快照直接覆盖文件，先写的那次修改就静默消失了 —— 这是最典型的
//! 「丢数据」事故，而且用户往往过很久才发现。
//!
//! ## 怎么合
//!
//! 用「上一次与磁盘对齐时的快照」当基准，分别算出双方各自改了什么，再合成一份：
//!
//! 1. **只有一方改动的字段** → 直接用那一方。绝大多数情况都走这条，等于零冲突。
//! 2. **双方都改且不一致** → 用该记录 `updated_at` 较晚的一方逐字段裁决
//!    （先按记录级别算一次谁更新，再用同一个结论裁决它内部的每个字段，
//!    避免同一条记录里出现「标题取 A、正文取 B」这种半新半旧）。
//! 3. **一方删除、另一方改动** → **删除优先**（tombstone 语义），并记一条冲突，
//!    让上层知道「有一次修改随删除一起消失了」。
//! 4. **一方新增** → 保留（双方各加一条，合并后两条都在）。
//!
//! ## 为什么能做到字段级
//!
//! 所有实体都带稳定 `id`，集合都是平铺数组，
//! 没有嵌套的树结构 —— 树关系表达成 `parent_id`，所以「合并一条记录的字段」
//! 就够用，不需要对齐子树。
//!
//! 合并结果会再走一遍应用自己的 `normalize()`，所以「某条记录指向的父记录被对方删了」
//! 这类跨记录不一致会自动回落，不需要在合并里特殊处理。
//!
//! **这一层不认识任何实体名**：它只在 `serde_json::Value` 上工作，最后一步才反序列化
//! 成调用方给的 `T`。唯一的约定是 `schema_version`（迁移版本号，永远取大值）。

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use kit_err::CoreResult;

/// 冲突裁决时站哪一边。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// 内存里的这份（正在写的这一方）
    Local,
    /// 磁盘上的那份（另一个进程写的）
    Disk,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Local => "本地",
            Side::Disk => "磁盘",
        }
    }
}

/// 冲突类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// 同一条记录的同一个字段，双方都改成了不同的值，最终取了 `winner` 那一边
    Field,
    /// 一方删除、另一方改动，最终按「删除优先」处理，`winner` 指删除方
    DeleteVsEdit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// 所在的集合名，如 `documents` / `tasks`
    pub collection: String,
    pub id: String,
    /// 冲突字段名；删除类冲突为空串
    pub field: String,
    pub kind: ConflictKind,
    pub winner: Side,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MergeReport {
    pub conflicts: Vec<Conflict>,
    /// 合并后从磁盘新增进来的记录数
    pub added: usize,
    /// 合并后按「删除优先」去掉的记录数
    pub removed: usize,
}

impl MergeReport {
    /// 磁盘没有被别人动过（或改动与本方完全不重叠时才算 clean）。
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty() && self.added == 0 && self.removed == 0
    }

    /// 给人看的一句话摘要，宿主可以直接打日志。
    pub fn summary(&self) -> String {
        if self.is_clean() {
            return "无需合并".to_string();
        }
        let mut parts = Vec::new();
        if self.added > 0 {
            parts.push(format!("并入 {} 条", self.added));
        }
        if self.removed > 0 {
            parts.push(format!("删除优先去掉 {} 条", self.removed));
        }
        if !self.conflicts.is_empty() {
            parts.push(format!("{} 处冲突", self.conflicts.len()));
        }
        parts.join("，")
    }
}

#[derive(Default)]
struct Ctx {
    collection: String,
    id: String,
    report: MergeReport,
}

impl Ctx {
    fn conflict(&mut self, field: &str, winner: Side) {
        self.report.conflicts.push(Conflict {
            collection: self.collection.clone(),
            id: self.id.clone(),
            field: field.to_string(),
            kind: ConflictKind::Field,
            winner,
        });
    }
}

/// 合并入口：`base` 是基准快照，`local` 是内存现状，`disk` 是磁盘现状。
///
/// 返回合并后的整库 `T`（**未** `normalize`，由调用方决定时机）和一份报告。
///
/// `T` 是应用自己的整库类型 —— 这一层只在 `Value` 上工作，最后一步反序列化回去。
/// 泛型化之前这里写死的是某个具体 Store，于是第二个应用只能复制整份文件（D057）。
pub fn merge_stores<T: DeserializeOwned>(
    base: &Value,
    local: &Value,
    disk: &Value,
) -> CoreResult<(T, MergeReport)> {
    let mut ctx = Ctx::default();
    let mut merged = merge_value(base, local, disk, Side::Local, "", &mut ctx);

    // 这不是「内容」，不能按谁更新来取：合并后倒退会让迁移版本号回退，一律取大值。
    // （曾经这里还有 `next_seq`：它是 id 的计数器，2026-11-28 因为「跨实例会撞 id」
    // 改成了 `毫秒_pid_进程内序号`，计数器不再落盘，这一行也随之删掉。）
    if let Value::Object(map) = &mut merged {
        take_max(map, "schema_version", local, disk);
    }

    let store: T = serde_json::from_value(merged)?;
    Ok((store, ctx.report))
}

fn merge_value(
    base: &Value,
    local: &Value,
    disk: &Value,
    prefer: Side,
    field: &str,
    ctx: &mut Ctx,
) -> Value {
    // 双方结果一样：没有分歧
    if local == disk {
        return local.clone();
    }
    // 本地没动 → 磁盘说了算
    if local == base {
        return disk.clone();
    }
    // 磁盘没动 → 本地说了算
    if disk == base {
        return local.clone();
    }

    match (base, local, disk) {
        (Value::Object(b), Value::Object(l), Value::Object(d)) => merge_object(b, l, d, prefer, ctx),
        (_, Value::Array(l), Value::Array(d)) if is_id_collection(l) && is_id_collection(d) => {
            let empty = Vec::new();
            let b = base.as_array().unwrap_or(&empty);
            merge_array(field, b, l, d, ctx)
        }
        // 叶子节点（标量 / 无 id 的数组）：只能整块选一边
        _ => {
            ctx.conflict(field, prefer);
            pick(prefer, local, disk)
        }
    }
}

fn merge_object(
    base: &Map<String, Value>,
    local: &Map<String, Value>,
    disk: &Map<String, Value>,
    prefer: Side,
    ctx: &mut Ctx,
) -> Value {
    let null = Value::Null;
    let mut out = Map::new();
    for key in union_keys(base, local, disk) {
        let b = base.get(&key).unwrap_or(&null);
        let l = local.get(&key).unwrap_or(&null);
        // 磁盘上是**旧格式**、整个键都不存在时，语义是「磁盘没改过这个字段」，
        // 用基准值顶上，而不是当成「值为 null」。
        //
        // 直接用 `unwrap_or(&null)` 会让输出变成 `"task_lists": null` 这类非法值：
        // `#[serde(default)]` 只对「键缺失」生效，对「键存在但值为 null」不生效，
        // 合并结果再反序列化就整份失败（v1 库升级后第一次写入即丢数据）。
        let d = disk.get(&key).unwrap_or(b);
        // 时间戳不是「内容」：双方都动过时按语义取（updated_at 取晚、created_at 取早），
        // 否则每次合并都会因为时间戳不同而多记一条无意义冲突。
        let v = if key == "updated_at" || key == "created_at" {
            merge_timestamp(&key, b, l, d)
        } else {
            merge_value(b, l, d, prefer, &key, ctx)
        };
        out.insert(key, v);
    }
    Value::Object(out)
}

fn merge_timestamp(key: &str, base: &Value, local: &Value, disk: &Value) -> Value {
    if local == disk || local == base {
        return disk.clone();
    }
    if disk == base {
        return local.clone();
    }
    match (local.as_i64(), disk.as_i64()) {
        (Some(l), Some(d)) => {
            let picked = if key == "created_at" { l.min(d) } else { l.max(d) };
            Value::from(picked)
        }
        _ => local.clone(),
    }
}

/// 字段级的 key 并集：本地原有顺序优先，再补基准和磁盘独有的键。
fn union_keys(
    base: &Map<String, Value>,
    local: &Map<String, Value>,
    disk: &Map<String, Value>,
) -> Vec<String> {
    let mut keys: Vec<String> = Vec::with_capacity(local.len() + 4);
    let mut seen = std::collections::HashSet::new();
    for m in [local, base, disk] {
        for k in m.keys() {
            if seen.insert(k.as_str()) {
                keys.push(k.clone());
            }
        }
    }
    keys
}

/// 集合层合并：记录按 `id` 对齐，逐条做三方合并。
fn merge_array(
    collection: &str,
    base: &[Value],
    local: &[Value],
    disk: &[Value],
    ctx: &mut Ctx,
) -> Value {
    let bmap = index_by_id(base);
    let dmap = index_by_id(disk);
    let lmap = index_by_id(local);
    let null = Value::Null;
    let mut out: Vec<Value> = Vec::with_capacity(local.len().max(disk.len()));

    let prev_collection = std::mem::replace(&mut ctx.collection, collection.to_string());

    // 1) 以本地顺序为骨架。数组顺序最终由 sort_order 决定，这里只保证不丢记录。
    for item in local {
        let Some(id) = id_of(item) else {
            out.push(item.clone());
            continue;
        };
        match (bmap.get(id), dmap.get(id)) {
            (_, Some(d)) => {
                let b = bmap.get(id).copied().unwrap_or(&null);
                out.push(merge_record(id, b, item, d, ctx));
            }
            (Some(b), None) => {
                // 磁盘上没有了：删除优先
                if **b != *item {
                    ctx.report.conflicts.push(Conflict {
                        collection: collection.to_string(),
                        id: id.to_string(),
                        field: String::new(),
                        kind: ConflictKind::DeleteVsEdit,
                        winner: Side::Disk,
                    });
                }
                ctx.report.removed += 1;
            }
            // 基准里没有、磁盘上也没有：这是本地新增的记录，必须留下
            (None, None) => out.push(item.clone()),
        }
    }

    // 2) 本地没有、磁盘有的：要么是对方新增，要么是本方删除
    for item in disk {
        let Some(id) = id_of(item) else {
            continue;
        };
        if lmap.contains_key(id) {
            continue;
        }
        match bmap.get(id) {
            None => {
                out.push(item.clone());
                ctx.report.added += 1;
            }
            Some(b) => {
                if **b != *item {
                    ctx.report.conflicts.push(Conflict {
                        collection: collection.to_string(),
                        id: id.to_string(),
                        field: String::new(),
                        kind: ConflictKind::DeleteVsEdit,
                        winner: Side::Local,
                    });
                }
                ctx.report.removed += 1;
            }
        }
    }

    ctx.collection = prev_collection;
    Value::Array(out)
}

/// 单条记录的三方合并。
///
/// 先按 `updated_at` 定出「谁更新」，再把这个结论作为该记录内所有字段冲突的裁决依据 ——
/// 这样同一条记录不会出现半新半旧的缝合结果。
fn merge_record(id: &str, base: &Value, local: &Value, disk: &Value, ctx: &mut Ctx) -> Value {
    let prefer = if updated_at(local) >= updated_at(disk) {
        Side::Local
    } else {
        Side::Disk
    };
    let prev_id = std::mem::replace(&mut ctx.id, id.to_string());
    let merged = merge_value(base, local, disk, prefer, "", ctx);
    ctx.id = prev_id;
    merged
}

fn pick(prefer: Side, local: &Value, disk: &Value) -> Value {
    match prefer {
        Side::Local => local.clone(),
        Side::Disk => disk.clone(),
    }
}

fn id_of(v: &Value) -> Option<&str> {
    v.get("id").and_then(Value::as_str)
}

fn updated_at(v: &Value) -> i64 {
    v.get("updated_at").and_then(Value::as_i64).unwrap_or(0)
}

/// 是否所有元素都是「带字符串 id 的对象」——只有这种数组才谈得上按记录对齐。
fn is_id_collection(items: &[Value]) -> bool {
    items.iter().all(|v| id_of(v).is_some())
}

fn index_by_id(items: &[Value]) -> BTreeMap<&str, &Value> {
    let mut map = BTreeMap::new();
    for item in items {
        if let Some(id) = id_of(item) {
            map.insert(id, item);
        }
    }
    map
}

fn take_max(out: &mut Map<String, Value>, key: &str, local: &Value, disk: &Value) {
    let l = local.get(key).and_then(Value::as_u64).unwrap_or(0);
    let d = disk.get(key).and_then(Value::as_u64).unwrap_or(0);
    out.insert(key.to_string(), Value::from(l.max(d)));
}
