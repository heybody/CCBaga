// [INPUT]: 本地额度文件事件、SQLite 身份目录与脱敏认证元数据、加密压缩保险库、精确进程查询、Cleaner 事务锁和 Tauri 进度通道。
// [OUTPUT]: 私有滚动诊断日志、打开 Claude、只读当前/已保存摘要及有界进程预览、用户保留选项与真实进度的停止/备份/切换/恢复/删除命令。
// [POS]: GUI 身份管理的原生入口；刷新只读工作区、不回收暂存文件；不提供凭据读取、任意文件或网络接口。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
mod archive;
#[cfg(any(ccd_embedded, all(test, target_os = "macos")))]
pub(crate) mod bridge;
#[cfg(test)]
mod backup_tests;
#[cfg(test)]
mod identity_only_tests;
mod catalog;
mod codec;
mod compression;
mod credentials;
pub(crate) mod database;
#[cfg(test)]
mod optimization_tests;
#[cfg(not(ccd_embedded))]
pub(crate) mod portable;
pub(crate) mod private;
mod profile;
mod store;
mod usage;
#[cfg(not(ccd_embedded))]
mod usage_watch;
#[cfg(test)]
mod tests;
use crate::progress::{Progress, Reporter};
use serde::{Deserialize, Serialize};
#[cfg(not(ccd_embedded))]
use tauri::{ipc::Channel, Manager};
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub skills: bool,
    pub plugins: bool,
    pub mcp: bool,
    pub settings: bool,
    pub projects: bool,
    pub history: bool,
    pub cache: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            skills: true,
            plugins: true,
            mcp: true,
            settings: true,
            projects: true,
            history: false,
            cache: false,
        }
    }
}
impl Policy {
    pub fn all() -> Self {
        Self {
            skills: false,
            plugins: false,
            mcp: false,
            settings: false,
            projects: false,
            history: false,
            cache: false,
        }
    }
    pub fn keeps(&self, category: &str) -> bool {
        match category {
            "skills" => self.skills,
            "plugins" => self.plugins,
            "mcp" => self.mcp,
            "settings" => self.settings,
            "history" => self.history,
            "cache" => self.cache,
            _ => false,
        }
    }
}
#[derive(Serialize)]
pub struct State {
    pub records: Vec<database::Record>,
    pub summaries: std::collections::BTreeMap<String, profile::Summary>,
    pub processes: Option<Vec<profile::ProcessPreview>>,
    pub processes_truncated: bool,
    pub active: String,
    pub recovery: Option<String>,
    pub running: bool,
    pub main_running: bool,
    pub services: Vec<String>,
    pub current: profile::Current,
    pub options: Options,
}
/// 本地维护开关：带入未归档会话、快速切换（缓存与会话直接挪动，不压缩不打包）。
#[derive(Serialize)]
pub struct Options {
    pub carry_sessions: bool,
    pub fast_archive: bool,
}
pub(crate) fn new_id() -> Result<String, String> {
    Ok(codec::random::<16>()?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn name(value: &str) -> Result<String, String> {
    let n = value.trim();
    if n.is_empty() || n.chars().count() > 64 || n.chars().any(char::is_control) {
        Err("身份名称需要 1–64 个字符。".into())
    } else {
        Ok(n.into())
    }
}
#[cfg(not(ccd_embedded))]
pub(crate) fn vault(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|_| "身份保险库无法定位。")?
        .join("identity-vault"))
}
/// 身份操作共用事务锁；两份滚动日志仅含阶段、路径与系统元数据。
#[cfg(not(ccd_embedded))]
fn diagnostic_reporter(app: &tauri::AppHandle, channel: Option<Channel<Progress>>) -> Result<Reporter, String> {
    let root = app.path().app_data_dir().map_err(|_| "诊断日志目录无法定位。")?.join("diagnostics");
    private::directory(&root)?;
    let path = root.join("identity-current.jsonl");
    if path.exists() {
        private::safe(&path)?;
        if std::fs::metadata(&path).map_err(store::problem)?.len() >= 4 * 1024 * 1024 {
            let previous = root.join("identity-previous.jsonl");
            if previous.exists() {
                private::safe(&previous)?;
                std::fs::remove_file(&previous).map_err(store::problem)?;
            }
            std::fs::rename(&path, &previous).map_err(store::problem)?;
        }
    }
    let file = if path.exists() {
        private::protect(&path)?;
        std::fs::OpenOptions::new().append(true).open(&path).map_err(store::problem)?
    } else {
        private::create(&path)?
    };
    let reporter = Reporter::channel(channel).with_file(file);
    reporter.diagnostic(serde_json::json!({"event": "operation_start", "version": app.package_info().version.to_string(), "os": std::env::consts::OS}));
    Ok(reporter)
}
#[cfg(not(ccd_embedded))]
fn state(app: &tauri::AppHandle) -> Result<State, String> {
    let home = crate::cleaner::identity::root()?;
    usage_watch::ensure(app, &home);
    read_state(&vault(app)?, &home)
}

#[cfg(target_os = "macos")]
pub(crate) fn lock_vault(path: &std::path::Path) -> Result<std::fs::File, String> {
    private::directory(path)?;
    // 目录句柄随事务释放，崩溃时由系统解锁，不留下过期锁文件。
    let dir = std::fs::File::open(path).map_err(store::problem)?;
    dir.try_lock().map_err(|_| "另一个身份操作正在进行，请稍后刷新。")?;
    Ok(dir)
}

fn read_state(vault_path: &std::path::Path, root_path: &std::path::Path) -> Result<State, String> {
    // 列表读取不能无锁打开会回收归档/暂存目录的 Store；文件事务只在持锁入口运行。
    let db = database::Database::open(vault_path)?;
    let records = db.records()?.into_iter().filter(|r| !r.empty).collect();
    let mut summaries = db.summaries()?;
    // 额度只读桌面 App 本地用量样本，按组织 UUID 对应；无样本或旧摘要缺组织时不显示。
    let usage = usage::read(root_path);
    if !usage.is_empty() {
        for (id, org) in db.summary_orgs()? {
            if let (Some(summary), Some(found)) = (summaries.get_mut(&id), usage.get(&org)) {
                summary.usage = Some(found.clone());
            }
        }
    }
    let mut current = profile::read(root_path);
    current.usage = current.org.as_ref().and_then(|org| usage.get(org)).cloned();
    let found = crate::cleaner::identity::running_processes();
    // 检查失败显示未知；不能把查询错误当作已确认停止。
    let main_running = found
        .as_ref()
        .map_or(true, |rows| rows.iter().any(|row| row.helper.is_none()));
    let (processes, processes_truncated) = profile::process_previews(found);
    let running = processes.as_ref().is_none_or(|rows| !rows.is_empty());
    Ok(State {
        records,
        summaries,
        processes,
        processes_truncated,
        active: catalog::workspace_id(vault_path, root_path, &db)?
            .unwrap_or_else(|| "current".into()),
        recovery: db.get("recovery")?,
        running,
        main_running,
        services: crate::cleaner::background_services(),
        current,
        options: Options {
            carry_sessions: db.flag("carry_sessions")?,
            fast_archive: db.flag("fast_archive")?,
        },
    })
}
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_options(
    app: tauri::AppHandle,
    carry_sessions: bool,
    fast_archive: bool,
) -> Result<State, String> {
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let result = (|| {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&app)?)?;
        let db = database::Database::open(&vault(&app)?)?;
        db.set_flag("carry_sessions", carry_sessions)?;
        db.set_flag("fast_archive", fast_archive)?;
        state(&app)
    })();
    cleaner.leave();
    result
}
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_read(app: tauri::AppHandle) -> Result<State, String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&app)?)?;
        state(&app)
    })
        .await
        .map_err(|_| "身份列表读取被中断。".to_string())?
}
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_stop(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    confirmed: Option<bool>,
    on_progress: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<Vec<String>, String> {
    if confirmed != Some(true) {
        return Err("未明确同意结束 Claude 进程；未执行操作。".into());
    }
    // Channel 本身不实现 Deserialize；官方可反序列化 ID 在当前 WebView 上绑定后可兼容无通道旧调用。
    let on_progress = on_progress.map(|id| id.channel_on(webview));
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let reporter = diagnostic_reporter(&worker, on_progress)?;
        reporter.log("stop", "running", "正在结束已识别的 Claude 进程。", 0, None);
        let result = crate::cleaner::stop_processes();
        match &result {
            Ok(count) => reporter.log("stop", "ok", "Claude 进程已结束。", *count, Some(*count)),
            Err(error) => reporter.log("stop", "error", error, 0, None),
        }
        // stop_processes 已核验进程退出，后台服务需单独读取。
        result.map(|_| crate::cleaner::background_services())
    })
    .await
    .map_err(|_| "结束进程被中断，请刷新。".to_string())
    .and_then(|r| r);
    cleaner.leave();
    result
}
/// 主进程已退出时结束遗留的后台进程与服务；确认后主进程又打开则拒绝，不结束用户正在用的 Claude。
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_stop_residual(
    app: tauri::AppHandle,
    confirmed: Option<bool>,
) -> Result<State, String> {
    if confirmed != Some(true) {
        return Err("未明确同意结束 Claude 残留；未执行操作。".into());
    }
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let found = crate::cleaner::identity::running_processes()?;
        if found.iter().any(|row| row.helper.is_none()) {
            return Err("Claude 主进程正在运行，未结束残留。".to_string());
        }
        crate::cleaner::stop_processes()?;
        crate::cleaner::stop_background_services()?;
        state(&worker)
    })
    .await
    .map_err(|_| "结束残留被中断，请刷新。".to_string())
    .and_then(|r| r);
    cleaner.leave();
    result
}
/// 只启动固定的 Claude 应用；与身份事务互斥，未完成恢复时拒绝打开。
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_open_claude(app: tauri::AppHandle) -> Result<(), String> {
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let db = database::Database::open(&vault(&worker)?)?;
        if db.get("recovery")?.is_some() {
            return Err("请先完成身份恢复，再打开 Claude。".into());
        }
        #[cfg(windows)]
        {
            crate::windows::open_external_url("claude://")
                .map_err(|_| "无法打开 Claude，请确认已安装 Claude Desktop。".into())
        }
        #[cfg(not(windows))]
        {
            #[cfg(target_os = "macos")]
            let status = std::process::Command::new("/usr/bin/open")
                .args(["-b", "com.anthropic.claudefordesktop"]).status();
            #[cfg(not(target_os = "macos"))]
            let status = std::process::Command::new("xdg-open").arg("claude://").status();
            match status {
                Ok(status) if status.success() => Ok(()),
                _ => Err("无法打开 Claude，请确认已安装 Claude Desktop。".into()),
            }
        }
    })
    .await
    .map_err(|_| "打开 Claude 被中断，请重试。".to_string())
    .and_then(|result| result);
    cleaner.leave();
    result
}
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_save(
    app: tauri::AppHandle,
    current_name: String,
    policy: Policy,
    on_progress: Channel<Progress>,
) -> Result<State, String> {
    let current_name = name(&current_name)?;
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let reporter = diagnostic_reporter(&worker, Some(on_progress))?;
        let result = (|| {
            let mut store =
                store::Store::open(&vault(&worker)?, &crate::cleaner::identity::root()?)?;
            store.save_current(&current_name, &policy, &reporter)?;
            state(&worker)
        })();
        if let Err(e) = &result {
            reporter.fail(e);
        }
        result
    })
    .await
    .map_err(|_| "身份备份中断，请重试。".to_string())
    .and_then(|r| r);
    cleaner.leave();
    result
}
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_switch(
    app: tauri::AppHandle,
    target_id: String,
    current_name: String,
    policy: Policy,
    recover: bool,
    on_progress: Channel<Progress>,
) -> Result<State, String> {
    let current_name = name(&current_name)?;
    if target_id != "empty" && !valid_id(&target_id) {
        return Err("身份编号无效。".into());
    }
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let reporter = diagnostic_reporter(&worker, Some(on_progress))?;
        let result = (|| {
            let mut store =
                store::Store::open(&vault(&worker)?, &crate::cleaner::identity::root()?)?;
            reporter.diagnostic(serde_json::json!({"event": "switch_context", "target": target_id, "recover": recover, "policy": policy, "fast_archive": store.db.flag("fast_archive")?, "carry_sessions": store.db.flag("carry_sessions")?}));
            if recover {
                store.recover(&current_name, &reporter)?;
            } else {
                store.switch(&target_id, &current_name, &policy, &reporter)?;
            }
            state(&worker)
        })();
        if let Err(e) = &result {
            reporter.fail(e);
        }
        result
    })
    .await
    .map_err(|_| "身份切换中断；请使用恢复操作。".to_string())
    .and_then(|r| r);
    cleaner.leave();
    result
}
#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_rename(
    app: tauri::AppHandle,
    id: String,
    value: String,
) -> Result<State, String> {
    if !valid_id(&id) {
        return Err("身份编号无效。".into());
    }
    let value = name(&value)?;
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let db = database::Database::open(&vault(&worker)?)?;
        if db.get("recovery")?.is_some() {
            return Err("请先恢复未完成的身份切换。".into());
        }
        db.rename(&id, &value)?;
        state(&worker)
    })
    .await
    .map_err(|_| "身份名称保存被中断。".to_string())
    .and_then(|r| r);
    cleaner.leave();
    result
}

#[cfg(not(ccd_embedded))]
#[tauri::command]
pub async fn identities_delete(
    app: tauri::AppHandle,
    id: String,
    policy: Policy,
    on_progress: Channel<Progress>,
) -> Result<State, String> {
    if id != "current" && !valid_id(&id) {
        return Err("身份编号无效。".into());
    }
    let cleaner = app.state::<crate::cleaner::Cleaner>();
    cleaner.enter()?;
    let worker = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _lock = lock_vault(&vault(&worker)?)?;
        let reporter = diagnostic_reporter(&worker, Some(on_progress))?;
        let action = || {
            let mut store =
                store::Store::open(&vault(&worker)?, &crate::cleaner::identity::root()?)?;
            store.delete(&id, &policy, &reporter)?;
            Ok(())
        };
        let result = action().and_then(|_| state(&worker));
        if let Err(e) = &result {
            reporter.fail(e);
        }
        result
    })
    .await
    .map_err(|_| "直接删除中断；请刷新检查剩余数据。".to_string())
    .and_then(|r| r);
    cleaner.leave();
    result
}
