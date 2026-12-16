// [INPUT]: 有界 OAuth 账号元数据、本机密钥、已认证旧归档与 SQLite 目录。
// [OUTPUT]: 稳定的本机 HMAC 账号索引与工作区槽位（未知账号沿用已选择槽位，但不冒充账号验证）、显式事务内旧账号索引迁移与已提交归档代次回收；缺摘要不主动解包。
// [POS]: 只按账号 UUID/组织（缺失时邮箱/组织）匹配；Code 缺账号元数据时回退 Desktop UUID；令牌刷新、名称变更不产生新身份。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use super::{database::Database, private, store::Store};
use ring::hmac;
use serde_json::Value;
use std::{fs, io::Read, path::Path};
pub(super) fn archive_name(name: &str) -> bool {
    name.strip_suffix(".baga").is_some_and(super::valid_id)
}
pub(super) fn account_key(value: &Value, key: &[u8]) -> Option<String> {
    let account = &value["oauthAccount"];
    let field = |name: &str| {
        account[name]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 254 && !s.chars().any(char::is_control))
    };
    let org = field("organizationUuid")
        .or_else(|| field("organizationName"))
        .unwrap_or("");
    let identity = if let Some(uuid) = field("accountUuid") {
        ("uuid", uuid.to_string(), org)
    } else {
        let email = field("emailAddress")?.to_lowercase();
        if !email.contains('@') {
            return None;
        }
        ("email", email, org)
    };
    let bytes = serde_json::to_vec(&identity).ok()?;
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), &bytes);
    Some(tag.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}
fn key_from_file(path: &Path, key: &[u8], extract: fn(&Value, &[u8]) -> Option<String>) -> Result<Option<String>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("身份账号索引无法读取。".into()),
    };
    private::parents(path.parent().ok_or("身份路径无效。")?)?;
    private::safe(path)?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return Ok(None);
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    fs::File::open(path)
        .map_err(|_| "身份账号索引无法读取。")?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "身份账号索引无法读取。")?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| "身份配置不是有效 JSON。")?;
    Ok(extract(&value, key))
}
fn file_key(path: &Path, key: &[u8]) -> Result<Option<String>, String> {
    key_from_file(path, key, account_key)
}
// Desktop 仅以随身份归档的账号 UUID 匹配；不采用未随身份恢复的组织/偏好字段。
// 与 Code 使用独立命名空间，不凭部分信息合并两类账号索引。
fn desktop_account_key(value: &Value, key: &[u8]) -> Option<String> {
    let uuid = value["lastKnownAccountUuid"].as_str()?.trim();
    if uuid.is_empty() || uuid.len() > 254 || uuid.chars().any(char::is_control) {
        return None;
    }
    let bytes = serde_json::to_vec(&("desktop-uuid", uuid, "")).ok()?;
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), &bytes);
    Some(tag.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}
pub(super) fn live_key(home: &Path, key: &[u8]) -> Result<Option<String>, String> {
    if let Some(key) = file_key(&home.join(".claude.json"), key)? {
        return Ok(Some(key));
    }
    for root in crate::cleaner::desktop_roots(home) {
        if let Ok(Some(key)) = key_from_file(&root.join("config.json"), key, desktop_account_key) {
            return Ok(Some(key));
        }
    }
    Ok(None)
}
// 只读已验收归档中的账号字段；迁移索引不能借用工作区正在登录的账号。
pub(super) fn stage_key(stage: &super::archive::Stage, key: &[u8]) -> Result<Option<String>, String> {
    let home = &stage.manifest.home;
    if let Some(n) = stage.manifest.sources.iter().position(|s| s.path == home.join(".claude.json")) {
        if let Some(key) = file_key(&stage.data(n), key)? {
            return Ok(Some(key));
        }
    }
    for root in crate::cleaner::desktop_roots(home) {
        if let Some(n) = stage.manifest.sources.iter().position(|s| {
            s.path == root.join("config.json") && s.keys.iter().any(|key| key == "lastKnownAccountUuid")
        }) {
            if let Ok(Some(key)) = key_from_file(&stage.data(n), key, desktop_account_key) {
                return Ok(Some(key));
            }
        }
    }
    Ok(None)
}
fn local_key(
    vault: &Path,
    home: &Path,
) -> Result<Option<String>, String> {
    let key_path = vault.join("key.bin");
    if !key_path.exists() {
        return Ok(None);
    }
    private::parents(vault)?;
    private::safe(&key_path)?;
    if fs::metadata(&key_path)
        .map_err(|_| "身份密钥无法读取。")?
        .len()
        != 32
    {
        return Err("身份密钥无效。".into());
    }
    let key = zeroize::Zeroizing::new(fs::read(key_path).map_err(|_| "身份密钥无法读取。")?);
    live_key(home, &key)
}
pub(super) fn current_id(
    vault: &Path,
    home: &Path,
    db: &Database,
) -> Result<Option<String>, String> {
    Ok(match local_key(vault, home)? {
        Some(key) => db.by_account(&key)?.map(|r| r.id),
        None => None,
    })
}
pub(super) fn workspace_id(
    vault: &Path,
    home: &Path,
    db: &Database,
) -> Result<Option<String>, String> {
    Ok(match local_key(vault, home)? {
        Some(key) => db.by_account(&key)?.map(|r| r.id),
        None => db.active_unknown()?.map(|r| r.id),
    })
}
impl Store {
    pub(super) fn index_legacy(&self) -> Result<(), String> {
        let migrate_desktop = self.db.get("desktop_uuid_index_v1")?.as_deref() != Some("1");
        for record in self.db.records()?.into_iter().filter(|r| {
            r.account_key.is_none() || (migrate_desktop && r.account_key.as_deref() == Some(""))
        }) {
            // 损坏的旧副本不自动删除；用户仍可单独删除或保留排查。
            let Ok(stage) = self.load(&record) else { continue; };
            let key = match stage.manifest.account_key.as_ref().filter(|k| !k.is_empty()) {
                Some(key) => Some(key.clone()),
                None => stage_key(&stage, &self.key)?,
            };
            self.db.index(&record.id, key.as_deref().unwrap_or(""))?;
            if !record.empty {
                let _ = self
                    .db
                    .set_summary(&record.id, &super::profile::summarize_stage(&stage));
            }
        }
        // 仅显式事务打开时迁移一次；普通刷新不解包旧备份。
        if migrate_desktop { self.db.set_flag("desktop_uuid_index_v1", true)?; }
        Ok(())
    }
    pub(super) fn compact(&self) -> Result<(), String> {
        // 仅在确实遇到重复索引时验收旧归档。只延续已验证的 Code 账号去重，
        // 不因补建 Desktop 索引或验收失败而自动删除历史备份。
        self.db.compact(|row, expected| {
            let Ok(stage) = self.load(row) else { return false; };
            let path = stage.manifest.home.join(".claude.json");
            let Some(n) = stage.manifest.sources.iter().position(|s| s.path == path) else { return false; };
            matches!(file_key(&stage.data(n), &self.key), Ok(Some(actual)) if actual == expected)
        })
    }
    pub(super) fn collect_generations(&self) -> Result<(), String> {
        let records = self.db.records()?;
        for entry in fs::read_dir(&self.vault).map_err(|_| "身份保险库无法读取。")? {
            let entry = entry.map_err(|_| "身份保险库无法读取。")?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if (archive_name(&name) && !records.iter().any(|r| r.archive == name))
                || name.strip_prefix(".pending-").is_some_and(super::valid_id)
            {
                private::safe(&entry.path())?;
                fs::remove_file(entry.path()).map_err(|_| "旧身份归档回收失败。")?;
            } else if let Some(generation) = name.strip_suffix(".plain") {
                // 快速切换的挪动存放目录随所属代次一起回收。
                let archive = format!("{generation}.baga");
                if archive_name(&archive) && !records.iter().any(|r| r.archive == archive) {
                    private::safe(&entry.path())?;
                    fs::remove_dir_all(entry.path()).map_err(|_| "旧身份归档回收失败。")?;
                }
            }
        }
        private::sync_parent(&self.vault.join("identities.sqlite"));
        Ok(())
    }
}
