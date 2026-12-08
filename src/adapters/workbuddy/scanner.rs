use crate::adapters::workbuddy::sqlite::{
    read_workbuddy_sessions, sqlite_bundle_size, WorkBuddySessionRow,
};
use crate::adapters::AdapterError;
use crate::models::{
    AttachmentCategory, AttachmentFile, AuditCategorySummary, CategoryBreakdown, OrphanItem,
    OrphanKind, ProcessGuardStatus, ScanReport, ScanTotals, SessionNode,
};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const MAX_LARGE_FILES: usize = 200;

struct ProjectSessionFiles {
    project_dir_name: String,
    jsonl_path: Option<PathBuf>,
    rollback_path: Option<PathBuf>,
    sidecar_dir: Option<PathBuf>,
}

pub fn scan_workbuddy(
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

    // 1. Read sessions metadata from workbuddy.db
    let db_sessions = read_workbuddy_sessions(data_root, &mut warnings)?;

    // 2. Discover project session files under `projects/<encoded-proj>/`
    let project_map = discover_project_sessions(data_root);

    // 3. Discover per-session `file-history/<uuid>` and `workspace/sessions/<uuid>`
    let file_history_map = list_uuid_subdirs(&data_root.join("file-history"));
    let ws_sessions_map = list_uuid_subdirs(&data_root.join("workspace").join("sessions"));

    // Known session IDs = union of DB sessions and project jsonl sessions
    let mut known_ids: HashSet<String> = HashSet::new();
    for id in db_sessions.keys() {
        known_ids.insert(id.clone());
    }
    for id in project_map.keys() {
        known_ids.insert(id.clone());
    }

    // 4. Build SessionNodes in parallel
    let id_vec: Vec<String> = known_ids.iter().cloned().collect();
    let mut sessions: Vec<SessionNode> = id_vec
        .par_iter()
        .map(|id| {
            build_workbuddy_session_node(
                id,
                db_sessions.get(id),
                project_map.get(id),
                file_history_map.get(id),
                ws_sessions_map.get(id),
            )
        })
        .collect();

    sessions.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));

    // 5. Global cleanable cache/log dirs & unreferenced session sidecar dirs
    let mut orphans: Vec<OrphanItem> = Vec::new();

    for (dir_name, label, kind) in [
        ("logs", "logs/ runtime logs", OrphanKind::TempMediaStorage),
        ("cache", "cache/ temporary files", OrphanKind::TempMediaStorage),
        ("traces", "traces/ diagnostic traces", OrphanKind::TempMediaStorage),
        (
            "shell-snapshots",
            "shell-snapshots/ cache",
            OrphanKind::TempMediaStorage,
        ),
        ("audit-log", "audit-log/ logs", OrphanKind::TempMediaStorage),
        (
            "clipboard-images",
            "clipboard-images/ pasted screenshots",
            OrphanKind::TempMediaStorage,
        ),
        (
            "changes-detail",
            "changes-detail/ diff cache",
            OrphanKind::TempMediaStorage,
        ),
    ] {
        let p = data_root.join(dir_name);
        if p.is_dir() {
            let (size, count, mtime) = dir_size_and_count(&p);
            if size > 0 || count > 0 {
                orphans.push(OrphanItem {
                    id: format!("wb-cache-{dir_name}"),
                    path: p.to_string_lossy().to_string(),
                    name: label.to_string(),
                    kind,
                    size,
                    file_count: count,
                    modified_at: mtime,
                });
            }
        }
    }

    for (sid, fh_path) in &file_history_map {
        if !known_ids.contains(sid) {
            let (size, count, mtime) = dir_size_and_count(fh_path);
            orphans.push(OrphanItem {
                id: format!("wb-orphan-fh-{sid}"),
                path: fh_path.to_string_lossy().to_string(),
                name: format!("file-history/{sid}"),
                kind: OrphanKind::BrainDirectory,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    for (sid, ws_path) in &ws_sessions_map {
        if !known_ids.contains(sid) {
            let (size, count, mtime) = dir_size_and_count(ws_path);
            orphans.push(OrphanItem {
                id: format!("wb-orphan-ws-{sid}"),
                path: ws_path.to_string_lossy().to_string(),
                name: format!("workspace/sessions/{sid}"),
                kind: OrphanKind::BrainDirectory,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    orphans.sort_by(|a, b| b.size.cmp(&a.size));

    // 6. Aggregate totals, categories, and large files
    let mut conversations_db_size: u64 = 0;
    let mut attachments_size: u64 = 0;
    let mut total_attachment_files: usize = 0;
    let mut running_sessions: usize = 0;
    let mut category_totals: HashMap<AttachmentCategory, u64> = HashMap::new();
    let mut category_counts: HashMap<AttachmentCategory, usize> = HashMap::new();
    let mut all_files: Vec<AttachmentFile> = Vec::new();

    for s in &sessions {
        conversations_db_size = conversations_db_size.saturating_add(s.db_size);
        attachments_size = attachments_size.saturating_add(s.attachments_size);
        total_attachment_files += s.files.len();
        if s.is_running {
            running_sessions += 1;
        }
        for cb in &s.category_breakdown {
            *category_totals.entry(cb.category).or_insert(0) += cb.size;
            *category_counts.entry(cb.category).or_insert(0) += cb.file_count;
        }
        all_files.extend(s.files.iter().cloned());
    }

    all_files.sort_by(|a, b| b.size.cmp(&a.size));
    all_files.truncate(MAX_LARGE_FILES);

    let orphans_size: u64 = orphans.iter().map(|o| o.size).sum();
    let wb_db_size = sqlite_bundle_size(&data_root.join("workbuddy.db"));
    let total_size = conversations_db_size
        .saturating_add(attachments_size)
        .saturating_add(orphans_size)
        .saturating_add(wb_db_size);

    warnings.push(
        "Protected WorkBuddy paths (binaries/, plugins/, app/, blobs/, connectors-marketplace*, skills/, ~/WorkBuddy workspaces) are permanently excluded."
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
            key: "systemLogs".to_string(),
            size: *category_totals
                .get(&AttachmentCategory::SystemLogs)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::SystemLogs)
                .unwrap_or(&0),
            requires_offline: false,
        },
        AuditCategorySummary {
            key: "sessionScratch".to_string(),
            size: *category_totals
                .get(&AttachmentCategory::SessionScratch)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::SessionScratch)
                .unwrap_or(&0),
            requires_offline: false,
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
    ];

    Ok(ScanReport {
        harness_id: "workbuddy".to_string(),
        data_root: data_root.to_string_lossy().to_string(),
        scanned_at: Utc::now().to_rfc3339(),
        scan_duration_ms: started.elapsed().as_millis() as u64,
        process_guard,
        totals: ScanTotals {
            total_size,
            conversations_db_size,
            db_reclaimable_estimate: 0,
            brain_attachments_size: attachments_size,
            orphans_size,
            summaries_db_size: wb_db_size,
            top_level_sessions: sessions.len(),
            subagent_sessions: 0,
            running_sessions,
            total_attachment_files,
            excluded_project_scratch_size: 0,
        },
        sessions,
        orphans,
        large_files: all_files,
        category_totals,
        audit_categories,
        warnings,
    })
}

fn discover_project_sessions(root: &Path) -> HashMap<String, ProjectSessionFiles> {
    let mut map: HashMap<String, ProjectSessionFiles> = HashMap::new();
    let projects_dir = root.join("projects");
    if !projects_dir.is_dir() {
        return map;
    }

    let Ok(proj_entries) = fs::read_dir(&projects_dir) else {
        return map;
    };
    for pe in proj_entries.flatten() {
        let proj_path = pe.path();
        if !proj_path.is_dir() {
            continue;
        }
        let proj_name = pe.file_name().to_string_lossy().to_string();
        let Ok(items) = fs::read_dir(&proj_path) else {
            continue;
        };

        for item in items.flatten() {
            let p = item.path();
            let fname = item.file_name().to_string_lossy().to_string();
            if p.is_file() {
                if let Some(id) = fname.strip_suffix(".jsonl") {
                    let entry = map
                        .entry(id.to_string())
                        .or_insert_with(|| ProjectSessionFiles {
                            project_dir_name: proj_name.clone(),
                            jsonl_path: None,
                            rollback_path: None,
                            sidecar_dir: None,
                        });
                    entry.jsonl_path = Some(p);
                } else if let Some(id) = fname.strip_suffix(".file-rollback.ndjson") {
                    let entry = map
                        .entry(id.to_string())
                        .or_insert_with(|| ProjectSessionFiles {
                            project_dir_name: proj_name.clone(),
                            jsonl_path: None,
                            rollback_path: None,
                            sidecar_dir: None,
                        });
                    entry.rollback_path = Some(p);
                }
            } else if p.is_dir() && looks_like_uuid(&fname) {
                let entry = map
                    .entry(fname)
                    .or_insert_with(|| ProjectSessionFiles {
                        project_dir_name: proj_name.clone(),
                        jsonl_path: None,
                        rollback_path: None,
                        sidecar_dir: None,
                    });
                entry.sidecar_dir = Some(p);
            }
        }
    }

    map
}

fn build_workbuddy_session_node(
    id: &str,
    row: Option<&WorkBuddySessionRow>,
    proj_files: Option<&ProjectSessionFiles>,
    file_history_path: Option<&PathBuf>,
    ws_session_path: Option<&PathBuf>,
) -> SessionNode {
    let title = row
        .and_then(|r| {
            if !r.custom_title.trim().is_empty() {
                Some(r.custom_title.trim().to_string())
            } else if !r.title.trim().is_empty() {
                Some(r.title.trim().to_string())
            } else {
                None
            }
        })
        .or_else(|| {
            proj_files
                .and_then(|pf| pf.jsonl_path.as_ref())
                .and_then(|p| sniff_title_from_jsonl(p))
        })
        .unwrap_or_else(|| format!("Session {}", &id[..id.len().min(8)]));

    let status = row
        .map(|r| r.status.clone())
        .unwrap_or_else(|| "unknown".to_string());
    let status_lower = status.to_ascii_lowercase();
    let is_running = status_lower.contains("running") || status_lower.contains("executing");

    // Soft-deleted sessions in WorkBuddy DB still keep their files on disk -> mark as archived for quick filtering!
    let archived = row.map(|r| r.soft_deleted).unwrap_or(false);

    let cwd = row.map(|r| r.cwd.clone()).unwrap_or_default();
    let project_label = if !cwd.trim().is_empty() {
        cwd.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_string()
    } else if let Some(pf) = proj_files {
        decode_project_label(&pf.project_dir_name)
    } else {
        String::new()
    };

    let jsonl_path = proj_files.and_then(|pf| pf.jsonl_path.as_ref());
    let jsonl_meta = jsonl_path.and_then(|p| fs::metadata(p).ok());
    let db_size = jsonl_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let jsonl_mtime = jsonl_meta
        .and_then(|m| m.modified().ok())
        .map(format_system_time);

    let last_modified_at = row
        .and_then(|r| timestamp_ms_or_sec_to_rfc3339(r.updated_at))
        .or(jsonl_mtime);

    let mut files: Vec<AttachmentFile> = Vec::new();
    let mut cat_sizes: HashMap<AttachmentCategory, (u64, usize)> = HashMap::new();
    let mut attachments_size: u64 = 0;

    // 1. Optional rollback ndjson -> SessionScratch (can be slimmed without losing transcript)
    if let Some(rb) = proj_files.and_then(|pf| pf.rollback_path.as_ref()) {
        if let Ok(meta) = fs::metadata(rb) {
            let sz = meta.len();
            let name = rb
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file-rollback.ndjson".to_string());
            attachments_size = attachments_size.saturating_add(sz);
            let stat = cat_sizes
                .entry(AttachmentCategory::SessionScratch)
                .or_insert((0, 0));
            stat.0 = stat.0.saturating_add(sz);
            stat.1 += 1;
            files.push(AttachmentFile {
                path: rb.to_string_lossy().to_string(),
                relative_path: format!("rollback/{name}"),
                name,
                extension: "ndjson".to_string(),
                size: sz,
                modified_at: meta.modified().ok().map(format_system_time),
                category: AttachmentCategory::SessionScratch,
                is_previewable_image: false,
                session_id: id.to_string(),
                session_title: title.clone(),
            });
        }
    }

    // 2. Sidecar dir `projects/<proj>/<uuid>/` (tool-results etc.)
    if let Some(sd) = proj_files.and_then(|pf| pf.sidecar_dir.as_ref()) {
        collect_dir_as_attachments(
            sd,
            "sidecar",
            AttachmentCategory::SystemLogs,
            id,
            &title,
            &mut files,
            &mut cat_sizes,
            &mut attachments_size,
        );
    }

    // 3. `file-history/<uuid>/` -> SessionScratch
    if let Some(fh) = file_history_path {
        collect_dir_as_attachments(
            fh,
            "file-history",
            AttachmentCategory::SessionScratch,
            id,
            &title,
            &mut files,
            &mut cat_sizes,
            &mut attachments_size,
        );
    }

    // 4. `workspace/sessions/<uuid>/` -> SessionScratch
    if let Some(ws) = ws_session_path {
        collect_dir_as_attachments(
            ws,
            "workspace-session",
            AttachmentCategory::SessionScratch,
            id,
            &title,
            &mut files,
            &mut cat_sizes,
            &mut attachments_size,
        );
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

    let total_size = db_size.saturating_add(attachments_size);
    let preview = if row.map(|r| r.transport == "cloud").unwrap_or(false) {
        "Cloud-synced session".to_string()
    } else {
        String::new()
    };

    SessionNode {
        id: id.to_string(),
        parent_id: None,
        title,
        preview,
        workspace_uris: if cwd.is_empty() { vec![] } else { vec![cwd] },
        project_label,
        status,
        is_running,
        archived,
        pinned: false,
        starred: false,
        step_count: 0,
        last_modified_at,
        db_path: jsonl_path.map(|p| p.to_string_lossy().to_string()),
        db_size,
        db_reclaimable_estimate: 0,
        brain_path: proj_files
            .and_then(|pf| pf.sidecar_dir.as_ref())
            .or(file_history_path)
            .or(ws_session_path)
            .map(|p| p.to_string_lossy().to_string()),
        attachments_size,
        total_size,
        tree_total_size: total_size,
        tree_attachments_size: attachments_size,
        tree_db_size: db_size,
        tree_db_reclaimable_estimate: 0,
        category_breakdown: breakdown,
        files,
        children: vec![],
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_dir_as_attachments(
    dir: &Path,
    prefix: &str,
    default_cat: AttachmentCategory,
    session_id: &str,
    session_title: &str,
    files: &mut Vec<AttachmentFile>,
    cat_sizes: &mut HashMap<AttachmentCategory, (u64, usize)>,
    total: &mut u64,
) {
    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let sz = meta.len();
        let rel = p
            .strip_prefix(dir)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/");
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| rel.clone());
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_image =
            matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg");
        let cat = if is_image {
            AttachmentCategory::Media
        } else {
            default_cat
        };

        *total = total.saturating_add(sz);
        let stat = cat_sizes.entry(cat).or_insert((0, 0));
        stat.0 = stat.0.saturating_add(sz);
        stat.1 += 1;

        files.push(AttachmentFile {
            path: p.to_string_lossy().to_string(),
            relative_path: format!("{prefix}/{rel}"),
            name,
            extension: ext,
            size: sz,
            modified_at: meta.modified().ok().map(format_system_time),
            category: cat,
            is_previewable_image: is_image,
            session_id: session_id.to_string(),
            session_title: session_title.to_string(),
        });
    }
}

fn looks_like_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    s.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn list_uuid_subdirs(dir: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    if !dir.is_dir() {
        return map;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                if looks_like_uuid(&name) {
                    map.insert(name, p);
                }
            }
        }
    }
    map
}

fn sniff_title_from_jsonl(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    for line in reader.lines().take(30).flatten() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(msg) = val.get("message") {
            if let Some(content) = msg.get("content").and_then(|v| v.as_str()) {
                let clean = content.trim();
                if !clean.is_empty() {
                    return Some(truncate_title(clean, 64));
                }
            }
        }
    }
    None
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let first = s.lines().next().unwrap_or(s).trim();
    let chars: Vec<char> = first.chars().collect();
    if chars.len() <= max_chars {
        first.to_string()
    } else {
        let mut out: String = chars[..max_chars].iter().collect();
        out.push('…');
        out
    }
}

fn decode_project_label(encoded: &str) -> String {
    let trimmed = encoded.trim_matches('-');
    let parts: Vec<&str> = trimmed.split('-').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        parts[parts.len() - 2..].join("-")
    } else {
        trimmed.to_string()
    }
}

fn timestamp_ms_or_sec_to_rfc3339(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    if ts > 10_000_000_000 {
        DateTime::<Utc>::from_timestamp_millis(ts).map(|dt| dt.to_rfc3339())
    } else {
        DateTime::<Utc>::from_timestamp(ts, 0).map(|dt| dt.to_rfc3339())
    }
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

fn format_system_time(st: SystemTime) -> String {
    let dt: DateTime<Utc> = st.into();
    dt.to_rfc3339()
}
