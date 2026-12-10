// [INPUT]: Cleaner 白名单、共享 Code 登录键常量、完整目录快照、用户保留策略与 JSON 配置。
// [OUTPUT]: Desktop OAuth缓存/账号标识按字段暂存与恢复；受限身份目标、Windows 普通叶节点大小写兼容与受限商店重定向、逐来源路径诊断、macOS 固定 Cache.noindex 别名兼容、独立于当前磁盘发现的根目录备份许可、窄配置提取/清空/恢复、保留策略与桌面身份元数据检测、进程结果和瞬态锁分类；不自动删除锁。
// [POS]: 身份保险库复用原有路径边界；不扫描项目源码、Shell 或系统代理配置。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md
use super::*;
use crate::identities::Policy;
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Source {
    pub path: PathBuf,
    pub category: String,
    pub keys: Vec<String>,
}
pub(crate) fn credential_keys(policy: &Policy) -> Vec<String> {
    let mut keys = config::CREDENTIAL_KEYS
        .iter()
        .map(|key| (*key).into())
        .collect::<Vec<String>>();
    if !policy.mcp {
        keys.extend(
            [
                "mcpOAuth",
                "mcpOAuthClientConfig",
                "mcpXaaIdp",
                "mcpXaaIdpConfig",
            ]
            .map(str::to_string),
        );
    }
    if !policy.plugins {
        keys.push("pluginSecrets".into());
    }
    keys
}
pub(crate) const SETTINGS_IDENTITY_KEYS: &[&str] = &[
    "env.CLAUDE_CODE_OAUTH_TOKEN",
    "env.ANTHROPIC_API_KEY",
    "env.ANTHROPIC_AUTH_TOKEN",
    "apiKeyHelper",
];
// Desktop 的身份字段与 Cookie/Safe Storage 一起切换，其他偏好仍留在工作区。
pub(crate) const DESKTOP_IDENTITY_KEYS: &[&str] = &[
    "oauth:tokenCache", "oauth:tokenCacheV2", "lastKnownAccountUuid",
];
fn definitions(root: &Path, policy: &Policy) -> Vec<Source> {
    let mut result: Vec<_> = targets::definitions(root)
        .into_iter()
        .filter(|t| {
            (matches!(t.group, "cache" | "history" | "account" | "desktop")
                || (t.group == "backups"
                    && (t.path.starts_with(root.join(".claude"))
                        || t.path.file_name().is_some_and(|n| {
                            n.to_string_lossy().starts_with(".claude.json.backup")
                        }))))
                && !(t.group == "history" && policy.history)
                && !(t.group == "cache" && policy.cache)
        })
        .map(|t| Source {
            path: t.path,
            category: t.group.into(),
            keys: if matches!(t.operation, Operation::Edit(config::EditKind::Account)) {
                config::ACCOUNT_KEYS.iter().map(|s| s.to_string()).collect()
            } else {
                Vec::new()
            },
        })
        .collect();
    if let Some(source) = result
        .iter_mut()
        .find(|s| s.path == root.join(".claude.json"))
    {
        if !policy.mcp {
            source.keys.push("mcpServers".into());
        }
        if !policy.projects {
            source.keys.push("projects".into());
            source.keys.push("githubRepoPaths".into());
        }
    }
    if let Some(source) = result
        .iter_mut()
        .find(|s| s.path == root.join(".claude/.credentials.json"))
    {
        source.keys = credential_keys(policy);
    }
    // Windows 的 Desktop 同样把 OAuth 缓存存在 config.json（DPAPI 加密，本机同一用户共用），一起随身份切换。
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    for desktop in targets::desktop_roots(root) {
        result.push(Source {
            path: desktop.join("config.json"),
            category: "desktop".into(),
            keys: DESKTOP_IDENTITY_KEYS.iter().map(|k| (*k).into()).collect(),
        });
    }
    if !policy.mcp {
        let roots: std::collections::BTreeSet<_> = result
            .iter()
            .filter(|s| {
                s.category == "desktop" && s.path.file_name().is_some_and(|n| n == "Local Storage")
            })
            .filter_map(|s| s.path.parent().map(Path::to_path_buf))
            .collect();
        for desktop in roots {
            result.push(Source {
                path: desktop.join("claude_desktop_config.json"),
                category: "mcp".into(),
                keys: vec!["mcpServers".into()],
            });
        }
    }
    for name in ["settings.json", "settings.local.json"] {
        result.push(Source {
            path: root.join(".claude").join(name),
            category: "settings".into(),
            keys: if policy.settings {
                SETTINGS_IDENTITY_KEYS.iter().map(|k| (*k).into()).collect()
            } else {
                Vec::new()
            },
        });
    }
    for (category, keep, names) in [
        (
            "skills",
            policy.skills,
            vec!["skills", "commands", "agents", "hooks"],
        ),
        ("plugins", policy.plugins, vec!["plugins"]),
        ("mcp", policy.mcp, vec![".mcp.json"]),
    ] {
        if !keep {
            for name in names {
                result.push(Source {
                    path: root.join(".claude").join(name),
                    category: category.into(),
                    keys: Vec::new(),
                });
            }
        }
    }
    #[cfg(target_os = "macos")]
    if !policy.cache {
        result.push(Source {
            path: root.join("Library/Application Support/Claude/Cache.noindex"),
            category: "cache".into(),
            keys: Vec::new(),
        });
    }
    result.sort_by(|a, b| a.path.cmp(&b.path));
    result.dedup_by(|a, b| a.path == b.path);
    result
}
fn canonical_source(path: &Path) -> bool {
    let Ok(actual) = canonicalize(path) else { return false };
    if actual == path { return true; }
    // Windows 会将普通 logs 解析成实际的 Logs；只接受叶节点的 ASCII 大小写差异。
    // 父路径仍须逐字相同，不能借此放行 junction、路径重定向或其他目录别名。
    #[cfg(windows)]
    if actual.parent() == path.parent() {
        return actual.file_name().and_then(|n| n.to_str())
            .zip(path.file_name().and_then(|n| n.to_str()))
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    }
    #[cfg(windows)]
    if let Some(expected) = crate::windows::paths::package_source(path) {
        return actual == expected || (actual.parent() == expected.parent()
            && actual.file_name().zip(expected.file_name()).is_some_and(|(a, b)|
                a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())));
    }
    false
}
// 只解析 Claude 的固定相对缓存别名；保留链接本身，空身份允许目标暂时不存在。
// 旧归档的 Cache 来源也在实际操作前通过同一入口映射，不改写归档。
pub(crate) fn resolve_source(root: &Path, source: &Source) -> Result<Source, String> {
    #[cfg(target_os = "macos")]
    if source.category == "cache" && source.keys.is_empty()
        && source.path == root.join("Library/Application Support/Claude/Cache")
        && fs::symlink_metadata(&source.path).is_ok_and(|m| m.file_type().is_symlink())
    {
        let parent = source.path.parent().unwrap();
        crate::identities::private::parents(parent)?;
        if !canonical_source(parent)
            || fs::read_link(&source.path).map_err(|e| e.to_string())? != Path::new("Cache.noindex")
        {
            return Err("Claude 缓存链接不符合固定同目录布局。".into());
        }
        let mut resolved = source.clone();
        resolved.path = parent.join("Cache.noindex");
        match fs::symlink_metadata(&resolved.path) {
            Ok(meta) => {
                if linked(&meta) || !meta.is_dir() || !canonical_source(&resolved.path) {
                    return Err("Claude 缓存链接目标必须是同目录普通文件夹。".into());
                }
                crate::identities::private::safe(&resolved.path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        return Ok(resolved);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = root;
    Ok(source.clone())
}
pub(crate) fn sources(root: &Path, policy: &Policy) -> Result<Vec<Source>, String> {
    sources_reported(root, policy, None)
}
pub(crate) fn sources_reported(root: &Path, policy: &Policy, reporter: Option<&crate::progress::Reporter>) -> Result<Vec<Source>, String> {
    let mut result = Vec::new();
    for source in definitions(root, policy) {
        let mut source = resolve_source(root, &source)?;
        if result.iter().any(|s: &Source| s.path == source.path) { continue; }
        let meta = match fs::symlink_metadata(&source.path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err("身份数据无法完整读取；未修改任何数据。".into()),
        };
        if let Some(reporter) = reporter {
            reporter.diagnostic(serde_json::json!({"event":"source_check", "path": source.path,
                "resolved": canonicalize(&source.path).ok(), "linked": linked(&meta),
                "category": source.category}));
        }
        if linked(&meta) || !canonical_source(&source.path) {
            return Err(format!("身份路径包含链接或特殊文件：{}（规范路径不匹配或节点为链接）。", source.path.display()));
        }
        crate::identities::private::parents(source.path.parent().ok_or("身份路径无效。")?)?;
        crate::identities::private::safe(&source.path)?;
        targets::measure(&source.path)?;
        if source.path == root.join(".claude.json") && !policy.settings {
            let value: serde_json::Value =
                serde_json::from_slice(&fs::read(&source.path).map_err(|_| "身份配置无法读取。")?)
                    .map_err(|_| "身份配置不是有效 JSON。")?;
            let object = value.as_object().ok_or("身份配置不是对象。")?;
            source.keys = object
                .keys()
                .filter(|k| {
                    !(policy.mcp && *k == "mcpServers")
                        && !(policy.projects && (*k == "projects" || *k == "githubRepoPaths"))
                })
                .cloned()
                .collect();
            if source.keys.is_empty() {
                continue;
            }
        }
        if !source.keys.is_empty() {
            let text = fs::read_to_string(&source.path).map_err(|_| "身份配置无法读取。")?;
            if extract(&source, &text)?
                .as_object()
                .is_some_and(|o| o.is_empty())
            {
                continue;
            }
        }
        result.push(source);
    }
    let all = result.clone();
    result.retain(|s| {
        !all.iter()
            .any(|p| p.path != s.path && p.keys.is_empty() && s.path.starts_with(&p.path))
    });
    Ok(result)
}
pub(crate) fn allowed(root: &Path, source: &Source) -> bool {
    let all = definitions(root, &Policy::all());
    let known = all.iter().any(|t| {
        t.path == source.path
            && t.category == source.category
            // 部分字段白名单不能被空 keys 绕过成整文件恢复。
            && !(t.category == "desktop" && t.path.file_name().is_some_and(|n| n == "config.json") && source.keys.is_empty())
            && ((source.path == root.join(".claude.json")
                && source.category == "account"
                && !source.keys.is_empty()
                && source
                    .keys
                    .iter()
                    .all(|k| !k.contains('.') && !k.contains('/')))
                || source.keys.iter().all(|k| t.keys.contains(k))
                || (source.category == "settings"
                    && source
                        .keys
                        .iter()
                        .all(|k| SETTINGS_IDENTITY_KEYS.contains(&k.as_str()))))
    });
    let special = source.keys.is_empty()
        && [
            (
                "Library/Preferences/ByHost",
                "com.anthropic.claudefordesktop",
                "desktop",
            ),
            ("Library/Caches", "com.anthropic.claudefordesktop", "cache"),
            ("Library/Logs/DiagnosticReports", "Claude", "cache"),
            ("Library/Application Support/CrashReporter", "Claude", "cache"),
        ]
        .iter()
        .any(|(parent, prefix, category)| {
            source.category == *category
                && source.path.parent() == Some(root.join(parent).as_path())
                && source
                    .path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with(prefix))
        });
    let root_backup = source.keys.is_empty()
        && source.category == "backups"
        && source.path.parent() == Some(root)
        && source
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name == ".claude.json.backup" || name.starts_with(".claude.json.backup.")
            });
    known || special || root_backup
}
pub(crate) fn fingerprint(path: &Path) -> Result<Vec<u8>, String> {
    Ok(targets::measure(path)?.2)
}
fn pointer(key: &str) -> String {
    format!("/{}", key.replace('.', "/"))
}
pub(crate) fn extract(source: &Source, text: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "身份配置不是有效 JSON。")?;
    if !value.is_object() {
        return Err("身份配置不是对象。".into());
    }
    Ok(serde_json::Value::Object(
        source
            .keys
            .iter()
            .filter_map(|k| value.pointer(&pointer(k)).cloned().map(|v| (k.clone(), v)))
            .collect(),
    ))
}
pub(crate) fn apply_config(source: &Source, saved: &serde_json::Value) -> Result<(), String> {
    if source.path.exists() {
        crate::identities::private::protect(&source.path)?;
    }
    let text = if source.path.exists() {
        fs::read_to_string(&source.path).map_err(|_| "身份配置无法读取。")?
    } else {
        "{}".into()
    };
    let mut current: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "身份配置不是有效 JSON。")?;
    if !current.is_object() {
        return Err("身份配置不是对象。".into());
    }
    for key in &source.keys {
        let mut parts = key.split('.');
        let first = parts.next().unwrap();
        let obj = if let Some(second) = parts.next() {
            let parent = current
                .as_object_mut()
                .unwrap()
                .entry(first)
                .or_insert_with(|| serde_json::json!({}));
            let object = parent.as_object_mut().ok_or("身份配置不是对象。")?;
            if let Some(v) = saved.get(key) {
                object.insert(second.into(), v.clone());
            } else {
                object.remove(second);
            }
            continue;
        } else {
            current.as_object_mut().unwrap()
        };
        if let Some(v) = saved.get(key) {
            obj.insert(first.into(), v.clone());
        } else {
            obj.remove(first);
        }
    }
    let bytes = serde_json::to_vec_pretty(&current).map_err(|_| "身份配置无法保存。")?;
    if source.path.exists() {
        file_io::atomic_write(&source.path, &bytes, 0o600)
    } else {
        crate::identities::private::write(&source.path, &bytes)
    }
}
pub(crate) fn root() -> Result<PathBuf, String> {
    home()
}
pub(crate) fn ensure_stopped() -> Result<(), String> {
    if running()? {
        Err("请先结束 Claude 进程，再切换身份。".into())
    } else {
        Ok(())
    }
}

pub(crate) fn running_processes() -> Result<Vec<ClaudeProcess>, String> {
    super::processes()
}

// ----- 锁仅从备份/恢复中排除，不借备份或结束进程删除工作区文件 -----
pub(crate) fn transient_lock(root: &Path, source: &Path, data: &Path) -> bool {
    targets::transient_lock(root, source, data)
}

pub(crate) fn account_key(key: &str) -> bool {
    config::ACCOUNT_KEYS.contains(&key)
}

// ----- 只检查桌面身份路径元数据，不读取 Cookie 或数据库正文 -----
/// Desktop 资料目录（macOS 应用支持目录；Windows 的 Roaming/Local 与 MSIX 路径）。
pub(crate) fn desktop_roots(root: &Path) -> Vec<std::path::PathBuf> {
    targets::desktop_roots(root)
}
pub(crate) fn desktop_present(root: &Path) -> bool {
    definitions(root, &Policy::default())
        .into_iter()
        .filter(|s| s.category == "desktop")
        .any(|s| {
            crate::identities::private::parents(s.path.parent().unwrap()).is_ok()
                && crate::identities::private::safe(&s.path).is_ok()
                && (s.keys.is_empty() || {
                    // 只剩界面偏好时不能把空身份误判为已登录；异常配置保守显示存在。
                    fs::metadata(&s.path).ok().filter(|m| m.len() <= 8 * 1024 * 1024)
                        .and_then(|_| fs::read_to_string(&s.path).ok())
                        .and_then(|text| extract(&s, &text).ok())
                        .map(|value| value.as_object().is_some_and(|o| !o.is_empty()))
                        .unwrap_or(true)
                })
        })
}
