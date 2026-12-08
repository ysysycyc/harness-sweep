use crate::adapters::AdapterError;
use crate::models::{
    CleanupActionEntry, CleanupMode, CleanupRequest, CleanupResult, CleanupSkippedEntry,
    ProcessGuardStatus,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const PROTECTED_TOP_LEVEL: &[&str] = &[
    ".credentials.yaml",
    ".anonymous-user-id",
    "profiles",
];

const CLEANABLE_GLOBAL_CACHES: &[&str] = &["logs", "tmp", "cache"];

pub fn execute_deepseek_cleanup(
    req: &CleanupRequest,
    process_guard: &ProcessGuardStatus,
) -> Result<CleanupResult, AdapterError> {
    let data_root = PathBuf::from(&req.data_root);
    if !data_root.is_dir() {
        return Err(AdapterError::InvalidDataRoot(req.data_root.clone()));
    }
    let canonical_root = fs::canonicalize(&data_root)?;

    let wants_session_delete =
        req.mode == CleanupMode::DeleteEntireSession && !req.session_ids_to_delete.is_empty();

    if wants_session_delete && process_guard.is_running {
        return Err(AdapterError::SafetyBlocked(
            "DeepSeek Harness is currently running. Quit DeepSeek Harness first before deleting entire sessions."
                .to_string(),
        ));
    }

    let mut result = CleanupResult {
        mode: req.mode,
        freed_bytes: 0,
        deleted_sessions: 0,
        deleted_files: 0,
        deleted_orphans: 0,
        vacuumed_dbs: 0,
        succeeded: Vec::new(),
        skipped: Vec::new(),
        errors: Vec::new(),
    };

    let mut deleted_ids: HashSet<String> = HashSet::new();

    // 1. Delete entire sessions (offline only) + remove projection cache + prune workspace.json
    if wants_session_delete {
        let session_dirs = locate_session_dirs(&canonical_root);
        let projcache_dir = canonical_root
            .join("storages")
            .join("session_projcache")
            .join("sessions");

        for raw_id in &req.session_ids_to_delete {
            if !is_safe_segment(raw_id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: raw_id.clone(),
                    reason: "Invalid session identifier".to_string(),
                });
                continue;
            }

            let mut session_freed = 0u64;
            let mut had_any = false;

            if let Some(sdir) = session_dirs.get(raw_id) {
                if sdir.is_dir() {
                    had_any = true;
                    let sz = dir_total_bytes(sdir);
                    match fs::remove_dir_all(sdir) {
                        Ok(()) => session_freed = session_freed.saturating_add(sz),
                        Err(e) => result.skipped.push(CleanupSkippedEntry {
                            target: sdir.to_string_lossy().to_string(),
                            reason: format!("Could not remove session directory: {e}"),
                        }),
                    }
                }
            }

            let cache_file = projcache_dir.join(format!("{raw_id}.json"));
            if cache_file.is_file() {
                had_any = true;
                let sz = fs::metadata(&cache_file).map(|m| m.len()).unwrap_or(0);
                if fs::remove_file(&cache_file).is_ok() {
                    session_freed = session_freed.saturating_add(sz);
                }
            }

            if had_any {
                deleted_ids.insert(raw_id.clone());
                result.deleted_sessions += 1;
                result.freed_bytes = result.freed_bytes.saturating_add(session_freed);
                result.succeeded.push(CleanupActionEntry {
                    target: raw_id.clone(),
                    action: "delete_deepseek_session".to_string(),
                    freed_bytes: session_freed,
                });
            }
        }

        if !deleted_ids.is_empty() {
            if let Err(e) = prune_workspace_json(&canonical_root, &deleted_ids) {
                result
                    .errors
                    .push(format!("Failed updating storages/workspace.json: {e}"));
            }
        }
    }

    // 2. Delete selected attachment / projection cache files (SlimKeepSession)
    for raw_path in &req.attachment_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if let Err(reason) = validate_deepseek_attachment_path(&canonical_root, &canon) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason,
            });
            continue;
        }

        if canon.is_file() {
            let sz = fs::metadata(&canon).map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(&canon) {
                Ok(()) => {
                    result.deleted_files += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(sz);
                    result.succeeded.push(CleanupActionEntry {
                        target: raw_path.clone(),
                        action: "delete_attachment".to_string(),
                        freed_bytes: sz,
                    });
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("File locked or inaccessible: {e}"),
                }),
            }
        }
    }

    // 3. Delete selected orphans (orphaned projection cache JSONs & global temp/log caches)
    for raw_path in &req.orphan_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if is_protected_path(&canonical_root, &canon) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason: "Protected DeepSeek Harness credentials, profile, or workspace index"
                    .to_string(),
            });
            continue;
        }

        let is_global_cache = CLEANABLE_GLOBAL_CACHES
            .iter()
            .any(|name| canon == canonical_root.join(name));
        if is_global_cache && canon.is_dir() {
            let (freed, skipped) = clear_directory_contents(&canon);
            result.deleted_orphans += 1;
            result.freed_bytes = result.freed_bytes.saturating_add(freed);
            result.succeeded.push(CleanupActionEntry {
                target: raw_path.clone(),
                action: "clear_dsh_cache".to_string(),
                freed_bytes: freed,
            });
            result.skipped.extend(skipped);
            continue;
        }

        let projcache_base = canonical_root
            .join("storages")
            .join("session_projcache")
            .join("sessions");
        if canon.starts_with(&projcache_base) && canon.is_file() {
            let sz = fs::metadata(&canon).map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(&canon) {
                Ok(()) => {
                    result.deleted_orphans += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(sz);
                    result.succeeded.push(CleanupActionEntry {
                        target: raw_path.clone(),
                        action: "delete_orphan_projcache".to_string(),
                        freed_bytes: sz,
                    });
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("Could not remove orphan cache file: {e}"),
                }),
            }
        } else {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason: "Blocked: path is outside allowed DeepSeek Harness cleanup directories"
                    .to_string(),
            });
        }
    }

    Ok(result)
}

fn is_safe_segment(s: &str) -> bool {
    !s.is_empty() && !s.contains('/') && !s.contains('\\') && !s.contains("..") && s.len() <= 128
}

fn is_protected_path(root: &Path, candidate: &Path) -> bool {
    for name in PROTECTED_TOP_LEVEL {
        let p = root.join(name);
        if candidate == p || candidate.starts_with(&p) {
            return true;
        }
    }
    if candidate == root.join("storages").join("workspace.json") {
        return true;
    }
    false
}

fn validate_deepseek_attachment_path(root: &Path, candidate: &Path) -> Result<(), String> {
    if is_protected_path(root, candidate) {
        return Err("Blocked: protected DeepSeek Harness credentials or profile path".to_string());
    }

    // Allow projection cache JSONs
    let projcache_base = root
        .join("storages")
        .join("session_projcache")
        .join("sessions");
    if candidate.starts_with(&projcache_base) && candidate != projcache_base {
        return Ok(());
    }

    // Allow non-primary attachment files inside `sessions/<ws>/<session-id>/...`
    let sessions_base = root.join("sessions");
    if let Ok(rel) = candidate.strip_prefix(&sessions_base) {
        if rel.components().count() >= 3 {
            let fname = candidate
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if !(fname.starts_with("session.") && fname.contains(".jsonl")) && fname != "session.lock"
            {
                return Ok(());
            }
            return Err("Blocked: primary session transcript cannot be deleted in slim mode".to_string());
        }
    }

    Err("Blocked: path is outside allowed DeepSeek Harness attachment directories".to_string())
}

fn locate_session_dirs(root: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let sessions_root = root.join("sessions");
    if !sessions_root.is_dir() {
        return map;
    }
    let Ok(ws_entries) = fs::read_dir(&sessions_root) else {
        return map;
    };
    for we in ws_entries.flatten() {
        let wp = we.path();
        if !wp.is_dir() {
            continue;
        }
        if let Ok(sentries) = fs::read_dir(&wp) {
            for se in sentries.flatten() {
                let sp = se.path();
                if sp.is_dir() {
                    let sid = se.file_name().to_string_lossy().to_string();
                    map.insert(sid, sp);
                }
            }
        }
    }
    map
}

fn prune_workspace_json(
    root: &Path,
    deleted_ids: &HashSet<String>,
) -> Result<(), std::io::Error> {
    let ws_path = root.join("storages").join("workspace.json");
    if !ws_path.is_file() {
        return Ok(());
    }
    let content = fs::read_to_string(&ws_path)?;
    let Ok(mut val) = serde_json::from_str::<Value>(&content) else {
        return Ok(());
    };

    for ptr in ["/global/archivedSessionIds", "/global/pinnedSessionIds"] {
        if let Some(arr) = val.pointer_mut(ptr).and_then(|v| v.as_array_mut()) {
            arr.retain(|v| {
                v.as_str()
                    .map(|id| !deleted_ids.contains(id))
                    .unwrap_or(true)
            });
        }
    }

    if let Some(workspaces) = val
        .pointer_mut("/tables/workspaces")
        .and_then(|v| v.as_object_mut())
    {
        for ws in workspaces.values_mut() {
            if let Some(sids) = ws.get_mut("sessionIds").and_then(|v| v.as_array_mut()) {
                sids.retain(|v| {
                    v.as_str()
                        .map(|id| !deleted_ids.contains(id))
                        .unwrap_or(true)
                });
            }
        }
    }

    let tmp = root
        .join("storages")
        .join(".workspace.json.sweep.tmp");
    let serialized = serde_json::to_string_pretty(&val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    fs::write(&tmp, serialized)?;
    fs::rename(&tmp, &ws_path)?;
    Ok(())
}

fn clear_directory_contents(dir: &Path) -> (u64, Vec<CleanupSkippedEntry>) {
    let mut freed = 0u64;
    let mut skipped = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, skipped);
    };
    for entry in entries.flatten() {
        let ep = entry.path();
        let Ok(meta) = fs::symlink_metadata(&ep) else {
            continue;
        };
        if meta.file_type().is_symlink() || meta.is_file() {
            let sz = if meta.is_file() { meta.len() } else { 0 };
            match fs::remove_file(&ep) {
                Ok(()) => freed = freed.saturating_add(sz),
                Err(e) => skipped.push(CleanupSkippedEntry {
                    target: ep.to_string_lossy().to_string(),
                    reason: format!("Could not remove cache entry: {e}"),
                }),
            }
        } else if meta.is_dir() {
            let sz = dir_total_bytes(&ep);
            match fs::remove_dir_all(&ep) {
                Ok(()) => freed = freed.saturating_add(sz),
                Err(e) => skipped.push(CleanupSkippedEntry {
                    target: ep.to_string_lossy().to_string(),
                    reason: format!("Could not remove cache dir: {e}"),
                }),
            }
        }
    }
    (freed, skipped)
}

fn dir_total_bytes(dir: &Path) -> u64 {
    WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::deepseek::scanner::scan_deepseek;
    use tempfile::TempDir;

    fn offline_guard() -> ProcessGuardStatus {
        ProcessGuardStatus {
            is_running: false,
            blocking_processes: vec![],
            can_delete_sessions: true,
            can_vacuum_db: true,
            can_clean_inactive_attachments: true,
        }
    }

    fn online_guard() -> ProcessGuardStatus {
        ProcessGuardStatus {
            is_running: true,
            blocking_processes: vec![],
            can_delete_sessions: false,
            can_vacuum_db: false,
            can_clean_inactive_attachments: true,
        }
    }

    fn create_mock_dsh_root() -> TempDir {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        let sid1 = "session-43563b82-6d05-48b6-8627-017bfbc27009";
        let sid_orphan = "session-deadbeef-0000-4000-8000-000000000000";

        let sdir = root.join(format!("sessions/--Users-dev-ws--/{sid1}"));
        let cache_dir = root.join("storages/session_projcache/sessions");
        fs::create_dir_all(&sdir).unwrap();
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(root.join("profiles/desktop")).unwrap();

        // Protected credentials & profiles
        fs::write(root.join(".credentials.yaml"), b"token: secret").unwrap();
        fs::write(root.join("profiles/desktop/cordis.yml"), b"plugins: {}").unwrap();

        // Session files
        fs::write(sdir.join("session.v4.jsonl.zstd"), vec![1u8; 40_000]).unwrap();
        fs::write(sdir.join("session.lock"), b"").unwrap();
        fs::write(sdir.join("capture.png"), vec![2u8; 12_000]).unwrap();

        // Projection caches (one active + one orphan)
        fs::write(
            cache_dir.join(format!("{sid1}.json")),
            r#"{
              "version": 7,
              "record": {
                "identity": { "createdAt": 1792659414293, "cwd": "/Users/dev/ws" },
                "rows": {
                  "title": { "val": "测试 DeepSeek 会话" },
                  "titleInput": { "val": { "first": { "text": "hello" }, "count": 3 } }
                }
              }
            }"#,
        )
        .unwrap();
        fs::write(cache_dir.join(format!("{sid_orphan}.json")), vec![3u8; 4_000]).unwrap();

        // workspace.json
        fs::write(
            root.join("storages/workspace.json"),
            format!(
                r#"{{
                  "global": {{
                    "archivedSessionIds": ["{sid1}"],
                    "pinnedSessionIds": []
                  }},
                  "tables": {{
                    "workspaces": {{
                      "ws-1": {{
                        "path": "/Users/dev/ws",
                        "title": "my-ws",
                        "sessionIds": ["{sid1}"]
                      }}
                    }}
                  }}
                }}"#
            ),
        )
        .unwrap();

        dir
    }

    #[test]
    fn scans_deepseek_sessions_archived_and_orphan_cache() {
        let dir = create_mock_dsh_root();
        let report = scan_deepseek(dir.path(), offline_guard()).unwrap();

        assert_eq!(report.harness_id, "deepseek");
        assert_eq!(report.totals.top_level_sessions, 1);
        assert_eq!(report.sessions[0].title, "测试 DeepSeek 会话");
        assert!(report.sessions[0].archived);
        assert_eq!(report.sessions[0].project_label, "my-ws");
        assert!(report
            .orphans
            .iter()
            .any(|o| o.id.starts_with("dsh-orphan-cache-")));
    }

    #[test]
    fn slim_mode_protects_credentials_and_primary_transcript() {
        let dir = create_mock_dsh_root();
        let root = dir.path();
        let sid1 = "session-43563b82-6d05-48b6-8627-017bfbc27009";

        let req = CleanupRequest {
            harness_id: "deepseek".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::SlimKeepSession,
            session_ids_to_delete: vec![],
            attachment_paths: vec![
                root.join(format!("sessions/--Users-dev-ws--/{sid1}/capture.png"))
                    .to_string_lossy()
                    .to_string(),
                root.join(format!(
                    "sessions/--Users-dev-ws--/{sid1}/session.v4.jsonl.zstd"
                ))
                .to_string_lossy()
                .to_string(),
            ],
            orphan_paths: vec![
                root.join("storages/session_projcache/sessions/session-deadbeef-0000-4000-8000-000000000000.json")
                    .to_string_lossy()
                    .to_string(),
                root.join(".credentials.yaml").to_string_lossy().to_string(),
            ],
            session_ids_to_vacuum: vec![],
        };

        let res = execute_deepseek_cleanup(&req, &online_guard()).unwrap();
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.deleted_orphans, 1);
        assert_eq!(res.skipped.len(), 2); // primary transcript + credentials blocked
        assert!(root.join(".credentials.yaml").exists());
        assert!(root
            .join(format!(
                "sessions/--Users-dev-ws--/{sid1}/session.v4.jsonl.zstd"
            ))
            .exists());
        assert!(!root
            .join(format!("sessions/--Users-dev-ws--/{sid1}/capture.png"))
            .exists());
    }

    #[test]
    fn deletes_deepseek_session_offline_and_prunes_workspace_json() {
        let dir = create_mock_dsh_root();
        let root = dir.path();
        let sid1 = "session-43563b82-6d05-48b6-8627-017bfbc27009";

        let req = CleanupRequest {
            harness_id: "deepseek".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::DeleteEntireSession,
            session_ids_to_delete: vec![sid1.to_string()],
            attachment_paths: vec![],
            orphan_paths: vec![],
            session_ids_to_vacuum: vec![],
        };

        assert!(execute_deepseek_cleanup(&req, &online_guard()).is_err());

        let res = execute_deepseek_cleanup(&req, &offline_guard()).unwrap();
        assert_eq!(res.deleted_sessions, 1);
        assert!(!root.join(format!("sessions/--Users-dev-ws--/{sid1}")).exists());
        assert!(!root
            .join(format!("storages/session_projcache/sessions/{sid1}.json"))
            .exists());

        let ws_text = fs::read_to_string(root.join("storages/workspace.json")).unwrap();
        assert!(!ws_text.contains(sid1));
    }
}
