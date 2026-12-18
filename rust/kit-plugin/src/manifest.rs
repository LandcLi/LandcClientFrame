// manifest 类型定义与校验（协议核心：宿主信任的第一个文件）
// ABI v3：permissions 从 Vec<String> 升级为结构化对象，支持 own/whitelist 两级权限。
// 旧数组格式（["storage","network","notification"]）仍兼容，会迁移映射到新结构。

use serde::{Deserialize, Serialize};

/// 旧 ABI v2 已知权限（迁移映射用）
pub const LEGACY_PERMISSIONS: &[&str] = &["network", "storage", "notification"];

/// 默认 ABI 版本（manifest 未声明 abi 时按 v2 处理）
pub const DEFAULT_ABI: u32 = 2;

/// 当前宿主实现的 ABI 版本
pub const HOST_ABI: u32 = 3;

/// 结构化权限声明：每个命名空间一组权限项
/// - "own" / "own_data_dir" — 限定在自己命名空间（数据目录/plugin.db）
/// - 显式条目（如 "https://api.github.com" / "read" / "write"）— 白名单
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    #[serde(default)]
    pub db: Vec<String>,
    #[serde(default)]
    pub fs: Vec<String>,
    #[serde(default)]
    pub http: Vec<String>,
    #[serde(default)]
    pub clipboard: Vec<String>,
    #[serde(default)]
    pub notify: Vec<String>,
    #[serde(default)]
    pub kv: Vec<String>,
    /// 跨插件调用白名单：可调用的目标插件 ID 列表
    /// permissions.plugin: ["landc.crypto", "landc.demo-echo"]
    /// host_call("plugin.call", {id:"landc.crypto", ...}) 时校验
    #[serde(default)]
    pub plugin: Vec<String>,
    /// UI 扩展点权限：插件可在宿主 UI 上注册元素（状态栏/面板/侧边栏/工具栏）
    /// - ["own"]  本插件命名空间内（推荐，最常用）
    /// - ["*"]    任意位置（一般不需要）
    /// - 显式列表 ["statusBar","panel"] 限定可注册的 UI 组件类型
    #[serde(default)]
    pub ui: Vec<String>,
}

impl Permissions {
    /// 检查命名空间下的某操作是否被授权
    /// ns: "db"/"fs"/"http"/"clipboard"/"notify"/"kv"/"plugin"/"ui"
    /// op: 操作名（如 "query"）或资源标识（如域名、路径、目标插件 id）
    pub fn allows(&self, ns: &str, op: &str) -> bool {
        let list = match ns {
            "db" => &self.db,
            "fs" => &self.fs,
            "http" => &self.http,
            "clipboard" => &self.clipboard,
            "notify" => &self.notify,
            "kv" => &self.kv,
            "plugin" => &self.plugin,
            "ui" => &self.ui,
            _ => return false,
        };
        if list.is_empty() {
            return false;
        }
        // own / own_data_dir 是宽匹配符
        if list.iter().any(|p| p == "own" || p == "own_data_dir") {
            return true;
        }
        // "*" 全通配（http 用）
        if list.iter().any(|p| p == "*") {
            return true;
        }
        // 列表有两种形状，不能一视同仁：
        //
        // - **op 维度**（db/fs/kv/clipboard/notify）：列表存的是操作名
        //   （`["read","write"]` / `["own"]`），要拿 op 去匹配。
        // - **资源维度**（http/plugin/ui）：列表存的是目标（域名 / 插件 id /
        //   组件类型），拿 op="get" 去匹配域名只会恒假。
        //
        // 这个区分原来漏了 http —— 于是 `permissions.http: ["*.github.com"]`
        // 的插件永远是 PERMISSION_DENIED，只有 `*` 和 `own` 能用。资源维度的
        // 具体校验在参数级（`perm::check` 里按 url/id/component 判）。
        if ns == "plugin" || ns == "ui" || ns == "http" {
            return true;
        }
        // 显式匹配（含 glob 风格 *.github.com）
        list.iter().any(|p| match_glob(p, op))
    }

    pub fn is_empty(&self) -> bool {
        self.db.is_empty() && self.fs.is_empty() && self.http.is_empty()
            && self.clipboard.is_empty() && self.notify.is_empty() && self.kv.is_empty()
            && self.plugin.is_empty() && self.ui.is_empty()
    }

    /// 权限分组视图：`[("fs", ["read","write"]), ...]`，**只含非空组**，
    /// 顺序固定（与 `perm::NAMESPACES` 一致）。
    ///
    /// 为什么不各宿主自己 `if !p.fs.is_empty()` 拼字符串：那样每多一个命名空间
    /// 就要改 N 处，而漏改**没有任何信号** —— 桌面装插件的确认框就曾漏掉 `ui`，
    /// 对着一个要往宿主界面上挂状态栏的插件显示「所需权限：（无）」。
    /// 一份实现在 core 里，测试才能对着 `perm::NAMESPACES` 逐项穷举。
    pub fn groups(&self) -> Vec<(&'static str, &Vec<String>)> {
        let all: [(&'static str, &Vec<String>); 8] = [
            ("db", &self.db),
            ("fs", &self.fs),
            ("http", &self.http),
            ("clipboard", &self.clipboard),
            ("notify", &self.notify),
            ("kv", &self.kv),
            ("plugin", &self.plugin),
            ("ui", &self.ui),
        ];
        all.into_iter().filter(|(_, v)| !v.is_empty()).collect()
    }

    /// 给人看的一句话权限摘要（桌面安装确认框、日志、界面提示共用）。
    ///
    /// 形如 `fs:{read,write}、ui:{statusBar}`；一条都没有时返回「（无）」。
    /// 措辞不属于界面：这里只负责「声明了哪些」，要不要翻译成
    /// 「文件系统：只读」是界面的自由。
    pub fn summary(&self) -> String {
        let parts: Vec<String> = self
            .groups()
            .into_iter()
            .map(|(ns, items)| format!("{ns}:{{{}}}", items.join(",")))
            .collect();
        if parts.is_empty() {
            "（无）".to_string()
        } else {
            parts.join("、")
        }
    }

    /// UI 扩展点的**组件级**校验。
    ///
    /// 为什么不能只用 `allows("ui", "panel.create")`：那条路径按命名空间判，
    /// 只要 `ui` 列表非空就放行 —— 于是 `ui: ["statusBar"]` 的插件也能注册
    /// panel / sidebar / toolbar。声明与执行必须对得上，所以单列一条：
    ///
    /// - `[]`            → 什么都不许注册
    /// - `["own"]`       → 允许（注册记录本来就带 plugin_id，天然限定在自己命名空间）
    /// - `["*"]`         → 允许
    /// - `["statusBar"]` → 只允许该组件（按组件名精确匹配）
    pub fn allows_ui_component(&self, component: &str) -> bool {
        self.ui
            .iter()
            .any(|p| p == "*" || p == "own" || p == component)
    }
}

/// 简单 glob：支持 * 通配符（前后缀匹配）
/// "*.github.com" 匹配 "api.github.com" / "www.github.com"
///
/// `pub` 是给 `perm` 用的：http 白名单匹配必须只有一份实现，
/// 闸门里再抄一遍正则就会「桌面放行的域名移动拒」。
pub fn match_glob(pattern: &str, value: &str) -> bool {
    if pattern == value {
        return true;
    }
    if pattern.starts_with("*.") {
        let suffix = &pattern[1..]; // ".github.com"
        return value.ends_with(suffix) && value.len() > suffix.len();
    }
    if pattern.ends_with(".*") {
        let prefix = &pattern[..pattern.len() - 1]; // "api."
        return value.starts_with(prefix);
    }
    false
}

/// 从 URL 里取出 host：`https://user:pw@api.github.com:443/x?y` → `api.github.com`。
///
/// 为什么必须单独一步：`permissions.http` 里写的是**域名模式**
/// （`"*.github.com"`），而 `host_call("http.get", {url})` 传的是**完整 URL**。
/// 直接拿模式比完整 URL，`"*.github.com".ends_with(".github.com")` 对
/// `"https://api.github.com/user"` 恒为假 —— 于是声明了域名也永远被拒。
///
/// 不是解析器：不做 punycode、不校验合法性。越界输入只会让 host 变成空串，
/// 而空串匹配不上任何白名单（fail-closed）。
pub fn host_of(url: &str) -> &str {
    let rest = match url.find("://") {
        Some(i) => &url[i + 3..],
        // 协议相对写法 `//host/path`（同一份 HTML 里两处都写得起）
        None => url.strip_prefix("//").unwrap_or(url),
    };
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    // userinfo@
    let rest = match rest.rfind('@') {
        Some(i) => &rest[i + 1..],
        None => rest,
    };
    // 端口：只认「最后一个冒号后面全是数字」，避免把 IPv6 的 ::1 切坏
    match rest.rfind(':') {
        Some(i) if !rest[i + 1..].is_empty() && rest[i + 1..].chars().all(|c| c.is_ascii_digit()) => {
            &rest[..i]
        }
        _ => rest,
    }
}

/// HTTP 白名单匹配。`pattern` 可以写域名模式（`*.github.com`）或完整前缀
/// （`https://api.github.com`），两种都支持，因为作者两种都会写。
pub fn http_allowed(patterns: &[String], url: &str) -> bool {
    let host = host_of(url);
    patterns.iter().any(|p| {
        if p == "*" {
            return true;
        }
        if p.contains("://") {
            // 带协议的写法按**域名相等**比，不能按字符串前缀：
            // `url.starts_with("https://api.github.com")` 会放过
            // `https://api.github.com.evil.com/x` —— 攻击者只要注册这个域名。
            let ph = host_of(p);
            return !ph.is_empty() && host == ph;
        }
        !host.is_empty() && match_glob(p, host)
    })
}

/// 这个插件被**编成独立应用**时，宿主那层壳怎么呈现（D125）。
///
/// 为什么由插件声明、由宿主判断，而不是打包器传参：
/// 同一个插件，装进宿主（① 形态）时不该白标 —— 那时它是宿主里的一个插件，用户还要
/// 看到别的插件；只有当它被**内嵌**进 exe（② 形态）时，它才是"这个应用"。
/// 所以判据是「本插件声明了 app」+「本插件是内嵌进来的」，两件事分别由插件与宿主掌握。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Presentation {
    /// 完整宿主：侧边栏、插件管理、从 zip 安装、宿主标识都在（① 形态的默认）
    #[default]
    Hosted,
    /// 白标：隐藏插件管理 / 安装入口 / 宿主标识，只留插件界面与设置（② 形态）
    App,
}

/// 宿主托管的 UI 组件**种类**（D152）。
///
/// 现在只有一种：`settings` —— 宿主按 `manifest.settings` 渲染的设置表单。
/// 以后可以扩（页面型托管视图等），但只认声明过的值，拼错就报错。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostedUiKind {
    /// 宿主渲染的设置页（条目来自 `manifest.settings`）
    Settings,
}

/// 托管 UI 组件贴在界面的哪个角（D152）—— 由插件作者声明，宿主/应用壳照此摆放。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostedUiPlacement {
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

impl Default for HostedUiPlacement {
    fn default() -> Self {
        HostedUiPlacement::TopRight
    }
}

/// 托管 UI 组件在哪种**形态**下显示（D152）。
///
/// 关键语义：作者只声明，不写代码判断「我现在是插件还是应用」——
/// 由载体按自己当前的形态过滤。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostedUiMode {
    /// 仅作为独立应用时显示（作为插件时不显示）
    App,
    /// 仅作为插件（装在宿主里）时显示
    Plugin,
}

fn default_hosted_show_in() -> Vec<HostedUiMode> {
    vec![HostedUiMode::App]
}

/// 一项宿主托管的 UI 组件声明（D152）。
///
/// 为什么放在 manifest 而不是插件 webui 里：同一份代码既可能被装在宿主里当插件，
/// 也可能被编译成独立应用；「这个入口在哪种形态出现、放在哪」是**界面意图**，
/// 应由声明表达，宿主/应用壳负责渲染与摆放，插件侧不写任何形态分支。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostedUiEntry {
    /// 组件 id（同插件内唯一）
    pub id: String,
    /// 种类（目前仅 settings）
    pub kind: HostedUiKind,
    /// 摆放位置（默认右上角）
    #[serde(default)]
    pub placement: HostedUiPlacement,
    /// 在哪些形态下显示（默认仅 app）
    #[serde(default = "default_hosted_show_in", rename = "showIn")]
    pub show_in: Vec<HostedUiMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    /// 下面三个在 `validate_manifest` 里都是**可选**（缺了给空值/0.0.0），
    /// 所以结构体上也必须可选 —— 否则同一个 manifest「能过校验、读不进来」，
    /// 直接 `from_str` 的地方（如 `list_installed`）会把它当成坏包。
    #[serde(default)]
    pub min_host_version: String,
    #[serde(default = "default_abi")]
    pub abi: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    pub icon: Option<String>,
    /// 结构化权限（v3）。若 manifest 用旧数组格式，迁移映射到此
    #[serde(default)]
    pub permissions: Permissions,
    /// 原始权限声明（仅用于显示/审计）
    #[serde(default, skip_serializing)]
    pub legacy_permissions: Vec<String>,
    /// 插件依赖：id → semver 约束（"^1.0.0" / "~1.0.0" / ">=1.0.0" / "1.0.0"）
    /// 加载时拓扑排序，依赖项先激活；版本不匹配拒绝激活
    #[serde(default)]
    pub dependencies: std::collections::HashMap<String, String>,
    pub platforms: Vec<String>,
    pub entry: String,
    pub binary: std::collections::HashMap<String, String>,
    /// `validate_manifest` 里缺省用 `ManifestCapabilities::default()`，
    /// 所以这里也必须可选（同一个理由：能过校验的 manifest 必须能被 serde 读进来）
    #[serde(default)]
    pub capabilities: ManifestCapabilities,
    /// 对外暴露的方法清单（其他插件可通过 plugin.call 调用）
    /// 用于详情页展示「其他插件可用接口」
    #[serde(default)]
    pub exports: Vec<ExportMethod>,
    /// 主页 URL（可选）
    #[serde(default)]
    pub homepage: Option<String>,
    /// 源码仓库 URL（可选）
    #[serde(default)]
    pub repository: Option<String>,
    /// 许可证标识（SPDX 短标识，如 "MIT" / "Apache-2.0"）（可选）
    #[serde(default)]
    pub license: Option<String>,
    /// 关键词（用于搜索、分类展示）
    #[serde(default)]
    pub keywords: Vec<String>,
    /// 分类（如 ["开发工具", "工具箱"]）
    #[serde(default)]
    pub categories: Vec<String>,
    /// 详细功能说明（多段文本，详情页展示）
    #[serde(default)]
    pub readme: Option<String>,
    /// 这把插件编成独立应用（② 形态）时，宿主外壳怎么呈现（D125）。
    /// 缺省 `hosted` = 不白标；只有「声明 app + 本插件是内嵌进来的」两条同时成立才白标，
    /// 所以把它装进别人的宿主（① 形态）时行为不变。
    #[serde(default)]
    pub presentation: Presentation,
    /// 宿主托管的 UI 组件声明（D152）：由宿主/应用壳渲染、按形态过滤、按 placement 摆放。
    /// 插件侧不写任何「当前是插件还是应用」的代码。
    #[serde(default, rename = "hostedUi")]
    pub hosted_ui: Vec<HostedUiEntry>,
    /// 独立窗口的默认尺寸（可选）。不声明 = 1024×720（历史默认）。
    #[serde(default)]
    pub window: Option<ManifestWindow>,
    /// 插件声明的设置项（D125）：**宿主渲染、宿主存储，插件只声明**。
    /// 放在 manifest 而不是运行时注册 —— 未加载的插件也应该能看到自己的设置项。
    #[serde(default)]
    pub settings: Vec<SettingItem>,
    /// 静态声明的面板（VSCode 终端 / 输出 风格，底部 dock 区域）
    /// 插件加载时宿主自动注册到 UiRegistry；运行时也可用 host_call("ui.panel.*") 动态增删
    #[serde(default)]
    pub panels: Vec<ManifestPanel>,
    /// 静态声明的侧边栏视图（VSCode Explorer / Search 风格，左侧活动栏入口）
    /// 插件加载时宿主自动注册到 UiRegistry；运行时也可用 host_call("ui.sidebar.*") 动态增删
    #[serde(default)]
    pub sidebar_views: Vec<ManifestSidebarView>,
    /// 插件作者声明的「建议启动时自动加载」默认值（initial value）
    /// - true:  建议宿主启动即加载（如状态栏项、后台监听类需要常驻的插件）
    /// - false: 建议按需加载（用户主动打开窗口/调 invoke 时才加载）
    /// 未声明时默认 false（保守策略，避免 VSCode 那种"装越多越卡"）
    /// 用户可在详情页覆盖此值（写入 plugin-prefs.json，优先级高于本字段）
    #[serde(default)]
    pub auto_load: bool,
}

/// 独立窗口的默认尺寸（D127 体检产出）。
///
/// 原来窗口写死 1024×720。对只有列表的插件够，对「列表 + 编辑」的三栏界面偏窄
/// （三栏分下来编辑区只剩 574px）。尺寸属于**插件的界面意图**，该由插件声明。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestWindow {
    pub width: f64,
    pub height: f64,
}

/// 设置项的**类型**。只认这四种。
///
/// 为什么不给自由 JSON：宿主只渲染这四种控件，多一种就要多一套控件与校验；
/// 而"插件自己画设置界面"那条路在 D125 被否了 —— 它会在独立应用里造出两个设置入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    String,
    Number,
    Boolean,
    Select,
}

/// `select` 的一个选项。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

/// 插件声明的一个设置项。**只声明，不渲染** —— 渲染与存储都在宿主（D125）。
///
/// 为什么声明放在 manifest 而不是运行时注册：设置项是**静态契约**，它决定
/// 「这个插件有哪些可配置的东西」，宿主在插件还没加载时就要能画出来（未加载的插件
/// 也应该能看到设置）。运行时注册做不到这一点。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingItem {
    /// 存进 config.json 的键名（同插件内唯一）
    pub key: String,
    /// 显示名
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// 类型：决定宿主用哪个控件
    #[serde(rename = "type")]
    pub kind: SettingKind,
    /// 默认值；缺省由类型决定（"" / 0 / false / 第一个选项）
    #[serde(default)]
    pub default: serde_json::Value,
    /// `number` 的取值范围（含端点）
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    /// `select` 的候选项（`select` 必须非空 —— 或给 `optionsFrom`，D139）
    #[serde(default)]
    pub options: Vec<SettingOption>,
    /// `select` 的**动态**选项来源（D139）：一个方法名，宿主渲染设置页时调它，
    /// 取 `{items: [{value, label}]}` 替换静态 `options`。
    ///
    /// 静态 `options` 可有可无：没有时它是唯一来源；有则作为调用失败
    /// （插件没加载/报错）时的兜底。`value/label` 的键名与静态选项一致，
    /// 前端不用改 —— 宿主把动态结果填回 `options` 再给前端。
    #[serde(default, rename = "optionsFrom")]
    pub options_from: Option<String>,
}

/// manifest 中静态声明的面板（VSCode 终端 / 输出 风格）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestPanel {
    /// 面板 id（同 plugin 内唯一）
    pub id: String,
    /// tab 标题
    pub title: String,
    /// tab 图标（支持 $(icon-name) 语法）
    #[serde(default)]
    pub icon: String,
    /// 面板内容 HTML 文件相对路径（相对插件 webui 目录）
    /// 宿主读取 + 内联代理（同嵌入打开机制）
    pub entry: String,
    /// 默认高度（px），默认 280
    #[serde(default = "default_panel_height")]
    pub default_height: u32,
    /// 是否允许用户关闭（隐藏到 tab 消失），默认 true
    #[serde(default = "default_true")]
    pub can_close: bool,
    /// 是否允许最小化（高度收为 0，tab 保留），默认 true
    #[serde(default = "default_true")]
    pub can_minimize: bool,
    /// 注册后是否**直接显示**，默认 false。
    ///
    /// 默认 false 的理由是「装越多越乱」：声明了面板不等于现在就要占屏幕，
    /// 宿主以前把显示交给 `host_call("ui.panel.show")`。
    /// 但那条路有个死结 —— **面板不显示就不出现在 dock 上，用户没有任何入口去点**，
    /// 而插件在 `plugin_init_v3` 里调 show 时静态面板还没注册完（管理器的注册
    /// 发生在 `PluginLoader::load` 返回之后）。于是「声明了 panels」的插件在界面上
    /// 根本不存在，LandcNote 的窗口级验证就是这么撞上的。
    ///
    /// 所以给作者一个表达「装完就该看见」的地方；不声明仍是原来的懒显示。
    #[serde(default)]
    pub default_visible: bool,
}

fn default_panel_height() -> u32 { 280 }
fn default_true() -> bool { true }

/// manifest 中静态声明的侧边栏视图（VSCode Explorer / Search 风格）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestSidebarView {
    /// 视图 id（同 plugin 内唯一）
    pub id: String,
    /// 视图标题（侧边栏顶部显示）
    pub title: String,
    /// 活动栏图标（支持 $(icon-name) 语法）
    #[serde(default)]
    pub icon: String,
    /// 视图内容 HTML 文件相对路径（相对插件 webui 目录）
    pub entry: String,
    /// 显示顺序（活动栏从上到下，priority 越小越靠上）
    #[serde(default)]
    pub priority: i32,
}

/// 插件对外暴露的方法描述（详情页与跨插件调用文档用）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportMethod {
    /// 方法名（invoke 路由的 method）
    pub name: String,
    /// 简短描述
    #[serde(default)]
    pub description: String,
    /// 参数说明（JSON Schema 摘要或自由文本）
    #[serde(default)]
    pub params: String,
    /// 返回值说明（JSON Schema 摘要或自由文本）
    #[serde(default)]
    pub returns: String,
}

fn default_abi() -> u32 {
    DEFAULT_ABI
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ManifestCapabilities {
    #[serde(default)]
    pub settings_page: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ManifestError {
    pub message: String,
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "manifest 校验失败: {}", self.message)
    }
}

impl std::error::Error for ManifestError {}

impl ManifestError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { message: msg.into() }
    }
}

/// 当前平台标识（与 manifest.platforms / binary 的 key 对齐）
pub fn current_platform() -> &'static str {
    #[cfg(target_os = "windows")]
    { "win32" }
    #[cfg(target_os = "macos")]
    { "darwin" }
    #[cfg(target_os = "linux")]
    { "linux" }
    #[cfg(target_os = "android")]
    { "android" }
    #[cfg(target_os = "ios")]
    { "ios" }
}

/// 校验 manifest。通过返回规范化 manifest，失败返回 ManifestError
/// 设置项的静态校验（D125）。**只在这里校一次** —— 宿主渲染时不再判断
/// 「这个 select 有没有选项」「default 类型对不对」，否则同一份契约要校两遍，
/// 而且两遍不一致时没人知道该信谁。
fn validate_settings(items: &[SettingItem]) -> Result<(), ManifestError> {
    let mut seen = std::collections::BTreeSet::new();
    for it in items {
        if it.key.trim().is_empty() {
            return Err(ManifestError::new("settings[].key 不能为空"));
        }
        if !seen.insert(it.key.clone()) {
            return Err(ManifestError::new(format!("设置项 key 重复：{}", it.key)));
        }
        if !it.default.is_null() {
            let type_ok = match it.kind {
                SettingKind::String | SettingKind::Select => it.default.is_string(),
                SettingKind::Number => it.default.is_number(),
                SettingKind::Boolean => it.default.is_boolean(),
            };
            if !type_ok {
                return Err(ManifestError::new(format!(
                    "设置项 {} 的 default 与 type 不符",
                    it.key
                )));
            }
        }
        match it.kind {
            SettingKind::Select => {
                // D139：静态 options 与动态 optionsFrom 至少给一个。
                // 只给 optionsFrom 时 default 不在这里校（选项运行期才知道），
                // 宿主拿到动态选项后再决定 default 是否有效。
                let has_from = it
                    .options_from
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if it.options.is_empty() && !has_from {
                    return Err(ManifestError::new(format!(
                        "设置项 {} 是 select，必须有 options 或 optionsFrom",
                        it.key
                    )));
                }
                if !it.options.is_empty() {
                    if let Some(d) = it.default.as_str() {
                        if !it.options.iter().any(|o| o.value == d) {
                            return Err(ManifestError::new(format!(
                                "设置项 {} 的 default 不在 options 里",
                                it.key
                            )));
                        }
                    }
                }
            }
            SettingKind::Number => {
                if let (Some(lo), Some(hi)) = (it.min, it.max) {
                    if lo > hi {
                        return Err(ManifestError::new(format!(
                            "设置项 {} 的 min 大于 max",
                            it.key
                        )));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn validate_manifest(raw: &serde_json::Value, host_version: &str) -> Result<PluginManifest, ManifestError> {
    let obj = raw.as_object().ok_or_else(|| ManifestError::new("manifest 必须是 JSON 对象"))?;

    let id = obj.get("id").and_then(|v| v.as_str()).ok_or_else(|| ManifestError::new("id 缺失或非字符串"))?;
    if !is_valid_id(id) {
        return Err(ManifestError::new("id 必须形如 landc.demo-echo（小写字母/数字/./-）"));
    }

    let name = obj.get("name").and_then(|v| v.as_str()).ok_or_else(|| ManifestError::new("name 缺失"))?;
    let name = name.trim();
    if name.is_empty() {
        return Err(ManifestError::new("name 不能为空"));
    }

    let version = obj.get("version").and_then(|v| v.as_str()).ok_or_else(|| ManifestError::new("version 缺失"))?;
    if !semver_valid(version) {
        return Err(ManifestError::new("version 不是合法 semver"));
    }

    let min_host_version = obj.get("minHostVersion").and_then(|v| v.as_str()).unwrap_or("0.0.0");
    if !semver_valid(min_host_version) {
        return Err(ManifestError::new("minHostVersion 不是合法 semver"));
    }
    if !semver_gte(host_version, min_host_version) {
        return Err(ManifestError::new(format!("需要宿主 >= {min_host_version}，当前 {host_version}")));
    }

    let platforms = obj.get("platforms").and_then(|v| v.as_array()).ok_or_else(|| ManifestError::new("platforms 必须是数组"))?;
    let platforms: Vec<String> = platforms.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    if platforms.len() != obj.get("platforms").unwrap().as_array().unwrap().len() {
        return Err(ManifestError::new("platforms 必须是字符串数组"));
    }
    let platform = current_platform();
    if !platforms.iter().any(|p| p == platform) {
        return Err(ManifestError::new(format!("插件不支持当前平台 {platform}（支持: {}）", platforms.join(", "))));
    }

    let entry = obj.get("entry").and_then(|v| v.as_str()).ok_or_else(|| ManifestError::new("entry 缺失"))?;
    if entry.contains("..") {
        return Err(ManifestError::new("entry 非法（不得包含 ..）"));
    }

    let binary = obj.get("binary").and_then(|v| v.as_object()).ok_or_else(|| ManifestError::new("binary 必须是对象"))?;
    let bin_for_platform = binary.get(platform).and_then(|v| v.as_str()).ok_or_else(|| ManifestError::new(format!("binary 缺少当前平台 {platform} 的产物路径")))?;
    if bin_for_platform.is_empty() {
        return Err(ManifestError::new(format!("binary.{platform} 为空")));
    }
    let binary: std::collections::HashMap<String, String> = binary.iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
        .collect();

    let (permissions, legacy_perms) = parse_permissions(obj.get("permissions"));

    let capabilities = match obj.get("capabilities") {
        Some(serde_json::Value::Object(_)) => {
            serde_json::from_value(obj.get("capabilities").unwrap().clone()).unwrap_or_default()
        }
        _ => ManifestCapabilities::default(),
    };

    let description = obj.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let author = obj.get("author").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let icon = obj.get("icon").and_then(|v| v.as_str()).map(String::from);

    let abi = obj.get("abi").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_ABI as u64) as u32;
    if abi > HOST_ABI {
        return Err(ManifestError::new(format!("插件 ABI v{abi} 高于宿主 ABI v{HOST_ABI}")));
    }

    // 解析 dependencies：对象格式 {"landc.crypto": "^1.0.0"}
    let mut dependencies: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(deps_val) = obj.get("dependencies") {
        match deps_val {
            serde_json::Value::Object(deps_obj) => {
                for (dep_id, constraint_val) in deps_obj {
                    if !is_valid_id(dep_id) {
                        return Err(ManifestError::new(format!("dependencies 键无效: {dep_id}")));
                    }
                    let constraint = constraint_val.as_str()
                        .ok_or_else(|| ManifestError::new(format!("dependencies[{dep_id}] 必须是字符串")))?;
                    if !semver_constraint_valid(constraint) {
                        return Err(ManifestError::new(format!("dependencies[{dep_id}] 不是合法 semver 约束: {constraint}")));
                    }
                    dependencies.insert(dep_id.clone(), constraint.to_string());
                }
            }
            _ => return Err(ManifestError::new("dependencies 必须是对象")),
        }
    }

    // 解析 exports：方法清单（用于详情页展示）
    let mut exports: Vec<ExportMethod> = Vec::new();
    if let Some(exp_val) = obj.get("exports") {
        let exp_arr = exp_val.as_array()
            .ok_or_else(|| ManifestError::new("exports 必须是数组"))?;
        for item in exp_arr {
            let item_obj = item.as_object()
                .ok_or_else(|| ManifestError::new("exports[*] 必须是对象"))?;
            let name = item_obj.get("name").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new("exports[*].name 缺失"))?
                .to_string();
            if name.is_empty() {
                return Err(ManifestError::new("exports[*].name 不能为空"));
            }
            exports.push(ExportMethod {
                name,
                description: item_obj.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                params: item_obj.get("params").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                returns: item_obj.get("returns").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            });
        }
    }

    // 可选元数据
    let homepage = obj.get("homepage").and_then(|v| v.as_str()).map(String::from);
    let repository = obj.get("repository").and_then(|v| v.as_str()).map(String::from);
    let license = obj.get("license").and_then(|v| v.as_str()).map(String::from);
    let readme = obj.get("readme").and_then(|v| v.as_str()).map(String::from);
    let keywords = obj.get("keywords").and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let categories = obj.get("categories").and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();

    // 解析 panels：静态声明的底部 dock 面板
    let mut panels: Vec<ManifestPanel> = Vec::new();
    if let Some(pv) = obj.get("panels") {
        let arr = pv.as_array()
            .ok_or_else(|| ManifestError::new("panels 必须是数组"))?;
        for item in arr {
            let io = item.as_object()
                .ok_or_else(|| ManifestError::new("panels[*] 必须是对象"))?;
            let id = io.get("id").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new("panels[*].id 缺失"))?
                .to_string();
            if id.is_empty() {
                return Err(ManifestError::new("panels[*].id 不能为空"));
            }
            let title = io.get("title").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new(format!("panels[{id}].title 缺失")))?
                .to_string();
            let entry = io.get("entry").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new(format!("panels[{id}].entry 缺失")))?
                .to_string();
            if entry.contains("..") {
                return Err(ManifestError::new(format!("panels[{id}].entry 不得包含 ..")));
            }
            panels.push(ManifestPanel {
                id,
                title,
                icon: io.get("icon").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                entry,
                default_height: io.get("defaultHeight").and_then(|v| v.as_i64()).unwrap_or(280) as u32,
                can_close: io.get("canClose").and_then(|v| v.as_bool()).unwrap_or(true),
                can_minimize: io.get("canMinimize").and_then(|v| v.as_bool()).unwrap_or(true),
                default_visible: io.get("defaultVisible").and_then(|v| v.as_bool()).unwrap_or(false),
            });
        }
    }

    // 解析 sidebarViews：静态声明的左侧栏视图入口
    let mut sidebar_views: Vec<ManifestSidebarView> = Vec::new();
    if let Some(sv) = obj.get("sidebarViews") {
        let arr = sv.as_array()
            .ok_or_else(|| ManifestError::new("sidebarViews 必须是数组"))?;
        for item in arr {
            let io = item.as_object()
                .ok_or_else(|| ManifestError::new("sidebarViews[*] 必须是对象"))?;
            let id = io.get("id").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new("sidebarViews[*].id 缺失"))?
                .to_string();
            if id.is_empty() {
                return Err(ManifestError::new("sidebarViews[*].id 不能为空"));
            }
            let title = io.get("title").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new(format!("sidebarViews[{id}].title 缺失")))?
                .to_string();
            let entry = io.get("entry").and_then(|v| v.as_str())
                .ok_or_else(|| ManifestError::new(format!("sidebarViews[{id}].entry 缺失")))?
                .to_string();
            if entry.contains("..") {
                return Err(ManifestError::new(format!("sidebarViews[{id}].entry 不得包含 ..")));
            }
            sidebar_views.push(ManifestSidebarView {
                id,
                title,
                icon: io.get("icon").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                entry,
                priority: io.get("priority").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            });
        }
    }

    // 解析 autoLoad：插件作者声明的「建议启动时自动加载」默认值
    // 不声明 → false（保守策略，避免 VSCode 那种"装越多越卡"）
    let auto_load = obj.get("autoLoad").and_then(|v| v.as_bool()).unwrap_or(false);

    // 呈现形态（D125）：只认两个值，**拼错就报错**。
    // 静默退回 hosted 会让「我明明写了 app」变成「产物还是完整宿主」，且没有任何提示。
    let presentation = match obj.get("presentation") {
        None => Presentation::Hosted,
        Some(v) => match v.as_str() {
            Some("hosted") => Presentation::Hosted,
            Some("app") => Presentation::App,
            _ => {
                return Err(ManifestError::new(
                    "presentation 只能是 \"hosted\"（默认）或 \"app\"",
                ))
            }
        },
    };

    // 窗口尺寸（D127）：只做范围校验。太小会画出不可用的窗口，太大在 1366×768 的
    // 笔记本上直接超出屏幕 —— 这两种都算插件的错，要在装的时候就报出来。
    let window: Option<ManifestWindow> = match obj.get("window") {
        None => None,
        Some(v) => {
            let w: ManifestWindow = serde_json::from_value(v.clone())
                .map_err(|e| ManifestError::new(format!("window 格式不对：{e}")))?;
            if !(320.0..=4096.0).contains(&w.width) {
                return Err(ManifestError::new("window.width 必须在 320..4096"));
            }
            if !(200.0..=4096.0).contains(&w.height) {
                return Err(ManifestError::new("window.height 必须在 200..4096"));
            }
            Some(w)
        }
    };

    // 托管 UI 声明（D152）：只看形状与取值，渲染由载体负责。
    let hosted_ui: Vec<HostedUiEntry> = match obj.get("hostedUi") {
        None => Vec::new(),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| ManifestError::new("hostedUi 必须是数组"))?;
            let mut out: Vec<HostedUiEntry> = Vec::new();
            for item in arr {
                let e: HostedUiEntry = serde_json::from_value(item.clone())
                    .map_err(|e| ManifestError::new(format!("hostedUi 格式不对：{e}")))?;
                if e.id.trim().is_empty() {
                    return Err(ManifestError::new("hostedUi[].id 不能为空"));
                }
                if e.show_in.is_empty() {
                    return Err(ManifestError::new(format!("hostedUi[{}].showIn 不能为空", e.id)));
                }
                if out.iter().any(|x| x.id == e.id) {
                    return Err(ManifestError::new(format!("hostedUi id 重复：{}", e.id)));
                }
                out.push(e);
            }
            out
        }
    };

    // 设置项（D125）：声明式契约，宿主渲染。校验在这里做一次，
    // 之后宿主渲染时不必再猜"这个 select 有没有选项"。
    let settings: Vec<SettingItem> = match obj.get("settings") {
        None => Vec::new(),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| ManifestError::new(format!("settings 格式不对：{e}")))?,
    };
    validate_settings(&settings)?;

    Ok(PluginManifest {
        id: id.to_string(),
        name: name.to_string(),
        version: version.to_string(),
        min_host_version: min_host_version.to_string(),
        abi,
        description,
        author,
        icon,
        permissions,
        legacy_permissions: legacy_perms,
        dependencies,
        platforms,
        entry: entry.to_string(),
        binary,
        capabilities,
        exports,
        presentation,
        hosted_ui,
        homepage,
        repository,
        license,
        keywords,
        categories,
        readme,
        window,
        settings,
        panels,
        sidebar_views,
        auto_load,
    })
}

/// 解析 permissions 字段，支持新结构对象 + 旧数组格式（迁移映射）
/// 返回 (v3 结构化权限, 旧格式原始数组——仅用于显示)
fn parse_permissions(raw: Option<&serde_json::Value>) -> (Permissions, Vec<String>) {
    let Some(val) = raw else { return (Permissions::default(), Vec::new()) };
    match val {
        // 新格式：结构化对象
        serde_json::Value::Object(_) => {
            let perms = serde_json::from_value::<Permissions>(val.clone()).unwrap_or_default();
            (perms, Vec::new())
        }
        // 旧格式：数组 ["storage","network","notification"]
        serde_json::Value::Array(arr) => {
            let legacy: Vec<String> = arr.iter()
                .filter_map(|p| p.as_str().map(String::from))
                .collect();
            let perms = migrate_legacy_permissions(&legacy);
            (perms, legacy)
        }
        _ => (Permissions::default(), Vec::new()),
    }
}

/// 旧权限数组迁移到 v3 结构化权限
fn migrate_legacy_permissions(legacy: &[String]) -> Permissions {
    let mut p = Permissions::default();
    for perm in legacy {
        match perm.as_str() {
            "storage" => {
                // 旧 storage → kv.own + fs.own_data_dir
                if !p.kv.contains(&"own".to_string()) { p.kv.push("own".to_string()); }
                if !p.fs.contains(&"own_data_dir".to_string()) { p.fs.push("own_data_dir".to_string()); }
            }
            "network" => {
                // 旧 network → http.*
                if !p.http.contains(&"*".to_string()) { p.http.push("*".to_string()); }
            }
            "notification" => {
                if !p.notify.contains(&"show".to_string()) { p.notify.push("show".to_string()); }
            }
            _ => {} // 未知权限忽略（向后兼容）
        }
    }
    p
}

fn is_valid_id(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

fn semver_valid(v: &str) -> bool {
    // ^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$
    let mut parts = v.splitn(2, '-');
    let core = parts.next().unwrap_or("");
    let pre = parts.next();
    if core.split('.').filter(|s| s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty()).count() != 3 {
        return false;
    }
    match pre {
        None => true,
        Some(p) => !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'),
    }
}

pub fn semver_gte(a: &str, b: &str) -> bool {
    let pa: Vec<u32> = a.split('-').next().unwrap_or("").split('.').map(|s| s.parse().unwrap_or(0)).collect();
    let pb: Vec<u32> = b.split('-').next().unwrap_or("").split('.').map(|s| s.parse().unwrap_or(0)).collect();
    for i in 0..3 {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y { return x > y; }
    }
    true
}

/// 解析 semver（去掉 pre-release 部分，返回 (major, minor, patch)）
fn semver_parse(v: &str) -> Option<(u32, u32, u32)> {
    let core = v.split('-').next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 { return None; }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

/// 校验 semver 约束语法合法
/// 支持：`1.0.0` / `^1.0.0` / `~1.0.0` / `>=1.0.0` / `>1.0.0` / `<1.0.0` / `<=1.0.0` / `=1.0.0`
pub fn semver_constraint_valid(constraint: &str) -> bool {
    let c = constraint.trim();
    if c.is_empty() { return false; }
    // 取出前缀操作符 + 版本
    let (op, ver) = if let Some(rest) = c.strip_prefix("^") {
        ("^", rest.trim())
    } else if let Some(rest) = c.strip_prefix("~") {
        ("~", rest.trim())
    } else if let Some(rest) = c.strip_prefix(">=") {
        (">=", rest.trim())
    } else if let Some(rest) = c.strip_prefix("<=") {
        ("<=", rest.trim())
    } else if let Some(rest) = c.strip_prefix(">") {
        (">", rest.trim())
    } else if let Some(rest) = c.strip_prefix("<") {
        ("<", rest.trim())
    } else if let Some(rest) = c.strip_prefix("=") {
        ("=", rest.trim())
    } else {
        ("=", c)
    };
    let _ = op;
    semver_valid(ver)
}

/// 检查版本号是否满足约束
/// "^1.0.0" → >=1.0.0, <2.0.0
/// "~1.0.0" → >=1.0.0, <1.1.0
/// "1.0.0" / "=1.0.0" → ==1.0.0
/// ">=1.0.0" → >=1.0.0
pub fn semver_match(constraint: &str, version: &str) -> bool {
    let c = constraint.trim();
    // 复合约束（暂不支持空格分隔的复合，先支持单约束）
    let (op, ver) = if let Some(rest) = c.strip_prefix("^") {
        ("^", rest.trim())
    } else if let Some(rest) = c.strip_prefix("~") {
        ("~", rest.trim())
    } else if let Some(rest) = c.strip_prefix(">=") {
        (">=", rest.trim())
    } else if let Some(rest) = c.strip_prefix("<=") {
        ("<=", rest.trim())
    } else if let Some(rest) = c.strip_prefix(">") {
        (">", rest.trim())
    } else if let Some(rest) = c.strip_prefix("<") {
        ("<", rest.trim())
    } else if let Some(rest) = c.strip_prefix("=") {
        ("=", rest.trim())
    } else {
        ("=", c)
    };
    let v_parsed = match semver_parse(version) {
        Some(v) => v,
        None => return false,
    };
    let c_parsed = match semver_parse(ver) {
        Some(c) => c,
        None => return false,
    };
    match op {
        "^" => {
            // ^1.0.0 → >=1.0.0, <2.0.0
            // ^0.1.0 → >=0.1.0, <0.2.0  (0.x 锁 minor)
            // ^0.0.3 → >=0.0.3, <0.0.4  (0.0.x 锁 patch)
            let (cmaj, cmin, cpat) = c_parsed;
            let (vmaj, vmin, vpat) = v_parsed;
            let lower_ok = (vmaj, vmin, vpat) >= (cmaj, cmin, cpat);
            let upper_ok = if cmaj > 0 {
                (vmaj, vmin, vpat) < (cmaj + 1, 0, 0)
            } else if cmin > 0 {
                (vmaj, vmin, vpat) < (0, cmin + 1, 0)
            } else {
                (vmaj, vmin, vpat) < (0, 0, cpat + 1)
            };
            lower_ok && upper_ok
        }
        "~" => {
            let (cmaj, cmin, _) = c_parsed;
            let (vmaj, vmin, vpat) = v_parsed;
            let lower_ok = (vmaj, vmin, vpat) >= c_parsed;
            let upper_ok = (vmaj, vmin, vpat) < (cmaj, cmin + 1, 0);
            lower_ok && upper_ok
        }
        "=" => v_parsed == c_parsed,
        ">=" => (v_parsed) >= c_parsed,
        "<=" => (v_parsed) <= c_parsed,
        ">" => (v_parsed) > c_parsed,
        "<" => (v_parsed) < c_parsed,
        _ => false,
    }
}
