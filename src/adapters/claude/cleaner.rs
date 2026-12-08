use crate::adapters::AdapterError;
use crate::models::{
    CleanupActionEntry, CleanupMode, CleanupRequest, CleanupResult, CleanupSkippedEntry,
    ProcessGuardStatus,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const PROTECTED_TOP_LEVEL: &[&str] = &[
    "settings.json",
    "skills",
    "skills.disabled",
    "plugins",
    "ssh",
    "ide",
    "state",
    "stats-cache.json",
];

const CLEANABLE_GLOBAL_CACHES: &[&str] = &[
    "paste-cache",
    "debug",
    "shell-snapshots",
    "cache",
    "telemetry",
    "backups",
];

pub fn execute_claude_cleanup(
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
            "Claude Code is currently running. Quit Claude Code first before deleting entire sessions."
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

    let mut deleted_root_session_ids: HashSet<String> = HashSet::new();

    // 1. Delete entire sessions (offline only)
    if wants_session_delete {
        let session_locations = locate_project_sessions(&canonical_root);
        let mut projects_to_prune_index: HashMap<PathBuf, HashSet<String>> = HashMap::new();

        for raw_id in &req.session_ids_to_delete {
            // Subagent child ID format: `<parent_id>::subagent::<stem>`
            if let Some((parent_id, sub_stem)) = raw_id.split_once("::subagent::") {
                if deleted_root_session_ids.contains(parent_id) {
                    continue;
                }
                if !is_safe_segment(parent_id) || !is_safe_segment(sub_stem) {
                    continue;
                }
                if let Some((proj_dir, _)) = session_locations.get(parent_id) {
                    let sub_dir = proj_dir.join(parent_id).join("subagents");
                    let mut sub_freed = 0u64;
                    let mut found = false;
                    for ext in ["jsonl", "meta.json"] {
                        let p = sub_dir.join(format!("{sub_stem}.{ext}"));
                        if p.is_file() {
                            found = true;
                            let sz = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                            if fs::remove_file(&p).is_ok() {
                                sub_freed = sub_freed.saturating_add(sz);
                            }
                        }
                    }
                    if found {
                        result.deleted_sessions += 1;
                        result.freed_bytes = result.freed_bytes.saturating_add(sub_freed);
                        result.succeeded.push(CleanupActionEntry {
                            target: raw_id.clone(),
                            action: "delete_claude_subagent".to_string(),
                            freed_bytes: sub_freed,
                        });
                    }
                }
                continue;
            }

            if !is_safe_segment(raw_id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: raw_id.clone(),
                    reason: "Invalid session identifier".to_string(),
                });
                continue;
            }

            let mut session_freed = 0u64;
            let mut had_any = false;

            if let Some((proj_dir, jsonl_path)) = session_locations.get(raw_id) {
                if jsonl_path.is_file() {
                    had_any = true;
                    let sz = fs::metadata(jsonl_path).map(|m| m.len()).unwrap_or(0);
                    match fs::remove_file(jsonl_path) {
                        Ok(()) => session_freed = session_freed.saturating_add(sz),
                        Err(e) => result.skipped.push(CleanupSkippedEntry {
                            target: jsonl_path.to_string_lossy().to_string(),
                            reason: format!("Could not remove session jsonl: {e}"),
                        }),
                    }
                }

                let sidecar = proj_dir.join(raw_id);
                if sidecar.is_dir() {
                    had_any = true;
                    let sz = dir_total_bytes(&sidecar);
                    match fs::remove_dir_all(&sidecar) {
                        Ok(()) => session_freed = session_freed.saturating_add(sz),
                        Err(e) => result.skipped.push(CleanupSkippedEntry {
                            target: sidecar.to_string_lossy().to_string(),
                            reason: format!("Could not remove sidecar directory: {e}"),
                        }),
                    }
                }

                projects_to_prune_index
                    .entry(proj_dir.clone())
                    .or_default()
                    .insert(raw_id.clone());
            }

            // Also remove per-session file-history/<id> and session-env/<id>
            for aux in ["file-history", "session-env"] {
                let p = canonical_root.join(aux).join(raw_id);
                if p.is_dir() {
                    had_any = true;
                    let sz = dir_total_bytes(&p);
                    if fs::remove_dir_all(&p).is_ok() {
                        session_freed = session_freed.saturating_add(sz);
                    }
                }
            }

            if had_any {
                deleted_root_session_ids.insert(raw_id.clone());
                result.deleted_sessions += 1;
                result.freed_bytes = result.freed_bytes.saturating_add(session_freed);
                result.succeeded.push(CleanupActionEntry {
                    target: raw_id.clone(),
                    action: "delete_claude_session".to_string(),
                    freed_bytes: session_freed,
                });
            }
        }

        // Atomically update each affected project's sessions-index.json
        for (proj_dir, ids) in projects_to_prune_index {
            if let Err(e) = prune_sessions_index_json(&proj_dir, &ids) {
                result.errors.push(format!(
                    "Failed updating sessions-index.json in {:?}: {e}",
                    proj_dir
                ));
            }
        }
    }

    // 2. Delete selected attachment files (file-history, session-env, or session sidecar files)
    let mut dirs_to_prune: HashSet<PathBuf> = HashSet::new();
    for raw_path in &req.attachment_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if let Err(reason) = validate_claude_attachment_path(&canonical_root, &canon) {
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
                    if let Some(parent) = canon.parent() {
                        dirs_to_prune.insert(parent.to_path_buf());
                    }
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("File locked or inaccessible: {e}"),
                }),
            }
        }
    }

    for dir in dirs_to_prune {
        prune_empty_dir_if_safe(&canonical_root, &dir);
    }

    // 3. Clean selected global caches and orphan dirs
    for raw_path in &req.orphan_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if is_protected_path(&canonical_root, &canon) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason: "Protected Claude configuration or memory path".to_string(),
            });
            continue;
        }

        // Global cleanable cache directories: clear contents while keeping root dir
        let is_global_cache = CLEANABLE_GLOBAL_CACHES
            .iter()
            .any(|name| canon == canonical_root.join(name));

        if is_global_cache && canon.is_dir() {
            let (freed, skipped) = clear_directory_contents(&canon);
            result.deleted_orphans += 1;
            result.freed_bytes = result.freed_bytes.saturating_add(freed);
            result.succeeded.push(CleanupActionEntry {
                target: raw_path.clone(),
                action: "clear_claude_cache".to_string(),
                freed_bytes: freed,
            });
            result.skipped.extend(skipped);
            continue;
        }

        // Orphan file-history/<uuid> or session-env/<uuid>
        let in_allowed = ["file-history", "session-env"].iter().any(|sub| {
            let sp = canonical_root.join(sub);
            canon.starts_with(&sp) && canon != sp
        });
        if !in_allowed {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason: "Blocked: path is outside allowed Claude cleanup directories".to_string(),
            });
            continue;
        }

        if canon.is_dir() {
            let sz = dir_total_bytes(&canon);
            match fs::remove_dir_all(&canon) {
                Ok(()) => {
                    result.deleted_orphans += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(sz);
                    result.succeeded.push(CleanupActionEntry {
                        target: raw_path.clone(),
                        action: "delete_orphan_dir".to_string(),
                        freed_bytes: sz,
                    });
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("Could not remove orphan dir: {e}"),
                }),
            }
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
    // Permanently protect `projects/<project>/memory/...` (long-term MEMORY.md etc.)
    let projects = root.join("projects");
    if let Ok(rel) = candidate.strip_prefix(&projects) {
        let mut comps = rel.components();
        let _proj = comps.next();
        if let Some(second) = comps.next() {
            if second.as_os_str() == "memory" {
                return true;
            }
        }
    }
    false
}

fn validate_claude_attachment_path(root: &Path, candidate: &Path) -> Result<(), String> {
    if is_protected_path(root, candidate) {
        return Err("Blocked: protected Claude settings or project memory path".to_string());
    }

    for sub in ["file-history", "session-env"] {
        let sp = root.join(sub);
        if candidate.starts_with(&sp) && candidate != sp {
            return Ok(());
        }
    }

    // Also allow files nested inside `projects/<project>/<session-uuid>/...` (depth >= 3 under projects/)
    let projects = root.join("projects");
    if let Ok(rel) = candidate.strip_prefix(&projects) {
        let count = rel.components().count();
        if count >= 3 {
            return Ok(());
        }
    }

    Err("Blocked: path is outside allowed Claude attachment directories".to_string())
}

fn locate_project_sessions(root: &Path) -> HashMap<String, (PathBuf, PathBuf)> {
    let mut map = HashMap::new();
    let projects = root.join("projects");
    if !projects.is_dir() {
        return map;
    }
    let Ok(proj_entries) = fs::read_dir(&projects) else {
        return map;
    };
    for pe in proj_entries.flatten() {
        let proj_dir = pe.path();
        if !proj_dir.is_dir() {
            continue;
        }
        if let Ok(items) = fs::read_dir(&proj_dir) {
            for item in items.flatten() {
                let p = item.path();
                if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        map.insert(stem.to_string(), (proj_dir.clone(), p));
                    }
                }
            }
        }
    }
    map
}

fn prune_sessions_index_json(
    proj_dir: &Path,
    deleted_ids: &HashSet<String>,
) -> Result<(), std::io::Error> {
    let idx_path = proj_dir.join("sessions-index.json");
    if !idx_path.is_file() {
        return Ok(());
    }
    let content = fs::read_to_string(&idx_path)?;
    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&content) else {
        return Ok(());
    };
    if let Some(entries) = val.get_mut("entries").and_then(|e| e.as_array_mut()) {
        entries.retain(|entry| {
            entry
                .get("sessionId")
                .and_then(|s| s.as_str())
                .map(|id| !deleted_ids.contains(id))
                .unwrap_or(true)
        });
    }
    let tmp = proj_dir.join(".sessions-index.json.sweep.tmp");
    let serialized = serde_json::to_string_pretty(&val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    fs::write(&tmp, serialized)?;
    fs::rename(&tmp, &idx_path)?;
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
        // Use symlink_metadata so dangling symlinks (like debug/latest) are also handled cleanly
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

fn prune_empty_dir_if_safe(root: &Path, dir: &Path) {
    let mut cur = dir.to_path_buf();
    for sub in ["file-history", "session-env"] {
        let base = root.join(sub);
        while cur.starts_with(&base) && cur != base {
            let is_empty = fs::read_dir(&cur)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false);
            if !is_empty || fs::remove_dir(&cur).is_err() {
                break;
            }
            match cur.parent() {
                Some(p) => cur = p.to_path_buf(),
                None => break,
            }
        }
    }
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
    use crate::adapters::claude::scanner::scan_claude;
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

    fn create_mock_claude_root() -> TempDir {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        let proj = root.join("projects/-Users-dev-my-app");
        let sid = "4e6a415e-5aca-4611-9597-1dde24c6c647";
        fs::create_dir_all(proj.join("memory")).unwrap();
        fs::create_dir_all(proj.join(sid).join("subagents")).unwrap();
        fs::create_dir_all(proj.join(sid).join("tool-results")).unwrap();
        fs::create_dir_all(root.join("file-history").join(sid)).unwrap();
        fs::create_dir_all(root.join("file-history/orphan-session-id")).unwrap();
        fs::create_dir_all(root.join("paste-cache")).unwrap();
        fs::create_dir_all(root.join("debug")).unwrap();

        // Protected settings & project memory
        fs::write(root.join("settings.json"), b"{\"theme\":\"dark\"}").unwrap();
        fs::write(proj.join("memory/MEMORY.md"), b"# Important project memory").unwrap();

        // Main session + sidecar + subagent
        fs::write(
            proj.join(format!("{sid}.jsonl")),
            "{\"type\":\"user\",\"message\":{\"content\":\"Refactor auth middleware\"}}\n",
        )
        .unwrap();
        fs::write(
            proj.join(sid).join("custom-title.json"),
            r#"{"customTitle":"Auth Middleware Refactor"}"#,
        )
        .unwrap();
        fs::write(
            proj.join(sid).join("tool-results/output_1.txt"),
            vec![1u8; 15_000],
        )
        .unwrap();
        fs::write(
            proj.join(sid).join("subagents/agent-a1.jsonl"),
            vec![2u8; 6_000],
        )
        .unwrap();

        // sessions-index.json
        fs::write(
            proj.join("sessions-index.json"),
            format!(
                r#"{{"version":1,"entries":[{{"sessionId":"{sid}","summary":"Auth Refactor","messageCount":12}}]}}"#
            ),
        )
        .unwrap();

        // File history & caches
        fs::write(root.join("file-history").join(sid).join("v1.bak"), vec![3u8; 9_000]).unwrap();
        fs::write(
            root.join("file-history/orphan-session-id/old.bak"),
            vec![4u8; 7_000],
        )
        .unwrap();
        fs::write(root.join("paste-cache/clip_1.png"), vec![5u8; 11_000]).unwrap();
        fs::write(root.join("debug/session.log"), vec![6u8; 5_000]).unwrap();

        dir
    }

    #[test]
    fn scans_claude_sessions_subagents_and_caches() {
        let dir = create_mock_claude_root();
        let report = scan_claude(dir.path(), offline_guard()).unwrap();

        assert_eq!(report.harness_id, "claude-code");
        assert_eq!(report.totals.top_level_sessions, 1);
        assert_eq!(report.totals.subagent_sessions, 1);
        assert_eq!(report.sessions[0].title, "Auth Middleware Refactor");
        assert_eq!(report.sessions[0].children.len(), 1);
        assert!(report.orphans.iter().any(|o| o.id == "claude-cache-paste-cache"));
        assert!(report.orphans.iter().any(|o| o.id == "claude-orphan-fh-orphan-session-id"));
    }

    #[test]
    fn slim_mode_protects_memory_and_settings() {
        let dir = create_mock_claude_root();
        let root = dir.path();
        let sid = "4e6a415e-5aca-4611-9597-1dde24c6c647";

        let req = CleanupRequest {
            harness_id: "claude-code".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::SlimKeepSession,
            session_ids_to_delete: vec![],
            attachment_paths: vec![
                root.join("file-history")
                    .join(sid)
                    .join("v1.bak")
                    .to_string_lossy()
                    .to_string(),
                root.join("projects/-Users-dev-my-app/memory/MEMORY.md")
                    .to_string_lossy()
                    .to_string(),
            ],
            orphan_paths: vec![
                root.join("paste-cache").to_string_lossy().to_string(),
                root.join("settings.json").to_string_lossy().to_string(),
            ],
            session_ids_to_vacuum: vec![],
        };

        let res = execute_claude_cleanup(&req, &online_guard()).unwrap();
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.deleted_orphans, 1);
        assert_eq!(res.skipped.len(), 2); // MEMORY.md & settings.json blocked
        assert!(root.join("projects/-Users-dev-my-app/memory/MEMORY.md").exists());
        assert!(root.join("settings.json").exists());
        assert!(root.join(format!("projects/-Users-dev-my-app/{sid}.jsonl")).exists());
        assert!(!root.join("paste-cache/clip_1.png").exists());
    }

    #[test]
    fn deletes_claude_session_offline_and_prunes_index() {
        let dir = create_mock_claude_root();
        let root = dir.path();
        let sid = "4e6a415e-5aca-4611-9597-1dde24c6c647";

        let req = CleanupRequest {
            harness_id: "claude-code".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::DeleteEntireSession,
            session_ids_to_delete: vec![sid.to_string()],
            attachment_paths: vec![],
            orphan_paths: vec![],
            session_ids_to_vacuum: vec![],
        };

        // Online must be rejected
        assert!(execute_claude_cleanup(&req, &online_guard()).is_err());

        // Offline succeeds and prunes sessions-index.json while keeping memory/
        let res = execute_claude_cleanup(&req, &offline_guard()).unwrap();
        assert_eq!(res.deleted_sessions, 1);
        assert!(!root.join(format!("projects/-Users-dev-my-app/{sid}.jsonl")).exists());
        assert!(!root.join(format!("projects/-Users-dev-my-app/{sid}")).exists());
        assert!(!root.join("file-history").join(sid).exists());
        assert!(root.join("projects/-Users-dev-my-app/memory/MEMORY.md").exists());

        let idx = fs::read_to_string(root.join("projects/-Users-dev-my-app/sessions-index.json"))
            .unwrap();
        assert!(!idx.contains(sid));
    }
}
