//! `kit-ticket` —— 应用无关的那一半控制平面（票的**验**这一侧）。
//!
//! - [`ticket`]：票结构、验签、能力、读范围、六种拒因、撤销表。
//! - [`auth`]：一次调用的主体身份，`owner() = on_behalf_of ?? subject.id`。
//!
//! # 不在这里的东西
//!
//! - **签发器**：各应用一份（`bookmark-issue` 之类）。签发是「谁有权签什么」，
//!   是控制平面的职责，不该躺进每个数据平面里。
//! - **读/写视图**：应用的业务过滤规则，留在应用里。

pub mod auth;
pub mod ticket;

pub use auth::{AuthContext, DEFAULT_LOCAL_OWNER};
pub use ticket::{
    now_secs, parse_relative, verify_ticket, Action, Capability, Constraints, Denied, DenyReason,
    FileRevocations, NoRevocations, ReadBounds, ReadScope, RelativeTime, Resource,
    RevocationList, SignatureVerifier, Subject, SubjectKind, Ticket, VerifiedTicket,
};

#[cfg(feature = "ed25519")]
pub use ticket::ed25519;
