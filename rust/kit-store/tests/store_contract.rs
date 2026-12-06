//! kit-store 自己的契约：泛型合并 + 原子写 + 备份轮换 + 损坏恢复。
//!
//! 这些断言**不经过任何应用**。理由：搬到 kit 之后，应用的测试仍然会覆盖这些路径
//! （它们走 `re-export`），但「应用全绿」证明不了「kit 单独可用」—— 一个只想用
//! 数据平面、不写界面的项目应该能只用这个 crate。这是 D058「检查器要能自己验自己」
//! 的同一条判据。

use serde::{Deserialize, Serialize};

use kit_store::{load_or_bootstrap, merge_stores, save, PersistStore};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Item {
    id: String,
    title: String,
    updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Doc {
    schema_version: u32,
    items: Vec<Item>,
}

impl PersistStore for Doc {
    fn bootstrap() -> Self {
        Doc {
            schema_version: 1,
            items: vec![Item {
                id: "a1".into(),
                title: "初始".into(),
                updated_at: 1,
            }],
        }
    }
    fn normalize(&mut self) {}
    fn trace_summary(&self) -> String {
        format!("items={}", self.items.len())
    }
}

fn dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("kit-store-{tag}-{nanos}"));
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn merge_是泛型的_不认识的库类型也能合() {
    let base = Doc {
        schema_version: 1,
        items: vec![
            Item {
                id: "a1".into(),
                title: "旧标题".into(),
                updated_at: 10,
            },
            Item {
                id: "a2".into(),
                title: "第二条".into(),
                updated_at: 10,
            },
        ],
    };
    let mut local = base.clone();
    local.items[0].title = "本地改的".into();
    let mut disk = base.clone();
    disk.items[1].title = "磁盘改的".into();

    let (merged, report): (Doc, _) = merge_stores(
        &serde_json::to_value(&base).unwrap(),
        &serde_json::to_value(&local).unwrap(),
        &serde_json::to_value(&disk).unwrap(),
    )
    .unwrap();

    // 两边的改动都要在：单方改动的字段直接取那一方。
    assert_eq!(merged.items[0].title, "本地改的");
    assert_eq!(merged.items[1].title, "磁盘改的");
    assert!(report.is_clean(), "两边改的不是同一条，不该有冲突");
}

#[test]
fn 同一条双方都改_取_updated_at_更新的那方_并记冲突() {
    let base = Doc {
        schema_version: 1,
        items: vec![Item {
            id: "a1".into(),
            title: "旧".into(),
            updated_at: 10,
        }],
    };
    let mut local = base.clone();
    local.items[0].title = "本地较旧".into();
    local.items[0].updated_at = 11;
    let mut disk = base.clone();
    disk.items[0].title = "磁盘较新".into();
    disk.items[0].updated_at = 99;

    let (merged, report): (Doc, _) = merge_stores(
        &serde_json::to_value(&base).unwrap(),
        &serde_json::to_value(&local).unwrap(),
        &serde_json::to_value(&disk).unwrap(),
    )
    .unwrap();

    assert_eq!(merged.items[0].title, "磁盘较新");
    assert_eq!(report.conflicts.len(), 1, "同一条同字段双方都改，必须记一条冲突");
}

#[test]
fn schema_version_永远取大值_不按更新时间裁() {
    let base = Doc {
        schema_version: 1,
        items: vec![],
    };
    let mut local = base.clone();
    local.schema_version = 3;
    let disk = base.clone();

    let (merged, _): (Doc, _) = merge_stores(
        &serde_json::to_value(&base).unwrap(),
        &serde_json::to_value(&local).unwrap(),
        &serde_json::to_value(&disk).unwrap(),
    )
    .unwrap();
    assert_eq!(merged.schema_version, 3);
}

#[test]
fn 打开即建库_写完能读回_第二次写留下备份() {
    let d = dir("roundtrip");
    let p = d.join("doc.json");

    let mut doc: Doc = load_or_bootstrap(&p).unwrap();
    assert!(p.is_file(), "读一次也要留下文件（打开即建库）");
    assert_eq!(doc.items.len(), 1);

    doc.items.push(Item {
        id: "a2".into(),
        title: "新加的".into(),
        updated_at: 2,
    });
    save(&p, &doc).unwrap();
    let bak = p.with_extension("json.bak");
    assert!(bak.is_file(), "第一次写之后就该有 .bak");

    let reloaded: Doc = load_or_bootstrap(&p).unwrap();
    assert_eq!(reloaded.items.len(), 2);
    assert_eq!(reloaded.items[1].id, "a2");
}

#[test]
fn 主文件坏了_从备份恢复_只回退一代() {
    let d = dir("recover");
    let p = d.join("doc.json");

    let mut doc: Doc = load_or_bootstrap(&p).unwrap();
    doc.items.push(Item {
        id: "a2".into(),
        title: "这一代之后进备份".into(),
        updated_at: 2,
    });
    save(&p, &doc).unwrap(); // 现在 .bak = 1 条，主文件 = 2 条

    doc.items.push(Item {
        id: "a3".into(),
        title: "只能靠主文件记住".into(),
        updated_at: 3,
    });
    save(&p, &doc).unwrap(); // 现在 .bak = 2 条，主文件 = 3 条

    std::fs::write(&p, "{ 这不是 json".as_bytes()).unwrap();
    let recovered: Doc = load_or_bootstrap(&p).unwrap();

    // `.bak` 只留一代（D059 记过这件事：只写过一次时它是空库）。
    // 所以恢复的期望是「上一代」，不是「最新」—— 断言写死这一点，
    // 免得日后有人把「回退一代」当成 bug 去修。
    assert_eq!(recovered.items.len(), 2, "应当救回上一代，而不是退化成空库");
    assert_eq!(recovered.items[1].id, "a2");
    assert!(
        p.is_file() && !std::fs::read(&p).unwrap().starts_with(b"{ "),
        "救回来之后主文件要被修好"
    );
}
