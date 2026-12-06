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

// ---------------- 错误码（D069） ----------------

/// 六个码**写死**，不许改：它们是对外 ABI 的一部分，改一个就等于给所有薄壳换语义。
///
/// 这条断言的价值不在「跑得过」，在于**重排会红**。把 `Expired` 和 `Revoked`
/// 的位置对调（一个真实的、看起来无害的「整理代码」动作），下面就会失败。
#[test]
fn 六种拒因的码是稳定的数字_且互不相同() {
    use kit_ticket::DenyReason;

    let all = [
        (DenyReason::Malformed { detail: "x".into() }, 201u32),
        (DenyReason::Expired, 202),
        (DenyReason::Revoked, 203),
        (DenyReason::SubjectMismatch, 204),
        (DenyReason::NotCovered { resource: bookmark(), action: Action::Read }, 205),
        (DenyReason::Unavailable { detail: "x".into() }, 206),
    ];

    let mut seen = std::collections::HashSet::new();
    for (reason, expected) in &all {
        assert_eq!(reason.code(), *expected, "码被改了：{reason:?}");
        assert!(seen.insert(*expected), "码重复：{expected} 出现两次");
    }
    assert_eq!(seen.len(), 6);
}

#[test]
fn 码自带域信息_控制平面在_2xx_数据平面在_1xx() {
    use kit_ticket::DenyReason;

    let reasons = [
        DenyReason::Malformed { detail: "x".into() },
        DenyReason::Expired,
        DenyReason::Revoked,
        DenyReason::SubjectMismatch,
        DenyReason::NotCovered { resource: bookmark(), action: Action::Read },
        DenyReason::Unavailable { detail: "x".into() },
    ];
    for r in &reasons {
        let c = r.code();
        assert!((200..300).contains(&c), "票的码必须在 2xx 段，实际 {c}：{r:?}");
    }

    // 数据平面那一段由 kit-err 定义；这里只验**两段不重叠**，
    // 否则 C 侧拿一个码分不清该问哪一层。
    let core_codes = [
        kit_err::CoreError::NotFound("x".into()).code(),
        kit_err::CoreError::Invalid("x".into()).code(),
        kit_err::CoreError::Io("x".into()).code(),
        kit_err::CoreError::Decode("x".into()).code(),
    ];
    for c in core_codes {
        assert!((100..200).contains(&c), "core 的码必须在 1xx 段，实际 {c}");
        assert!(!(200..300).contains(&c), "两段重叠了：{c}");
    }
}

#[test]
fn 只有不可达可重试_过期与撤销要重签() {
    use kit_ticket::{Denied, DenyReason};

    // 「过期」与「不可达」的处置完全相反：前者重签，后者重试。
    // 挤成一个码会让 agent 去重试一张死票，或去重签一张本来好的票。
    let retry = Denied::new(DenyReason::Unavailable { detail: "db down".into() });
    assert!(retry.retryable);
    assert_eq!(retry.code(), 206);

    for reason in [
        DenyReason::Expired,
        DenyReason::Revoked,
        DenyReason::SubjectMismatch,
        DenyReason::Malformed { detail: "x".into() },
        DenyReason::NotCovered { resource: bookmark(), action: Action::Read },
    ] {
        let d = Denied::new(reason);
        assert!(!d.retryable, "只有 Unavailable 可重试，实际可重试：{:?}", d.reason);
    }
}

#[test]
fn denied_的码就是_reason_的码_薄壳可以只转发() {
    use kit_ticket::{Denied, DenyReason};

    let d = Denied::new(DenyReason::Expired);
    assert_eq!(d.code(), d.reason.code());
    assert_eq!(d.code(), 202);
}

// ---------------- Action 映射往返（D069 的「映射表第二份」） ----------------

#[test]
fn 每个_action_都能往返_且_as_str_互不相同() {
    use kit_ticket::Action;

    // 遍历而不是手列三个：手列等于在测试里再开一份定义。
    let mut names = std::collections::HashSet::new();
    for a in Action::all() {
        let s = a.as_str();
        assert_eq!(Action::from_str(s), Some(*a), "往返丢了：{s}");
        assert!(names.insert(s), "as_str 有重复，from_str 就会歧义：{s}");
    }

    // all() 漏一个变体时，上面那条照样绿（少测一个）。这条把「漏」变红：
    // Action 只有 3 个变体，加第 4 个就必须来这里改数字 —— **这是有意的不便**，
    // 因为它是唯一能让「忘记更新 all()」暴露出来的地方。
    assert_eq!(Action::all().len(), 3, "变体数变了，all() 与这条断言都要更新");
}

#[test]
fn 不认识的和大小写不符的一律拒绝() {
    use kit_ticket::Action;

    // 反向断言：不只验「对的能过」，还验「不该过的不过」。
    // 宽容解析会把签发方拼错的字（"Read"）静默变成一个合法权限。
    for bad in ["", "Read", "READ", " read", "read ", "share", "delete2", "删"] {
        assert_eq!(Action::from_str(bad), None, "不该被解析：{bad:?}");
    }
}

#[test]
fn action_的线上字符串与_serde_一致() {
    use kit_ticket::Action;

    // as_str 与 serde 的 rename_all = snake_case 是两条独立路径，
    // 对同一条票会产出两种字符串 —— 在这条断言之前没人核对过它们是否一致。
    for a in Action::all() {
        let via_serde = serde_json::to_value(a).unwrap();
        assert_eq!(via_serde.as_str(), Some(a.as_str()), "serde 与 as_str 不一致：{a:?}");
    }
}
