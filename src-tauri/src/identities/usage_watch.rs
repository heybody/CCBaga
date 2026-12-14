// [INPUT]: 与额度读取共用的 Claude 本地历史文件路径。
// [OUTPUT]: 合并连续写入后向主窗口发送无载荷的额度更新通知。
// [POS]: 只监听父目录的直接子项，兼容临时文件重命名替换；失败时由原定时刷新兜底。
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::Duration;
use tauri::Emitter;

// 单实例托盘只需一份订阅。每次读取时检查目录，首次安装或切换后可重新挂接。
static WATCH: Mutex<Option<(PathBuf, u64, RecommendedWatcher)>> = Mutex::new(None);

pub(super) fn ensure(app: &tauri::AppHandle, home: &Path) {
    let Ok(mut current) = WATCH.lock() else { return };
    let Some(path) = super::usage::history_path(home).filter(|p| p.parent().is_some_and(Path::is_dir)) else {
        *current = None;
        return;
    };
    #[cfg(unix)]
    let inode = {
        use std::os::unix::fs::MetadataExt;
        path.parent().and_then(|dir| dir.metadata().ok()).map_or(0, |m| m.ino())
    };
    #[cfg(not(unix))]
    let inode = 0;
    if current.as_ref().is_some_and(|(old, ino, _)| old == &path && *ino == inode) {
        return;
    }
    let app = app.clone();
    *current = watch(&path, move || {
        let _ = app.emit_to("main", "usage-history-changed", ());
    }).ok().map(|watcher| (path, inode, watcher));
}

fn watch(path: &Path, changed: impl Fn() + Send + 'static) -> notify::Result<RecommendedWatcher> {
    let (tx, rx) = mpsc::sync_channel(1);
    let name = path.file_name().unwrap().to_owned();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        if let Ok(event) = result {
            if !event.kind.is_access() && event.paths.iter().any(|p| p.file_name() == Some(&name)) {
                let _ = tx.try_send(());
            }
        }
    })?;
    watcher.watch(path.parent().unwrap(), RecursiveMode::NonRecursive)?;
    std::thread::Builder::new().name("usage-watch".into()).spawn(move || {
        while rx.recv().is_ok() {
            loop {
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(()) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                }
            }
            changed();
        }
    })?;
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn observes_writes_and_replacements_only_for_history() {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("ccd-watch-{}", super::super::new_id().unwrap()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("plan-usage-history.json");
        let other = dir.join("other.tmp");
        let (tx, rx) = mpsc::channel();
        let watcher = watch(&path, move || { let _ = tx.send(()); }).unwrap();
        fs::write(&other, "other").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(700)).is_err());
        fs::write(&path, "first").unwrap();
        fs::write(&path, "second").unwrap();
        rx.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        fs::rename(&other, &path).unwrap();
        rx.recv_timeout(Duration::from_secs(4)).unwrap();
        fs::write(&path, "last").unwrap();
        rx.recv_timeout(Duration::from_secs(4)).unwrap();
        drop(watcher);
        fs::remove_dir_all(dir).unwrap();
    }
}
