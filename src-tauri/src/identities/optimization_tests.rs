// [INPUT]: 虚构 UUID/组织/凭据、隔离文件系统和归档格式。
// [OUTPUT]: macOS Cache.noindex 新旧归档、快慢切换、回滚/崩溃恢复与链接拒绝； Desktop UUID 去重/旧索引迁移/Code 优先及异常回退、A/B 往返去重、刷新凭据覆盖、跨组织隔离、旧版迁移与覆盖故障、Windows 双卷切换/回滚/会话合并、普通日志大小写与父目录边界、缓存占用时部分挪动回填、新 Windows 资料目录/回滚/Cowork 保留、个人设置和共享代理保留回归。
// [POS]: 账号匹配与不可变归档代次的离线证明，不读取真实用户数据。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use super::*;
#[cfg(windows)]
use dunce::canonicalize;
#[cfg(not(windows))]
use std::fs::canonicalize;
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    time::Instant,
};
pub(super) struct Fixture {
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    pub(super) vault: PathBuf,
}
impl Fixture {
    pub(super) fn new() -> Self {
        let root = canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!("baga-opt-{}", new_id().unwrap()));
        let home = root.join("home");
        private::directory(&home.join(".claude")).unwrap();
        Self {
            vault: root.join("vault"),
            root,
            home,
        }
    }
    pub(super) fn write(&self, path: &str, text: &[u8]) {
        let path = self.home.join(path);
        private::directory(path.parent().unwrap()).unwrap();
        private::write(&path, text).unwrap();
    }
    pub(super) fn login(&self, id: &str, org: &str, token: &str) {
        self.write(".claude.json", serde_json::to_string(&serde_json::json!({"oauthAccount":{"accountUuid":id,"organizationUuid":org,"emailAddress":format!("{id}@example.invalid"),"displayName":id}})).unwrap().as_bytes());
        self.write(
            ".claude/.credentials.json",
            serde_json::to_string(&serde_json::json!({"claudeAiOauth":{"accessToken":token}}))
                .unwrap()
                .as_bytes(),
        );
    }
    pub(super) fn token(&self) -> String {
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(self.home.join(".claude/.credentials.json")).unwrap())
                .unwrap();
        value["claudeAiOauth"]["accessToken"]
            .as_str()
            .unwrap()
            .into()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn repeated_accounts_update_one_slot_and_keep_latest_tokens_and_history() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.login("A", "one", "a-first");
    f.write(".claude/history.jsonl", b"a-history");
    s.switch("empty", "A custom", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    f.login("B", "one", "b-first");
    f.write(".claude/history.jsonl", b"b-history");
    s.switch(&a, "B custom", &p, &r).unwrap();
    let b = s.records().into_iter().find(|row| row.id != a).unwrap().id;
    assert_eq!(f.token(), "a-first");
    for n in 0..4 {
        f.login("A", "one", &format!("a-refresh-{n}"));
        f.write(".claude/history.jsonl", format!("a-new-{n}").as_bytes());
        assert_eq!(
            catalog::current_id(&f.vault, &f.home, &s.db)
                .unwrap()
                .as_deref(),
            Some(a.as_str())
        );
        s.switch(&b, "name changed", &p, &r).unwrap();
        assert_eq!(
            f.token(),
            if n == 0 {
                "b-first".into()
            } else {
                format!("b-refresh-{}", n - 1)
            }
        );
        f.login("B", "one", &format!("b-refresh-{n}"));
        s.switch(&a, "another name", &p, &r).unwrap();
        assert_eq!(f.token(), format!("a-refresh-{n}"));
        assert_eq!(
            fs::read(f.home.join(".claude/history.jsonl")).unwrap(),
            format!("a-new-{n}").as_bytes()
        );
        assert_eq!(s.records().len(), 2);
    }
    assert_eq!(
        s.records().iter().find(|row| row.id == a).unwrap().name,
        "A custom"
    );
    // 已经是 A 时不允许用旧 A 快照覆盖当前新令牌。
    f.login("A", "one", "a-live");
    s.switch(&a, "same", &p, &r).unwrap();
    assert_eq!(f.token(), "a-live");
    s.fail_after_clear = true;
    assert!(s.switch(&b, "failure", &p, &r).is_err());
    assert_eq!(f.token(), "a-live");
    assert_eq!(s.records().len(), 2);
    assert!(s.db.get("recovery").unwrap().is_none());
    drop(s);
    let s = store::Store::open(&f.vault, &f.home).unwrap();
    let generations = fs::read_dir(&f.vault)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|e| e == "baga"))
        .count();
    assert_eq!(generations, s.records().len());
}
#[test]
fn matching_is_private_stable_and_never_collapses_unknown_or_other_organizations() {
    let key = [8; 32];
    let a = serde_json::json!({"oauthAccount":{"accountUuid":"A","organizationUuid":"one","emailAddress":"old@example.invalid"}});
    let renamed = serde_json::json!({"oauthAccount":{"accountUuid":"A","organizationUuid":"one","emailAddress":"new@example.invalid","displayName":"changed"}});
    assert_eq!(
        catalog::account_key(&a, &key),
        catalog::account_key(&renamed, &key)
    );
    let mut other = a.clone();
    other["oauthAccount"]["organizationUuid"] = "two".into();
    assert_ne!(
        catalog::account_key(&a, &key),
        catalog::account_key(&other, &key)
    );
    assert_ne!(
        catalog::account_key(&a, &key),
        catalog::account_key(&a, &[9; 32])
    );
    assert!(catalog::account_key(
        &serde_json::json!({"oauthAccount":{"displayName":"unknown"}}),
        &key
    )
    .is_none());
    let f = Fixture::new();
    f.login("A", "one", "token");
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    s.switch("empty", "one", &Policy::default(), &Reporter::channel(None))
        .unwrap();
    let a = s.records()[0].id.clone();
    f.login("B", "one", "manual-login");
    assert!(catalog::current_id(&f.vault, &f.home, &s.db)
        .unwrap()
        .is_none());
    f.login("A", "two", "different-org");
    s.switch(&a, "two", &Policy::default(), &Reporter::channel(None))
        .unwrap();
    assert_eq!(s.records().len(), 2);
    assert!(!serde_json::to_string(&s.records())
        .unwrap()
        .contains("account_key"));
}
#[test]
fn gzip_compatibility_and_zstd_authentication_are_preserved() {
    let data = vec![55; 2 * 1024 * 1024];
    let key = [7; 32];
    for legacy in [true, false] {
        let seal = codec::Seal::new(Vec::new(), &key).unwrap();
        let encrypted = if legacy {
            let mut gzip = flate2::write::GzEncoder::new(seal, flate2::Compression::default());
            gzip.write_all(&data).unwrap();
            gzip.finish().unwrap().finish().unwrap()
        } else {
            let mut encoder = compression::encode(seal).unwrap();
            encoder.write_all(&data).unwrap();
            encoder.finish().unwrap().finish().unwrap()
        };
        let decode = |bytes: Vec<u8>| {
            let open = codec::Open::new(std::io::Cursor::new(bytes), &key)?;
            let mut decoded = compression::decode(open)?;
            let mut result = Vec::new();
            decoded.read_to_end(&mut result)?;
            Ok::<_, std::io::Error>(result)
        };
        assert_eq!(decode(encrypted.clone()).unwrap(), data);
        for cut in [1, 16, 20] {
            assert!(decode(encrypted[..encrypted.len() - cut].to_vec()).is_err());
        }
        let mut extra = encrypted.clone();
        extra.push(0);
        assert!(decode(extra).is_err());
        let mut damaged = encrypted;
        damaged[80] ^= 1;
        assert!(decode(damaged).is_err());
    }
}
#[test]
fn updating_an_archive_commits_the_new_generation_with_its_recovery_marker() {
    let f = Fixture::new();
    f.login("A", "one", "old");
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    let p = Policy::default();
    let r = Reporter::channel(None);
    s.switch("empty", "A", &p, &r).unwrap();
    let old = s.records()[0].clone();
    s.switch(&old.id, "empty", &p, &r).unwrap();
    f.login("A", "one", "latest");
    let (new, stage) = s.save("update", &p, &r).unwrap();
    assert_eq!(old.id, new.id);
    assert_ne!(old.archive, new.archive);
    assert_eq!(
        s.db.by_account(new.account_key.as_deref().unwrap())
            .unwrap()
            .unwrap()
            .archive,
        old.archive
    );
    s.db.pending(&new, "empty").unwrap();
    s.clear(&store::Store::selected(&stage, &p), &r, "clear")
        .unwrap();
    drop(stage);
    drop(s);
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    assert_eq!(
        s.db.get("recovery").unwrap().as_deref(),
        Some(old.id.as_str())
    );
    s.recover("checkpoint", &r).unwrap();
    assert_eq!(f.token(), "latest");
}
#[test]
#[ignore = "manual synthetic performance measurement"]
fn synthetic_switch_and_compression_benchmark() {
    let f = Fixture::new();
    f.login("A", "one", "fixture");
    // 代表性 JSONL：重复结构、变化文本、500 个会话；仅人工合成数据。
    let mut data = Vec::new();
    for n in 0..150_000u64 {
        writeln!(data,"{{\"role\":\"assistant\",\"id\":{n},\"content\":\"synthetic session tool output {}\"}}", n.wrapping_mul(2654435761u64)).unwrap();
    }
    let start = Instant::now();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&data).unwrap();
    let gzip = gzip.finish().unwrap();
    let gz_time = start.elapsed();
    let start = Instant::now();
    let mut zstd = compression::encode(Vec::new()).unwrap();
    zstd.write_all(&data).unwrap();
    let zstd = zstd.finish().unwrap();
    let zs_time = start.elapsed();
    for n in 0..500 {
        f.write(
            &format!(".claude/projects/fixture/{n}.jsonl"),
            &data[n * 100..n * 100 + 256 * 1024],
        );
    }
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    let start = Instant::now();
    s.switch("empty", "A", &Policy::default(), &Reporter::channel(None))
        .unwrap();
    let stash = start.elapsed();
    let id = s.records().into_iter().find(|r| !r.empty).unwrap().id;
    let start = Instant::now();
    s.switch(&id, "empty", &Policy::default(), &Reporter::channel(None))
        .unwrap();
    let restore = start.elapsed();
    eprintln!("synthetic {} bytes: gzip={} bytes {:?}; zstd={} bytes {:?}; 500-file stash {:?}; restore {:?}",data.len(),gzip.len(),gz_time,zstd.len(),zs_time,stash,restore);
    assert!(zstd.len() < data.len());
    assert_eq!(f.token(), "fixture");
}

#[test]
fn rejected_catalog_update_never_replaces_the_committed_archive_or_live_account() {
    let f = Fixture::new();
    let p = Policy::default();
    let r = Reporter::channel(None);
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.login("A", "one", "a-old");
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].clone();
    f.login("B", "one", "b-old");
    s.switch(&a.id, "B", &p, &r).unwrap();
    let b = s.records().into_iter().find(|row| row.id != a.id).unwrap();
    let committed = fs::read(f.vault.join(&a.archive)).unwrap();
    f.login("A", "one", "a-live");
    let connection = rusqlite::Connection::open(f.vault.join("identities.sqlite")).unwrap();
    connection.execute_batch("CREATE TRIGGER reject_update BEFORE UPDATE ON identities BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert!(s.switch(&b.id, "update", &p, &r).is_err());
    assert_eq!(f.token(), "a-live");
    assert_eq!(fs::read(f.vault.join(&a.archive)).unwrap(), committed);
    assert_eq!(
        s.db.by_account(a.account_key.as_deref().unwrap())
            .unwrap()
            .unwrap()
            .archive,
        a.archive
    );
    assert!(s.db.get("recovery").unwrap().is_none());
}

#[test]
fn version_one_gzip_catalog_migrates_and_old_duplicate_targets_remain_usable() {
    let f = Fixture::new();
    let p = Policy::default();
    let r = Reporter::channel(None);
    let s = store::Store::open(&f.vault, &f.home).unwrap();
    let mut ids = Vec::new();
    for n in 0..2 {
        f.login("A", "one", &format!("legacy-{n}"));
        let (mut record, stage) = s.save_checkpoint("legacy", &p, &r).unwrap();
        let original = record.archive.clone();
        record.archive = format!("{}.baga", record.id);
        record.account_key = None;
        record.saved_at = n + 1;
        let open =
            codec::Open::new(fs::File::open(f.vault.join(&original)).unwrap(), &s.key).unwrap();
        let decoded = compression::decode(open).unwrap();
        let mut old_tar = tar::Archive::new(decoded);
        let seal = codec::Seal::new(
            private::create(&f.vault.join(&record.archive)).unwrap(),
            &s.key,
        )
        .unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            seal,
            flate2::Compression::default(),
        ));
        for entry in old_tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            let path = entry.path().unwrap().into_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if path == std::path::Path::new("manifest.json") {
                let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                value.as_object_mut().unwrap().remove("account_key");
                bytes = serde_json::to_vec(&value).unwrap();
            }
            let mut header = entry.header().clone();
            header.set_size(bytes.len() as u64);
            header.set_cksum();
            tar.append_data(&mut header, &path, &bytes[..]).unwrap();
        }
        let file = tar
            .into_inner()
            .unwrap()
            .finish()
            .unwrap()
            .finish()
            .unwrap();
        file.sync_all().unwrap();
        s.db.remember(&record).unwrap();
        ids.push(record.id);
        fs::remove_file(f.vault.join(original)).unwrap();
        drop(stage);
    }
    drop(s);
    let connection = rusqlite::Connection::open(f.vault.join("identities.sqlite")).unwrap();
    connection
        .execute_batch("ALTER TABLE identities DROP COLUMN account_key; PRAGMA user_version=1;")
        .unwrap();
    drop(connection);
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    assert_eq!(s.records().len(), 2);
    assert!(s
        .records()
        .iter()
        .all(|row| row.account_key.as_ref().is_some_and(|key| !key.is_empty())));
    // 旧 UI 仍可传入迁移前的卡片编号；同账号切换不回灌过期凭据。
    s.switch(&ids[0], "current", &p, &r).unwrap();
    assert_eq!(f.token(), "legacy-1");
    assert_eq!(s.records().len(), 1);
    assert_eq!(s.records()[0].id, ids[1]);
}
#[test]
fn switching_from_empty_identity_does_not_leak_empty_sqlite_rows_or_archives() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.login("A", "one", "a-token");
    s.switch("empty", "A slot", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    // 处于空身份时再次切回已暂存身份，不应残留 empty=1 记录或空归档。
    s.switch(&a, "ignored", &p, &r).unwrap();
    s.switch("empty", "A slot", &p, &r).unwrap();
    s.switch(&a, "ignored", &p, &r).unwrap();
    let connection = rusqlite::Connection::open(f.vault.join("identities.sqlite")).unwrap();
    let empty_rows: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM identities WHERE empty != 0",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(empty_rows, 0);
    let bagas = fs::read_dir(&f.vault)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".baga"))
        .count();
    assert_eq!(bagas, 1);
}
#[test]
fn opening_and_switching_preserve_distinct_desktop_accounts_and_personal_settings() {
    let f = Fixture::new();
    f.login("code-a", "org-a", "code-token");
    #[cfg(windows)]
    let desktop = "AppData/Roaming/Claude";
    #[cfg(not(windows))]
    let desktop = "Library/Application Support/Claude";
    let retained = [
        (
            "config.json",
            r#"{"lastKnownAccountUuid":"desktop-b","theme":"dark"}"#,
        ),
        ("Preferences", r#"{"personal":"keep"}"#),
        (
            "Local State",
            r#"{"os_crypt":{"encrypted_key":"fixture-key"}}"#,
        ),
        ("mcp-user-tool-toggles.json", r#"{"keep":true}"#),
        ("developer_settings.json", r#"{"keep":true}"#),
        ("window-state.json", r#"{"keep":true}"#),
        (
            "local-agent-mode-sessions/desktop-b/session.json",
            "keep session",
        ),
        (
            "local-agent-mode-sessions/skills-plugin/org-b/SKILL.md",
            "keep skill",
        ),
    ];
    for (name, text) in retained {
        f.write(&format!("{desktop}/{name}"), text.as_bytes());
    }
    f.write(
        &format!("{desktop}/Local Storage/state"),
        b"desktop-b-login",
    );
    let assert_retained = || {
        for (name, text) in retained {
            let bytes = fs::read(f.home.join(desktop).join(name)).unwrap();
            // macOS 与 Windows 的 config.json 登录字段随身份切换，只核对保留的偏好。
            if cfg!(any(target_os = "macos", target_os = "windows")) && name == "config.json" {
                let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(value["theme"], "dark");
            } else {
                assert_eq!(bytes, text.as_bytes());
            }
        }
    };
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    assert_retained();
    assert!(f.home.join(desktop).join("Local Storage/state").exists());
    let p = Policy {
        history: true,
        cache: true,
        ..Policy::default()
    };
    let r = Reporter::channel(None);
    s.switch("empty", "Account A", &p, &r).unwrap();
    assert_retained();
    // Linux 不处理 macOS 路径；其余平台仅暂存明确的 Desktop 登录存储。
    assert_eq!(
        f.home.join(desktop).join("Local Storage").exists(),
        cfg!(target_os = "linux")
    );
    let saved = s.records().into_iter().find(|row| !row.empty).unwrap();
    s.switch(&saved.id, "Empty", &p, &r).unwrap();
    assert_retained();
    assert_eq!(
        fs::read(f.home.join(desktop).join("Local Storage/state")).unwrap(),
        b"desktop-b-login"
    );
    assert_eq!(f.token(), "code-token");
}

#[test]
fn retained_proxy_and_account_repo_paths_follow_the_selected_policy() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    f.write(
        ".claude.json",
        &serde_json::to_vec(&serde_json::json!({
            "oauthAccount": {"accountUuid": "acct-a", "organizationUuid": "org-a"},
            "changelogLastFetched": 1791955499521u64,
            "lastClawdEntranceVersion": "2.1.299",
            "githubRepoPaths": {"owner-a/repo": ["/workspace/a"]},
            "projects": {"/workspace/a": {"allowedTools": []}},
        }))
        .unwrap(),
    );
    f.write(
        ".claude/.credentials.json",
        br#"{"claudeAiOauth":{"accessToken":"token-a"}}"#,
    );
    f.write(
        ".claude/settings.json",
        br#"{"theme":"dark","env":{"HTTPS_PROXY":"http://127.0.0.1:10801","NO_PROXY":"localhost,127.0.0.1","SHARED_FLAG":"1"}}"#,
    );
    f.write(
        ".claude/.oauth_refresh.lock.owner",
        br#"{"pid":1872,"pidSpace":"HOST-A"}"#,
    );

    let mut policy = Policy::default();
    policy.projects = false;

    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    s.switch("empty", "Account A", &policy, &r).unwrap();

    // 选择保留设置时，共享代理保持可用；账号与仓库索引按各自保留策略处理。
    assert_eq!(
        fs::read(f.home.join(".claude/.oauth_refresh.lock.owner")).unwrap(),
        br#"{"pid":1872,"pidSpace":"HOST-A"}"#
    );
    // 瞬态锁不随身份归档；结束进程、备份、切换均不暗中删除工作区锁。
    fs::remove_file(f.home.join(".claude/.oauth_refresh.lock.owner")).unwrap();
    let empty_claude: serde_json::Value =
        serde_json::from_slice(&fs::read(f.home.join(".claude.json")).unwrap()).unwrap();
    assert!(empty_claude.get("changelogLastFetched").is_none());
    assert!(empty_claude.get("lastClawdEntranceVersion").is_none());
    assert!(empty_claude.get("githubRepoPaths").is_none());
    let empty_settings: serde_json::Value =
        serde_json::from_slice(&fs::read(f.home.join(".claude/settings.json")).unwrap()).unwrap();
    assert_eq!(empty_settings["theme"], "dark");
    assert_eq!(empty_settings["env"]["SHARED_FLAG"], "1");
    assert_eq!(
        empty_settings["env"]["HTTPS_PROXY"],
        "http://127.0.0.1:10801"
    );
    assert_eq!(empty_settings["env"]["NO_PROXY"], "localhost,127.0.0.1");

    // 用户随后修改的共享代理不能被旧身份快照覆盖。
    f.write(
        ".claude.json",
        &serde_json::to_vec(&serde_json::json!({
            "oauthAccount": {"accountUuid": "acct-b", "organizationUuid": "org-b"},
            "githubRepoPaths": {"owner-b/repo": ["/workspace/b"]},
        }))
        .unwrap(),
    );
    f.write(
        ".claude/.credentials.json",
        br#"{"claudeAiOauth":{"accessToken":"token-b"}}"#,
    );
    f.write(
        ".claude/settings.json",
        br#"{"theme":"dark","env":{"HTTPS_PROXY":"http://127.0.0.1:10802","SHARED_FLAG":"1"}}"#,
    );
    let a_id = s.records().into_iter().find(|rec| !rec.empty).unwrap().id;
    s.switch(&a_id, "Account B", &policy, &r).unwrap();

    let restored_settings: serde_json::Value =
        serde_json::from_slice(&fs::read(f.home.join(".claude/settings.json")).unwrap()).unwrap();
    assert_eq!(
        restored_settings["env"]["HTTPS_PROXY"],
        "http://127.0.0.1:10802"
    );
    assert!(restored_settings["env"].get("NO_PROXY").is_none());
    let restored_claude: serde_json::Value =
        serde_json::from_slice(&fs::read(f.home.join(".claude.json")).unwrap()).unwrap();
    assert!(restored_claude["githubRepoPaths"]
        .get("owner-a/repo")
        .is_some());
    assert!(restored_claude["githubRepoPaths"]
        .get("owner-b/repo")
        .is_none());
    assert!(!f.home.join(".claude/.oauth_refresh.lock.owner").exists());
}

#[test]
fn in_place_backup_preserves_workspace_and_missing_summaries_stay_lazy() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();

    f.write(
        ".claude.json",
        &serde_json::to_vec(&serde_json::json!({
            "oauthAccount": {
                "accountUuid": "acct-max",
                "organizationUuid": "org-max",
                "emailAddress": "max@example.invalid",
                "displayName": "Max User",
                "organizationName": "Max Org",
                "subscriptionType": "claude_max_20x"
            }
        }))
        .unwrap(),
    );
    f.write(
        ".claude/.credentials.json",
        br#"{"claudeAiOauth":{"accessToken":"tok-max","refreshToken":"ref-max","expiresAt":4102444800000,"subscriptionType":"max","rateLimitTier":"default_claude_max_20x"}}"#,
    );
    f.write(".claude.lock", b"stale");
    f.write(".claude.json.lock", b"stale-json");

    // 原地备份不改工作区、锁或浏览器指针，也不冒充完成过联动切换。
    s.save_current("主力 Max 20x", &p, &r).unwrap();
    assert_eq!(fs::read(f.home.join(".claude.lock")).unwrap(), b"stale");
    assert_eq!(
        fs::read(f.home.join(".claude.json.lock")).unwrap(),
        b"stale-json"
    );
    assert_eq!(f.token(), "tok-max");
    assert_eq!(s.records().len(), 1);
    let rec = &s.records()[0];
    assert_eq!(rec.name, "主力 Max 20x");
    assert!(s.db.get("active").unwrap().is_none());

    // 摘要只输出显示字段和本地时间状态，不宣称服务器验证成功。
    let current = profile::read(&f.home);
    assert_eq!(current.plan.as_deref(), Some("Max 20x"));
    assert_eq!(current.auth_status.as_deref(), Some("local_unexpired"));

    let summaries = s.db.summaries().unwrap();
    let sum = summaries.get(&rec.id).unwrap();
    assert_eq!(sum.email.as_deref(), Some("max@example.invalid"));
    assert_eq!(sum.organization.as_deref(), Some("Max Org"));
    assert_eq!(sum.plan.as_deref(), Some("Max 20x"));
    assert_eq!(sum.auth_status.as_deref(), Some("local_unexpired"));
    assert_eq!(sum.expires_at, Some(4102444800000));

    // 缺摘要不能触发自动解密归档；即使该归档损坏也保持目录可读。
    let rec_id = rec.id.clone();
    let archive = rec.archive.clone();
    s.db.connection
        .execute("DELETE FROM identity_summaries WHERE id=?1", [&rec_id])
        .unwrap();
    assert!(s.db.summaries().unwrap().is_empty());
    fs::write(f.vault.join(archive), b"synthetic unreadable archive").unwrap();
    drop(s);

    let s = store::Store::open(&f.vault, &f.home).unwrap();
    assert!(s.db.summaries().unwrap().is_empty());
    assert_eq!(s.records()[0].id, rec_id);
}

#[test]
fn desktop_only_accounts_update_selected_slots_without_extra_cards() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let cookie = &crate::cleaner::identity::desktop_roots(&f.home)[0]
        .join("Cookies")
        .strip_prefix(&f.home)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.write(cookie, b"desktop-A");
    s.switch("empty", "Desktop A", &p, &r).unwrap();
    let a = s.records().into_iter().find(|r| !r.empty).unwrap().id;
    f.write(cookie, b"desktop-B");
    s.switch(&a, "Desktop B", &p, &r).unwrap();
    let b = s.records().into_iter().find(|r| r.id != a && !r.empty).unwrap().id;
    for n in 0..3 {
        assert_eq!(catalog::workspace_id(&f.vault, &f.home, &s.db).unwrap().as_deref(), Some(a.as_str()));
        assert!(catalog::current_id(&f.vault, &f.home, &s.db).unwrap().is_none());
        f.write(cookie, format!("desktop-A-{n}").as_bytes());
        s.switch(&b, "不应生成新A卡片", &p, &r).unwrap();
        f.write(cookie, format!("desktop-B-{n}").as_bytes());
        s.switch(&a, "不应生成新B卡片", &p, &r).unwrap();
        assert_eq!(fs::read(f.home.join(cookie)).unwrap(), format!("desktop-A-{n}").as_bytes());
        let records = s.records();
        assert_eq!(records.len(), 2);
        assert_eq!(records.iter().find(|r| r.id == a).unwrap().name, "Desktop A");
        assert_eq!(records.iter().find(|r| r.id == b).unwrap().name, "Desktop B");
        assert_eq!(fs::read_dir(&f.vault).unwrap().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "baga")).count(), 2);
    }
    f.write(cookie, b"desktop-A-latest");
    s.switch(&a, "再次选中自身", &p, &r).unwrap();
    assert_eq!(fs::read(f.home.join(cookie)).unwrap(), b"desktop-A-latest");
    assert_eq!(s.records().len(), 2);
    let (checkpoint, _stage) = s.save_checkpoint("恢复前检查点", &p, &r).unwrap();
    assert_ne!(checkpoint.id, a);
    s.db.remember(&checkpoint).unwrap();
    assert_eq!(s.records().len(), 3);
}

#[test]
fn unknown_slot_does_not_absorb_new_code_account_or_overwrite_empty_workspace() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let cookie = &crate::cleaner::identity::desktop_roots(&f.home)[0]
        .join("Cookies")
        .strip_prefix(&f.home)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.write(cookie, b"desktop-A");
    s.switch("empty", "Desktop A", &p, &r).unwrap();
    let a = s.records().into_iter().find(|r| !r.empty).unwrap();
    s.switch(&a.id, "空工作区", &p, &r).unwrap();
    f.login("new-code", "one", "fixture");
    assert!(catalog::workspace_id(&f.vault, &f.home, &s.db).unwrap().is_none());
    let (new_account, _stage) = s.save("新的Code账号", &p, &r).unwrap();
    assert_ne!(new_account.id, a.id);
    fs::remove_file(f.home.join(cookie)).unwrap();
    fs::remove_file(f.home.join(".claude.json")).unwrap();
    fs::remove_file(f.home.join(".claude/.credentials.json")).unwrap();
    let (empty, _stage) = s.save("原位数据已不存在", &p, &r).unwrap();
    assert!(empty.empty);
    assert_ne!(empty.id, a.id);
    assert!(f.vault.join(&a.archive).exists());
}

#[test]
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn desktop_oauth_fields_roundtrip_preserve_preferences_and_refresh() {
    let f = Fixture::new();
    let path = &desktop_file(&f, "config.json");
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    let read = || -> serde_json::Value { serde_json::from_slice(&fs::read(f.home.join(path)).unwrap()).unwrap() };
    f.write(path, br#"{"oauth:tokenCache":"old-a","oauth:tokenCacheV2":"a","lastKnownAccountUuid":"A","theme":"dark","unrelated":{"keep":true}}"#);
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    assert!(read().get("oauth:tokenCacheV2").is_none());
    assert_eq!(read()["theme"], "dark");
    assert!(!crate::cleaner::identity::desktop_present(&f.home));
    f.write(path, br#"{"oauth:tokenCacheV2":"b","lastKnownAccountUuid":"B","theme":"light","unrelated":{"keep":true}}"#);
    s.switch(&a, "B", &p, &r).unwrap();
    let b = s.records().into_iter().find(|v|v.id != a).unwrap().id;
    assert_eq!(read()["oauth:tokenCacheV2"], "a");
    assert_eq!(read()["oauth:tokenCache"], "old-a");
    assert_eq!(read()["lastKnownAccountUuid"], "A");
    assert_eq!(read()["theme"], "light");
    for _ in 0..3 {
        s.switch(&b, "A", &p, &r).unwrap();
        assert_eq!(read()["oauth:tokenCacheV2"], "b");
        assert!(read().get("oauth:tokenCache").is_none());
        s.switch(&a, "B", &p, &r).unwrap();
        assert_eq!(read()["oauth:tokenCacheV2"], "a");
        assert_eq!(s.records().len(), 2);
    }
}

#[test]
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn legacy_desktop_archive_restores_without_other_accounts_oauth_cache() {
    let f = Fixture::new();
    let path = &desktop_file(&f, "config.json");
    let cookies = &desktop_file(&f, "Cookies");
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    // 模拟旧归档：只有Cookie，没有新增的config身份字段。
    f.write(cookies, b"legacy-cookie");
    s.switch("empty", "Legacy", &p, &r).unwrap();
    let legacy = s.records()[0].id.clone();
    f.write(path, br#"{"oauth:tokenCacheV2":"other-account","lastKnownAccountUuid":"other","theme":"light"}"#);
    s.switch(&legacy, "New", &p, &r).unwrap();
    assert_eq!(fs::read(f.home.join(cookies)).unwrap(), b"legacy-cookie");
    let v: serde_json::Value = serde_json::from_slice(&fs::read(f.home.join(path)).unwrap()).unwrap();
    assert!(v.get("oauth:tokenCacheV2").is_none());
    assert!(v.get("lastKnownAccountUuid").is_none());
    assert_eq!(v["theme"], "light");
}

#[test]
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn desktop_config_allowlist_rejects_full_file_and_unknown_fields() {
    let f = Fixture::new();
    let mut source = crate::cleaner::identity::Source {
        path: f.home.join(desktop_file(&f, "config.json")),
        category: "desktop".into(), keys: vec!["oauth:tokenCacheV2".into()],
    };
    assert!(crate::cleaner::identity::allowed(&f.home, &source));
    source.keys.clear();
    assert!(!crate::cleaner::identity::allowed(&f.home, &source));
    source.keys.push("theme".into());
    assert!(!crate::cleaner::identity::allowed(&f.home, &source));
}

#[test]
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn desktop_oauth_rollback_restores_outgoing_cache() {
    let f = Fixture::new();
    let path = &desktop_file(&f, "config.json");
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.write(path, br#"{"oauth:tokenCacheV2":"a","lastKnownAccountUuid":"A"}"#);
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    f.write(path, br#"{"oauth:tokenCacheV2":"b","lastKnownAccountUuid":"B","theme":"light"}"#);
    s.fail_after_clear = true;
    assert!(s.switch(&a, "B", &p, &r).is_err());
    let v: serde_json::Value = serde_json::from_slice(&fs::read(f.home.join(path)).unwrap()).unwrap();
    assert_eq!(v["oauth:tokenCacheV2"], "b");
    assert_eq!(v["lastKnownAccountUuid"], "B");
    assert!(s.db.get("recovery").unwrap().is_none());
}
#[test]
fn carry_sessions_keeps_live_history_and_merges_archived_without_overwrite() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    // A 的会话在开关打开前随身份归档。
    f.login("A", "one", "a-token");
    f.write(".claude/projects/p/a.jsonl", b"a-session");
    f.write(".claude/projects/p/shared.jsonl", b"a-shared");
    f.write(".claude/history.jsonl", b"a-prompt");
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    assert!(!f.home.join(".claude/projects/p/a.jsonl").exists());
    f.login("B", "one", "b-token");
    f.write(".claude/projects/p/b.jsonl", b"b-session");
    f.write(".claude/projects/p/shared.jsonl", b"b-shared");
    f.write(".claude/history.jsonl", b"b-prompt");
    s.db.set_flag("carry_sessions", true).unwrap();
    s.db.set_flag("fast_archive", true).unwrap();
    s.switch(&a, "B", &p, &r).unwrap();
    assert_eq!(f.token(), "a-token");
    let read = |path: &str| fs::read(f.home.join(path)).unwrap();
    // 当前会话带入，A 的旧会话只补缺，同名非 jsonl 以外的文件不覆盖、jsonl 追加。
    assert_eq!(read(".claude/projects/p/b.jsonl"), b"b-session");
    assert_eq!(read(".claude/projects/p/a.jsonl"), b"a-session");
    assert_eq!(read(".claude/projects/p/shared.jsonl"), b"b-shared\na-shared");
    assert_eq!(read(".claude/history.jsonl"), b"b-prompt\na-prompt");
    let b_row = s.records().into_iter().find(|row| row.id != a).unwrap();
    assert!(b_row.policy.history);
    let b = b_row.id;
    // B 的归档（快速档）不含会话；切回 B 后工作区会话保持不变、不重复追加。
    s.switch(&b, "A", &p, &r).unwrap();
    assert_eq!(f.token(), "b-token");
    assert_eq!(read(".claude/projects/p/shared.jsonl"), b"b-shared\na-shared");
    assert_eq!(read(".claude/history.jsonl"), b"b-prompt\na-prompt");
    // 关闭开关后恢复原语义：会话随身份归档。
    s.db.set_flag("carry_sessions", false).unwrap();
    s.db.set_flag("fast_archive", false).unwrap();
    s.switch(&a, "B", &p, &r).unwrap();
    assert_eq!(f.token(), "a-token");
    assert!(!f.home.join(".claude/projects/p/b.jsonl").exists());
}
#[cfg(windows)]
#[test]
fn locked_cache_returns_partially_parked_data_without_pending_recovery() {
    locked_cache_rollback(false);
}
#[cfg(windows)]
#[test]
fn append_open_log_with_delete_sharing_still_blocks_directory_move_and_rolls_back() {
    locked_cache_rollback(true);
}
#[cfg(windows)]
fn locked_cache_rollback(append_log: bool) {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_SHARE_DELETE};
    let f = Fixture::new();
    super::private::directory(&f.vault).unwrap();
    let log_path = f.vault.join("diagnostic-test.jsonl");
    let r = Reporter::channel(None).with_file(super::private::create(&log_path).unwrap());
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    s.db.set_flag("fast_archive", true).unwrap();
    f.login("A", "one", "a-token");
    f.write(".claude/.last-cleanup", b"first-cache");
    f.write(".claude/cache/held.log", b"locked-cache");
    // 两种真实占用：目录不共享删除；Native Host 追加日志（即使共享删除也挡住父目录移动）。
    let held = if append_log {
        fs::OpenOptions::new().append(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(f.home.join(".claude/cache/held.log")).unwrap()
    } else { fs::OpenOptions::new().read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(f.home.join(".claude/cache")).unwrap() };
    let error = s.switch("empty", "A", &p, &r).unwrap_err();
    assert!(error.contains("系统错误码"), "{error}");
    assert!(s.db.get("recovery").unwrap().is_none());
    assert!(s.db.get("target").unwrap().is_none());
    assert!(s.db.get("browser.previous").unwrap().is_none());
    assert_eq!(f.token(), "a-token");
    assert_eq!(fs::read(f.home.join(".claude/.last-cleanup")).unwrap(), b"first-cache");
    assert_eq!(fs::read(f.home.join(".claude/cache/held.log")).unwrap(), b"locked-cache");
    // 无需正常退出即可读取失败现场；日志只有路径和错误，没有身份正文。
    let text = fs::read_to_string(&log_path).unwrap();
    let entries: Vec<serde_json::Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let failure = entries.iter().find(|row| row["details"]["event"] == "move_error").unwrap();
    assert_eq!(failure["details"]["source"], f.home.join(".claude/cache").to_string_lossy().as_ref());
    assert!(failure["details"]["os_error"].is_number());
    assert!(failure["details"]["destination"].as_str().unwrap().contains(".plain"));
    assert!(entries.iter().any(|row| row["details"]["progress"]["message"] == "已回填全部移动缓存，尚未清除登录身份。"));
    assert!(!text.contains("a-token"));
    assert!(!text.contains("locked-cache"));
    // 解除占用后可以再次切换，并从归档恢复全部数据。
    drop(held);
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    s.switch(&a, "empty", &p, &r).unwrap();
    assert_eq!(f.token(), "a-token");
    assert_eq!(fs::read(f.home.join(".claude/.last-cleanup")).unwrap(), b"first-cache");
    assert_eq!(fs::read(f.home.join(".claude/cache/held.log")).unwrap(), b"locked-cache");
}
#[test]
fn fast_archive_moves_history_and_cache_with_rollback_recover_and_old_archive_mix() {
    let f = Fixture::new();
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    let read = |path: &str| fs::read(f.home.join(path)).unwrap();
    let plain_dirs = || {
        fs::read_dir(&f.vault)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".plain"))
            .count()
    };
    // A 用旧格式（完整归档）暂存。
    f.login("A", "one", "a-token");
    f.write(".claude/projects/p/a.jsonl", b"a-session");
    #[cfg(target_os = "macos")]
    f.write("Library/Caches/com.anthropic.claudefordesktop/a.bin", b"a-cache");
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    assert_eq!(plain_dirs(), 0);
    // 打开快速切换：B 的会话与缓存整目录挪走，A 从旧归档恢复。
    s.db.set_flag("fast_archive", true).unwrap();
    f.login("B", "one", "b-token");
    f.write(".claude/projects/p/b.jsonl", b"b-session");
    #[cfg(target_os = "macos")]
    f.write("Library/Caches/com.anthropic.claudefordesktop/b.bin", b"b-cache");
    s.switch(&a, "B", &p, &r).unwrap();
    assert_eq!(f.token(), "a-token");
    assert_eq!(read(".claude/projects/p/a.jsonl"), b"a-session");
    assert!(!f.home.join(".claude/projects/p/b.jsonl").exists());
    #[cfg(target_os = "macos")]
    assert_eq!(read("Library/Caches/com.anthropic.claudefordesktop/a.bin"), b"a-cache");
    assert_eq!(plain_dirs(), 1);
    let b = s.records().into_iter().find(|row| row.id != a).unwrap().id;
    // 切回 B：数据挪回，A 也改为挪动存放。
    s.switch(&b, "A", &p, &r).unwrap();
    assert_eq!(f.token(), "b-token");
    assert_eq!(read(".claude/projects/p/b.jsonl"), b"b-session");
    assert!(!f.home.join(".claude/projects/p/a.jsonl").exists());
    #[cfg(target_os = "macos")]
    assert_eq!(read("Library/Caches/com.anthropic.claudefordesktop/b.bin"), b"b-cache");
    // 清空后失败回滚：B 的数据挪回工作区，A 的存放不受影响。
    s.fail_after_clear = true;
    assert!(s.switch(&a, "B", &p, &r).is_err());
    s.fail_after_clear = false;
    assert_eq!(f.token(), "b-token");
    assert_eq!(read(".claude/projects/p/b.jsonl"), b"b-session");
    assert!(s.db.get("recovery").unwrap().is_none());
    s.switch(&a, "B", &p, &r).unwrap();
    assert_eq!(read(".claude/projects/p/a.jsonl"), b"a-session");
    assert!(!f.home.join(".claude/projects/p/b.jsonl").exists());
    // 模拟崩溃：A 已挪走、未恢复目标，恢复后 A 原样回来。
    let (saved, stage) = s.save_switch("A", &p, &r, true).unwrap();
    s.db.pending(&saved, &b).unwrap();
    let current = store::Store::selected(&stage, &p);
    s.park(&stage, &current, &r).unwrap();
    s.clear(&current, &r, "clear").unwrap();
    assert!(!f.home.join(".claude/projects/p/a.jsonl").exists());
    drop(stage);
    s.recover("恢复前状态", &r).unwrap();
    assert_eq!(f.token(), "a-token");
    assert_eq!(read(".claude/projects/p/a.jsonl"), b"a-session");
    assert!(!f.home.join(".claude/projects/p/b.jsonl").exists());
    // 关闭快速切换后仍能切回 B（从挪动存放读取），并回收不再引用的存放目录。
    s.db.set_flag("fast_archive", false).unwrap();
    s.switch(&b, "A", &p, &r).unwrap();
    assert_eq!(read(".claude/projects/p/b.jsonl"), b"b-session");
    drop(s);
    let s = store::Store::open(&f.vault, &f.home).unwrap();
    let referenced: Vec<_> = s.records().into_iter().map(|row| row.archive).collect();
    for entry in fs::read_dir(&f.vault).unwrap().filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(generation) = name.strip_suffix(".plain") {
            assert!(referenced.contains(&format!("{generation}.baga")));
        }
    }
}
#[test]
fn carry_sessions_moves_unarchived_desktop_sidebar_cards_to_the_new_account() {
    let root_count = crate::cleaner::identity::desktop_roots(&Fixture::new().home).len();
    for root_index in 0..root_count {
        let f = Fixture::new();
        let r = Reporter::channel(None);
        let p = Policy::default();
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        let desktop = crate::cleaner::identity::desktop_roots(&f.home)[root_index].clone();
        let cards = desktop.strip_prefix(&f.home).unwrap().join("claude-code-sessions");
        let card = |account: &str, org: &str, name: &str| {
            cards.join(account).join(org).join(name).to_string_lossy().into_owned()
        };
        // B 先登录并暂存，之后在 A 上工作。
        f.login("bbbbbbbb-0000", "org-bbbb-0000", "b-token");
        s.switch("empty", "B", &p, &r).unwrap();
        let b = s.records()[0].id.clone();
        f.login("aaaaaaaa-0000", "org-aaaa-0000", "a-token");
        f.write(&card("aaaaaaaa-0000", "org-aaaa-0000", "local_open.json"), br#"{"isArchived":false,"title":"open"}"#);
        f.write(&card("aaaaaaaa-0000", "org-aaaa-0000", "local_done.json"), br#"{"isArchived":true}"#);
        f.write(&card("aaaaaaaa-0000", "org-aaaa-0000", "local_both.json"), br#"{"isArchived":false,"from":"a"}"#);
        f.write(&card("bbbbbbbb-0000", "org-bbbb-0000", "local_both.json"), br#"{"isArchived":false,"from":"b"}"#);
        f.write(&card("aaaaaaaa-0000", "org-aaaa-0000", "scheduled-tasks.json"), b"{}");
        s.db.set_flag("carry_sessions", true).unwrap();
        s.switch(&b, "A", &p, &r).unwrap();
        assert_eq!(f.token(), "b-token");
        let exists = |path: &str| f.home.join(path).exists();
        assert!(exists(&card("bbbbbbbb-0000", "org-bbbb-0000", "local_open.json")));
        assert!(!exists(&card("aaaaaaaa-0000", "org-aaaa-0000", "local_open.json")));
        // 已归档、非卡片文件留在原账号；同名不覆盖。
        assert!(exists(&card("aaaaaaaa-0000", "org-aaaa-0000", "local_done.json")));
        assert!(exists(&card("aaaaaaaa-0000", "org-aaaa-0000", "scheduled-tasks.json")));
        assert_eq!(
            fs::read(f.home.join(card("bbbbbbbb-0000", "org-bbbb-0000", "local_both.json"))).unwrap(),
            br#"{"isArchived":false,"from":"b"}"#
        );
        assert!(exists(&card("aaaaaaaa-0000", "org-aaaa-0000", "local_both.json")));
        // 关闭开关后不再挪动。
        s.db.set_flag("carry_sessions", false).unwrap();
        let a = s.records().into_iter().find(|row| row.id != b).unwrap().id;
        s.switch(&a, "B", &p, &r).unwrap();
        assert!(exists(&card("bbbbbbbb-0000", "org-bbbb-0000", "local_open.json")));
    }
}

/// Desktop 资料目录下的文件，按平台换算成相对 HOME 的路径（macOS 应用支持目录，Windows AppData/Roaming）。
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn desktop_file(f: &Fixture, name: &str) -> String {
    crate::cleaner::identity::desktop_roots(&f.home)[0]
        .join(name)
        .strip_prefix(&f.home)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[cfg(windows)]
#[test]
fn new_windows_desktop_layout_switches_login_and_rolls_back_without_touching_cowork() {
    let f = Fixture::new();
    let root = "AppData/Local/Claude-Data/claude_pzs8sxrjxfjjc";
    let config = format!("{root}/config.json");
    let cookies = format!("{root}/Network/Cookies");
    let r = Reporter::channel(None);
    let p = Policy::default();
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    let read = || -> serde_json::Value {
        serde_json::from_slice(&fs::read(f.home.join(&config)).unwrap()).unwrap()
    };
    let preserved = [
        "Local State", "claude_desktop_config.json", "local-agent-mode-sessions/task",
        "claude-code/2.1.309/9078b9c1d466/claude.exe",
    ];
    for name in preserved { f.write(&format!("{root}/{name}"), b"keep"); }
    // 新旧目录共存时都归档登录，不扩大为整个 Claude-Data 目录。
    f.write("AppData/Roaming/Claude/Cookies", b"old-layout-cookie");
    f.write(&config, br#"{"oauth:tokenCacheV2":"a","lastKnownAccountUuid":"A","theme":"dark"}"#);
    f.write(&cookies, b"a-cookie");
    let sources = crate::cleaner::identity::sources(&f.home, &p).unwrap();
    assert!(sources.iter().any(|source| source.path == f.home.join(&config)));
    assert!(sources.iter().all(|source| crate::cleaner::identity::allowed(&f.home, source)));
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    assert!(read().get("oauth:tokenCacheV2").is_none());
    assert!(!f.home.join(&cookies).exists());
    assert!(!f.home.join("AppData/Roaming/Claude/Cookies").exists());
    let mut source = crate::cleaner::identity::Source {
        path: f.home.join(&config), category: "desktop".into(), keys: vec![],
    };
    assert!(!crate::cleaner::identity::allowed(&f.home, &source));
    source.path = f.home.join(root);
    assert!(!crate::cleaner::identity::allowed(&f.home, &source));
    f.write(&config, br#"{"oauth:tokenCacheV2":"b","lastKnownAccountUuid":"B","theme":"light"}"#);
    f.write(&cookies, b"b-cookie");
    s.fail_after_clear = true;
    assert!(s.switch(&a, "B", &p, &r).is_err());
    assert_eq!(read()["oauth:tokenCacheV2"], "b");
    assert_eq!(fs::read(f.home.join(&cookies)).unwrap(), b"b-cookie");
    assert!(s.db.get("recovery").unwrap().is_none());
    s.fail_after_clear = false;
    s.switch(&a, "B", &p, &r).unwrap();
    assert_eq!(read()["oauth:tokenCacheV2"], "a");
    assert_eq!(read()["theme"], "light");
    assert_eq!(fs::read(f.home.join(&cookies)).unwrap(), b"a-cookie");
    assert_eq!(fs::read(f.home.join("AppData/Roaming/Claude/Cookies")).unwrap(), b"old-layout-cookie");
    let b = s.records().into_iter().find(|row| row.id != a).unwrap().id;
    s.switch(&b, "A", &p, &r).unwrap();
    assert_eq!(read()["oauth:tokenCacheV2"], "b");
    assert_eq!(fs::read(f.home.join(&cookies)).unwrap(), b"b-cookie");
    for name in preserved { assert_eq!(fs::read(f.home.join(root).join(name)).unwrap(), b"keep"); }
}

#[cfg(windows)]
#[test]
fn windows_native_host_log_case_round_trips_without_weakening_path_boundaries() {
    for fast in [false, true] {
        let f = Fixture::new();
        let r = Reporter::channel(None);
        let p = Policy::default();
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.db.set_flag("fast_archive", fast).unwrap();
        f.login("A", "one", "a-token");
        f.write(".claude.json.backup", b"root-backup");
        s.switch("empty", "A", &p, &r).unwrap();
        let a = s.records()[0].id.clone();
        // 模拟 Native Host 在空身份期间新建大写 Logs，白名单仍是小写 logs。
        f.write("AppData/Local/Claude/Logs/chrome-native-host.log", b"native-log");
        let expected = f.home.join("AppData/Local/Claude/logs");
        assert_ne!(canonicalize(&expected).unwrap(), expected);
        s.switch(&a, "empty logs", &p, &r).unwrap();
        assert_eq!(f.token(), "a-token");
        assert_eq!(fs::read(f.home.join(".claude.json.backup")).unwrap(), b"root-backup");
        assert!(s.db.get("recovery").unwrap().is_none());
        // 切回刚保存的日志身份，再返回 A，内容不能被大小写修复丢弃。
        let logs = s.records().into_iter().find(|row| row.id != a).unwrap().id;
        s.switch(&logs, "A", &p, &r).unwrap();
        assert_eq!(fs::read(expected.join("chrome-native-host.log")).unwrap(), b"native-log");
        s.switch(&a, "logs", &p, &r).unwrap();
        assert_eq!(f.token(), "a-token");
    }
}

#[cfg(windows)]
#[test]
fn windows_log_junction_and_redirected_parent_are_refused_without_changes() {
    for parent in [false, true] {
        let f = Fixture::new();
        let outside = f.root.join("outside");
        private::directory(&outside).unwrap();
        private::write(&outside.join("keep"), b"untouched").unwrap();
        let link = f.home.join(if parent { "AppData/Local/Claude" } else { "AppData/Local/Claude/logs" });
        private::directory(link.parent().unwrap()).unwrap();
        if parent { private::directory(&outside.join("logs")).unwrap(); }
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link.to_string_lossy().replace('/', "\\"))
            .arg(outside.to_string_lossy().replace('/', "\\")).output().unwrap();
        assert!(status.status.success(), "junction fixture: {}", String::from_utf8_lossy(&status.stderr));
        let result = crate::cleaner::identity::sources(&f.home, &Policy::default());
        // 先移除 junction 本身，不遍历它，夹具清理只处理普通目录。
        fs::remove_dir(&link).unwrap();
        assert!(result.is_err());
        assert_eq!(fs::read(outside.join("keep")).unwrap(), b"untouched");
    }
}

#[cfg(windows)]
#[test]
fn windows_root_backup_restores_under_system_owned_home_without_changing_acl() {
    let f = Fixture::new();
    let p = Policy::default();
    let r = Reporter::channel(None);
    let mut s = store::Store::open(&f.vault, &f.home).unwrap();
    f.login("A", "one", "a-token");
    f.write(".claude.json.backup", b"backup-under-shared-home");
    s.switch("empty", "A", &p, &r).unwrap();
    let a = s.records()[0].id.clone();
    // 只对隔离夹具赋予 SYSTEM 所有者；普通非管理员开发环境允许跳过此特权样本。
    let changed = std::process::Command::new("icacls").arg(&f.home)
        .args(["/setowner", "*S-1-5-18"]).output().unwrap();
    if !changed.status.success() {
        assert!(std::env::var_os("CI").is_none(), "CI must exercise SYSTEM-owned HOME");
        eprintln!("SYSTEM owner fixture requires an elevated test environment");
        return;
    }
    assert!(!crate::windows::owned(&f.home));
    assert!(private::directory(&f.home).is_err());
    s.switch(&a, "empty", &p, &r).unwrap();
    assert_eq!(f.token(), "a-token");
    assert_eq!(fs::read(f.home.join(".claude.json.backup")).unwrap(), b"backup-under-shared-home");
    assert!(!crate::windows::owned(&f.home));
    assert!(s.db.get("recovery").unwrap().is_none());
}

// 需要两个真实卷；CCBAGA_TEST_OTHER_VOLUME 指向允许创建临时夹具的目录。
#[cfg(windows)]
#[test]
#[ignore]
fn cross_volume_fast_switch_restore_rollback_and_carry_history() {
    let other = PathBuf::from(std::env::var_os("CCBAGA_TEST_OTHER_VOLUME").expect("second volume fixture directory"));
    for fast in [false, true] {
        let f = Fixture::new();
        let root = canonicalize(&other).unwrap().join(format!("baga-cross-volume-{}", new_id().unwrap()));
        private::directory(&root.join("home")).unwrap();
        let other = Fixture { home: root.join("home"), vault: root.join("vault"), root };
        assert!(!crate::windows::paths::same_volume(&f.home, &other.home));
        let mut s = store::Store::open(&other.vault, &f.home).unwrap();
        s.db.set_flag("fast_archive", fast).unwrap();
        let r = Reporter::channel(None);
        let p = Policy::default();
        f.login("A", "one", "a-token");
        f.write(".claude/cache/data", b"cache-a");
        f.write(".claude/projects/p/a.jsonl", b"history-a");
        s.switch("empty", "A", &p, &r).unwrap();
        let a = s.records()[0].id.clone();
        assert!(!f.home.join(".claude/cache").exists());
        s.switch(&a, "empty", &p, &r).unwrap();
        assert_eq!(fs::read(f.home.join(".claude/cache/data")).unwrap(), b"cache-a");
        assert_eq!(f.token(), "a-token");
        s.fail_after_clear = true;
        assert!(s.switch("empty", "A", &p, &r).is_err());
        assert_eq!(fs::read(f.home.join(".claude/cache/data")).unwrap(), b"cache-a");
        assert_eq!(f.token(), "a-token");
        assert!(s.db.get("recovery").unwrap().is_none());
        s.fail_after_clear = false;
        s.switch("empty", "A", &p, &r).unwrap();
        s.db.set_flag("carry_sessions", true).unwrap();
        s.switch(&a, "empty", &p, &r).unwrap();
        assert_eq!(fs::read(f.home.join(".claude/projects/p/a.jsonl")).unwrap(), b"history-a");
        assert_eq!(f.token(), "a-token");
        assert!(s.db.get("recovery").unwrap().is_none());
    }
}

#[cfg(any(target_os = "macos", windows))]
mod desktop_uuid {
    use super::*;
    fn config() -> &'static str {
        #[cfg(windows)] { "AppData/Roaming/Claude/config.json" }
        #[cfg(target_os = "macos")] { "Library/Application Support/Claude/config.json" }
    }
    fn login(f: &Fixture, id: &str) {
        f.write(".claude.json", br#"{"projects":{}}"#);
        f.write(config(), serde_json::to_vec(&serde_json::json!({"lastKnownAccountUuid":id,"theme":"dark"})).unwrap().as_slice());
        f.write(".claude/.credentials.json", br#"{"claudeAiOauth":{"accessToken":"fixture"}}"#);
    }
    #[test]
    fn desktop_uuid_reuses_named_slots_and_round_trips_distinct_accounts() {
        let f = Fixture::new();
        let p = Policy::default();
        let r = Reporter::channel(None);
        login(&f, "desktop-a");
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.save_current("7自定义名称", &p, &r).unwrap();
        let a = s.records()[0].id.clone();
        s.save_current("7自定义名称", &p, &r).unwrap();
        assert_eq!(s.records().len(), 1);
        assert_eq!(s.records()[0].name, "7自定义名称");
        login(&f, "desktop-b");
        assert_eq!(catalog::workspace_id(&f.vault, &f.home, &s.db).unwrap(), None);
        s.save_current("B", &p, &r).unwrap();
        let b = s.records().into_iter().find(|row| row.id != a).unwrap().id;
        for _ in 0..2 {
            s.switch(&a, "B", &p, &r).unwrap();
            assert_eq!(catalog::current_id(&f.vault, &f.home, &s.db).unwrap(), Some(a.clone()));
            s.switch(&b, "A", &p, &r).unwrap();
        }
        assert_eq!(s.records().len(), 2);
        assert_eq!(s.records().iter().find(|row| row.id == a).unwrap().name, "7自定义名称");
    }
    #[test]
    fn desktop_uuid_code_metadata_has_priority_and_does_not_merge_namespaces() {
        let f = Fixture::new();
        login(&f, "same-uuid");
        let key = [3; 32];
        let desktop = catalog::live_key(&f.home, &key).unwrap().unwrap();
        f.login("same-uuid", "org", "fixture");
        let value: serde_json::Value = serde_json::from_slice(&fs::read(f.home.join(".claude.json")).unwrap()).unwrap();
        let code = catalog::live_key(&f.home, &key).unwrap().unwrap();
        assert_eq!(Some(code.clone()), catalog::account_key(&value, &key));
        assert_ne!(code, desktop);
        f.write(".claude.json", b"{}");
        assert_eq!(catalog::live_key(&f.home, &key).unwrap(), Some(desktop));
        let p = Policy::default();
        let r = Reporter::channel(None);
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.save_current("Desktop", &p, &r).unwrap();
        f.login("same-uuid", "org", "fixture");
        s.save_current("Code", &p, &r).unwrap();
        f.write(".claude.json", b"{}");
        s.save_current("Desktop", &p, &r).unwrap();
        f.login("same-uuid", "org", "fixture-refreshed");
        s.save_current("Code", &p, &r).unwrap();
        assert_eq!(s.records().len(), 2);
    }
    #[test]
    fn desktop_uuid_invalid_and_linked_configs_do_not_guess_accounts() {
        let f = Fixture::new();
        f.write(".claude.json", b"{}");
        let key = [4; 32];
        for data in [b"invalid".as_slice(), br#"{"lastKnownAccountUuid":" "}"#, br#"{"lastKnownAccountUuid":"bad\nvalue"}"#] {
            f.write(config(), data);
            assert_eq!(catalog::live_key(&f.home, &key).unwrap(), None);
        }
        #[cfg(unix)] {
            fs::remove_file(f.home.join(config())).unwrap();
            f.write("external.json", br#"{"lastKnownAccountUuid":"external"}"#);
            std::os::unix::fs::symlink(f.home.join("external.json"), f.home.join(config())).unwrap();
            assert_eq!(catalog::live_key(&f.home, &key).unwrap(), None);
        }
    }
    #[test]
    fn desktop_uuid_preserves_distinct_historical_backups_after_indexing() {
        let f = Fixture::new();
        let p = Policy::default();
        let r = Reporter::channel(None);
        let s = store::Store::open(&f.vault, &f.home).unwrap();
        let mut originals = Vec::new();
        for i in 1..=2 {
            login(&f, "desktop-a");
            f.write(".claude/history.jsonl", format!("history-{i}").as_bytes());
            let (mut row, _stage) = s.save_checkpoint("历史", &p, &r).unwrap();
            row.account_key = None;
            row.saved_at = i;
            s.db.remember(&row).unwrap();
            originals.push(row);
        }
        drop(s);
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.switch(&originals[1].id, "甲", &p, &r).unwrap();
        assert_eq!(s.records().len(), 2);
        for row in originals { assert!(f.vault.join(row.archive).is_file()); }
    }
    #[test]
    fn desktop_uuid_legacy_archive_backfills_from_saved_data_once() {
        let f = Fixture::new();
        login(&f, "saved-a");
        let p = Policy::default();
        let r = Reporter::channel(None);
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.save_current("3旧名称", &p, &r).unwrap();
        let row = s.records()[0].clone();
        // 重封存为旧格式：归档和数据库都没有 Desktop 账号索引。
        let mut stage = s.load(&row).unwrap();
        stage.manifest.account_key = Some(String::new());
        fs::write(stage.path.join("manifest.json"), serde_json::to_vec(&stage.manifest).unwrap()).unwrap();
        let seal = codec::Seal::new(Vec::new(), &s.key).unwrap();
        let encoder = compression::encode(seal).unwrap();
        let mut tar = tar::Builder::new(encoder);
        tar.append_path_with_name(stage.path.join("manifest.json"), "manifest.json").unwrap();
        for entry in fs::read_dir(stage.path.join("data")).unwrap() {
            let entry = entry.unwrap();
            let target = PathBuf::from("data").join(entry.file_name());
            if entry.path().is_dir() {
                tar.append_dir_all(target, entry.path()).unwrap();
            } else {
                tar.append_path_with_name(entry.path(), target).unwrap();
            }
        }
        let bytes = tar.into_inner().unwrap().finish().unwrap().finish().unwrap();
        drop(stage);
        fs::write(f.vault.join(&row.archive), &bytes).unwrap();
        let verified = s.load(&row).expect("重封存旧归档必须先通过原生验收");
        assert!(catalog::stage_key(&verified, &s.key).unwrap().is_some(), "旧归档应保留 Desktop UUID 字段");
        drop(verified);
        s.db.index(&row.id, "").unwrap();
        s.db.set_flag("desktop_uuid_index_v1", false).unwrap();
        drop(s);
        login(&f, "live-b");
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        assert!(s.records()[0].account_key.as_ref().is_some_and(|k| !k.is_empty()));
        assert_eq!(catalog::current_id(&f.vault, &f.home, &s.db).unwrap(), None);
        assert_eq!(fs::read(f.vault.join(&row.archive)).unwrap(), bytes);
        login(&f, "saved-a");
        assert_eq!(catalog::current_id(&f.vault, &f.home, &s.db).unwrap(), Some(row.id.clone()));
        s.save_current("3旧名称", &p, &r).unwrap();
        assert_eq!(s.records().len(), 1);
        assert_eq!(s.records()[0].id, row.id);
        assert_eq!(s.records()[0].name, "3旧名称");
        assert!(s.db.flag("desktop_uuid_index_v1").unwrap());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_cache_noindex_old_archive_switch_backup_and_recovery() {
    use std::os::unix::fs::symlink;
    for fast in [false, true] {
        let f = Fixture::new();
        let r = Reporter::channel(None);
        let p = Policy::default();
        let cache = f.home.join("Library/Application Support/Claude/Cache");
        let actual = cache.with_file_name("Cache.noindex");
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.db.set_flag("fast_archive", fast).unwrap();
        // 先生成旧布局归档（包括快速模式的旧 .plain 数据）。
        f.login("A", "one", "a-token");
        f.write("Library/Application Support/Claude/Cache/data", b"a-cache");
        f.write(".claude/history.jsonl", b"a-history");
        s.switch("empty", "A", &p, &r).unwrap();
        let a = s.records()[0].id.clone();
        symlink("Cache.noindex", &cache).unwrap();
        // 目标不存在的合法别名可以往返空身份。
        assert!(crate::cleaner::identity::sources(&f.home, &p).is_ok());
        f.login("B", "one", "b-token");
        f.write("Library/Application Support/Claude/Cache.noindex/data", b"b-cache");
        f.write(".claude/history.jsonl", b"b-history");
        let sources = crate::cleaner::identity::sources(&f.home, &p).unwrap();
        assert_eq!(sources.iter().filter(|s| s.path == actual).count(), 1);
        assert!(!sources.iter().any(|s| s.path == cache));
        // 原地备份读取真实目录但不改变链接或工作区。
        let (_, stage) = s.save("B backup", &p, &r).unwrap();
        assert_eq!(fs::read(cache.join("data")).unwrap(), b"b-cache");
        drop(stage);
        s.switch(&a, "B", &p, &r).unwrap();
        let b = s.records().into_iter().find(|row| row.id != a).unwrap().id;
        assert_eq!(fs::read(actual.join("data")).unwrap(), b"a-cache");
        assert_eq!(f.token(), "a-token");
        assert_eq!(fs::read(f.home.join(".claude/history.jsonl")).unwrap(), b"a-history");
        assert_eq!(fs::read_link(&cache).unwrap(), PathBuf::from("Cache.noindex"));
        s.fail_after_clear = true;
        assert!(s.switch(&b, "A", &p, &r).is_err());
        s.fail_after_clear = false;
        assert_eq!(fs::read(cache.join("data")).unwrap(), b"a-cache");
        assert_eq!(f.token(), "a-token");
        assert!(s.db.get("recovery").unwrap().is_none());
        s.switch(&b, "A", &p, &r).unwrap();
        assert_eq!(fs::read(cache.join("data")).unwrap(), b"b-cache");
        assert_eq!(f.token(), "b-token");
        // 模拟中途退出，重新打开保险库再恢复。
        let (saved, stage) = s.save_switch("B", &p, &r, fast).unwrap();
        s.db.pending(&saved, &a).unwrap();
        let selected = store::Store::selected(&stage, &p);
        s.park(&stage, &selected, &r).unwrap();
        s.clear(&selected, &r, "clear").unwrap();
        drop(stage);
        drop(s);
        let mut s = store::Store::open(&f.vault, &f.home).unwrap();
        s.recover("恢复前状态", &r).unwrap();
        assert_eq!(fs::read(cache.join("data")).unwrap(), b"b-cache");
        assert_eq!(f.token(), "b-token");
        assert_eq!(fs::read(f.home.join(".claude/history.jsonl")).unwrap(), b"b-history");
        s.switch("empty", "B", &p, &r).unwrap();
        assert!(!actual.exists());
        assert!(cache.is_symlink());
        s.switch(&b, "empty", &p, &r).unwrap();
        assert_eq!(fs::read(cache.join("data")).unwrap(), b"b-cache");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_cache_noindex_rejects_other_links_and_preserves_policy() {
    use std::os::unix::fs::symlink;
    use crate::cleaner::identity;
    let f = Fixture::new();
    let cache = f.home.join("Library/Application Support/Claude/Cache");
    let actual = cache.with_file_name("Cache.noindex");
    f.write("Library/Application Support/Claude/Cache.noindex/data", b"cache");
    for target in [PathBuf::from("../elsewhere"), actual.clone(), PathBuf::from("Other")] {
        symlink(target, &cache).unwrap();
        assert!(identity::sources(&f.home, &Policy::default()).is_err());
        fs::remove_file(&cache).unwrap();
    }
    symlink("Cache.noindex", &cache).unwrap();
    let mut keep = Policy::default();
    keep.cache = true;
    assert!(!identity::sources(&f.home, &keep).unwrap().iter().any(|s| s.category == "cache"));
    fs::remove_dir_all(&actual).unwrap();
    symlink(&f.root, &actual).unwrap();
    assert!(identity::sources(&f.home, &Policy::default()).is_err());
    fs::remove_file(&actual).unwrap();
    private::write(&actual, b"not-directory").unwrap();
    assert!(identity::sources(&f.home, &Policy::default()).is_err());
    fs::remove_file(&actual).unwrap();
    // 父目录重定向仍拒绝。
    let desktop = cache.parent().unwrap();
    let moved = desktop.with_file_name("Claude-moved");
    fs::rename(desktop, &moved).unwrap();
    symlink(&moved, desktop).unwrap();
    assert!(identity::sources(&f.home, &Policy::default()).is_err());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "需显式指定 CCBAGA_READONLY_HOME；仅执行真实路径只读预检"]
fn macos_cache_noindex_readonly_preflight() {
    let home = PathBuf::from(std::env::var_os("CCBAGA_READONLY_HOME").expect("需显式指定只读检查目录"));
    let sources = crate::cleaner::identity::sources(&home, &Policy::default()).unwrap();
    let actual = home.join("Library/Application Support/Claude/Cache.noindex");
    assert_eq!(sources.iter().filter(|s| s.path == actual).count(), 1);
    assert!(!sources.iter().any(|s| s.path == actual.with_file_name("Cache")));
    println!("只读预检通过，来源数：{}，缓存真实路径仅出现一次。", sources.len());
}
