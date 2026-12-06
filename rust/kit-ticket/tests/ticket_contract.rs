//! `kit-ticket` 自己的契约。
//!
//! 这一段替代了 D057 硬边界 1 ——「`Resource` 是闭合枚举，所以只能复制整份文件」。
//! 断言分两组：**线上格式不变**（旧票照样验得过），**新资源名不需要改库**。

use kit_ticket::{
    Action, AuthContext, Capability, Constraints, ReadBounds, ReadScope, RelativeTime, Resource,
};

fn bookmark() -> Resource {
    Resource::new("bookmark")
}

#[test]
fn 资源名的线上格式仍是裸字符串_旧票照样验得过() {
    let json = serde_json::to_string(&bookmark()).unwrap();
    assert_eq!(json, "\"bookmark\"", "改成 newtype 之后线上格式不能变");
    let back: Resource = serde_json::from_str("\"bookmark\"").unwrap();
    assert_eq!(back, bookmark());
}

#[test]
fn 库里没写过的新资源名也能解析_不必改库() {
    // 第 3 个应用出现时，这一条就是「不用再复制一份 ticket.rs」的依据。
    let r: Resource = serde_json::from_str("\"readlater\"").unwrap();
    assert_eq!(r.as_str(), "readlater");
    assert_ne!(r, bookmark());
}

#[test]
fn 票没覆盖的资源是_denied_不是_all() {
    let caps = vec![Capability {
        resource: bookmark(),
        actions: vec![Action::Read],
        constraints: None,
    }];
    let bounds = ReadBounds::from_caps(&caps, &[bookmark(), Resource::new("folder")], 1_700_000_000_000);

    assert_eq!(bounds.scope(bookmark()), ReadScope::All, "覆盖了且无约束 = 全给");
    assert_eq!(
        bounds.scope(Resource::new("folder")),
        ReadScope::Denied,
        "没覆盖 = 一条都不给。把它当 All 就是 D021 那个真洞"
    );
    // 连资源表里都没有的名字也必须 Denied —— 这一条是被变异逼出来的：
    // `scope()` 里原来写着 `unwrap_or(ReadScope::All)`，而上面的两条断言都撞不到它
    // （表里声明过的资源一定在 `scopes` 里，只是值可能是 Denied）。也就是说
    // 「查一个没声明过的资源」会拿到全权，而当时没有任何断言量到这条路径。
    assert_eq!(
        bounds.scope(Resource::new("从未在任何地方声明过")),
        ReadScope::Denied,
        "查表外资源拿到 All = 越权"
    );
    assert!(!bounds.is_unbounded());
}

#[test]
fn 系统身份恒全权() {
    let bounds = ReadBounds::default();
    assert_eq!(bounds.scope(Resource::new("从来没有人在票里写过它")), ReadScope::All);
    assert!(bounds.is_unbounded());
    assert!(!bounds.is_from_ticket());
}

#[test]
fn 出现窗口时取更宽的那条_并保留票上写的天数() {
    let caps = vec![
        Capability {
            resource: bookmark(),
            actions: vec![Action::Read],
            constraints: Some(Constraints {
                created_after: Some(RelativeTime::days(7)),
            }),
        },
        Capability {
            resource: bookmark(),
            actions: vec![Action::Read],
            constraints: Some(Constraints {
                created_after: Some(RelativeTime::days(30)),
            }),
        },
    ];
    let now = 1_700_000_000_000i64;
    let bounds = ReadBounds::from_caps(&caps, &[bookmark()], now);
    match bounds.scope(bookmark()) {
        ReadScope::Since { days, floor } => {
            assert_eq!(days, 30, "并集取更宽的那条：-30d 覆盖 -7d");
            assert_eq!(floor, RelativeTime::days(30).cutoff_millis(now));
        }
        other => panic!("应当是 Since，实际 {other:?}"),
    }
}

#[test]
fn 不带票的归属是共享常量_带票才是_on_behalf_of() {
    // 这一条守的是 D054：`subject_id()` 答「谁在调」，`owner()` 答「数据归谁」。
    let local = AuthContext::local();
    assert_eq!(local.owner(), kit_ticket::DEFAULT_LOCAL_OWNER);
    assert_eq!(local.subject_id(), "local");
    assert!(local.is_system());

    let as_user = AuthContext::local_as("u-1");
    assert_eq!(as_user.owner(), "u-1");
    assert!(as_user.owner_filter().is_none(), "系统身份不过滤，读得到全部");
}
