//! JSON 文件持久化。
//!
//! 选 JSON 而不是 SQLite 的原因：这一层是可替换实现，先用最简方案把
//! 「一份 core，多端复用」的链路跑通；文件小、可读、易备份，日后换 sqlite
//! 只需替换本模块，`PersistStore` 的实现方对外接口不变。
//!
//! 写入采用「临时文件 + 备份轮换」，避免写到一半崩溃导致资料库损坏。
//!
//! 入口函数 [`load_or_bootstrap`] 是「打开或创建」语义：文件不存在就建库并落盘，
//! 因此**读一次也会留下文件**。详见该函数的文档。
//!
//! 多进程（桌面端 + CLI）会同时打开同一个文件，所以「读磁盘 → 三方合并 → 写回」
//! 这一整段必须在一把文件锁里完成，否则两个进程都读到旧快照、都写回去，
//! 合并也救不回后写覆盖先写的问题。锁是 `<库名>.lock` 这样的旁路文件，
//! 用 `O_EXCL` 创建；进程崩溃留下的陈旧锁超过 [`STALE_LOCK`] 会被自动回收。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use kit_err::{CoreError, CoreResult};



/// 能放进数据平面的存储。
///
/// 为什么抽这三个而不是「通用 CRUD」：`persist` 这一层承载的是**与业务无关、
/// 也最不该被重写一遍**的东西 —— 原子写、fsync、备份轮换、损坏恢复、
/// 载入时的锁内重判。抽走它们，第二个应用就不用把那 400 行连同它踩过的坑
/// （残留 `.tmp` 让库永久只读、主文件与备份同时消失的窗口）再踩一次。
///
/// 反过来说：**不抽业务**。应用 `store.rs` 里的实体 CRUD、层级规则、读视图转发
/// 都不上提 —— 那是蓝图里「抽出一堆谁都不好用的中间层」要防的东西（D056）。
pub trait PersistStore: Serialize + DeserializeOwned {
    /// 全新库（含默认记录之类的初始内容）。
    fn bootstrap() -> Self;
    /// 载入后修复：补默认记录、修悬空引用、升版本号。**必须幂等**。
    fn normalize(&mut self);
    /// 诊断追踪里的一行摘要，如 `items=3`。默认空串。
    fn trace_summary(&self) -> String {
        String::new()
    }
}

/// 写锁最长持有时间：持有超过这个时长还没释放，视为进程崩溃后遗留。
const STALE_LOCK: Duration = Duration::from_secs(10);

/// 诊断追踪：环境变量指向一个文件时，把加载分支与每次落盘的
/// 「磁盘 id 集合 / 写出 id 集合」追加进去。
///
/// 变量名取 `LANDCKIT_TRACE`，并**兼容旧名 `LANDCBM_TRACE`** —— 后者是这份代码还在
/// `LandcBookmark` 里时就有的，`tooling/concurrency-drill.sh` 与 `trace-report.mjs`
/// 都按旧名打开。改名是为了让 kit 不带应用前缀，保留旧名是为了让已有工具不用改。
pub fn trace(msg: &str) {
    let Ok(p) = std::env::var("LANDCKIT_TRACE")
        .or_else(|_| std::env::var("LANDCBM_TRACE"))
    else {
        return;
    };
    if p.is_empty() {
        return;
    }
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&p) {
        // 必须先拼成一行、再一次 write_all 写出。
        // 用 `writeln!(f, "{} pid={} {msg}", ...)` 时格式化会拆成多次写系统调用，
        // 多进程追加就会互相插进对方半行里（实际踩到：`pid=3000pid=7180 SAVE ...`）。
        let line = format!("{} pid={} {msg}\n", now_ms(), std::process::id());
        let _ = f.write_all(line.as_bytes());
    }
}

/// 从任意一份快照里取某个集合的 `id` 列表；取不到就返回空。
/// 只给 [`trace`] 的调用方拼日志用，不参与业务判断。
pub fn trace_ids(v: &Value, collection: &str) -> Vec<String> {
    v.get(collection)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.get("id").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 抢锁最长等待时间。正常写入是毫秒级，2 秒还没拿到只可能是真有另一个写者在跑。
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// 打开资料库：**打开或创建**。
///
/// 四种情形：
/// - 文件存在且可解析 → 直接读。
/// - 文件与 `.bak` 都不存在 → bootstrap 一份空库，**并立即落盘**。
/// - 主文件缺失但 `.bak` 在 → 从备份恢复内容，并把主文件补回去。
/// - 主文件损坏 → 试备份；都不可用就保留现场（另存 `.corrupt`）后报错，绝不静默清空。
///
/// 即：返回 `Ok` 时，`path` 一定已经存在于磁盘上。
///
/// # 后三条分支都在写锁里做
///
/// 它们都会写盘，而且判断依据（「文件在不在」）是别的进程会改的状态。锁外判断
/// 再写盘属于 TOCTOU：并发演练实测过它的后果 —— 一个进程在别人替换文件的瞬间
/// 启动，会把旧备份回灌成主文件、甚至建一个空库盖掉整份数据，而**所有进程退出码
/// 都是 0**。所以慢路径统一「先拿锁、再重判、才动手」。
///
/// 快路径（主文件可读）不拿锁：rename 是原子替换，读到的要么是旧版要么是新版，
/// 两份都是完整 JSON，不会读到半截。
///
/// # 副作用：只读用法也会创建文件
///
/// 第二条是「初始化契约」的要求：core 被打开之后，磁盘上就该有库，不能只存在内存里。
/// 代价是本函数**不再是只读的** —— 拿它去「探测库在不在」等于探测即创建。
///
/// 需要判断库是否存在，请自己看 [`file_stamp`] 或 `Path::exists()`；
/// 需要「不存在就什么都不做」的流程（备份、迁移、安装后自检），必须先判空再调用，
/// 不能靠本函数返回什么来区分。这条与 sqlite 的 `SQLITE_OPEN_CREATE` 语义一致。
pub fn load_or_bootstrap<T: PersistStore>(path: &Path) -> CoreResult<T> {
    // 「载入后必修复」由这一层保证，不交给调用方记得调。
    //
    // 这不是洁癖：`NoteCore::open` 原来自己在 load 之后调 `normalize()`，
    // 第二个应用照抄时极易漏掉 —— 而漏掉的表现是「旧数据能读出来，但默认记录没补、
    // 悬空引用没修」，看起来像数据坏了。**每条返回分支都要修复**，所以放在外层一次，
    // 而不是在下面四个 `return Ok(store)` 前面各写一遍（那种写法漏一条就少一条）。
    let mut store = load_raw::<T>(path)?;
    store.normalize();
    Ok(store)
}

fn load_raw<T: PersistStore>(path: &Path) -> CoreResult<T> {
    // 快路径：主文件可读就直接返回，不碰锁（绝大多数调用走这里）。
    if let Ok(store) = read_store::<T>(path) {
        trace(&format!("LOAD branch=main {}", store.trace_summary()));
        return Ok(store);
    }

    // 慢路径：读不到主文件。**必须在写锁里重新判断**，原因有两条：
    //
    // 1. 「文件在不在」是会被别人改的状态，锁外看一眼就下结论属于 TOCTOU；
    // 2. 下面两条分支**都会写盘**（把备份复制回去 / 建一个空库），而写盘必须有锁，
    //    否则会和另一个正在保存的进程互相覆盖。
    //
    // 2026-11-30 的并发演练里，40 个进程同时写一份库，丢了 1–5 条且全部退出码 0。
    // 追踪指认的直接原因就是这里：进程在别的写者替换文件的瞬间启动，锁外看到
    // 「主文件不在」，要么把旧备份回灌到主文件（退回旧版），要么 bootstrap 一个
    // 空库（最严重的一次把 31 条写成 0 条再写回 1 条）。
    let _lock = WriteLock::acquire(path)?;

    // 拿到锁后重读：刚才很可能只是撞上了别的进程的原子替换（现在替换已不可见，
    // 但保留这次重读，锁外那次失败也可能是因为文件正被写、随后就绪）。
    let first_err = match read_store::<T>(path) {
        Ok(store) => {
            trace(&format!("LOAD branch=main-after-lock {}", store.trace_summary()));
            return Ok(store);
        }
        Err(e) => e,
    };
    let backup = backup_path(path);

    // 主文件不在或已损坏：从备份恢复（此时持锁，不会与任何写者交叉）。
    if let Ok(store) = read_store::<T>(&backup) {
        trace(&format!("LOAD branch=backup-recopy {}", store.trace_summary()));
        fs::copy(&backup, path)?;
        return Ok(store);
    }

    // 主文件和备份都没有：才是真的全新资料库，bootstrap 一份空库并落盘。
    //
    // 「必须立刻落盘」是初始化契约：早先这里只返回内存里的空库、不写文件，于是
    // 「已初始化」只存在于内存中 —— 装完 App 打开一次、什么都没做，私有目录里空空如也，
    // 任何以「文件存在与否」判断库可用的调用方（CLI 首次只读、备份、迁移、安装后自检）
    // 都会把它当成从没初始化过。写失败就往上抛：连初始化都写不了盘，第一次写操作
    // 只会以更难懂的方式失败。
    if !path.exists() {
        let store = T::bootstrap();
        trace(&format!("LOAD branch=bootstrap {}", store.trace_summary()));
        // 已持锁，直接 write_atomic；走 save() 会二次抢锁把自己锁死。
        write_atomic(path, &store)?;
        return Ok(store);
    }

    // 主文件在、但内容坏了，备份也没救：保留现场再报错，绝不静默清空。
    let corrupt = path.with_extension("corrupt");
    let _ = fs::rename(path, &corrupt);
    // `first_err` 是 `CoreError`，它的 `Display` **自带分类前缀**（「数据解析失败：」）。
    // 直接把它拼进一个新的 `Decode` 会被外层 `Display` 再套一层，用户看到的是
    // 「数据解析失败：数据解析失败：expected value…」—— 这条分支是部署出错时用户
    // 看到的第一句话，值得说人话。所以 Decode 取内层原文；其它类型保留完整描述
    // （它们的措辞不是本函数能改写的）。
    let detail = match first_err {
        CoreError::Decode(m) => m,
        other => other.to_string(),
    };
    Err(CoreError::Decode(format!(
        "{detail}（原文件已另存为 {}）",
        corrupt.display()
    )))
}

fn read_store<T: DeserializeOwned>(path: &Path) -> CoreResult<T> {
    let raw = fs::read_to_string(path)?;
    if raw.trim().is_empty() {
        // 空文件不等于「新资料库」：新库压根不会有文件（文件不存在才走 bootstrap）。
        // 文件存在却为空，只可能是截断、掉电或磁盘写满，必须按损坏处理并交给上层试备份。
        // 早先这里直接返回空库，用户看到空库后随手新建一条，就会把唯一好备份也覆盖掉。
        return Err(CoreError::Decode("文件内容为空（疑似写入中断）".into()));
    }
    let store: T = serde_json::from_str(&raw)?;
    Ok(store)
}

/// 完整落盘（带锁）。给「不需要合并」的调用方用，例如测试与初始化。
///
/// 注意：`NoteCore::save` **不能**调这个函数 —— 它自己已经持有同一把锁，
/// 再进一次会把自己锁死。
pub fn save<T: PersistStore>(path: &Path, store: &T) -> CoreResult<()> {
    let _lock = WriteLock::acquire(path)?;
    write_atomic(path, store)
}

/// 原子写：临时文件 + 备份轮换，任何一步失败都不会让主文件消失或变成半截。
///
/// # 两处 fsync 才是「掉电安全」的全部含义
///
/// 没有它们，这套写法只挡**进程崩溃**，挡不住**整机掉电** —— 而本模块从第一版起
/// 就按掉电承诺（见 [`read_store`] 里「截断、掉电或磁盘写满」那段）：
///
/// 1. 临时文件写完要 `sync_all`。否则数据还在 page cache 里，`rename` 已经生效、
///    内容却没落盘，掉电后得到「文件在、内容是空或半截」—— 正是下面 `read_store`
///    要拦的那种损坏，只是拦的时候已经没救了。
/// 2. `rename` 之后要 sync 父目录。POSIX 下目录项变更的持久化靠它；少了这一步，
///    掉电后文件可能回退到旧名字（数据还在磁盘上，但下次打开会走「主文件缺失、
///    从 .bak 恢复」分支，白丢一次最新写入）。
///
/// 顺序不能换：**内容落盘 → 改目录项 → 目录项落盘**。
///
/// 代价是每次保存多一到两次同步写。用户保存是能感知的操作，几毫秒到几十毫秒
/// 完全无感；而丢数据是灾难。这个取舍与 D017（离线单机语义）同向：
/// 数据在本地，就得对本地断电负责。
pub fn write_atomic<T: PersistStore>(path: &Path, store: &T) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(store)?;
    let tmp = path.with_extension("json.tmp");

    // 上一次写失败留下的 `.tmp` 必须先清掉，否则这份库会变成**永久只读**。
    //
    // 实测（2026-12-01，30 MB 虚拟盘跑到满）：写满时 create 出来的 0 字节 `.tmp`，
    // 之后即使腾出空间，连 `open(O_TRUNC)` 都会被拒 —— EACCES(5)。Python 里同一句
    // `open(tmp, "wb")` 报的是 PermissionError，可见不是 Rust 特有行为，是文件停在了
    // 那个状态。手工删掉 `.tmp` 之后，同一条命令立刻成功。
    //
    // 后果有多严重：用户清掉一些文件、磁盘又有空间了，App 依然一次都存不进去，
    // 而且报的是「拒绝访问」—— 看起来像权限问题，实际是上一次磁盘满的余波。
    //
    // 能安全删除的前提：`write_atomic` 的所有调用方都持着 [`WriteLock`]
    // （`save` 与 `load_or_bootstrap` 都是），不会有另一个写者正在写同一个 tmp。
    let _ = fs::remove_file(&tmp);
    if let Err(e) = write_and_sync(&tmp, json.as_bytes()) {
        // 这次也失败了（磁盘满最典型），同样不能把半成品留在盘上。
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    // 备份轮换。**主文件这一步绝不能被移走、改名或删除。**
    //
    // 早先的写法是 `rename(path, .bak)` 再 `rename(tmp, path)`：两步之间 path
    // 不存在，而 `.bak` 已被先删掉，于是「主文件与备份同时不见」这个状态是真实
    // 存在过的窗口。另一个进程此刻启动，`load_or_bootstrap` 看到「什么都没有」，
    // 就会回灌旧备份、甚至 bootstrap 一个空库并写盘 —— 2026-11-30 的并发演练里，
    // 40 个进程写同一份库丢了 1–5 条，全部进程退出码 0，就是这条分支造成的。
    //
    // 现在用「硬链接保留上一版 + rename 原子替换」：
    // - `hard_link` 是 O(1)，不复制内容（大库也不会变慢），旧 inode 由 `.bak` 持有；
    // - `rename` 在 POSIX 是 rename(2)、在 Windows 是 MoveFileEx(REPLACE_EXISTING)，
    //   都是**原子替换**：任何读者只会看到「旧版」或「新版」，看不到缺失。
    //
    // 备份本身仍是尽力而为：它只是恢复用的第二条命，失败不能连累这次写入 ——
    // 主文件这一份是完整的新数据，用户的数据不靠 .bak 兜底。但**失败时不许把
    // 旧备份弄没**（2026-12-05 修），具体见 [`rotate_backup`]。
    if path.exists() {
        let backup = backup_path(path);
        // 空的主文件说明它本身已损坏，不能拿它顶掉可能还有效的旧备份；
        // 删掉它也不会丢数据（内容本来就是空的）。
        let healthy = fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false);
        if healthy {
            rotate_backup(path, &backup);
        } else {
            fs::remove_file(path)?;
        }
    }
    fs::rename(&tmp, path)?;
    sync_dir(path.parent());
    Ok(())
}

/// 原子写一份**任意文本**（不要求是 [`PersistStore`] 的 JSON 库）。
///
/// 与 [`write_atomic`] 同一套「tmp → fsync → rename → sync_dir」流程；
/// **不做 `.bak` 备份轮换** —— 备份是「整库」语义（一个库一份），
/// 插件自己的普通文件不该凭空多出 .bak。
///
/// 用途：宿主 `host_call` 的 `fs.write` 原子化（D144）——
/// 「tmp + rename」在这一层只有这一处实现，宿主不自己再写一份。
pub fn write_text_atomic(path: &Path, text: &str) -> CoreResult<()> {
    write_text_atomic_impl(path, text, false)
}

/// 与 [`write_text_atomic`] 同一套，但**写前轮换 `.bak`**（单代，`<名>.bak`）——
/// 和 [`write_atomic`] 的备份规则同一份（[`rotate_backup`]）：只有主文件存在且非空
/// 才轮换，空主文件直接删掉、不拿它顶掉可能有效的旧备份。
///
/// 用途：宿主 `fs.write` 的 `backup: true`（D148 —— note 的库要 .bak 恢复）；
/// 通用 fs 写默认**不带**（插件普通文件不该凭空多 .bak）。
pub fn write_text_atomic_backup(path: &Path, text: &str) -> CoreResult<()> {
    write_text_atomic_impl(path, text, true)
}

fn write_text_atomic_impl(path: &Path, text: &str, backup: bool) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);

    // 与 write_atomic 同一口径：上一次写失败留下的 .tmp 先清掉，别让它把这里变永久只读。
    let _ = fs::remove_file(&tmp);
    if let Err(e) = write_and_sync(&tmp, text.as_bytes()) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if backup && path.exists() {
        let bak = backup_path(path);
        let healthy = fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false);
        if healthy {
            rotate_backup(path, &bak);
        } else {
            fs::remove_file(path)?;
        }
    }
    fs::rename(&tmp, path)?;
    sync_dir(path.parent());
    Ok(())
}

/// 手动锁（不持 guard，显式 [`unlock_file`]）—— 给宿主 `host_call` 的 `fs.lock`（D148）：
/// 插件跨多次 host_call 持锁（拿锁 → 读/合并/写 → 放锁），不能靠 Rust 的 Drop。
///
/// 与 [`WriteLock`] 同一份实现（[`acquire_lock_file`]：O_EXCL 创建 `<名>.lock` +
/// stale 回收 + 短暂重试）。**同一进程内也互斥**（锁文件是文件系统级）。
pub fn lock_file(path: &Path) -> CoreResult<()> {
    acquire_lock_file(&lock_path(path))
}

/// 释放 [`lock_file`] 拿到的锁（删 `<名>.lock`；不存在不算错）。
pub fn unlock_file(path: &Path) {
    let _ = fs::remove_file(lock_path(path));
}

/// 写文件并**确保内容真的落到存储设备上**。
///
/// `fs::write` 只把数据交给 OS 就返回；换成 `File` + `write_all` 唯一的目的
/// 就是拿到 `sync_all` 的机会。这一步与 `fs::write` 的差别，就是掉电后
/// 数据还在不在。
fn write_and_sync(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    use std::io::Write;
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

/// 让目录项的变更落盘（POSIX 上 `rename` 的持久化靠它）。
///
/// 失败**故意**不上抛，两个原因：
/// - 某些文件系统不支持对目录 fsync（网络盘、部分 FUSE）会返回 `EINVAL`；
/// - Windows 的 `File::open` 打不开目录（需要 `FILE_FLAG_BACKUP_SEMANTICS`），
///   但 NTFS 自己会用日志保证 rename 的持久性，这里本来就是 no-op。
///
/// 此时文件内容已经落盘（`write_and_sync` 保证），丢的只是「改名这一步」的
/// 持久性 —— 掉电后回退到旧名字，`load_or_bootstrap` 仍能从 `.bak` 恢复。
/// 为这个让整次保存失败，等于拿一个罕见故障换掉一个常见故障。
fn sync_dir(dir: Option<&Path>) {
    let Some(dir) = dir else { return };
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
    }
}

/// 读磁盘上的当前快照（不修复、不迁移，只为合并比对）。
///
/// 文件不存在、为空、JSON 坏掉都返回 `None` —— 这几种情况没法参与合并，
/// 由调用方决定「照旧覆盖」还是「报错」。
pub fn read_snapshot(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    serde_json::from_str(&raw).ok()
}

/// 文件指纹：长度 + 修改时间。
///
/// 只用来判断「磁盘有没有可能被改过」—— 相等就跳过读文件与解析，
/// 让常驻的桌面端在每次读数据前都能低成本地自查一次。
pub type FileStamp = (u64, Option<std::time::SystemTime>);

pub fn file_stamp(path: &Path) -> Option<FileStamp> {
    fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

/// 写盘锁。`Drop` 时删除锁文件，panic 展开也会走到。
#[derive(Debug)]
pub struct WriteLock {
    path: PathBuf,
}

impl WriteLock {
    /// 抢锁；拿不到就短暂重试，超时才报错（不无限等，避免 UI 卡死）。
    pub fn acquire(path: &Path) -> CoreResult<Self> {
        let lock = lock_path(path);
        acquire_lock_file(&lock)?;
        Ok(Self { path: lock })
    }
}

/// 拿 `<名>.lock` 文件锁（O_EXCL）：[`WriteLock::acquire`] 与 [`lock_file`] 共用这一份。
fn acquire_lock_file(lock: &Path) -> CoreResult<()> {
    if let Some(parent) = lock.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let deadline = Instant::now() + LOCK_TIMEOUT;
    loop {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock)
        {
            Ok(mut f) => {
                use std::io::Write;
                let _ = write!(f, "{}", std::process::id());
                return Ok(());
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if is_stale(lock) {
                    // 上一个写者崩了，锁留了下来；回收后立刻重试。
                    // 追踪它：回收活锁 = 两个写者同时进临界区，是最直接的丢记录原因。
                    trace("LOCK stale-steal");
                    let _ = fs::remove_file(lock);
                    continue;
                }
                if Instant::now() >= deadline {
                    trace("LOCK timeout");
                    return Err(CoreError::Io(
                        "另一个实例正在写入这份数据，请稍后重试".to_string(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn is_stale(lock: &Path) -> bool {
    fs::metadata(lock)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|elapsed| elapsed > STALE_LOCK)
        .unwrap_or(false)
}

fn lock_path(path: &Path) -> PathBuf {
    path.with_extension("lock")
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

/// 备份轮换用的中转名（`<文件名>.bak.tmp`）。
///
/// 它与 `write_atomic` 的 `.json.tmp` 是**两个不同的文件**：一个是「新主文件写一半」，
/// 一个是「新备份建一半」，混用会让「清理上一次的残留」互相踩。
fn backup_staging_path(path: &Path) -> PathBuf {
    let mut name = backup_path(path).into_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

/// 把当前主文件轮换成 `.bak`，**旧备份在新备份建成之前不许删**。
///
/// 曾经的写法是 `remove_file(.bak)` → `hard_link` → 失败则 `copy`，两处失败都用
/// `let _` 忽略。它在「删得掉、建不出来」的组合下会走到一个很难受的状态：
/// 旧备份已经没了，新备份也没建成 —— 恰好是磁盘满的时候最可能发生，也正是
/// 最需要那份备份的时候。NTFS 上 `hard_link` 是 O(1) 不会因空间不足失败，
/// 所以这条路径平时不显形；**不支持硬链接的文件系统（exFAT、SMB 网络盘）
/// 会退到 `copy`，而 `copy` 需要空间**，于是磁盘满 = 备份凭空消失。
///
/// 现在改成「先建到中转名，再原子改名换上去」：
/// - 建成之前不动 `.bak`，失败就直接返回，旧备份原样留着（它是上一版，总比没有强）；
/// - `rename` 覆盖旧 `.bak` 在 POSIX 与 Windows 都是原子替换，读者看不到缺失。
///
/// 备份仍是尽力而为：失败只影响「第二条命」，主文件那份已是最新完整数据。
fn rotate_backup(path: &Path, backup: &Path) {
    let staging = backup_staging_path(path);
    // 上一次轮换如果被强杀，可能留下半截的中转文件。
    let _ = fs::remove_file(&staging);

    if fs::hard_link(path, &staging).is_err() {
        // 不支持硬链接的文件系统（exFAT、部分网络盘）退回复制。
        if fs::copy(path, &staging).is_err() {
            let _ = fs::remove_file(&staging);
            return;
        }
    }

    if fs::rename(&staging, backup).is_err() {
        let _ = fs::remove_file(&staging);
    }
}
