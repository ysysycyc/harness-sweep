use crate::adapters::antigravity::sqlite::{
    delete_summaries_entries, read_conversation_summaries, sqlite_bundle_size,
    vacuum_conversation_db,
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

/// Executes tiered cleanup for Antigravity with strict path containment and process gating.
pub fn execute_antigravity_cleanup(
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
    let wants_vacuum = !req.session_ids_to_vacuum.is_empty();

    // Hard offline gate for whole-session deletion & DB VACUUM
    if (wants_session_delete || wants_vacuum) && process_guard.is_running {
        return Err(AdapterError::SafetyBlocked(
            "Antigravity or language_server is currently running. Quit Antigravity first before deleting entire sessions or running SQLite VACUUM."
                .to_string(),
        ));
    }

    // Load latest summaries to enforce running-session protection & parent->child cascade
    let (summaries, _) = read_conversation_summaries(&canonical_root)?;
    let running_ids: HashSet<String> = summaries
        .values()
        .filter(|s| {
            let st = s.status.to_ascii_uppercase();
            st.contains("RUNNING") || st.contains("ACTIVE") || s.not_fully_idle
        })
        .map(|s| s.conversation_id.clone())
        .collect();

    let mut children_by_parent: HashMap<String, Vec<String>> = HashMap::new();
    for row in summaries.values() {
        if !row.parent_conversation_id.is_empty() {
            children_by_parent
                .entry(row.parent_conversation_id.clone())
                .or_default()
                .push(row.conversation_id.clone());
        }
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

    // Track sessions fully deleted so we don't double-delete their attachments/VACUUM
    let mut deleted_session_ids: HashSet<String> = HashSet::new();

    // 1. Delete entire sessions (cascading subagent children) when in DeleteEntireSession mode
    if wants_session_delete {
        let mut expanded_ids: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = req.session_ids_to_delete.clone();
        while let Some(id) = stack.pop() {
            if expanded_ids.insert(id.clone()) {
                if let Some(kids) = children_by_parent.get(&id) {
                    for kid in kids {
                        stack.push(kid.clone());
                    }
                }
            }
        }

        let mut safe_ids: HashSet<String> = HashSet::new();
        for id in expanded_ids {
            if running_ids.contains(&id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: id,
                    reason: "Session is currently running".to_string(),
                });
                continue;
            }
            if !is_safe_id(&id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: id,
                    reason: "Invalid session identifier".to_string(),
                });
                continue;
            }
            safe_ids.insert(id);
        }

        if !safe_ids.is_empty() {
            // Update conversation_summaries.db atomically first
            if let Err(err) = delete_summaries_entries(&canonical_root, &safe_ids) {
                result.errors.push(format!(
                    "Failed updating conversation_summaries.db: {err}"
                ));
            } else {
                // Remove binary summary cache so Antigravity rebuilds cleanly without ghost rows
                let hub_cache = canonical_root.join("agyhub_summaries_proto.pb");
                if hub_cache.is_file() {
                    let _ = fs::remove_file(&hub_cache);
                }
            }

            for id in &safe_ids {
                let mut session_freed = 0u64;
                let mut had_any_file = false;

                // conversations/<id>.db (+ -wal, -shm) and legacy .pb
                for fname in [
                    format!("{id}.db"),
                    format!("{id}.db-wal"),
                    format!("{id}.db-shm"),
                    format!("{id}.pb"),
                ] {
                    let p = canonical_root.join("conversations").join(&fname);
                    if p.is_file() {
                        had_any_file = true;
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

                // brain/<id>/
                let bdir = canonical_root.join("brain").join(id);
                if bdir.is_dir() {
                    had_any_file = true;
                    let sz = dir_total_bytes(&bdir);
                    match fs::remove_dir_all(&bdir) {
                        Ok(()) => session_freed = session_freed.saturating_add(sz),
                        Err(e) => result.skipped.push(CleanupSkippedEntry {
                            target: bdir.to_string_lossy().to_string(),
                            reason: format!("Could not remove brain directory: {e}"),
                        }),
                    }
                }

                // annotations/<id>.pbtxt
                let annot = canonical_root
                    .join("annotations")
                    .join(format!("{id}.pbtxt"));
                if annot.is_file() {
                    had_any_file = true;
                    let sz = fs::metadata(&annot).map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(&annot).is_ok() {
                        session_freed = session_freed.saturating_add(sz);
                    }
                }

                // presence/<id>.lock
                let lock = canonical_root
                    .join("presence")
                    .join(format!("{id}.lock"));
                if lock.is_file() {
                    had_any_file = true;
                    let sz = fs::metadata(&lock).map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(&lock).is_ok() {
                        session_freed = session_freed.saturating_add(sz);
                    }
                }

                if had_any_file || summaries.contains_key(id) {
                    deleted_session_ids.insert(id.clone());
                    result.deleted_sessions += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(session_freed);
                    result.succeeded.push(CleanupActionEntry {
                        target: id.clone(),
                        action: "delete_session".to_string(),
                        freed_bytes: session_freed,
                    });
                }
            }
        }
    }

    // 2. Delete selected attachment files inside brain/<session_id>/...
    let mut dirs_to_prune: HashSet<PathBuf> = HashSet::new();
    for raw_path in &req.attachment_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };

        if let Err(reason) = validate_path_inside_allowed_subdir(&canonical_root, &canon, &["brain"]) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason,
            });
            continue;
        }

        // Determine owning session ID from brain/<session_id>/...
        if let Some(owner_id) = extract_brain_session_id(&canonical_root, &canon) {
            if deleted_session_ids.contains(&owner_id) {
                continue;
            }
            if running_ids.contains(&owner_id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: raw_path.clone(),
                    reason: "Belongs to a currently running session".to_string(),
                });
                continue;
            }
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
                Err(e) => {
                    result.skipped.push(CleanupSkippedEntry {
                        target: raw_path.clone(),
                        reason: format!("File locked or inaccessible: {e}"),
                    });
                }
            }
        }
    }

    // Best-effort remove empty leaf directories inside brain/<uuid>/... (never remove brain/<uuid> itself)
    let brain_root = canonical_root.join("brain");
    for dir in dirs_to_prune {
        prune_empty_nested_dirs(&brain_root, &dir);
    }

    // 3. Delete selected orphan paths
    for raw_path in &req.orphan_paths {
        let p = PathBuf::from(raw_path);
        let Ok(canon) = fs::canonicalize(&p) else {
            continue;
        };
        if let Err(reason) = validate_path_inside_allowed_subdir(
            &canonical_root,
            &canon,
            &["brain", "annotations", "presence"],
        ) {
            result.skipped.push(CleanupSkippedEntry {
                target: raw_path.clone(),
                reason,
            });
            continue;
        }

        let is_temp_media = canon == brain_root.join("tempmediaStorage");
        if is_temp_media && canon.is_dir() {
            let sz = dir_total_bytes(&canon);
            let mut failed = false;
            if let Ok(entries) = fs::read_dir(&canon) {
                for entry in entries.flatten() {
                    let ep = entry.path();
                    let r = if ep.is_dir() {
                        fs::remove_dir_all(&ep)
                    } else {
                        fs::remove_file(&ep)
                    };
                    if let Err(e) = r {
                        failed = true;
                        result.skipped.push(CleanupSkippedEntry {
                            target: ep.to_string_lossy().to_string(),
                            reason: format!("Could not remove temp media entry: {e}"),
                        });
                    }
                }
            }
            if !failed {
                let remaining = dir_total_bytes(&canon);
                let freed = sz.saturating_sub(remaining);
                result.deleted_orphans += 1;
                result.freed_bytes = result.freed_bytes.saturating_add(freed);
                result.succeeded.push(CleanupActionEntry {
                    target: raw_path.clone(),
                    action: "clean_temp_media".to_string(),
                    freed_bytes: freed,
                });
            }
        } else if canon.is_dir() {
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
                    reason: format!("Could not remove orphan directory: {e}"),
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

    // 4. VACUUM selected conversation DBs (offline only)
    if wants_vacuum {
        let unique_vacuum: HashSet<String> = req.session_ids_to_vacuum.iter().cloned().collect();
        for id in unique_vacuum {
            if deleted_session_ids.contains(&id) {
                continue;
            }
            if running_ids.contains(&id) {
                result.skipped.push(CleanupSkippedEntry {
                    target: id,
                    reason: "Cannot VACUUM a running session".to_string(),
                });
                continue;
            }
            if !is_safe_id(&id) {
                continue;
            }
            let db_path = canonical_root
                .join("conversations")
                .join(format!("{id}.db"));
            if !db_path.is_file() {
                continue;
            }
            let before = sqlite_bundle_size(&db_path);
            match vacuum_conversation_db(&db_path) {
                Ok(freed) => {
                    result.vacuumed_dbs += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(freed);
                    result.succeeded.push(CleanupActionEntry {
                        target: format!("{id}.db (was {}B)", before),
                        action: "vacuum_db".to_string(),
                        freed_bytes: freed,
                    });
                }
                Err(e) => {
                    result.skipped.push(CleanupSkippedEntry {
                        target: db_path.to_string_lossy().to_string(),
                        reason: format!("VACUUM failed: {e}"),
                    });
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

fn validate_path_inside_allowed_subdir(
    canonical_root: &Path,
    candidate: &Path,
    allowed_subdirs: &[&str],
) -> Result<(), String> {
    // Hard-block top-level scratch/ project directory under all circumstances
    let top_scratch = canonical_root.join("scratch");
    if candidate == top_scratch || candidate.starts_with(&top_scratch) {
        return Err("Blocked: top-level scratch/ project directory is permanently protected".to_string());
    }

    for sub in allowed_subdirs {
        let sub_path = canonical_root.join(sub);
        if candidate.starts_with(&sub_path) && candidate != sub_path {
            return Ok(());
        }
    }
    Err("Blocked: path is outside allowed Antigravity cleanup directories".to_string())
}

fn extract_brain_session_id(canonical_root: &Path, candidate: &Path) -> Option<String> {
    let brain = canonical_root.join("brain");
    let rel = candidate.strip_prefix(&brain).ok()?;
    let first = rel.components().next()?;
    let name = first.as_os_str().to_string_lossy().to_string();
    if name == "tempmediaStorage" {
        None
    } else {
        Some(name)
    }
}

fn prune_empty_nested_dirs(brain_root: &Path, start: &Path) {
    let mut cur = start.to_path_buf();
    while cur.starts_with(brain_root) {
        // Depth relative to brain_root: depth 1 is `brain/<uuid>` which we keep intact
        let depth = cur
            .strip_prefix(brain_root)
            .map(|r| r.components().count())
            .unwrap_or(0);
        if depth <= 1 {
            break;
        }
        let is_empty = fs::read_dir(&cur)
            .map(|mut it| it.next().is_none())
            .unwrap_or(false);
        if !is_empty {
            break;
        }
        if fs::remove_dir(&cur).is_err() {
            break;
        }
        match cur.parent() {
            Some(p) => cur = p.to_path_buf(),
            None => break,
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
    use crate::adapters::antigravity::scanner::scan_antigravity;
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

    fn create_mock_antigravity_root() -> TempDir {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        fs::create_dir_all(root.join("conversations")).unwrap();
        fs::create_dir_all(root.join("brain/parent-1/.system_generated/logs")).unwrap();
        fs::create_dir_all(root.join("brain/parent-1/scratch")).unwrap();
        fs::create_dir_all(root.join("brain/child-1")).unwrap();
        fs::create_dir_all(root.join("brain/running-1")).unwrap();
        fs::create_dir_all(root.join("brain/orphan-99")).unwrap();
        fs::create_dir_all(root.join("annotations")).unwrap();
        fs::create_dir_all(root.join("presence")).unwrap();
        // Top-level user project scratch directory (MUST NEVER BE DELETED)
        fs::create_dir_all(root.join("scratch/my-important-project")).unwrap();
        fs::write(
            root.join("scratch/my-important-project/main.rs"),
            b"fn main() {}",
        )
        .unwrap();

        // Populate conversation_summaries.db
        let conn = Connection::open(root.join("conversation_summaries.db")).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE conversation_summaries (
                conversation_id text PRIMARY KEY,
                title text DEFAULT '',
                preview text DEFAULT '',
                step_count integer DEFAULT 0,
                last_modified_time text DEFAULT '',
                workspace_uris text DEFAULT '',
                status text DEFAULT '',
                project_id text DEFAULT '',
                parent_conversation_id text DEFAULT '',
                nesting_depth integer DEFAULT 0,
                not_fully_idle integer DEFAULT 0,
                last_user_input_time text DEFAULT ''
            );
            INSERT INTO conversation_summaries VALUES
              ('parent-1', 'Build feature', 'preview', 12, '2026-12-01T10:00:00Z', '[\"file:///repo/demo\"]', 'CASCADE_RUN_STATUS_IDLE', 'demo', '', 0, 0, '2026-12-01T10:00:00Z'),
              ('child-1', '', 'subagent', 4, '2026-12-01T10:01:00Z', '[\"file:///repo/demo\"]', 'CASCADE_RUN_STATUS_IDLE', 'demo', 'parent-1', 1, 0, '2026-12-01T10:01:00Z'),
              ('running-1', 'Active task', 'busy', 5, '2026-12-08T10:00:00Z', '', 'CASCADE_RUN_STATUS_RUNNING', '', '', 0, 1, '2026-12-08T10:00:00Z');
            ",
        )
        .unwrap();

        // Create session sqlite DBs
        for id in ["parent-1", "child-1", "running-1"] {
            let c = Connection::open(root.join("conversations").join(format!("{id}.db"))).unwrap();
            c.execute_batch("CREATE TABLE steps (idx integer PRIMARY KEY, step_payload blob);")
                .unwrap();
            c.execute("INSERT INTO steps VALUES (1, ?1)", [vec![42u8; 4096]])
                .unwrap();
        }

        // Annotations & presence
        fs::write(
            root.join("annotations/parent-1.pbtxt"),
            r#"title:"父会话标题" archived:true pinned:false"#,
        )
        .unwrap();
        fs::write(root.join("presence/parent-1.lock"), b"").unwrap();
        fs::write(root.join("presence/child-1.lock"), b"").unwrap();

        // Attachments
        fs::write(
            root.join("brain/parent-1/screenshot.png"),
            vec![1u8; 10_000],
        )
        .unwrap();
        fs::write(
            root.join("brain/parent-1/.system_generated/logs/transcript_full.jsonl"),
            vec![2u8; 20_000],
        )
        .unwrap();
        fs::write(root.join("brain/parent-1/scratch/temp.py"), vec![3u8; 5_000]).unwrap();
        fs::write(root.join("brain/child-1/sub_img.png"), vec![4u8; 4_000]).unwrap();
        fs::write(root.join("brain/running-1/active.png"), vec![5u8; 6_000]).unwrap();
        fs::write(root.join("brain/orphan-99/stale.bin"), vec![6u8; 8_000]).unwrap();

        dir
    }

    #[test]
    fn scans_tree_orphans_and_excludes_top_scratch() {
        let dir = create_mock_antigravity_root();
        let report = scan_antigravity(dir.path(), offline_guard()).unwrap();

        assert_eq!(report.totals.top_level_sessions, 2); // parent-1 and running-1
        assert_eq!(report.totals.subagent_sessions, 1); // child-1
        assert_eq!(report.totals.running_sessions, 1);
        assert_eq!(report.orphans.len(), 1);
        assert_eq!(report.orphans[0].name, "brain/orphan-99");

        let parent = report
            .sessions
            .iter()
            .find(|s| s.id == "parent-1")
            .expect("parent-1 found");
        assert_eq!(parent.title, "父会话标题");
        assert!(parent.archived);
        assert_eq!(parent.children.len(), 1);
        assert_eq!(parent.children[0].id, "child-1");
        assert!(parent.tree_attachments_size >= 39_000);
    }

    #[test]
    fn slim_mode_keeps_session_and_blocks_running_and_top_scratch() {
        let dir = create_mock_antigravity_root();
        let root = dir.path();

        let req = CleanupRequest {
            harness_id: "antigravity".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::SlimKeepSession,
            session_ids_to_delete: vec![],
            attachment_paths: vec![
                root.join("brain/parent-1/screenshot.png")
                    .to_string_lossy()
                    .to_string(),
                root.join("brain/running-1/active.png")
                    .to_string_lossy()
                    .to_string(),
                root.join("scratch/my-important-project/main.rs")
                    .to_string_lossy()
                    .to_string(),
            ],
            orphan_paths: vec![root
                .join("brain/orphan-99")
                .to_string_lossy()
                .to_string()],
            session_ids_to_vacuum: vec![],
        };

        // Allowed even while Antigravity is running for inactive attachments
        let res = execute_antigravity_cleanup(&req, &online_guard()).unwrap();
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.deleted_orphans, 1);
        assert_eq!(res.skipped.len(), 2); // running-1 attachment + top-level scratch blocked

        // Session DB must still exist, top scratch must still exist, running attachment must still exist
        assert!(root.join("conversations/parent-1.db").exists());
        assert!(!root.join("brain/parent-1/screenshot.png").exists());
        assert!(root.join("brain/running-1/active.png").exists());
        assert!(root.join("scratch/my-important-project/main.rs").exists());
        assert!(!root.join("brain/orphan-99").exists());
    }

    #[test]
    fn delete_session_requires_offline_and_cascades_children() {
        let dir = create_mock_antigravity_root();
        let root = dir.path();

        let req = CleanupRequest {
            harness_id: "antigravity".to_string(),
            data_root: root.to_string_lossy().to_string(),
            mode: CleanupMode::DeleteEntireSession,
            session_ids_to_delete: vec!["parent-1".to_string(), "running-1".to_string()],
            attachment_paths: vec![],
            orphan_paths: vec![],
            session_ids_to_vacuum: vec![],
        };

        // Online must be rejected
        assert!(execute_antigravity_cleanup(&req, &online_guard()).is_err());

        // Offline succeeds, cascades child-1, skips running-1
        let res = execute_antigravity_cleanup(&req, &offline_guard()).unwrap();
        assert_eq!(res.deleted_sessions, 2); // parent-1 + cascaded child-1
        assert_eq!(res.skipped.len(), 1); // running-1 protected
        assert!(!root.join("conversations/parent-1.db").exists());
        assert!(!root.join("conversations/child-1.db").exists());
        assert!(!root.join("brain/parent-1").exists());
        assert!(!root.join("brain/child-1").exists());
        assert!(root.join("conversations/running-1.db").exists());

        // Summary DB updated accordingly
        let (summaries, _) = read_conversation_summaries(root).unwrap();
        assert!(!summaries.contains_key("parent-1"));
        assert!(!summaries.contains_key("child-1"));
        assert!(summaries.contains_key("running-1"));
    }
}
