use crate::adapters::codex::scanner::extract_thread_id_from_rollout;
use crate::adapters::codex::sqlite::{
    clear_codex_logs_db, delete_codex_threads_from_dbs, discover_codex_dbs, read_codex_threads,
    vacuum_sqlite_db,
};
use crate::adapters::AdapterError;
use crate::models::{
    CleanupActionEntry, CleanupMode, CleanupRequest, CleanupResult, CleanupSkippedEntry,
    ProcessGuardStatus,
};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const PROTECTED_TOP_LEVEL: &[&str] = &[
    "config.toml",
    "AGENTS.md",
    "rules",
    "skills",
    "skills.disabled",
    "plugins",
    "computer-use",
    "memories",
    "vendor_imports",
    "sqlite",
    "hooks.json",
    "keybindings.json",
    "installation_id",
];

pub fn execute_codex_cleanup(
    req: &CleanupRequest,
    process_guard: &ProcessGuardStatus,
) -> Result<CleanupResult, AdapterError> {
    let data_root = PathBuf::from(&req.data_root);
    if !data_root.is_dir() {
        return Err(AdapterError::InvalidDataRoot(req.data_root.clone()));
    }
    let canonical_root = fs::canonicalize(&data_root)?;
    let dbs = discover_codex_dbs(&canonical_root);

    let real_session_ids: Vec<String> = req
        .session_ids_to_delete
        .iter()
        .filter(|id| !id.starts_with("__codex_db__:"))
        .cloned()
        .collect();

    let wants_session_delete =
        req.mode == CleanupMode::DeleteEntireSession && !real_session_ids.is_empty();
    let wants_vacuum = !req.session_ids_to_vacuum.is_empty();
    let wants_logs_clear = req.orphan_paths.iter().any(|p| {
        let candidate = fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p));
        is_logs_sqlite_path(&canonical_root, &candidate)
    });

    // Hard offline gate for SQLite mutations (session delete, logs DB clear, VACUUM)
    if (wants_session_delete || wants_vacuum || wants_logs_clear) && process_guard.is_running {
        return Err(AdapterError::SafetyBlocked(
            "Codex is currently running. Quit Codex first before deleting sessions, clearing logs SQLite, or running VACUUM."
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

    let mut deleted_thread_ids: HashSet<String> = HashSet::new();

    // 1. Delete entire sessions (offline, cascading child threads + DB sync + rollout removal)
    if wants_session_delete {
        let mut warnings = Vec::new();
        let threads = if let Some(ref sdb) = dbs.state_db {
            read_codex_threads(sdb, &mut warnings).unwrap_or_default()
        } else {
            HashMap::new()
        };

        let mut children_by_parent: HashMap<String, Vec<String>> = HashMap::new();
        for t in threads.values() {
            if let Some(ref pid) = t.parent_id {
                children_by_parent
                    .entry(pid.clone())
                    .or_default()
                    .push(t.id.clone());
            }
        }

        let mut expanded_ids: HashSet<String> = HashSet::new();
        let mut stack = real_session_ids;
        while let Some(id) = stack.pop() {
            if !is_safe_id(&id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: id,
                    reason: "Invalid thread identifier".to_string(),
                });
                continue;
            }
            if expanded_ids.insert(id.clone()) {
                if let Some(kids) = children_by_parent.get(&id) {
                    for kid in kids {
                        stack.push(kid.clone());
                    }
                }
            }
        }

        // Map rollout files on disk by ID so we remove them even if state DB missed rollout_path
        let rollout_map = discover_rollout_files_by_id(&canonical_root);

        for id in &expanded_ids {
            let mut session_freed = 0u64;
            let mut had_any = threads.contains_key(id);

            // Rollout file(s)
            let mut rollout_candidates: Vec<PathBuf> = Vec::new();
            if let Some(p) = rollout_map.get(id) {
                rollout_candidates.push(p.clone());
            }
            if let Some(t) = threads.get(id) {
                if !t.rollout_path.trim().is_empty() {
                    let p = PathBuf::from(&t.rollout_path);
                    if p.is_file() && !rollout_candidates.contains(&p) {
                        if let Ok(canon) = fs::canonicalize(&p) {
                            if canon.starts_with(&canonical_root) {
                                rollout_candidates.push(canon);
                            }
                        }
                    }
                }
            }

            for rp in rollout_candidates {
                if rp.is_file() {
                    had_any = true;
                    let sz = fs::metadata(&rp).map(|m| m.len()).unwrap_or(0);
                    match fs::remove_file(&rp) {
                        Ok(()) => session_freed = session_freed.saturating_add(sz),
                        Err(e) => result.skipped.push(CleanupSkippedEntry {
                            target: rp.to_string_lossy().to_string(),
                            reason: format!("Could not remove rollout file: {e}"),
                        }),
                    }
                }
            }

            // Per-thread attachments/<id>/
            let att_dir = canonical_root.join("attachments").join(id);
            if att_dir.is_dir() {
                had_any = true;
                let sz = dir_total_bytes(&att_dir);
                match fs::remove_dir_all(&att_dir) {
                    Ok(()) => session_freed = session_freed.saturating_add(sz),
                    Err(e) => result.skipped.push(CleanupSkippedEntry {
                        target: att_dir.to_string_lossy().to_string(),
                        reason: format!("Could not remove attachment dir: {e}"),
                    }),
                }
            }

            if had_any {
                deleted_thread_ids.insert(id.clone());
                result.deleted_sessions += 1;
                result.freed_bytes = result.freed_bytes.saturating_add(session_freed);
                result.succeeded.push(CleanupActionEntry {
                    target: id.clone(),
                    action: "delete_codex_session".to_string(),
                    freed_bytes: session_freed,
                });
            }
        }

        if !deleted_thread_ids.is_empty() {
            // Update shared SQLite DBs & VACUUM them to immediately reclaim space
            match delete_codex_threads_from_dbs(&dbs, &deleted_thread_ids) {
                Ok(db_freed) => {
                    result.freed_bytes = result.freed_bytes.saturating_add(db_freed);
                    if db_freed > 0 {
                        result.succeeded.push(CleanupActionEntry {
                            target: "Codex SQLite DBs (prune + VACUUM)".to_string(),
                            action: "prune_codex_dbs".to_string(),
                            freed_bytes: db_freed,
                        });
                    }
                }
                Err(e) => result
                    .errors
                    .push(format!("Failed pruning Codex SQLite databases: {e}")),
            }

            // Filter session_index.jsonl atomically
            if let Err(e) = prune_session_index_jsonl(&canonical_root, &deleted_thread_ids) {
                result
                    .errors
                    .push(format!("Failed updating session_index.jsonl: {e}"));
            }
        }
    }

    // 2. Delete selected attachment files under attachments/
    for raw_path in &req.attachment_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };
        if let Err(reason) = validate_codex_path(&canonical_root, &canon, &["attachments"]) {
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

    // 3. Clean selected orphans / shared caches (`.tmp/`, `logs_*.sqlite`, `tmp/`, `shell_snapshots/`, stale state files, orphan attachments)
    for raw_path in &req.orphan_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if is_protected_path(&canonical_root, &canon) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason: "Protected Codex configuration or application path".to_string(),
            });
            continue;
        }

        // Special safe handling: `logs_*.sqlite` -> clear `logs` table & VACUUM (never unlink db file)
        if is_logs_sqlite_path(&canonical_root, &canon) {
            match clear_codex_logs_db(&canon) {
                Ok(freed) => {
                    result.deleted_orphans += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(freed);
                    result.succeeded.push(CleanupActionEntry {
                        target: raw_path.clone(),
                        action: "clear_logs_db".to_string(),
                        freed_bytes: freed,
                    });
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("Could not clear logs sqlite: {e}"),
                }),
            }
            continue;
        }

        // Special handling: `.tmp`, `tmp`, `shell_snapshots` -> clear contents inside while preserving root dir & lock files
        if canon == canonical_root.join(".tmp")
            || canon == canonical_root.join("tmp")
            || canon == canonical_root.join("shell_snapshots")
        {
            let (freed, skipped_list) = clear_directory_contents_parallel(&canon);
            result.deleted_orphans += 1;
            result.freed_bytes = result.freed_bytes.saturating_add(freed);
            result.succeeded.push(CleanupActionEntry {
                target: raw_path.clone(),
                action: "clear_temp_dir".to_string(),
                freed_bytes: freed,
            });
            result.skipped.extend(skipped_list);
            continue;
        }

        // Stale `..codex-global-state.json.tmp-*` at root
        let is_stale_global_state = canon.parent() == Some(canonical_root.as_path())
            && canon
                .file_name()
                .and_then(|s| s.to_str())
                .map(|n| n.starts_with("..codex-global-state.json.tmp-"))
                .unwrap_or(false);

        if is_stale_global_state && canon.is_file() {
            let sz = fs::metadata(&canon).map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(&canon) {
                Ok(()) => {
                    result.deleted_orphans += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(sz);
                    result.succeeded.push(CleanupActionEntry {
                        target: raw_path.clone(),
                        action: "delete_stale_temp".to_string(),
                        freed_bytes: sz,
                    });
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("Could not remove temp file: {e}"),
                }),
            }
            continue;
        }

        // Orphan attachment dir or orphan rollout file
        if let Err(reason) = validate_codex_path(
            &canonical_root,
            &canon,
            &["attachments", "sessions", "archived_sessions"],
        ) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason,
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
        } else if canon.is_file() {
            let sz = fs::metadata(&canon).map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(&canon) {
                Ok(()) => {
                    result.deleted_orphans += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(sz);
                    result.succeeded.push(CleanupActionEntry {
                        target: raw_path.clone(),
                        action: "delete_orphan_file".to_string(),
                        freed_bytes: sz,
                    });
                }
                Err(e) => result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: format!("Could not remove orphan file: {e}"),
                }),
            }
        }
    }

    // 4. VACUUM selected shared SQLite DBs (`__codex_db__:<filename>`)
    if wants_vacuum {
        let unique: HashSet<String> = req.session_ids_to_vacuum.iter().cloned().collect();
        for id in unique {
            if let Some(fname) = id.strip_prefix("__codex_db__:") {
                if !is_safe_id(fname) || !fname.ends_with(".sqlite") {
                    continue;
                }
                let db_path = canonical_root.join(fname);
                if !db_path.is_file() {
                    continue;
                }
                match vacuum_sqlite_db(&db_path) {
                    Ok(freed) => {
                        result.vacuumed_dbs += 1;
                        result.freed_bytes = result.freed_bytes.saturating_add(freed);
                        result.succeeded.push(CleanupActionEntry {
                            target: fname.to_string(),
                            action: "vacuum_db".to_string(),
                            freed_bytes: freed,
                        });
                    }
                    Err(e) => result.skipped.push(CleanupSkippedEntry {
                        target: db_path.to_string_lossy().to_string(),
                        reason: format!("VACUUM failed: {e}"),
                    }),
                }
            }
        }
    }

    Ok(result)
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains("..")
        && id.len() <= 128
}

fn is_protected_path(root: &Path, candidate: &Path) -> bool {
    for name in PROTECTED_TOP_LEVEL {
        let p = root.join(name);
        if candidate == p || candidate.starts_with(&p) {
            return true;
        }
    }
    if candidate.parent() == Some(root) {
        if let Some(fname) = candidate.file_name().and_then(|s| s.to_str()) {
            if fname.starts_with("state_")
                || fname.starts_with("thread_history_")
                || fname.starts_with("memories_")
                || fname.starts_with("goals_")
            {
                return true;
            }
        }
    }
    false
}

fn is_logs_sqlite_path(root: &Path, candidate: &Path) -> bool {
    if candidate.parent() != Some(root) {
        return false;
    }
    candidate
        .file_name()
        .and_then(|s| s.to_str())
        .map(|n| n.starts_with("logs_") && n.ends_with(".sqlite"))
        .unwrap_or(false)
}

fn validate_codex_path(
    canonical_root: &Path,
    candidate: &Path,
    allowed_subdirs: &[&str],
) -> Result<(), String> {
    if is_protected_path(canonical_root, candidate) {
        return Err("Blocked: protected Codex configuration/application path".to_string());
    }
    for sub in allowed_subdirs {
        let sp = canonical_root.join(sub);
        if candidate.starts_with(&sp) && candidate != sp {
            return Ok(());
        }
    }
    Err("Blocked: path is outside allowed Codex cleanup directories".to_string())
}

fn discover_rollout_files_by_id(root: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for sub in ["sessions", "archived_sessions"] {
        let dir = root.join(sub);
        if !dir.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&dir).follow_links(false).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            if let Some(id) = extract_thread_id_from_rollout(&fname) {
                map.insert(id, entry.path().to_path_buf());
            }
        }
    }
    map
}

fn prune_session_index_jsonl(
    root: &Path,
    deleted_ids: &HashSet<String>,
) -> Result<(), std::io::Error> {
    let path = root.join("session_index.jsonl");
    if !path.is_file() {
        return Ok(());
    }
    let content = fs::read_to_string(&path)?;
    let mut kept = Vec::new();
    for line in content.lines() {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line) {
            if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                if deleted_ids.contains(id) {
                    continue;
                }
            }
        }
        kept.push(line);
    }
    let tmp = root.join(".session_index.jsonl.sweep.tmp");
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    fs::write(&tmp, out)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Clears entries inside `.tmp` / `tmp` / `shell_snapshots` in parallel while preserving `.lock` files.
fn clear_directory_contents_parallel(dir: &Path) -> (u64, Vec<CleanupSkippedEntry>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, vec![]);
    };
    let paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();

    let results: Vec<(u64, Option<CleanupSkippedEntry>)> = paths
        .par_iter()
        .map(|ep| {
            let fname = ep.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // Keep coordination lock files intact
            if fname.ends_with(".lock") {
                return (0, None);
            }
            if ep.is_dir() {
                let sz = dir_total_bytes(ep);
                match fs::remove_dir_all(ep) {
                    Ok(()) => (sz, None),
                    Err(e) => (
                        0,
                        Some(CleanupSkippedEntry {
                            target: ep.to_string_lossy().to_string(),
                            reason: format!("In use or inaccessible: {e}"),
                        }),
                    ),
                }
            } else if ep.is_file() {
                let sz = fs::metadata(ep).map(|m| m.len()).unwrap_or(0);
                match fs::remove_file(ep) {
                    Ok(()) => (sz, None),
                    Err(e) => (
                        0,
                        Some(CleanupSkippedEntry {
                            target: ep.to_string_lossy().to_string(),
                            reason: format!("In use or inaccessible: {e}"),
                        }),
                    ),
                }
            } else {
                (0, None)
            }
        })
        .collect();

    let mut freed = 0u64;
    let mut skipped = Vec::new();
    for (f, sk) in results {
        freed = freed.saturating_add(f);
        if let Some(s) = sk {
            if skipped.len() < 50 {
                skipped.push(s);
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
    use crate::adapters::codex::scanner::scan_codex;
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

    fn create_mock_codex_root() -> TempDir {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        fs::create_dir_all(root.join("sessions/2026/07/21")).unwrap();
        fs::create_dir_all(root.join("archived_sessions")).unwrap();
        fs::create_dir_all(root.join("attachments/019e6c6f-f010-7dd2-9a55-bd2b2faacddd")).unwrap();
        fs::create_dir_all(root.join("attachments/orphan-att-id")).unwrap();
        fs::create_dir_all(root.join(".tmp/git-abc123")).unwrap();
        fs::create_dir_all(root.join("computer-use/Codex.app")).unwrap();

        // Protected config & app
        fs::write(root.join("config.toml"), b"model = \"o3\"").unwrap();
        fs::write(root.join("computer-use/Codex.app/bin"), b"binary").unwrap();

        // .tmp junk + lock
        fs::write(root.join(".tmp/git-abc123/pack.bin"), vec![7u8; 25_000]).unwrap();
        fs::write(root.join(".tmp/.staging.lock"), b"").unwrap();
        fs::write(
            root.join("..codex-global-state.json.tmp-12345"),
            vec![1u8; 4096],
        )
        .unwrap();

        let parent_id = "019e6c6f-f010-7dd2-9a55-bd2b2faacddd";
        let child_id = "019e6c6f-f010-7dd2-9a55-bd2b2faacdde";

        let parent_rollout = root.join(format!(
            "sessions/2026/07/21/rollout-2026-07-21T10-00-00-{parent_id}.jsonl.zst"
        ));
        let child_rollout = root.join(format!(
            "archived_sessions/rollout-2026-07-21T10-05-00-{child_id}.jsonl.zst"
        ));
        fs::write(&parent_rollout, vec![2u8; 12_000]).unwrap();
        fs::write(&child_rollout, vec![3u8; 6_000]).unwrap();
        fs::write(
            root.join(format!("attachments/{parent_id}/pasted.png")),
            vec![4u8; 8_000],
        )
        .unwrap();
        fs::write(root.join("attachments/orphan-att-id/old.txt"), vec![5u8; 3_000]).unwrap();

        // session_index.jsonl
        fs::write(
            root.join("session_index.jsonl"),
            format!(
                "{{\"id\":\"{parent_id}\",\"thread_name\":\"Parent Task\",\"updated_at\":\"2026-07-21T10:00:00Z\"}}\n{{\"id\":\"{child_id}\",\"thread_name\":\"Child Task\",\"updated_at\":\"2026-07-21T10:05:00Z\"}}\n"
            ),
        )
        .unwrap();

        // state_5.sqlite
        let state_conn = Connection::open(root.join("state_5.sqlite")).unwrap();
        state_conn
            .execute_batch(&format!(
                "
                CREATE TABLE threads (
                    id TEXT PRIMARY KEY,
                    rollout_path TEXT NOT NULL,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL,
                    cwd TEXT NOT NULL,
                    title TEXT NOT NULL,
                    name TEXT,
                    preview TEXT NOT NULL DEFAULT '',
                    archived INTEGER NOT NULL DEFAULT 0,
                    is_pinned INTEGER NOT NULL DEFAULT 0,
                    attached_thread_parent_id TEXT
                );
                INSERT INTO threads VALUES
                  ('{parent_id}', '{}', 1784628000, 1784628000, '/repo/codex-app', 'Parent Title', '', '', 0, 0, NULL),
                  ('{child_id}', '{}', 1784628300, 1784628300, '/repo/codex-app', 'Child Title', '', '', 1, 0, '{parent_id}');
                ",
                parent_rollout.to_string_lossy(),
                child_rollout.to_string_lossy()
            ))
            .unwrap();

        // thread_history_1.sqlite
        let hist_conn = Connection::open(root.join("thread_history_1.sqlite")).unwrap();
        hist_conn
            .execute_batch(
                "
                CREATE TABLE thread_turns (thread_id TEXT, turn_id TEXT, PRIMARY KEY(thread_id, turn_id));
                CREATE TABLE thread_items (thread_id TEXT, turn_id TEXT, item_id TEXT, item_json TEXT, PRIMARY KEY(thread_id, turn_id, item_id));
                ",
            )
            .unwrap();
        hist_conn
            .execute(
                "INSERT INTO thread_items VALUES (?1, 't1', 'i1', ?2)",
                (parent_id, "x".repeat(16_000)),
            )
            .unwrap();

        // logs_2.sqlite (make it > 64KB so it shows up as clearable logs DB)
        let logs_conn = Connection::open(root.join("logs_2.sqlite")).unwrap();
        logs_conn
            .execute_batch(
                "CREATE TABLE logs (id INTEGER PRIMARY KEY AUTOINCREMENT, target TEXT, feedback_log_body TEXT, thread_id TEXT);",
            )
            .unwrap();
        let big_body = "log_entry_".repeat(1000);
        for _ in 0..15 {
            logs_conn
                .execute(
                    "INSERT INTO logs (target, feedback_log_body, thread_id) VALUES ('codex', ?1, ?2)",
                    (&big_body, parent_id),
                )
                .unwrap();
        }

        dir
    }

    #[test]
    fn scans_codex_tree_tmp_and_logs() {
        let dir = create_mock_codex_root();
        let report = scan_codex(dir.path(), offline_guard()).unwrap();

        assert_eq!(report.harness_id, "codex");
        assert_eq!(report.totals.top_level_sessions, 1);
        assert_eq!(report.totals.subagent_sessions, 1);
        assert!(report.orphans.iter().any(|o| o.id == "codex-dot-tmp"));
        assert!(report
            .orphans
            .iter()
            .any(|o| o.id.starts_with("codex-logs-db-")));
        assert!(report
            .orphans
            .iter()
            .any(|o| o.name == "attachments/orphan-att-id"));
    }

    #[test]
    fn cleans_dot_tmp_online_and_protects_config_and_logs_offline_gate() {
        let dir = create_mock_codex_root();
        let root = dir.path();

        // Online clearing logs_2.sqlite must be rejected
        let logs_req = CleanupRequest {
            harness_id: "codex".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::SlimKeepSession,
            session_ids_to_delete: vec![],
            attachment_paths: vec![],
            orphan_paths: vec![root.join("logs_2.sqlite").to_string_lossy().to_string()],
            session_ids_to_vacuum: vec![],
        };
        assert!(execute_codex_cleanup(&logs_req, &online_guard()).is_err());

        // Online clearing .tmp + blocked config.toml
        let tmp_req = CleanupRequest {
            harness_id: "codex".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::SlimKeepSession,
            session_ids_to_delete: vec![],
            attachment_paths: vec![],
            orphan_paths: vec![
                root.join(".tmp").to_string_lossy().to_string(),
                root.join("config.toml").to_string_lossy().to_string(),
            ],
            session_ids_to_vacuum: vec![],
        };
        let res = execute_codex_cleanup(&tmp_req, &online_guard()).unwrap();
        assert_eq!(res.deleted_orphans, 1);
        assert_eq!(res.skipped.len(), 1); // config.toml protected
        assert!(!root.join(".tmp/git-abc123").exists());
        assert!(root.join(".tmp/.staging.lock").exists()); // lock preserved
        assert!(root.join("config.toml").exists());
    }

    #[test]
    fn deletes_codex_session_cascading_children_and_clears_logs_offline() {
        let dir = create_mock_codex_root();
        let root = dir.path();
        let parent_id = "019e6c6f-f010-7dd2-9a55-bd2b2faacddd";

        let req = CleanupRequest {
            harness_id: "codex".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::DeleteEntireSession,
            session_ids_to_delete: vec![parent_id.to_string()],
            attachment_paths: vec![],
            orphan_paths: vec![root.join("logs_2.sqlite").to_string_lossy().to_string()],
            session_ids_to_vacuum: vec![],
        };

        let res = execute_codex_cleanup(&req, &offline_guard()).unwrap();
        assert_eq!(res.deleted_sessions, 2); // parent + cascaded child
        assert_eq!(res.deleted_orphans, 1); // logs_2.sqlite cleared & vacuumed
        assert!(root.join("logs_2.sqlite").exists()); // schema preserved!
        assert!(root.join("computer-use/Codex.app/bin").exists());

        // Verify SQLite rows are gone
        let state = Connection::open(root.join("state_5.sqlite")).unwrap();
        let cnt: i64 = state
            .query_row("SELECT count(*) FROM threads", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cnt, 0);

        let logs = Connection::open(root.join("logs_2.sqlite")).unwrap();
        let lcnt: i64 = logs
            .query_row("SELECT count(*) FROM logs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(lcnt, 0);

        let idx_text = fs::read_to_string(root.join("session_index.jsonl")).unwrap();
        assert!(idx_text.trim().is_empty());
    }
}
