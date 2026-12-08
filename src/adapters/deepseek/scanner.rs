use crate::adapters::AdapterError;
use crate::models::{
    AttachmentCategory, AttachmentFile, AuditCategorySummary, CategoryBreakdown, OrphanItem,
    OrphanKind, ProcessGuardStatus, ScanReport, ScanTotals, SessionNode,
};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const MAX_LARGE_FILES: usize = 200;

#[derive(Debug, Default)]
struct WorkspaceIndex {
    archived_ids: HashSet<String>,
    pinned_ids: HashSet<String>,
    session_workspace_title: HashMap<String, String>,
    session_workspace_path: HashMap<String, String>,
}

#[derive(Debug, Default)]
struct ProjCacheMeta {
    title: Option<String>,
    first_input: Option<String>,
    input_count: i64,
    cwd: Option<String>,
    created_at_ms: Option<i64>,
    cache_path: PathBuf,
    cache_size: u64,
}

struct DiscoveredDshSession {
    id: String,
    workspace_dir_name: String,
    session_dir: PathBuf,
}

pub fn scan_deepseek(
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

    // 1. Read storages/workspace.json
    let ws_index = read_workspace_index(data_root);

    // 2. Read storages/session_projcache/sessions/*.json
    let proj_caches = read_proj_caches(data_root);

    // 3. Discover session directories under sessions/<encoded-workspace>/<session-id>/
    let sessions_root = data_root.join("sessions");
    let mut discovered: Vec<DiscoveredDshSession> = Vec::new();
    let mut known_ids: HashSet<String> = HashSet::new();

    if sessions_root.is_dir() {
        if let Ok(ws_entries) = fs::read_dir(&sessions_root) {
            for ws_entry in ws_entries.flatten() {
                let ws_path = ws_entry.path();
                if !ws_path.is_dir() {
                    continue;
                }
                let ws_name = ws_entry.file_name().to_string_lossy().to_string();
                let Ok(sess_entries) = fs::read_dir(&ws_path) else {
                    continue;
                };
                for se in sess_entries.flatten() {
                    let sp = se.path();
                    if !sp.is_dir() {
                        continue;
                    }
                    let sid = se.file_name().to_string_lossy().to_string();
                    known_ids.insert(sid.clone());
                    discovered.push(DiscoveredDshSession {
                        id: sid,
                        workspace_dir_name: ws_name.clone(),
                        session_dir: sp,
                    });
                }
            }
        }
    }

    // 4. Build SessionNodes in parallel
    let mut sessions: Vec<SessionNode> = discovered
        .par_iter()
        .map(|d| build_dsh_session_node(d, &ws_index, proj_caches.get(&d.id)))
        .collect();

    sessions.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));

    // 5. Identify orphaned projection caches (`storages/session_projcache/sessions/<id>.json` with no session dir)
    let mut orphans: Vec<OrphanItem> = Vec::new();
    for (sid, meta) in &proj_caches {
        if !known_ids.contains(sid) {
            let mtime = fs::metadata(&meta.cache_path)
                .and_then(|m| m.modified())
                .ok()
                .map(format_system_time);
            orphans.push(OrphanItem {
                id: format!("dsh-orphan-cache-{sid}"),
                path: meta.cache_path.to_string_lossy().to_string(),
                name: format!("session_projcache/{sid}.json (orphan cache)"),
                kind: OrphanKind::AnnotationFile,
                size: meta.cache_size,
                file_count: 1,
                modified_at: mtime,
            });
        }
    }

    // Also detect common cleanable temp/log dirs if present
    for (rel_dir, label) in [
        ("logs", "logs/ diagnostic logs"),
        ("tmp", "tmp/ temporary files"),
        ("cache", "cache/ temporary files"),
    ] {
        let p = data_root.join(rel_dir);
        if p.is_dir() {
            let (sz, cnt, mtime) = dir_size_and_count(&p);
            if sz > 0 || cnt > 0 {
                orphans.push(OrphanItem {
                    id: format!("dsh-cache-{rel_dir}"),
                    path: p.to_string_lossy().to_string(),
                    name: label.to_string(),
                    kind: OrphanKind::TempMediaStorage,
                    size: sz,
                    file_count: cnt,
                    modified_at: mtime,
                });
            }
        }
    }

    orphans.sort_by(|a, b| b.size.cmp(&a.size));

    // 6. Aggregate totals, categories, and large files
    let mut conversations_db_size: u64 = 0;
    let mut attachments_size: u64 = 0;
    let mut total_attachment_files: usize = 0;
    let mut category_totals: HashMap<AttachmentCategory, u64> = HashMap::new();
    let mut category_counts: HashMap<AttachmentCategory, usize> = HashMap::new();
    let mut all_files: Vec<AttachmentFile> = Vec::new();

    for s in &sessions {
        conversations_db_size = conversations_db_size.saturating_add(s.db_size);
        attachments_size = attachments_size.saturating_add(s.attachments_size);
        total_attachment_files += s.files.len();
        for cb in &s.category_breakdown {
            *category_totals.entry(cb.category).or_insert(0) += cb.size;
            *category_counts.entry(cb.category).or_insert(0) += cb.file_count;
        }
        all_files.extend(s.files.iter().cloned());
    }

    all_files.sort_by(|a, b| b.size.cmp(&a.size));
    all_files.truncate(MAX_LARGE_FILES);

    let orphans_size: u64 = orphans.iter().map(|o| o.size).sum();
    let ws_json_size = fs::metadata(data_root.join("storages").join("workspace.json"))
        .map(|m| m.len())
        .unwrap_or(0);
    let total_size = conversations_db_size
        .saturating_add(attachments_size)
        .saturating_add(orphans_size)
        .saturating_add(ws_json_size);

    warnings.push(
        "Protected DeepSeek Harness files (.credentials.yaml, .anonymous-user-id, profiles/, workspace.json) are permanently excluded from deletion."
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
            key: "sessionScratch".to_string(),
            size: *category_totals
                .get(&AttachmentCategory::SessionScratch)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::SessionScratch)
                .unwrap_or(&0),
            requires_offline: false,
        },
    ];

    Ok(ScanReport {
        harness_id: "deepseek".to_string(),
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
            summaries_db_size: ws_json_size,
            top_level_sessions: sessions.len(),
            subagent_sessions: 0,
            running_sessions: 0,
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

fn build_dsh_session_node(
    d: &DiscoveredDshSession,
    ws_index: &WorkspaceIndex,
    cache: Option<&ProjCacheMeta>,
) -> SessionNode {
    let title = cache
        .and_then(|c| c.title.clone())
        .or_else(|| cache.and_then(|c| c.first_input.clone()))
        .unwrap_or_else(|| d.id.clone());

    let preview = cache
        .and_then(|c| c.first_input.clone())
        .unwrap_or_default();

    let archived = ws_index.archived_ids.contains(&d.id);
    let pinned = ws_index.pinned_ids.contains(&d.id);

    let cwd = cache
        .and_then(|c| c.cwd.clone())
        .or_else(|| ws_index.session_workspace_path.get(&d.id).cloned())
        .unwrap_or_default();

    let project_label = ws_index
        .session_workspace_title
        .get(&d.id)
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if !cwd.is_empty() {
                cwd.trim_end_matches(['/', '\\'])
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
                    .to_string()
            } else {
                decode_dsh_workspace_label(&d.workspace_dir_name)
            }
        });

    let mut primary_transcript: Option<PathBuf> = None;
    let mut db_size: u64 = 0;
    let mut latest_mtime: Option<SystemTime> = None;
    let mut files: Vec<AttachmentFile> = Vec::new();
    let mut cat_sizes: HashMap<AttachmentCategory, (u64, usize)> = HashMap::new();
    let mut attachments_size: u64 = 0;

    for entry in WalkDir::new(&d.session_dir)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let sz = meta.len();
        if let Ok(mt) = meta.modified() {
            if latest_mtime.map(|l| mt > l).unwrap_or(true) {
                latest_mtime = Some(mt);
            }
        }

        let rel = p
            .strip_prefix(&d.session_dir)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/");
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| rel.clone());

        // Primary session transcript file (e.g. `session.v4.jsonl.zstd`)
        if !rel.contains('/') && name.starts_with("session.") && name.contains(".jsonl") {
            db_size = db_size.saturating_add(sz);
            primary_transcript = Some(p.to_path_buf());
            continue;
        }
        // Skip zero-byte session.lock from attachment clutter (cleaned on whole-session delete)
        if name == "session.lock" {
            continue;
        }

        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_image =
            matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg");
        let category = if is_image {
            AttachmentCategory::Media
        } else if rel.to_ascii_lowercase().contains("log")
            || rel.to_ascii_lowercase().contains("subagent")
            || ext == "log"
        {
            AttachmentCategory::SystemLogs
        } else if rel.to_ascii_lowercase().contains("scratch")
            || rel.to_ascii_lowercase().contains("tmp")
        {
            AttachmentCategory::SessionScratch
        } else {
            AttachmentCategory::ArtifactsAndData
        };

        attachments_size = attachments_size.saturating_add(sz);
        let stat = cat_sizes.entry(category).or_insert((0, 0));
        stat.0 = stat.0.saturating_add(sz);
        stat.1 += 1;

        files.push(AttachmentFile {
            path: p.to_string_lossy().to_string(),
            relative_path: rel,
            name,
            extension: ext,
            size: sz,
            modified_at: meta.modified().ok().map(format_system_time),
            category,
            is_previewable_image: is_image,
            session_id: d.id.clone(),
            session_title: title.clone(),
        });
    }

    // Include projection cache JSON as a slim-able cache file under SystemLogs
    if let Some(c) = cache {
        if c.cache_path.is_file() && c.cache_size > 0 {
            let sz = c.cache_size;
            attachments_size = attachments_size.saturating_add(sz);
            let stat = cat_sizes
                .entry(AttachmentCategory::SystemLogs)
                .or_insert((0, 0));
            stat.0 = stat.0.saturating_add(sz);
            stat.1 += 1;

            let name = c
                .cache_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("{}.json", d.id));
            files.push(AttachmentFile {
                path: c.cache_path.to_string_lossy().to_string(),
                relative_path: format!("projcache/{name}"),
                name,
                extension: "json".to_string(),
                size: sz,
                modified_at: fs::metadata(&c.cache_path)
                    .and_then(|m| m.modified())
                    .ok()
                    .map(format_system_time),
                category: AttachmentCategory::SystemLogs,
                is_previewable_image: false,
                session_id: d.id.clone(),
                session_title: title.clone(),
            });
        }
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

    let last_modified_at = latest_mtime
        .map(format_system_time)
        .or_else(|| {
            cache
                .and_then(|c| c.created_at_ms)
                .and_then(DateTime::<Utc>::from_timestamp_millis)
                .map(|dt| dt.to_rfc3339())
        });

    let total_size = db_size.saturating_add(attachments_size);

    SessionNode {
        id: d.id.clone(),
        parent_id: None,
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
        step_count: cache.map(|c| c.input_count).unwrap_or(0),
        last_modified_at,
        db_path: primary_transcript.map(|p| p.to_string_lossy().to_string()),
        db_size,
        db_reclaimable_estimate: 0,
        brain_path: Some(d.session_dir.to_string_lossy().to_string()),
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

fn read_workspace_index(data_root: &Path) -> WorkspaceIndex {
    let mut idx = WorkspaceIndex::default();
    let ws_path = data_root.join("storages").join("workspace.json");
    let Ok(content) = fs::read_to_string(ws_path) else {
        return idx;
    };
    let Ok(val) = serde_json::from_str::<Value>(&content) else {
        return idx;
    };

    if let Some(arr) = val
        .pointer("/global/archivedSessionIds")
        .and_then(|v| v.as_array())
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                idx.archived_ids.insert(s.to_string());
            }
        }
    }

    if let Some(arr) = val
        .pointer("/global/pinnedSessionIds")
        .and_then(|v| v.as_array())
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                idx.pinned_ids.insert(s.to_string());
            }
        }
    }

    if let Some(workspaces) = val.pointer("/tables/workspaces").and_then(|v| v.as_object()) {
        for ws in workspaces.values() {
            let ws_title = ws
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let ws_dir = ws
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(sids) = ws.get("sessionIds").and_then(|v| v.as_array()) {
                for s in sids {
                    if let Some(sid) = s.as_str() {
                        if !ws_title.is_empty() {
                            idx.session_workspace_title
                                .insert(sid.to_string(), ws_title.clone());
                        }
                        if !ws_dir.is_empty() {
                            idx.session_workspace_path
                                .insert(sid.to_string(), ws_dir.clone());
                        }
                    }
                }
            }
        }
    }

    idx
}

fn read_proj_caches(data_root: &Path) -> HashMap<String, ProjCacheMeta> {
    let mut map = HashMap::new();
    let dir = data_root
        .join("storages")
        .join("session_projcache")
        .join("sessions");
    if !dir.is_dir() {
        return map;
    }

    let Ok(entries) = fs::read_dir(&dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let sz = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let mut meta = ProjCacheMeta {
            cache_path: p.clone(),
            cache_size: sz,
            ..Default::default()
        };

        if let Ok(content) = fs::read_to_string(&p) {
            if let Ok(val) = serde_json::from_str::<Value>(&content) {
                meta.title = val
                    .pointer("/record/rows/title/val")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                meta.first_input = val
                    .pointer("/record/rows/titleInput/val/first/text")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                meta.input_count = val
                    .pointer("/record/rows/titleInput/val/count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                meta.cwd = val
                    .pointer("/record/identity/cwd")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                meta.created_at_ms = val
                    .pointer("/record/identity/createdAt")
                    .and_then(|v| v.as_i64());
            }
        }
        map.insert(stem.to_string(), meta);
    }

    map
}

fn decode_dsh_workspace_label(encoded: &str) -> String {
    let trimmed = encoded.trim_matches('-');
    let parts: Vec<&str> = trimmed.split('-').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        parts[parts.len() - 2..].join("-")
    } else {
        trimmed.to_string()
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
