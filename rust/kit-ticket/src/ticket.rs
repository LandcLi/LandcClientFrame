//! 票据：`05-protocol-v1.md` 的要素一（认证）、要素三（能力）、要素四（拒绝）。
//!
//! # 这一份从哪来，以及为什么是「库」不是「复制品」
//!
//! 这段代码原先在 `LandcNote/rust/core-note` 里，`LandcBookmark` 接手时整份复制
//! 了一遍（D057 量过：753 行）。复制而不是依赖的唯一原因写在 D057 硬边界 1：
//! `Resource` 是**闭合枚举**，而靠 feature flag 加变体会让「数据平面认识两个应用的
//! 资源」。
//!
//! D064 把那个原因去掉了：`Resource` 改成开放名（见下），于是这一份可以只有一份，
//! 白名单上移到**签发器**（谁有权签什么），不再靠「验签器认识哪些应用」。
//!
//! # 边界
//!
//! 这个模块**只验不签**。签发在控制平面（各应用自己的 issue，将来换成 Go 的
//! LandcSSO），两边不共用代码 —— 与 05 拒绝 HMAC 的理由同源：只要数据平面
//! 手里有签发能力，「数据平面不做授权判断」这条边界就从后门破了。
//!
//! # 能力从哪来
//!
//! [`VerifiedTicket`] 的构造函数是私有的，crate 外**只能**由
//! [`verify_ticket`] 得到；而 [`AuthContext::from_ticket`] 又要一张
//! `VerifiedTicket`，还要过一遍撤销表。所以「带票的身份」在类型上不可能绕过验签，
//! 也不需要宿主自觉 —— 忘不掉。
//!
//! 反过来，[`AuthContext::system`] 是**不需要票**的全权身份。这不是漏洞，是产品
//! 语义（单机可离线用），05 要素二写明 `Subject.ticket` 对 System 内部调用可为空。
//! 它挡不住本地进程，也不打算挡：要挡的是跨进程的 agent 调用方（MCP），那条路只能带票。

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 当前 unix 秒。票据里的 `issued_at` / `expires_at` 都用秒。
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------- 主体 ----------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    User,
    Agent,
    System,
}

/// 一次调用的主体。
///
/// `on_behalf_of` 与 `id` 并列进审计日志；两者不一致时由
/// [`VerifiedTicket::assert_subject`] 拒（`SubjectMismatch`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    pub kind: SubjectKind,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
}

impl Subject {
    pub fn system(id: impl Into<String>) -> Self {
        Self { kind: SubjectKind::System, id: id.into(), on_behalf_of: None }
    }

    /// 审计行：主体、代谁、以及这张票不是本地系统身份。
    pub fn audit_line(&self) -> String {
        match &self.on_behalf_of {
            Some(who) => format!("{:?}({}) on_behalf_of={who}", self.kind, self.id),
            None => format!("{:?}({})", self.kind, self.id),
        }
    }
}

// ---------------- 能力 ----------------

/// 资源名。**开放**，由各应用自己声明（`Resource::new("bookmark")`）。
///
/// # 为什么从闭合枚举改成开放名
///
/// 它原来是 `enum { Bookmark, Folder }`，于是第二个应用接进来只能**复制整份文件**
/// 再加两个变体（`LandcBookmark` 为此改了 46 行，见 D057 硬边界 1）。
/// 白名单该在**签发器**那一层（谁有权签什么），不在验签这一层 —— 验签只需要
/// 「这个名字是不是我想要的那个」。
///
/// **线上格式不变**：`#[serde(transparent)]`，序列化出来仍是一个 JSON 字符串
/// （`"bookmark"` / `"folder"`），旧票照样验得过。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Resource(String);

impl Resource {
    pub fn new(name: impl Into<String>) -> Self {
        Resource(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Resource {
    fn from(s: &str) -> Self {
        Resource::new(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Read,
    Write,
    Delete,
}

impl Action {
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Read => "read",
            Action::Write => "write",
            Action::Delete => "delete",
        }
    }

    /// 从线上字符串解析。**严格匹配**，不做大小写归一、不去空格。
    ///
    /// # 为什么必须有这个方法，而不是让调用方自己 match
    ///
    /// D069 实测过：一个 `extern "C"` 薄壳要解析 action，只能在薄壳里抄三个分支。
    /// 抄出来的东西编译得过、跑得对，但**它是第二份定义** —— kit 加第四个 action 时，
    /// 薄壳那份不知道（这里没有编译错误能提醒它），于是票里写着 `share`、
    /// 薄壳解析成 `None`、C 侧得到「参数错」，看起来像调用方传错了。
    /// 现在实到这里，[`as_str`](Self::as_str) 与它构成一对可往返的映射，
    /// 且有测试逐个变体验证往返无损。
    ///
    /// # 为什么不宽松（为什么不接受 `"Read"`）
    ///
    /// 这个字符串来自票据与 wire 报文，宽容解析会把「签发方拼写错了」静默变成
    /// 「一个合法的更小权限」。宁可返回 `None` 让调用方明确拒绝。
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Action::Read),
            "write" => Some(Action::Write),
            "delete" => Some(Action::Delete),
            _ => None,
        }
    }

    /// 全变体清单。给它存在的理由只有一个：**测试要能遍历**。
    /// 手工在测试里列三个变体，等于又开了一份定义。
    pub fn all() -> &'static [Action] {
        &[Action::Read, Action::Write, Action::Delete]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    pub resource: Resource,
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraints: Option<Constraints>,
}

/// 只此一个键（05 要素三）。出现在 `write`/`delete` 上整张票拒。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Constraints {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_after: Option<RelativeTime>,
}

/// 相对时间，形如 `-30d`。**不接受绝对时间戳**：时区与时钟漂移不进协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelativeTime {
    days: u32,
}

impl RelativeTime {
    pub fn days(days: u32) -> Self {
        Self { days }
    }

    pub fn as_days(&self) -> u32 {
        self.days
    }

    /// 下推成 `created_at >= cutoff` 用的毫秒时间戳（`created_at` 是毫秒）。
    pub fn cutoff_millis(&self, now_millis: i64) -> i64 {
        now_millis - i64::from(self.days) * 86_400_000
    }
}

impl fmt::Display for RelativeTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "-{}d", self.days)
    }
}

impl Serialize for RelativeTime {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("-{}d", self.days))
    }
}

impl<'de> Deserialize<'de> for RelativeTime {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        parse_relative(&raw).map_err(serde::de::Error::custom)
    }
}

/// 只认 `-<数字>d`。写成 `+30d` / `30` / `-1w` 一律拒 —— 协议里没有第二种写法。
pub fn parse_relative(raw: &str) -> Result<RelativeTime, String> {
    let bad = || format!("相对时间只接受 -<天>d 形如 \"-30d\"，收到 {raw:?}");
    let rest = raw.strip_prefix('-').ok_or_else(bad)?;
    let digits = rest.strip_suffix('d').ok_or_else(bad)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let days: u32 = digits.parse().map_err(|_| bad())?;
    Ok(RelativeTime { days })
}

// ---------------- 票据 ----------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub subject: Subject,
    pub capabilities: Vec<Capability>,
    pub issued_at: i64,
    /// v1 允许 `None`：长期票靠撤销表失效。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// 撤销表按它定位。
    pub nonce: String,
}

/// 验签通过、形状合法、且没过期的票。
///
/// 构造是私有的：crate 外只能经 [`verify_ticket`] 拿到。
#[derive(Debug, Clone)]
pub struct VerifiedTicket(Ticket);

impl VerifiedTicket {
    pub fn subject(&self) -> &Subject {
        &self.0.subject
    }

    pub fn nonce(&self) -> &str {
        &self.0.nonce
    }

    pub fn expires_at(&self) -> Option<i64> {
        self.0.expires_at
    }

    pub fn capabilities(&self) -> &[Capability] {
        &self.0.capabilities
    }

    /// 票覆盖不覆盖这次请求。
    ///
    /// 这里**只判资源类型 + 动作**，不求值 `constraints`（那是第 4 步的下推）。
    /// `constraints` 出现在非 `read` 动作上时再拒一次 —— `verify_ticket` 已经拒过，
    /// 这里是第二道闸：将来有人手写 `Ticket` 反序列化绕过入口时仍拦得住。
    pub fn allows(&self, resource: Resource, action: Action) -> Result<(), Denied> {
        for cap in self.0.capabilities.iter().filter(|c| c.resource == resource) {
            if !cap.actions.contains(&action) {
                continue;
            }
            if cap.constraints.is_some() && action != Action::Read {
                return Err(Denied::new(DenyReason::Malformed {
                    detail: format!(
                        "{} 的约束出现在 {} 动作上（规则 2：只允许 read）",
                        resource.as_str(),
                        action.as_str()
                    ),
                }));
            }
            return Ok(());
        }
        Err(Denied::new(DenyReason::NotCovered { resource, action }))
    }

    /// 本次调用声称代表 `acting_id`，问这张票答不答应。
    ///
    /// 只认两种：票的 `id`（以自己的身份劳动）或票的 `on_behalf_of`（代票上写的那个主体）。
    /// 其它一律 `SubjectMismatch`。
    ///
    /// # 为什么 `on_behalf_of` 必须在这里被认，而不是只审计
    ///
    /// 2026-11-29 之前这个函数只比 `id`，于是 `{agent, agent-a, on_behalf_of: user-b}`
    /// 这张票**永远无法以 `user-b` 的身份通过校验** —— 签发器能签、票里有、校验不认，
    /// `on_behalf_of` 从写进协议那天起就没生效过。当时没有调用方（CLI 没有 `--as`），
    /// 所以没暴露。加 `--as` 时立刻撞上。
    ///
    /// # 为什么这不等于「参数能扩权」
    ///
    /// `on_behalf_of` 是**票上**的字段，由控制平面签发并签名。`--as` 只能声明「我是票里
    /// 已经写好的某一个」，声明成第三个身份（`--as c`）直接拒。要代 C 操作，得去控制平面
    /// 申请一张 `on_behalf_of=c` 的新票 —— 命令行参数不扩大权限，只对齐审计。
    pub fn assert_subject(&self, acting_id: &str) -> Result<(), Denied> {
        let s = &self.0.subject;
        if s.id == acting_id || s.on_behalf_of.as_deref() == Some(acting_id) {
            return Ok(());
        }
        Err(Denied::new(DenyReason::SubjectMismatch))
    }

    /// 这张票对各资源的读边界（`created_at` 毫秒下界）。
    ///
    /// # 多条 capability 取并集，不是取交集
    ///
    /// 一张票可能同时有 `note:read` 和 `note:read?created_after=-7d`。两条都是「允许」，
    /// 所以合起来的允许范围是两者的**并集** = 更宽松的那条（`-30d` 比 `-7d` 宽）。
    /// 因此：只要有一条覆盖该 resource 的 read 没有约束，整条通道就**无边界**。
    /// 取交集会让「多申请一条权限反而缩小范围」，没人会这么设计。
    ///
    /// # 为什么不是「一次调用一次」
    ///
    /// 05 要素三的撤销是**每命令一次**（那是往返成本决定的）；这里是纯本地计算，
    /// 没有往返，所以按需算 —— 视图层每个方法调用时算一次。粒度是天，毫秒级抖动无影响。
    pub fn read_bounds(&self, resources: &[Resource], now_millis: i64) -> ReadBounds {
        ReadBounds::from_caps(&self.0.capabilities, resources, now_millis)
    }
}

/// 一个资源在一次读调用里的可见范围。
///
/// **三态必须在类型上分开。** 最初这里用的是 `Option<i64>`（`None` = 无边界），
/// 结果 `search` 出了个真洞：票里只有 `note:read`、没有 `task:read` 时，
/// 任务的 scope 是 `None`，被当成「无边界」→ 搜索照常返回任务命中。
/// 「未授权」和「无约束」的可观测行为完全不同（前者一条都不给，后者全给），
/// 挤进同一个 `None` 就必然出错。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadScope {
    /// 票不覆盖该资源的 read —— 一条都不该看见。
    Denied,
    /// 覆盖，且没有时间边界。
    All,
    /// 覆盖，但只到 `created_at >= floor`（毫秒）。
    ///
    /// `days` 是票上**写的**那个窗口（`-30d` 的 30），不是从 `floor` 反推的。
    /// 保留它有实际用途：`floor` 随调用时刻漂移，任何「把约束讲给调用方听」的输出
    /// 只要用绝对时间戳，两次调用的字节就不一样（2026-12-01 的 mcp 契约因此假红过一次，
    /// 两次 CLI 调用跨了整分钟边界）。相对形式才是稳定的，也才是用户能听懂的说法。
    Since { floor: i64, days: u32 },
}

impl Default for ReadScope {
    fn default() -> Self {
        // `ReadBounds::default()` 代表系统身份：全权。
        Self::All
    }
}

impl ReadScope {
    pub fn permits(&self, created_at: i64) -> bool {
        match self {
            ReadScope::Denied => false,
            ReadScope::All => true,
            ReadScope::Since { floor, .. } => created_at >= *floor,
        }
    }

    pub fn is_all(&self) -> bool {
        matches!(self, ReadScope::All)
    }
}

/// 一次读调用里各资源的可见范围。
///
/// 由 [`VerifiedTicket::read_bounds`] 求出；应用的读视图在返回前据此过滤。
/// 系统身份（[`ReadBounds::default`]）恒为全 [`ReadScope::All`]。
///
/// # 为什么是「按资源名查」，不是几个具名字段
///
/// 原来它是 `{ bookmarks: ReadScope, folders: ReadScope }` —— 字段名就是某个应用的
/// 实体名，第三个应用只能再改一遍结构体。改成按名字查之后，**应用传入自己声明的
/// 资源表**，kit 只负责按票算范围。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadBounds {
    /// 是否由票求出。`false` = 系统身份，全权。
    from_ticket: bool,
    scopes: Vec<(Resource, ReadScope)>,
}

impl ReadBounds {
    /// 手写一组范围。给**测试**与「视图层自己收窄」用：
    /// 不是每处范围都来自票（比如只读最近 N 天的页面视图）。
    ///
    /// 表里没有的资源按 [`ReadScope::Denied`] 处理 —— 与 `from_caps` 一致，
    /// 「没写」不等于「全给」。
    pub fn manual(scopes: impl IntoIterator<Item = (Resource, ReadScope)>) -> Self {
        ReadBounds {
            from_ticket: true,
            scopes: scopes.into_iter().collect(),
        }
    }

    /// 从票的能力表求出。**票没覆盖的资源是 [`ReadScope::Denied`]，不是 All。**
    pub fn from_caps(caps: &[Capability], resources: &[Resource], now_millis: i64) -> Self {
        ReadBounds {
            from_ticket: true,
            scopes: resources
                .iter()
                .map(|r| (r.clone(), scope_for(caps, r, now_millis)))
                .collect(),
        }
    }

    pub fn scope(&self, resource: Resource) -> ReadScope {
        if !self.from_ticket {
            return ReadScope::All;
        }
        self.scopes
            .iter()
            .find(|(r, _)| r == &resource)
            .map(|(_, s)| *s)
            .unwrap_or(ReadScope::Denied)
    }

    /// 全部无边界 = 与不带票看到的完全一致。测试用。
    pub fn is_unbounded(&self) -> bool {
        !self.from_ticket || self.scopes.iter().all(|(_, s)| s.is_all())
    }

    pub fn is_from_ticket(&self) -> bool {
        self.from_ticket
    }
}

/// 单一资源的范围求解。见 [`VerifiedTicket::read_bounds`] 的并集说明。
fn scope_for(caps: &[Capability], resource: &Resource, now_millis: i64) -> ReadScope {
    let mut found = false;
    let mut max_days: Option<u32> = None;
    for cap in caps.iter().filter(|c| &c.resource == resource && c.actions.contains(&Action::Read)) {
        found = true;
        match cap.constraints.as_ref().and_then(|c| c.created_after) {
            // 并集：只要有一条无约束，这条通道就没有边界。
            None => return ReadScope::All,
            // 取最大天数 = 最早 cutoff = 最宽的窗口。
            // 注意方向：`-7d` 的 cutoff 更晚（窗口更小），`-30d` 更早（窗口更大）。
            Some(rel) => max_days = Some(max_days.map_or(rel.as_days(), |d| d.max(rel.as_days()))),
        }
    }
    if !found {
        return ReadScope::Denied;
    }
    // `found` 为真时 `max_days` 一定是 `Some`：只有 `Some(rel)` 分支会设置它，
    // 而 `None` 分支直接 return 了。这里 unwrap 的前提就这两行，别再收窄。
    let days = max_days.unwrap_or(0);
    ReadScope::Since {
        floor: RelativeTime::days(days).cutoff_millis(now_millis),
        days,
    }
}

// ---------------- 拒绝 ----------------

/// 05 要素四的拒因，**六种**。
///
/// # 为什么是六种，不是草案写的七种
///
/// 草案列了七种（`NoTicket` / `Malformed` / `Expired` / `Revoked` /
/// `SubjectMismatch` / `NotCovered` / `ConstraintViolated`）。2026-11-29 补齐跨端
/// 断言时才发现，其中两种**在这套代码里从来没有产生者**：
///
/// - `NoTicket`：v1 的「不带票 = 本地系统身份、全权」（D017）让这条永远走不到。
///   真正「没带票却要票」的语义在 MCP 层表现为**启动失败**，不在拒绝回执里。
/// - `ConstraintViolated`：越界在集合上是「过滤掉」，在单条上是「找不到」——
///   后者是刻意的：说「存在但在边界外」等于泄露记录存在性。
///
/// 两个死变体已经删掉（D028）。留着它们的代价不是几行代码，是**每个读协议的人
/// 都以为存在这两种信号**，并且会照着它写出永远不触发的告警。
///
/// 所以这里的规矩是：**每一种都必须有产生者，且都在
/// `tooling/mcp-contract.sh` 里被跨端逐字节断言过**。加变体时那条枚举断言会红。
///
/// `Unavailable` 是对草案的修订，不是原七种之一：撤销表不可达时必须 **fail-closed**，
/// 而「暂不可用」和「已撤销」的处置不同（后者要重签，前者重试即可）。
/// 挤进 `Revoked` 会让 agent 去重签一张本来就好的票。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    /// 票格式错，含「约束出现在 write/delete 上」
    Malformed { detail: String },
    /// 票过期
    Expired,
    /// 已撤销
    Revoked,
    /// id 与 on_behalf_of 不一致
    SubjectMismatch,
    /// 票不覆盖这次请求
    NotCovered { resource: Resource, action: Action },
    /// 撤销表不可达 —— fail-closed，但值得重试
    Unavailable { detail: String },
}

impl DenyReason {
    /// 稳定的数字码。**只增不改**：已发布的数字永不重用、永不重排。
    ///
    /// # 为什么这个数字必须在 kit 里，而不是在调用方
    ///
    /// D069 实测过：一个 `extern "C"` 薄壳要在 C 侧给出原因码，只能在薄壳里
    /// `match` 六个变体 —— 编译得过、跑得对，但**数字语义的权威落到了薄壳里**。
    /// 换个人写另一份薄壳，完全可以把 `Expired` 定成 5、`NotCovered` 定成 2，
    /// 同一张票在两种 ABI 上报不同的码，而两边都不算错。
    ///
    /// 所以数字由这里定义，薄壳只转发。判据不是「有码」，是
    /// **「除本文件外没有任何地方定义这些数字」**。
    ///
    /// # 为什么从 2xx 开始
    ///
    /// 码要**自带域信息**，否则 C 侧拿到 `1` 分不清是「文件不存在」还是「票格式错」——
    /// `CoreError` 也在发码。分段后单看数字就知道该去问哪一层：
    ///
    /// | 段 | 域 |
    /// |---|---|
    /// | `0` | 成功 |
    /// | `1xx` | 数据平面（`CoreError`：文件 / 解码 / 参数） |
    /// | `2xx` | 控制平面（本函数：票与权限） |
    /// | `3xx` | 预留给宿主 / 加载器 |
    pub fn code(&self) -> u32 {
        match self {
            DenyReason::Malformed { .. } => 201,
            DenyReason::Expired => 202,
            DenyReason::Revoked => 203,
            DenyReason::SubjectMismatch => 204,
            DenyReason::NotCovered { .. } => 205,
            DenyReason::Unavailable { .. } => 206,
        }
    }

    /// 该不该重试。`Unavailable` 重试即可；`Expired` / `Revoked` 要重签。
    ///
    /// 这是 `code()` 之外唯一能让调用方**不看字符串**就分支的维度 ——
    /// 「过期」与「不可用」的处置完全相反，挤进一个码会让 agent 重试一张死票。
    pub fn retryable(&self) -> bool {
        matches!(self, DenyReason::Unavailable { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Denied {
    pub reason: DenyReason,
    /// 两端日志对齐用。不是安全边界，不含任何票内容。
    pub request_id: String,
    pub retryable: bool,
}

static REQ_SEQ: AtomicU64 = AtomicU64::new(0);

fn next_request_id() -> String {
    let n = REQ_SEQ.fetch_add(1, Ordering::Relaxed);
    let micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    format!("req-{micros:x}-{n:x}")
}

impl Denied {
    pub fn new(reason: DenyReason) -> Self {
        let retryable = reason.retryable();
        Self { reason, request_id: next_request_id(), retryable }
    }

    /// 转发 `reason.code()`。**不要在别处再写一份映射** —— 见 `DenyReason::code` 的注释。
    pub fn code(&self) -> u32 {
        self.reason.code()
    }
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match &self.reason {
            DenyReason::Malformed { detail } => format!("票据格式错误：{detail}"),
            DenyReason::Expired => "票据已过期（该重签）".to_string(),
            DenyReason::Revoked => "票据已被撤销（该重签）".to_string(),
            DenyReason::SubjectMismatch => "票据主体与请求主体不一致".to_string(),
            DenyReason::NotCovered { resource, action } => {
                format!("票据不覆盖 {}:{}（该申请权限）", resource.as_str(), action.as_str())
            }
            DenyReason::Unavailable { detail } => format!("撤销状态不可达（已按拒绝处理）：{detail}"),
        };
        write!(f, "{msg} [{}]", self.request_id)
    }
}

// ---------------- 验签 ----------------

/// 验签能力的最小接口。
///
/// 做成 trait 而不是直接调 ed25519：`core-note` 的默认构建不带密码学依赖
/// （Flutter 的 `.so` 体积贵），启用 `ed25519` feature 才有实现。
pub trait SignatureVerifier {
    fn verify(&self, message: &[u8], signature: &[u8]) -> bool;
}

/// 解析 + 验签 + 形状校验 + 过期。撤销**不在**这里（见 [`AuthContext::from_ticket`]）。
pub fn verify_ticket(
    raw: &str,
    verifier: &dyn SignatureVerifier,
    now_secs: i64,
) -> Result<VerifiedTicket, Denied> {
    let malformed = |detail: String| Denied::new(DenyReason::Malformed { detail });

    let (payload_b64, sig_b64) = raw
        .split_once('.')
        .ok_or_else(|| malformed("票据必须是 base64url(payload).base64url(sig) 两段".into()))?;
    if payload_b64.is_empty() || sig_b64.is_empty() {
        return Err(malformed("票据的两段都不能为空".into()));
    }
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|e| malformed(format!("payload 不是 base64url：{e}")))?;
    let sig = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|e| malformed(format!("签名不是 base64url：{e}")))?;

    if !verifier.verify(&payload, &sig) {
        return Err(malformed("签名验证失败".into()));
    }

    let ticket: Ticket = serde_json::from_slice(&payload)
        .map_err(|e| malformed(format!("payload 不是合法的票：{e}")))?;

    if ticket.subject.id.trim().is_empty() {
        return Err(malformed("subject.id 不能为空".into()));
    }
    if ticket.nonce.trim().is_empty() {
        return Err(malformed("nonce 不能为空（撤销表靠它定位）".into()));
    }
    if ticket.issued_at > now_secs + 300 {
        // 允许 5 分钟时钟漂移。超过就不是漂移了，是签错了或改过 payload。
        return Err(malformed(format!(
            "issued_at={} 比当前时间还晚 5 分钟以上",
            ticket.issued_at
        )));
    }

    // 规则 2：约束只允许出现在 read 上，否则整张票拒。
    for cap in &ticket.capabilities {
        if cap.constraints.is_some() {
            if let Some(bad) = cap.actions.iter().find(|a| **a != Action::Read) {
                return Err(malformed(format!(
                    "{} 的约束出现在 {} 动作上（规则 2：只允许 read）",
                    cap.resource.as_str(),
                    bad.as_str()
                )));
            }
        }
    }

    if let Some(exp) = ticket.expires_at {
        if now_secs >= exp {
            return Err(Denied::new(DenyReason::Expired));
        }
    }

    Ok(VerifiedTicket(ticket))
}

// ---------------- 撤销 ----------------

/// 撤销表。
///
/// v1 同机部署：数据平面**每条命令入口**查一次（05 要素三）。实现里不许缓存 ——
/// 缓存会把「1 秒内失效」变成「缓存过期才失效」，而那正是这条判据要防的事。
pub trait RevocationList {
    /// `Ok(true)` 已撤销；`Err` 不可达（调用方必须 fail-closed）。
    fn is_revoked(&self, nonce: &str) -> Result<bool, String>;
}

/// 空表。只给测试和不带票的宿主用；带票的路径必须给一个真表。
pub struct NoRevocations;

impl RevocationList for NoRevocations {
    fn is_revoked(&self, _nonce: &str) -> Result<bool, String> {
        Ok(false)
    }
}

/// 一行一个 nonce，`#` 开头是注释。
///
/// 文件**必须存在**：不存在说明控制平面没在跑，此时「没有撤销记录」不等于
/// 「没有被撤销」—— 所以返回 `Err`，由调用方 fail-closed 成 `Unavailable`。
pub struct FileRevocations {
    path: PathBuf,
}

impl FileRevocations {
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self { path: path.as_ref().to_path_buf() }
    }
}

impl RevocationList for FileRevocations {
    fn is_revoked(&self, nonce: &str) -> Result<bool, String> {
        let text = std::fs::read_to_string(&self.path)
            .map_err(|e| format!("读不到撤销表 {}：{e}", self.path.display()))?;
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .any(|l| l == nonce))
    }
}

// ---------------- ed25519 ----------------

#[cfg(feature = "ed25519")]
pub mod ed25519 {
    use super::SignatureVerifier;
    use ed25519_dalek::{Signature, VerifyingKey};

    /// 只持公钥。私钥不在这边，将来也不会。
    pub struct Verifier {
        key: VerifyingKey,
    }

    impl Verifier {
        pub fn from_bytes(bytes: &[u8; 32]) -> Result<Self, String> {
            VerifyingKey::from_bytes(bytes)
                .map(|key| Self { key })
                .map_err(|e| format!("公钥不合法：{e}"))
        }

        pub fn from_hex(hex: &str) -> Result<Self, String> {
            let bytes = decode_hex(hex)?;
            let arr: [u8; 32] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| format!("公钥必须是 32 字节（64 个 hex 字符），收到 {} 字节", bytes.len()))?;
            Self::from_bytes(&arr)
        }

        pub fn public_key_hex(&self) -> String {
            encode_hex(self.key.as_bytes())
        }
    }

    impl SignatureVerifier for Verifier {
        fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
            use ed25519_dalek::Verifier as _;
            let Ok(sig) = Signature::from_slice(signature) else {
                return false;
            };
            self.key.verify(message, &sig).is_ok()
        }
    }

    /// 一组公钥：轮换期新旧并列，**逐个试，任一通过即通过**。
    ///
    /// 为什么不是「票里带 `kid`」：payload 是跨语言字节对齐的契约（Go 签、Rust 验，
    /// `tests/go_ticket.rs` 里逐字节比对）。加一个字段要两端同时改、要给旧票兜底，
    /// 而且 **serde 默认忽略未知字段** —— 旧版数据平面读到带 `kid` 的新票不会报错，
    /// 只会用唯一那把钥匙验，验不过就报「签名验证失败」，而真正的原因是「它不知道
    /// 去挑哪把」。多持几把钥匙是单侧的：旧版读不懂多值语法会明确报「公钥不合法」，
    /// 回退也只是把串改回一把。**看得见的失败，比安静的正确答案更重要。**
    pub struct KeyRing {
        keys: Vec<Verifier>,
    }

    impl KeyRing {
        /// 从文本解析。逗号或换行分隔（同一个值会从命令行、环境变量、`@文件` 三条路
        /// 过来，文件里写换行更顺眼）；整行 `#` 开头算注释 —— 与撤销表同一种写法，
        /// 这两个东西会出现在同一份手写配置旁边。
        ///
        /// 两种错误要分开看：
        /// - **空项**（尾逗号、空行）跳过 —— 那是排版噪声。
        /// - **不合法的一把**整体失败并点名第几把 —— 跳过等于「某把钥匙悄悄失效」，
        ///   症状是「昨天能验的票今天不行」，而 stderr 上一个字都没有。
        pub fn from_text(s: &str) -> Result<Self, String> {
            let mut keys: Vec<Verifier> = Vec::new();
            let mut n = 0usize;
            for line in s.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                for field in line.split(',') {
                    let t = field.trim();
                    if t.is_empty() {
                        continue;
                    }
                    n += 1;
                    let v = Verifier::from_hex(t)
                        .map_err(|e| format!("第 {n} 把公钥不合法：{e}"))?;
                    // 同一把写两遍不改变语义，只多验一次。但「列表里有几把」这个
                    // 数字会骗人，所以按去重后算。
                    if !keys.iter().any(|k| k.key.as_bytes() == v.key.as_bytes()) {
                        keys.push(v);
                    }
                }
            }
            if keys.is_empty() {
                return Err("公钥列表是空的（至少一把，64 个 hex 字符）".into());
            }
            Ok(Self { keys })
        }

        pub fn len(&self) -> usize {
            self.keys.len()
        }

        pub fn is_empty(&self) -> bool {
            self.keys.is_empty()
        }
    }

    impl std::fmt::Debug for KeyRing {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            // 只报把数，不报钥匙本身：Debug 会被写进错误信息与测试断言，
            // 一串 64 字符的 hex 在里面只会把真正有用的那句挤掉。
            write!(f, "KeyRing({} keys)", self.keys.len())
        }
    }

    impl SignatureVerifier for KeyRing {
        fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
            // 顺序只影响快慢，不影响结果。一次 ed25519 验签是几十微秒，轮换期
            // 也就两三把 —— 为「先试最新那把」做排序不值得（而且会让行为依赖
            // 列表顺序，那种依赖没人会记得）。
            self.keys.iter().any(|k| k.verify(message, signature))
        }
    }

    fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
        let s = s.trim();
        if s.len() % 2 != 0 {
            return Err("hex 长度必须是偶数".into());
        }
        let mut out = Vec::with_capacity(s.len() / 2);
        let b = s.as_bytes();
        for i in (0..b.len()).step_by(2) {
            let hi = hex_val(b[i])?;
            let lo = hex_val(b[i + 1])?;
            out.push(hi << 4 | lo);
        }
        Ok(out)
    }

    fn hex_val(c: u8) -> Result<u8, String> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(format!("不是 hex 字符：{}", c as char)),
        }
    }

    fn encode_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }
}
