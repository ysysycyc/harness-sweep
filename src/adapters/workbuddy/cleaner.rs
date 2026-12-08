use crate::adapters::workbuddy::sqlite::{
    delete_workbuddy_sessions_from_db, read_workbuddy_sessions,
};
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
    "binaries",
    "plugins",
    "app",
    "blobs",
    "connectors-marketplace",
    "connectors-marketplace-sources",
    "appearance-resources",
    "extensions",
    "security",
    "local_storage",
    "tencent-docx",
    "external-packages",
    "storage",
    "skills",
    "skills.disabled",
    "workbuddy.db",
    "workbuddy.db-wal",
    "workbuddy.db-shm",
    ".mcp.json",
    "mcp-tool-list.json",
];

const CLEANABLE_GLOBAL_CACHES: &[&str] = &[
    "logs",
    "cache",
    "traces",
    "shell-snapshots",
    "audit-log",
    "clipboard-images",
    "changes-detail",
];

pub fn execute_workbuddy_cleanup(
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
            "WorkBuddy is currently running. Quit WorkBuddy first before deleting entire sessions."
                .to_string(),
        ));
    }

    let mut warnings = Vec::new();
    let db_sessions = read_workbuddy_sessions(&canonical_root, &mut warnings).unwrap_or_default();
    let running_ids: HashSet<String> = db_sessions
        .values()
        .filter(|s| {
            let st = s.status.to_ascii_lowercase();
            st.contains("running") || st.contains("executing")
        })
        .map(|s| s.id.clone())
        .collect();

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

    // 1. Delete entire sessions (offline only)
    if wants_session_delete {
        let proj_locations = locate_project_sessions(&canonical_root);

        for raw_id in &req.session_ids_to_delete {
            if !is_safe_segment(raw_id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: raw_id.clone(),
                    reason: "Invalid session identifier".to_string(),
                });
                continue;
            }
            if running_ids.contains(raw_id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: raw_id.clone(),
                    reason: "Session is currently running".to_string(),
                });
                continue;
            }

            let mut session_freed = 0u64;
            let mut had_any = db_sessions.contains_key(raw_id);

            if let Some(proj_dir) = proj_locations.get(raw_id) {
                for fname in [
                    format!("{raw_id}.jsonl"),
                    format!("{raw_id}.file-rollback.ndjson"),
                ] {
                    let p = proj_dir.join(&fname);
                    if p.is_file() {
                        had_any = true;
                        let sz = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        match fs::remove_file(&p) {
                            Ok(()) => session_freed = session_freed.saturating_add(sz),
                            Err(e) => result.skipped.push(CleanupSkippedEntry {
                                target: p.to_string_lossy().to_string(),
                                reason: format!("Could not remove file: {e}"),
                            }),
                        }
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
                            reason: format!("Could not remove sidecar dir: {e}"),
                        }),
                    }
                }
            }

            // Per-session file-history/<id> and workspace/sessions/<id>
            for aux_dir in [
                canonical_root.join("file-history").join(raw_id),
                canonical_root
                    .join("workspace")
                    .join("sessions")
                    .join(raw_id),
            ] {
                if aux_dir.is_dir() {
                    had_any = true;
                    let sz = dir_total_bytes(&aux_dir);
                    if fs::remove_dir_all(&aux_dir).is_ok() {
                        session_freed = session_freed.saturating_add(sz);
                    }
                }
            }

            if had_any {
                deleted_ids.insert(raw_id.clone());
                result.deleted_sessions += 1;
                result.freed_bytes = result.freed_bytes.saturating_add(session_freed);
                result.succeeded.push(CleanupActionEntry {
                    target: raw_id.clone(),
                    action: "delete_workbuddy_session".to_string(),
                    freed_bytes: session_freed,
                });
            }
        }

        if !deleted_ids.is_empty() {
            match delete_workbuddy_sessions_from_db(&canonical_root, &deleted_ids) {
                Ok(db_freed) => {
                    result.freed_bytes = result.freed_bytes.saturating_add(db_freed);
                    if db_freed > 0 {
                        result.succeeded.push(CleanupActionEntry {
                            target: "workbuddy.db (prune + VACUUM)".to_string(),
                            action: "prune_workbuddy_db".to_string(),
                            freed_bytes: db_freed,
                        });
                    }
                }
                Err(e) => result
                    .errors
                    .push(format!("Failed updating workbuddy.db: {e}")),
            }
        }
    }

    // 2. Delete selected attachment files (rollback ndjson, tool-results, file-history, workspace/sessions/<id>)
    let mut dirs_to_prune: HashSet<PathBuf> = HashSet::new();
    for raw_path in &req.attachment_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if let Err(reason) = validate_workbuddy_attachment_path(&canonical_root, &canon) {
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
                reason: "Protected WorkBuddy runtime, plugin, blob, or database path".to_string(),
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
                action: "clear_workbuddy_cache".to_string(),
                freed_bytes: freed,
            });
            result.skipped.extend(skipped);
            continue;
        }

        // Orphan file-history/<uuid> or workspace/sessions/<uuid>
        let fh_base = canonical_root.join("file-history");
        let ws_base = canonical_root.join("workspace").join("sessions");
        let in_allowed = (canon.starts_with(&fh_base) && canon != fh_base)
            || (canon.starts_with(&ws_base) && canon != ws_base);

        if !in_allowed {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason: "Blocked: path is outside allowed WorkBuddy cleanup directories"
                    .to_string(),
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
    // Never delete `workspace/sessions/gc_index.sqlite*`
    let ws_sessions = root.join("workspace").join("sessions");
    if candidate.parent() == Some(ws_sessions.as_path()) {
        if let Some(fname) = candidate.file_name().and_then(|s| s.to_str()) {
            if fname.starts_with("gc_index.sqlite") {
                return true;
            }
        }
    }
    false
}

fn validate_workbuddy_attachment_path(root: &Path, candidate: &Path) -> Result<(), String> {
    if is_protected_path(root, candidate) {
        return Err("Blocked: protected WorkBuddy runtime or database path".to_string());
    }

    let fh_base = root.join("file-history");
    if candidate.starts_with(&fh_base) && candidate != fh_base {
        return Ok(());
    }

    let ws_base = root.join("workspace").join("sessions");
    if let Ok(rel) = candidate.strip_prefix(&ws_base) {
        // Must be inside a specific session subdir (`workspace/sessions/<uuid>/...`)
        if rel.components().count() >= 2 {
            return Ok(());
        }
    }

    // Inside `projects/<proj>/<uuid>/...` or `projects/<proj>/<uuid>.file-rollback.ndjson`
    let proj_base = root.join("projects");
    if let Ok(rel) = candidate.strip_prefix(&proj_base) {
        let count = rel.components().count();
        if count >= 3 {
            return Ok(());
        }
        if count == 2 {
            if let Some(fname) = candidate.file_name().and_then(|s| s.to_str()) {
                if fname.ends_with(".file-rollback.ndjson") {
                    return Ok(());
                }
            }
        }
    }

    Err("Blocked: path is outside allowed WorkBuddy attachment directories".to_string())
}

fn locate_project_sessions(root: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let projects = root.join("projects");
    if !projects.is_dir() {
        return map;
    }
    let Ok(entries) = fs::read_dir(&projects) else {
        return map;
    };
    for pe in entries.flatten() {
        let pdir = pe.path();
        if !pdir.is_dir() {
            continue;
        }
        if let Ok(items) = fs::read_dir(&pdir) {
            for item in items.flatten() {
                let p = item.path();
                let fname = item.file_name().to_string_lossy().to_string();
                if p.is_file() {
                    if let Some(id) = fname.strip_suffix(".jsonl") {
                        map.insert(id.to_string(), pdir.clone());
                    } else if let Some(id) = fname.strip_suffix(".file-rollback.ndjson") {
                        map.entry(id.to_string()).or_insert_with(|| pdir.clone());
                    }
                } else if p.is_dir() && fname.len() == 36 {
                    map.entry(fname).or_insert_with(|| pdir.clone());
                }
            }
        }
    }
    map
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

fn prune_empty_dir_if_safe(root: &Path, dir: &Path) {
    let mut cur = dir.to_path_buf();
    for base in [
        root.join("file-history"),
        root.join("workspace").join("sessions"),
    ] {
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
    use crate::adapters::workbuddy::scanner::scan_workbuddy;
    use rusqlite::Connection;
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

    fn create_mock_workbuddy_root() -> TempDir {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        let sid1 = "69dd81ac-f807-4ed7-bf82-f4ce1f2228b7";
        let sid_orphan = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

        let proj = root.join("projects/Users-dev-WorkBuddy-2026-10-13");
        fs::create_dir_all(proj.join(sid1).join("tool-results")).unwrap();
        fs::create_dir_all(root.join("file-history").join(sid1)).unwrap();
        fs::create_dir_all(root.join("file-history").join(sid_orphan)).unwrap();
        fs::create_dir_all(root.join("workspace/sessions").join(sid1)).unwrap();
        fs::create_dir_all(root.join("logs")).unwrap();
        fs::create_dir_all(root.join("clipboard-images")).unwrap();
        fs::create_dir_all(root.join("binaries")).unwrap();
        fs::create_dir_all(root.join("blobs/00")).unwrap();

        // Protected runtime & blobs
        fs::write(root.join("binaries/node"), b"node-binary").unwrap();
        fs::write(root.join("blobs/00/sha256blob"), vec![9u8; 4096]).unwrap();

        // Session transcript, rollback, tool-results, file-history, workspace session
        fs::write(proj.join(format!("{sid1}.jsonl")), vec![1u8; 20_000]).unwrap();
        fs::write(
            proj.join(format!("{sid1}.file-rollback.ndjson")),
            vec![2u8; 8_000],
        )
        .unwrap();
        fs::write(
            proj.join(sid1).join("tool-results/call_00.txt"),
            vec![3u8; 12_000],
        )
        .unwrap();
        fs::write(
            root.join("file-history").join(sid1).join("rev1.bak"),
            vec![4u8; 6_000],
        )
        .unwrap();
        fs::write(
            root.join("file-history").join(sid_orphan).join("stale.bak"),
            vec![5u8; 5_000],
        )
        .unwrap();
        fs::write(
            root.join("workspace/sessions").join(sid1).join("snap.bin"),
            vec![6u8; 7_000],
        )
        .unwrap();

        // Global caches
        fs::write(root.join("logs/main.log"), vec![7u8; 30_000]).unwrap();
        fs::write(
            root.join("clipboard-images/clip.png"),
            vec![8u8; 9_000],
        )
        .unwrap();

        // workbuddy.db with one soft-deleted session (deleted_at > 0 -> archived: true)
        let conn = Connection::open(root.join("workbuddy.db")).unwrap();
        conn.execute_batch(&format!(
            "
            CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                cwd TEXT NOT NULL,
                title TEXT,
                custom_title TEXT,
                status TEXT NOT NULL DEFAULT 'completed',
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                deleted_at INTEGER,
                transport TEXT NOT NULL DEFAULT 'local'
            );
            INSERT INTO sessions VALUES
              ('{sid1}', '/Users/dev/WorkBuddy/2026-10-13', '制作周报PPT', '', 'completed', 1784774000000, 1784774046154, 1784774046154, 'local');
            "
        ))
        .unwrap();

        dir
    }

    #[test]
    fn scans_workbuddy_sessions_soft_deleted_and_caches() {
        let dir = create_mock_workbuddy_root();
        let report = scan_workbuddy(dir.path(), offline_guard()).unwrap();

        assert_eq!(report.harness_id, "workbuddy");
        assert_eq!(report.totals.top_level_sessions, 1);
        assert_eq!(report.sessions[0].title, "制作周报PPT");
        assert!(report.sessions[0].archived); // soft-deleted mapped to archived
        assert!(report.orphans.iter().any(|o| o.id == "wb-cache-logs"));
        assert!(report.orphans.iter().any(|o| o.id == "wb-cache-clipboard-images"));
        assert!(report
            .orphans
            .iter()
            .any(|o| o.id.starts_with("wb-orphan-fh-")));
    }

    #[test]
    fn slim_mode_cleans_logs_and_attachments_while_protecting_binaries_and_blobs() {
        let dir = create_mock_workbuddy_root();
        let root = dir.path();
        let sid1 = "69dd81ac-f807-4ed7-bf82-f4ce1f2228b7";

        let req = CleanupRequest {
            harness_id: "workbuddy".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::SlimKeepSession,
            session_ids_to_delete: vec![],
            attachment_paths: vec![
                root.join("projects/Users-dev-WorkBuddy-2026-10-13")
                    .join(sid1)
                    .join("tool-results/call_00.txt")
                    .to_string_lossy()
                    .to_string(),
                root.join("binaries/node").to_string_lossy().to_string(),
            ],
            orphan_paths: vec![
                root.join("logs").to_string_lossy().to_string(),
                root.join("blobs").to_string_lossy().to_string(),
            ],
            session_ids_to_vacuum: vec![],
        };

        let res = execute_workbuddy_cleanup(&req, &online_guard()).unwrap();
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.deleted_orphans, 1);
        assert_eq!(res.skipped.len(), 2); // binaries/node & blobs protected
        assert!(root.join("binaries/node").exists());
        assert!(root.join("blobs/00/sha256blob").exists());
        assert!(!root.join("logs/main.log").exists());
        assert!(root
            .join(format!("projects/Users-dev-WorkBuddy-2026-10-13/{sid1}.jsonl"))
            .exists());
    }

    #[test]
    fn deletes_workbuddy_session_offline_and_prunes_db() {
        let dir = create_mock_workbuddy_root();
        let root = dir.path();
        let sid1 = "69dd81ac-f807-4ed7-bf82-f4ce1f2228b7";

        let req = CleanupRequest {
            harness_id: "workbuddy".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::DeleteEntireSession,
            session_ids_to_delete: vec![sid1.to_string()],
            attachment_paths: vec![],
            orphan_paths: vec![],
            session_ids_to_vacuum: vec![],
        };

        assert!(execute_workbuddy_cleanup(&req, &online_guard()).is_err());

        let res = execute_workbuddy_cleanup(&req, &offline_guard()).unwrap();
        assert_eq!(res.deleted_sessions, 1);
        assert!(!root
            .join(format!("projects/Users-dev-WorkBuddy-2026-10-13/{sid1}.jsonl"))
            .exists());
        assert!(!root.join("file-history").join(sid1).exists());
        assert!(!root.join("workspace/sessions").join(sid1).exists());

        let conn = Connection::open(root.join("workbuddy.db")).unwrap();
        let cnt: i64 = conn
            .query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt, 0);
    }
}
