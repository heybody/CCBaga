// Agent 仅提供固定动作。保险库位置、归档策略和凭据处理都由 Rust 决定。
use super::*;
use serde_json::{json, Value};
use std::path::Path;

fn revision(state: &State, live: Option<&str>) -> String {
    // 同一个确认框打开期间，独立版也可能已经切换、改名或更新备份。
    let data = json!([
        live,
        state.active,
        state.records,
        state.recovery,
        state.options,
        state.current.present,
        state.current.email,
        state.current.display_name,
        state.current.org
    ]);
    ring::digest::digest(&ring::digest::SHA256, data.to_string().as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// 与额度行按完整邮箱匹配，无需向界面传递归档中的邮箱原文。
fn account_key(email: Option<&str>) -> Option<String> {
    let normalized = email?.trim().to_lowercase();
    if !normalized.contains('@') {
        return None;
    }
    Some(
        ring::digest::digest(&ring::digest::SHA256, normalized.as_bytes())
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

fn view(state: &State, revision: &str) -> Value {
    let records: Vec<_> = state
        .records
        .iter()
        .map(|r| {
            let summary = state.summaries.get(&r.id);
            json!({"id":r.id,"name":r.name,"saved_at":r.saved_at,
            "account_key":account_key(summary.and_then(|s|s.email.as_deref())),
            "plan":summary.and_then(|s|s.plan.as_ref()),
            "usage":summary.and_then(|s|s.usage.as_ref())})
        })
        .collect();
    json!({"revision":revision,"active":state.active,"records":records,
        "running":state.running,"known":state.processes.is_some(),
        "recovery":state.recovery.is_some(),"options":state.options,
        "present":state.current.present || state.current.desktop_present,
        "account_key":account_key(state.current.email.as_deref()),
        "current":state.current.display_name.as_deref().filter(|s|!s.is_empty())
            .or_else(||state.current.email.as_deref().and_then(|s|s.split('@').next())),
        "usage":state.current.usage})
}

pub(crate) fn execute(home: &Path, vault: &Path, args: &[String]) -> Result<Value, String> {
    let _lock = lock_vault(vault)?;
    let state = read_state(vault, home)?;
    // 未入库的两个 Desktop 身份可能同样没有显示名称，确认时也须核对 UUID。
    let live = catalog::live_key(home, b"ccd-revision-v1")?;
    let revision = revision(&state, live.as_deref());
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    if args == ["list"] {
        return Ok(view(&state, &revision));
    }
    let ["--confirm", expected, action, rest @ ..] = args.as_slice() else {
        return Err("请先读取身份列表并确认操作。".into());
    };
    if *expected != revision {
        return Err("身份或选项已经变化，请刷新后重新确认。".into());
    }
    if state.recovery.is_some() && !matches!(*action, "recover" | "stop") {
        return Err("请先恢复中断的切换。".into());
    }
    let id = |value: &str| {
        state
            .records
            .iter()
            .find(|r| valid_id(value) && r.id == value)
            .ok_or_else(|| "身份不存在，请刷新。".to_string())
    };
    let reporter = Reporter::channel(None);
    let policy = Policy::default();
    match (*action, rest) {
        ("rename", [target, value]) => {
            let row = id(target)?;
            database::Database::open(vault)?.rename(&row.id, &name(value)?)?;
        }
        ("option", [key, value])
            if matches!(*key, "carry_sessions" | "fast_archive")
                && matches!(*value, "true" | "false") =>
        {
            database::Database::open(vault)?.set_flag(key, *value == "true")?;
        }
        ("save", [value]) => {
            let value = name(value)?;
            let policy = state
                .records
                .iter()
                .find(|r| r.id == state.active)
                .map(|r| r.policy.clone())
                .unwrap_or_default();
            store::Store::open(vault, home)?.save_current(&value, &policy, &reporter)?;
        }
        ("switch", [target, value]) => {
            if *target != "empty" {
                id(target)?;
            }
            if *target == state.active {
                return Err("已经是当前身份。".into());
            }
            let value = name(value)?;
            store::Store::open(vault, home)?.switch(target, &value, &policy, &reporter)?;
        }
        ("recover", []) if state.recovery.is_some() => {
            store::Store::open(vault, home)?.recover("恢复前状态", &reporter)?;
        }
        ("delete", [target]) if *target != state.active => {
            id(target)?;
            store::Store::open(vault, home)?.delete(target, &policy, &reporter)?;
        }
        ("stop", []) if state.running && state.processes.is_some() => {
            crate::cleaner::stop_processes()?;
        }
        #[cfg(ccd_embedded)]
        ("quit-desktop", [pid]) => {
            extern "C" {
                fn ccd_quit_desktop(pid: i32) -> i32;
            }
            let pid = pid
                .parse::<i32>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or("桌面进程无效。")?;
            if unsafe { ccd_quit_desktop(pid) } != 1 {
                return Err("Claude Desktop 状态已变化或未接受退出请求。".into());
            }
        }
        // 仅有 Claude Code 在运行时也允许打开桌面应用。
        ("open", []) if state.processes.is_some() => {
            let status = std::process::Command::new("/usr/bin/open")
                .args(["-b", "com.anthropic.claudefordesktop"])
                .status();
            if !status.is_ok_and(|s| s.success()) {
                return Err("无法打开 Claude Desktop。".into());
            }
        }
        _ => return Err("操作参数或运行状态无效，请刷新。".into()),
    }
    Ok(json!({"ok":true}))
}

#[cfg(test)]
mod tests {
    use super::super::optimization_tests::Fixture;
    use super::*;
    #[test]
    fn two_hosts_share_backups_and_reject_stale_actions() {
        let f = Fixture::new();
        let run = |args: &[&str]| {
            execute(
                &f.home,
                &f.vault,
                &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            )
        };
        let rev = || {
            run(&["list"]).unwrap()["revision"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        f.login("a", "org", "fixture-a");
        let initial = rev();
        assert!(run(&["save", "a"]).is_err());
        assert!(run(&["--confirm", &initial, "quit-desktop", "-1"]).is_err());
        run(&["--confirm", &initial, "save", "账号甲"]).unwrap();
        let state = run(&["list"]).unwrap();
        assert!(!state.to_string().contains("fixture-a"));
        assert!(!state.to_string().contains("a@example.invalid"));
        assert_eq!(
            state["account_key"],
            account_key(Some(" A@EXAMPLE.invalid ")).unwrap()
        );
        assert_eq!(state["records"][0]["account_key"], state["account_key"]);
        let a = state["records"][0]["id"].as_str().unwrap();
        assert!(run(&["--confirm", &initial, "rename", a, "wrong"]).is_err());
        assert!(run(&["--confirm", &rev(), "delete", a]).is_err());
        let previous = rev();
        let mut app = store::Store::open(&f.vault, &f.home).unwrap();
        app.db.rename(a, "甲").unwrap();
        assert!(run(&["--confirm", &previous, "switch", "empty", "wrong"]).is_err());
        app.switch("empty", "甲", &Policy::default(), &Reporter::channel(None))
            .unwrap();
        f.login("b", "org", "fixture-b");
        run(&["--confirm", &rev(), "switch", a, "乙"]).unwrap();
        assert_eq!(f.token(), "fixture-a");
        let b = app.records().into_iter().find(|r| r.name == "乙").unwrap();
        app.switch(&b.id, "甲", &Policy::default(), &Reporter::channel(None))
            .unwrap();
        assert_eq!(f.token(), "fixture-b");
        run(&["--confirm", &rev(), "rename", a, "甲新"]).unwrap();
        run(&["--confirm", &rev(), "option", "fast_archive", "true"]).unwrap();
        assert!(app.db.flag("fast_archive").unwrap());
        assert!(app.records().iter().any(|r| r.name == "甲新"));
        run(&["--confirm", &rev(), "delete", a]).unwrap();
        assert_eq!(app.records().len(), 1);
    }
    #[test]
    fn lock_excludes_another_host_and_releases_on_drop() {
        let f = Fixture::new();
        let lock = lock_vault(&f.vault).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "identities::bridge::tests::other_process_cannot_read_mid_switch",
            ])
            .env("CCD_TEST_LOCK", &f.vault)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(lock_vault(&f.vault).is_err());
        drop(lock);
        assert!(lock_vault(&f.vault).is_ok());
    }

    #[test]
    fn other_process_cannot_read_mid_switch() {
        if let Some(path) = std::env::var_os("CCD_TEST_LOCK") {
            assert!(lock_vault(Path::new(&path)).is_err());
        }
    }

    #[test]
    fn interrupted_host_can_recover_in_agent() {
        let f = Fixture::new();
        f.login("a", "org", "original");
        let mut app = store::Store::open(&f.vault, &f.home).unwrap();
        let (saved, stage) = app
            .save("原身份", &Policy::default(), &Reporter::channel(None))
            .unwrap();
        app.db.pending(&saved, "empty").unwrap();
        drop(stage);
        drop(app);
        f.login("b", "org", "new");
        let state = execute(&f.home, &f.vault, &["list".into()]).unwrap();
        assert_eq!(state["recovery"], true);
        let mut args = [
            "--confirm".into(),
            state["revision"].as_str().unwrap().into(),
            "open".into(),
        ];
        assert!(execute(&f.home, &f.vault, &args).is_err());
        args[2] = "recover".into();
        execute(&f.home, &f.vault, &args).unwrap();
        assert_eq!(f.token(), "original");
    }
}
