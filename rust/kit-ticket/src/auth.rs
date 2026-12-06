//! `AuthContext` —— 一次调用的主体身份：系统身份，或一张验过的票。
//!
//! 从 `LandcNote` → `LandcBookmark`（复制）→ 这里（唯一一份）。这一层与应用无关：
//! 它只回答三件事 —— 谁在调（`subject_id`）、数据归谁（`owner`）、这次能读多大范围
//! （`read_bounds`）。**它不认识任何实体。**
//!
//! 应用的读/写视图（`ReadView` / `WriteView`）留在应用里：那些是业务的过滤规则，
//! 上提就等于把业务搬进库。

use crate::ticket::{
    Action, Denied, DenyReason, ReadBounds, Resource, RevocationList, Subject, VerifiedTicket,
};

/// 不带票的本地写入归属谁。
///
/// 这个值必须是**共享的**：三个应用对「没有身份时写进去的 owner 是谁」得是同一个答案，
/// 否则「同一份数据被两个应用看到」这件事在 owner 上就对不齐。
pub const DEFAULT_LOCAL_OWNER: &str = "u-1";

/// 一次调用的主体身份：系统身份，或一张验过的票。
#[derive(Debug, Clone)]
pub struct AuthContext {
    subject: Subject,
    ticket: Option<VerifiedTicket>,
    local_owner: String,
}

impl AuthContext {
    /// 本地宿主的全权身份。**不需要票** —— 单机可离线用的产品语义（D017）。
    pub fn system(id: impl Into<String>) -> Self {
        Self {
            subject: Subject::system(id),
            ticket: None,
            local_owner: DEFAULT_LOCAL_OWNER.to_string(),
        }
    }

    pub fn local() -> Self {
        Self::system("local")
    }

    /// 本地宿主，但把写入归属改成本机某个主体。
    pub fn local_as(owner: impl Into<String>) -> Self {
        let mut ctx = Self::local();
        ctx.local_owner = owner.into();
        ctx
    }

    /// 带票身份。撤销检查就在这一句里，所以「每命令一次」是类型逼出来的。
    pub fn from_ticket(
        ticket: VerifiedTicket,
        revocations: &dyn RevocationList,
    ) -> Result<Self, Denied> {
        match revocations.is_revoked(ticket.nonce()) {
            Ok(false) => Ok(Self {
                subject: ticket.subject().clone(),
                ticket: Some(ticket),
                local_owner: DEFAULT_LOCAL_OWNER.to_string(),
            }),
            Ok(true) => Err(Denied::new(DenyReason::Revoked)),
            Err(detail) => Err(Denied::new(DenyReason::Unavailable { detail })),
        }
    }

    pub fn subject_id(&self) -> &str {
        &self.subject.id
    }

    /// 新记录归属谁：`on_behalf_of ?? subject.id`；系统身份用 `local_owner`。
    ///
    /// **这一句是隔离的全部**：`subject_id()` 答「谁在调」，`owner()` 答「数据归谁」。
    /// 合成一个字段会让代表用户干活的 agent 把记录写到自己名下（D054 的现场）。
    pub fn owner(&self) -> &str {
        match &self.ticket {
            Some(t) => {
                let s = t.subject();
                s.on_behalf_of.as_deref().unwrap_or(&s.id)
            }
            None => &self.local_owner,
        }
    }

    /// 读过滤用的归属。`None` = 不过滤（系统身份全权）。
    pub fn owner_filter(&self) -> Option<&str> {
        if self.is_system() {
            None
        } else {
            Some(self.owner())
        }
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn ticket(&self) -> Option<&VerifiedTicket> {
        self.ticket.as_ref()
    }

    pub fn is_system(&self) -> bool {
        self.ticket.is_none()
    }

    pub fn allows(&self, resource: Resource, action: Action) -> Result<(), Denied> {
        match &self.ticket {
            None => Ok(()),
            Some(t) => t.allows(resource, action),
        }
    }

    /// 本次调用声称代表 `acting_id`。不带票一律拒（系统身份没有「别人」可代）。
    pub fn assert_acting_as(&self, acting_id: &str) -> Result<(), Denied> {
        let Some(t) = &self.ticket else {
            return Err(Denied::new(DenyReason::SubjectMismatch));
        };
        t.assert_subject(acting_id)
    }

    /// 可见范围。`resources` 是**应用自己声明的资源表** —— kit 不认识它们，
    /// 只按票算每个名字对应多少范围。系统身份恒全权。
    pub fn read_bounds(&self, resources: &[Resource], now_millis: i64) -> ReadBounds {
        match &self.ticket {
            None => ReadBounds::default(),
            Some(t) => t.read_bounds(resources, now_millis),
        }
    }
}
