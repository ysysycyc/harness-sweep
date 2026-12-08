use crate::adapters::codex::sqlite::{
    discover_codex_dbs, read_codex_threads, read_logs_stats, read_thread_history_stats,
    sqlite_bundle_size, CodexThreadRow,
};
use crate::adapters::AdapterError;
use crate::models::{
    AttachmentCategory, AttachmentFile, AuditCategorySummary, CategoryBreakdown, OrphanItem,
    OrphanKind, ProcessGuardStatus, ScanReport, ScanTotals, SessionNode,
};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const MAX_LARGE_FILES: usize = 200;

#[derive(Deserialize)]
struct SessionIndexLine {
    id: String,
    #[serde(default)]
    thread_name: String,
    #[serde(default)]
    updated_at: String,
}

pub fn scan_codex(
    data_root: &Path,
    process_guard: ProcessGuardStatus,
) -> Result<ScanReport, AdapterError> {
    if !data_root.is_dir() {
        return Err(AdapterError::InvalidDataRoot(
            data_root.to_string_lossy().to_string(),
        ));
    }

    let started = Instant::now();
    let mut warnings = Vec::new();
    let dbs = discover_codex_dbs(data_root);

    // 1. Read threads metadata from state_*.sqlite
    let threads = if let Some(ref state_db) = dbs.state_db {
        read_codex_threads(state_db, &mut warnings)?
    } else {
        HashMap::new()
    };

    // 2. Read session_index.jsonl fallback titles
    let index_titles = read_session_index(data_root);

    // 3. Read per-thread stats from thread_history_*.sqlite & logs_*.sqlite
    let (history_stats, history_reclaimable) = if let Some(ref hdb) = dbs.history_db {
        read_thread_history_stats(hdb, &mut warnings)
    } else {
        (HashMap::new(), 0)
    };

    let (logs_per_thread, logs_row_count, logs_reclaimable) = if let Some(ref ldb) = dbs.logs_db {
        read_logs_stats(ldb, &mut warnings)
    } else {
        (HashMap::new(), 0, 0)
    };

    // 4. Discover rollout files on disk (sessions/ and archived_sessions/)
    let mut rollout_by_id: HashMap<String, (PathBuf, bool)> = HashMap::new();
    let mut unparseable_rollouts: Vec<PathBuf> = Vec::new();

    for (subdir, is_archived) in [("sessions", false), ("archived_sessions", true)] {
        let dir = data_root.join(subdir);
        if !dir.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&dir).follow_links(false).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy();
            if !(fname.ends_with(".jsonl") || fname.ends_with(".jsonl.zst")) {
                continue;
            }
            if let Some(id) = extract_thread_id_from_rollout(&fname) {
                rollout_by_id.insert(id, (p.to_path_buf(), is_archived));
            } else {
                unparseable_rollouts.push(p.to_path_buf());
            }
        }
    }

    // 5. Discover per-thread attachments under attachments/<uuid>/
    let attachments_dir = data_root.join("attachments");
    let mut attachment_dirs: HashMap<String, PathBuf> = HashMap::new();
    if attachments_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&attachments_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    attachment_dirs.insert(name, p);
                }
            }
        }
    }

    // Known thread IDs = union of state DB threads and discovered rollout files
    let mut known_ids: HashSet<String> = HashSet::new();
    for id in threads.keys() {
        known_ids.insert(id.clone());
    }
    for id in rollout_by_id.keys() {
        known_ids.insert(id.clone());
    }

    // 6. Build flat SessionNodes in parallel
    let id_vec: Vec<String> = known_ids.iter().cloned().collect();
    let flat_nodes: Vec<SessionNode> = id_vec
        .par_iter()
        .map(|id| {
            build_codex_session_node(
                id,
                threads.get(id),
                index_titles.get(id),
                rollout_by_id.get(id),
                history_stats.get(id),
                logs_per_thread.get(id).copied().unwrap_or(0),
                attachment_dirs.get(id),
            )
        })
        .collect();

    // 7. Scan shared junk & orphans (`.tmp/`, `logs_*.sqlite`, `tmp/`, `shell_snapshots/`, stale `.tmp-*` state files, unreferenced attachments)
    let mut orphans: Vec<OrphanItem> = Vec::new();

    // 7a. `.tmp/` (aggregated as one high-impact item so 50k+ tiny git-* dirs never freeze UI)
    let dot_tmp = data_root.join(".tmp");
    if dot_tmp.is_dir() {
        let (size, count, mtime) = dir_size_and_count_parallel(&dot_tmp);
        if size > 0 || count > 0 {
            orphans.push(OrphanItem {
                id: "codex-dot-tmp".to_string(),
                path: dot_tmp.to_string_lossy().to_string(),
                name: ".tmp (git-* & staging cache)".to_string(),
                kind: OrphanKind::TempMediaStorage,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    // 7b. `logs_*.sqlite` (clearable runtime log database — clearing keeps schema & migrations intact!)
    let mut logs_db_size = 0u64;
    if let Some(ref ldb) = dbs.logs_db {
        logs_db_size = sqlite_bundle_size(ldb);
        if logs_db_size > 65_536 && logs_row_count > 0 {
            let fname = ldb
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("logs.sqlite");
            let mtime = fs::metadata(ldb)
                .and_then(|m| m.modified())
                .ok()
                .map(format_system_time);
            orphans.push(OrphanItem {
                id: format!("codex-logs-db-{fname}"),
                path: ldb.to_string_lossy().to_string(),
                name: format!("{fname} ({logs_row_count} log rows — clear & VACUUM, offline)"),
                kind: OrphanKind::TempMediaStorage,
                size: logs_db_size,
                file_count: logs_row_count,
                modified_at: mtime,
            });
        }
    }

    // 7c. `tmp/` and `shell_snapshots/`
    for (dir_name, label) in [
        ("tmp", "tmp/ temporary files"),
        ("shell_snapshots", "shell_snapshots/ cache"),
    ] {
        let p = data_root.join(dir_name);
        if p.is_dir() {
            let (size, count, mtime) = dir_size_and_count(&p);
            if size > 0 || count > 0 {
                orphans.push(OrphanItem {
                    id: format!("codex-{dir_name}"),
                    path: p.to_string_lossy().to_string(),
                    name: label.to_string(),
                    kind: OrphanKind::TempMediaStorage,
                    size,
                    file_count: count,
                    modified_at: mtime,
                });
            }
        }
    }

    // 7d. Stale `..codex-global-state.json.tmp-*` files
    if let Ok(entries) = fs::read_dir(data_root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with("..codex-global-state.json.tmp-") {
                let meta = fs::metadata(&p).ok();
                orphans.push(OrphanItem {
                    id: format!("codex-stale-state-{fname}"),
                    path: p.to_string_lossy().to_string(),
                    name: fname,
                    kind: OrphanKind::PresenceLock,
                    size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    file_count: 1,
                    modified_at: meta.and_then(|m| m.modified().ok()).map(format_system_time),
                });
            }
        }
    }

    // 7e. Unreferenced attachment dirs under attachments/<uuid>/
    for (id, apath) in &attachment_dirs {
        if !known_ids.contains(id) {
            let (size, count, mtime) = dir_size_and_count(apath);
            orphans.push(OrphanItem {
                id: format!("codex-orphan-att-{id}"),
                path: apath.to_string_lossy().to_string(),
                name: format!("attachments/{id}"),
                kind: OrphanKind::BrainDirectory,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    // 7f. Unparseable leftover rollout files
    for p in unparseable_rollouts {
        let meta = fs::metadata(&p).ok();
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        orphans.push(OrphanItem {
            id: format!("codex-orphan-rollout-{name}"),
            path: p.to_string_lossy().to_string(),
            name,
            kind: OrphanKind::AnnotationFile,
            size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            file_count: 1,
            modified_at: meta.and_then(|m| m.modified().ok()).map(format_system_time),
        });
    }

    orphans.sort_by(|a, b| b.size.cmp(&a.size));

    // 8. Aggregate metrics, large files, and shared DB fragmentation
    let mut category_totals: HashMap<AttachmentCategory, u64> = HashMap::new();
    let mut category_counts: HashMap<AttachmentCategory, usize> = HashMap::new();
    let mut all_files: Vec<AttachmentFile> = Vec::new();
    let mut rollout_files_total_size: u64 = 0;
    let mut session_attachments_size: u64 = 0;
    let mut total_attachment_files: usize = 0;

    for node in &flat_nodes {
        rollout_files_total_size = rollout_files_total_size.saturating_add(node.db_size);
        session_attachments_size = session_attachments_size.saturating_add(node.attachments_size);
        total_attachment_files += node.files.len();
        for cb in &node.category_breakdown {
            *category_totals.entry(cb.category).or_insert(0) += cb.size;
            *category_counts.entry(cb.category).or_insert(0) += cb.file_count;
        }
        all_files.extend(node.files.iter().cloned());
    }

    all_files.sort_by(|a, b| b.size.cmp(&a.size));
    all_files.truncate(MAX_LARGE_FILES);

    // 9. Build parent-child session tree
    let (mut tree_sessions, subagent_count) = build_session_tree(flat_nodes);

    // Add synthetic shared DB entries to allow offline VACUUM of thread_history_*.sqlite / logs_*.sqlite via the Audit View
    let mut shared_db_reclaimable = history_reclaimable.saturating_add(logs_reclaimable);
    let mut vacuum_candidates = 0usize;

    let history_db_size = dbs
        .history_db
        .as_ref()
        .map(|p| sqlite_bundle_size(p))
        .unwrap_or(0);
    let state_db_size = dbs
        .state_db
        .as_ref()
        .map(|p| sqlite_bundle_size(p))
        .unwrap_or(0);

    // Attach shared DB vacuum metadata to top-level virtual note or first eligible session?
    // Even cleaner: expose shared DB vacuumable size on a synthetic non-deletable vacuum node ONLY if > 0
    if let Some(ref hdb) = dbs.history_db {
        if history_reclaimable > 0 {
            vacuum_candidates += 1;
            let fname = hdb
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("thread_history.sqlite");
            tree_sessions.push(make_shared_db_vacuum_node(
                &format!("__codex_db__:{fname}"),
                &format!("Shared DB: {fname}"),
                hdb,
                history_db_size,
                history_reclaimable,
            ));
        }
    }
    if let Some(ref ldb) = dbs.logs_db {
        if logs_reclaimable > 0 {
            vacuum_candidates += 1;
            let fname = ldb
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("logs.sqlite");
            tree_sessions.push(make_shared_db_vacuum_node(
                &format!("__codex_db__:{fname}"),
                &format!("Shared DB: {fname}"),
                ldb,
                logs_db_size,
                logs_reclaimable,
            ));
        }
    }
    if vacuum_candidates == 0 {
        shared_db_reclaimable = 0;
    }

    tree_sessions.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));

    let top_level_sessions = tree_sessions
        .iter()
        .filter(|s| !s.id.starts_with("__codex_db__:"))
        .count();

    let orphans_size: u64 = orphans.iter().map(|o| o.size).sum();

    // Avoid double-counting: total_size = rollout files + thread_history db + state db + orphans (which includes logs_db & .tmp) + session attachments
    let conversations_db_size = rollout_files_total_size.saturating_add(history_db_size);
    let total_size = conversations_db_size
        .saturating_add(state_db_size)
        .saturating_add(session_attachments_size)
        .saturating_add(orphans_size);

    warnings.push(
        "Protected Codex directories (config.toml, skills/, plugins/, rules/, computer-use/, memories) are permanently excluded."
            .to_string(),
    );

    let audit_categories = vec![
        AuditCategorySummary {
            key: "orphans".to_string(),
            size: orphans_size,
            item_count: orphans.len(),
            requires_offline: false,
        },
        AuditCategorySummary {
            key: "dbFragmentation".to_string(),
            size: shared_db_reclaimable,
            item_count: vacuum_candidates,
            requires_offline: true,
        },
        AuditCategorySummary {
            key: "media".to_string(),
            size: *category_totals.get(&AttachmentCategory::Media).unwrap_or(&0),
            item_count: *category_counts.get(&AttachmentCategory::Media).unwrap_or(&0),
            requires_offline: false,
        },
        AuditCategorySummary {
            key: "artifactsAndData".to_string(),
            size: *category_totals
                .get(&AttachmentCategory::ArtifactsAndData)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::ArtifactsAndData)
                .unwrap_or(&0),
            requires_offline: false,
        },
        AuditCategorySummary {
            key: "systemLogs".to_string(),
            size: *category_totals
                .get(&AttachmentCategory::SystemLogs)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::SystemLogs)
                .unwrap_or(&0),
            requires_offline: false,
        },
    ];

    Ok(ScanReport {
        harness_id: "codex".to_string(),
        data_root: data_root.to_string_lossy().to_string(),
        scanned_at: Utc::now().to_rfc3339(),
        scan_duration_ms: started.elapsed().as_millis() as u64,
        process_guard,
        totals: ScanTotals {
            total_size,
            conversations_db_size,
            db_reclaimable_estimate: shared_db_reclaimable,
            brain_attachments_size: session_attachments_size,
            orphans_size,
            summaries_db_size: state_db_size,
            top_level_sessions,
            subagent_sessions: subagent_count,
            running_sessions: 0,
            total_attachment_files,
            excluded_project_scratch_size: 0,
        },
        sessions: tree_sessions,
        orphans,
        large_files: all_files,
        category_totals,
        audit_categories,
        warnings,
    })
}

fn make_shared_db_vacuum_node(
    id: &str,
    title: &str,
    db_path: &Path,
    db_size: u64,
    reclaimable: u64,
) -> SessionNode {
    SessionNode {
        id: id.to_string(),
        parent_id: None,
        title: title.to_string(),
        preview: "Shared Codex SQLite database (VACUUM only, not a deletable chat session)"
            .to_string(),
        workspace_uris: vec![],
        project_label: "Codex SQLite".to_string(),
        status: "SHARED_DB".to_string(),
        is_running: false,
        archived: false,
        pinned: true,
        starred: false,
        step_count: 0,
        last_modified_at: fs::metadata(db_path)
            .and_then(|m| m.modified())
            .ok()
            .map(format_system_time),
        db_path: Some(db_path.to_string_lossy().to_string()),
        db_size,
        db_reclaimable_estimate: reclaimable,
        brain_path: None,
        attachments_size: 0,
        total_size: 0, // Do not double count into session total; shown for VACUUM
        tree_total_size: 0,
        tree_attachments_size: 0,
        tree_db_size: db_size,
        tree_db_reclaimable_estimate: reclaimable,
        category_breakdown: vec![],
        files: vec![],
        children: vec![],
    }
}

fn build_codex_session_node(
    id: &str,
    thread: Option<&CodexThreadRow>,
    index_entry: Option<&(String, String)>,
    rollout: Option<&(PathBuf, bool)>,
    hist: Option<&crate::adapters::codex::sqlite::ThreadHistoryStat>,
    _log_bytes: u64,
    attachment_dir: Option<&PathBuf>,
) -> SessionNode {
    let title = thread
        .and_then(|t| {
            if !t.name.trim().is_empty() {
                Some(t.name.trim().to_string())
            } else if !t.title.trim().is_empty() {
                Some(t.title.trim().to_string())
            } else {
                None
            }
        })
        .or_else(|| {
            index_entry
                .map(|(n, _)| n.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| format!("Thread {}", &id[..id.len().min(8)]));

    let preview = thread.map(|t| t.preview.clone()).unwrap_or_default();
    let archived = thread
        .map(|t| t.archived)
        .unwrap_or_else(|| rollout.map(|(_, a)| *a).unwrap_or(false));
    let pinned = thread.map(|t| t.is_pinned).unwrap_or(false);
    let parent_id = thread.and_then(|t| t.parent_id.clone());

    let cwd = thread.map(|t| t.cwd.clone()).unwrap_or_default();
    let project_label = cwd
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string();

    // Resolve rollout path from state DB or discovered filesystem path
    let resolved_rollout: Option<PathBuf> = rollout
        .map(|(p, _)| p.clone())
        .or_else(|| {
            thread
                .map(|t| PathBuf::from(&t.rollout_path))
                .filter(|p| p.is_file())
        });

    let rollout_size = resolved_rollout
        .as_ref()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    let rollout_mtime = resolved_rollout
        .as_ref()
        .and_then(|p| fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .map(format_system_time);

    let hist_bytes = hist.map(|h| h.payload_bytes).unwrap_or(0);
    let step_count = hist.map(|h| h.item_count).unwrap_or(0);

    // Scan attachment directory if present
    let (files, category_breakdown, attachments_size) = if let Some(adir) = attachment_dir {
        scan_attachment_dir(adir, id, &title)
    } else {
        (Vec::new(), Vec::new(), 0)
    };

    let last_modified_at = thread
        .and_then(|t| DateTime::<Utc>::from_timestamp(t.updated_at, 0))
        .map(|dt| dt.to_rfc3339())
        .or_else(|| {
            index_entry
                .map(|(_, ts)| ts.clone())
                .filter(|s| !s.is_empty())
        })
        .or(rollout_mtime);

    let db_size = rollout_size.saturating_add(hist_bytes);
    let total_size = db_size.saturating_add(attachments_size);

    SessionNode {
        id: id.to_string(),
        parent_id,
        title,
        preview,
        workspace_uris: if cwd.is_empty() { vec![] } else { vec![cwd] },
        project_label,
        status: if archived {
            "ARCHIVED".to_string()
        } else {
            "IDLE".to_string()
        },
        is_running: false,
        archived,
        pinned,
        starred: false,
        step_count,
        last_modified_at,
        db_path: resolved_rollout.map(|p| p.to_string_lossy().to_string()),
        db_size,
        db_reclaimable_estimate: 0,
        brain_path: attachment_dir.map(|p| p.to_string_lossy().to_string()),
        attachments_size,
        total_size,
        tree_total_size: total_size,
        tree_attachments_size: attachments_size,
        tree_db_size: db_size,
        tree_db_reclaimable_estimate: 0,
        category_breakdown,
        files,
        children: Vec::new(),
    }
}

fn scan_attachment_dir(
    dir: &Path,
    session_id: &str,
    session_title: &str,
) -> (Vec<AttachmentFile>, Vec<CategoryBreakdown>, u64) {
    let mut files = Vec::new();
    let mut cat_sizes: HashMap<AttachmentCategory, (u64, usize)> = HashMap::new();
    let mut total = 0u64;

    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let size = meta.len();
        let rel = path
            .strip_prefix(dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| rel.clone());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg");
        let is_media = is_image || matches!(ext.as_str(), "mp4" | "mov" | "webm" | "mp3" | "wav");
        let category = if is_media {
            AttachmentCategory::Media
        } else {
            AttachmentCategory::ArtifactsAndData
        };

        total = total.saturating_add(size);
        let stat = cat_sizes.entry(category).or_insert((0, 0));
        stat.0 = stat.0.saturating_add(size);
        stat.1 += 1;

        files.push(AttachmentFile {
            path: path.to_string_lossy().to_string(),
            relative_path: rel,
            name,
            extension: ext,
            size,
            modified_at: meta.modified().ok().map(format_system_time),
            category,
            is_previewable_image: is_image,
            session_id: session_id.to_string(),
            session_title: session_title.to_string(),
        });
    }

    files.sort_by(|a, b| b.size.cmp(&a.size));
    let mut breakdown: Vec<CategoryBreakdown> = cat_sizes
        .into_iter()
        .map(|(category, (size, file_count))| CategoryBreakdown {
            category,
            size,
            file_count,
        })
        .collect();
    breakdown.sort_by(|a, b| b.size.cmp(&a.size));

    (files, breakdown, total)
}

/// Extracts UUID from `rollout-2026-07-21T11-32-13-019f82bb-31d7-7f51-8b68-d47988d79354.jsonl.zst`
pub fn extract_thread_id_from_rollout(filename: &str) -> Option<String> {
    let trimmed = filename
        .strip_suffix(".jsonl.zst")
        .or_else(|| filename.strip_suffix(".jsonl"))?;
    if trimmed.len() < 36 {
        return None;
    }
    let candidate = &trimmed[trimmed.len() - 36..];
    let bytes = candidate.as_bytes();
    if bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && candidate
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn read_session_index(data_root: &Path) -> HashMap<String, (String, String)> {
    let mut map = HashMap::new();
    let path = data_root.join("session_index.jsonl");
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        if let Ok(entry) = serde_json::from_str::<SessionIndexLine>(line) {
            if !entry.id.is_empty() {
                map.insert(entry.id, (entry.thread_name, entry.updated_at));
            }
        }
    }
    map
}

fn build_session_tree(flat_nodes: Vec<SessionNode>) -> (Vec<SessionNode>, usize) {
    let mut by_id: HashMap<String, SessionNode> = flat_nodes
        .into_iter()
        .map(|n| (n.id.clone(), n))
        .collect();
    let all_ids: HashSet<String> = by_id.keys().cloned().collect();

    let mut children_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut attached: HashSet<String> = HashSet::new();

    for (id, node) in &by_id {
        if let Some(ref pid) = node.parent_id {
            if all_ids.contains(pid) && !would_create_cycle(id, pid, &by_id) {
                children_map.entry(pid.clone()).or_default().push(id.clone());
                attached.insert(id.clone());
            }
        }
    }

    let root_ids: Vec<String> = by_id
        .keys()
        .filter(|id| !attached.contains(*id))
        .cloned()
        .collect();
    let subagent_count = attached.len();

    fn assemble(
        id: &str,
        by_id: &mut HashMap<String, SessionNode>,
        children_map: &HashMap<String, Vec<String>>,
    ) -> Option<SessionNode> {
        let mut node = by_id.remove(id)?;
        let mut kids = Vec::new();
        if let Some(cids) = children_map.get(id) {
            for cid in cids {
                if let Some(c) = assemble(cid, by_id, children_map) {
                    kids.push(c);
                }
            }
        }
        kids.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));

        let mut tree_total = node.total_size;
        let mut tree_att = node.attachments_size;
        let mut tree_db = node.db_size;
        for c in &kids {
            tree_total = tree_total.saturating_add(c.tree_total_size);
            tree_att = tree_att.saturating_add(c.tree_attachments_size);
            tree_db = tree_db.saturating_add(c.tree_db_size);
        }
        node.tree_total_size = tree_total;
        node.tree_attachments_size = tree_att;
        node.tree_db_size = tree_db;
        node.children = kids;
        Some(node)
    }

    let mut roots = Vec::new();
    for rid in root_ids {
        if let Some(r) = assemble(&rid, &mut by_id, &children_map) {
            roots.push(r);
        }
    }
    roots.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));
    (roots, subagent_count)
}

fn would_create_cycle(
    child_id: &str,
    parent_id: &str,
    by_id: &HashMap<String, SessionNode>,
) -> bool {
    let mut cur = Some(parent_id);
    let mut depth = 0;
    while let Some(id) = cur {
        if id == child_id || depth > 32 {
            return true;
        }
        depth += 1;
        cur = by_id.get(id).and_then(|n| n.parent_id.as_deref());
    }
    false
}

fn dir_size_and_count(dir: &Path) -> (u64, usize, Option<String>) {
    let mut size = 0u64;
    let mut count = 0usize;
    let mut latest: Option<SystemTime> = None;

    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                size = size.saturating_add(meta.len());
                count += 1;
                if let Ok(mt) = meta.modified() {
                    if latest.map(|l| mt > l).unwrap_or(true) {
                        latest = Some(mt);
                    }
                }
            }
        }
    }

    if latest.is_none() {
        latest = fs::metadata(dir).and_then(|m| m.modified()).ok();
    }
    (size, count, latest.map(format_system_time))
}

/// Parallelizes scanning huge directories like `~/.codex/.tmp` (50k+ subdirs) across top-level entries.
fn dir_size_and_count_parallel(dir: &Path) -> (u64, usize, Option<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0, None);
    };
    let top_entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    let (size, count): (u64, usize) = top_entries
        .par_iter()
        .map(|p| {
            if p.is_file() {
                let sz = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                (sz, 1usize)
            } else if p.is_dir() {
                let mut s = 0u64;
                let mut c = 0usize;
                for e in WalkDir::new(p).follow_links(false).into_iter().flatten() {
                    if e.file_type().is_file() {
                        if let Ok(m) = e.metadata() {
                            s = s.saturating_add(m.len());
                            c += 1;
                        }
                    }
                }
                (s, c)
            } else {
                (0, 0)
            }
        })
        .reduce(|| (0, 0), |a, b| (a.0.saturating_add(b.0), a.1 + b.1));

    let mtime = fs::metadata(dir)
        .and_then(|m| m.modified())
        .ok()
        .map(format_system_time);
    (size, count, mtime)
}

fn format_system_time(st: SystemTime) -> String {
    let dt: DateTime<Utc> = st.into();
    dt.to_rfc3339()
}
