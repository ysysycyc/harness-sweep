use crate::adapters::AdapterError;
use crate::models::{
    AttachmentCategory, AttachmentFile, AuditCategorySummary, CategoryBreakdown, OrphanItem,
    OrphanKind, ProcessGuardStatus, ScanReport, ScanTotals, SessionNode,
};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const MAX_LARGE_FILES: usize = 200;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionsIndexFile {
    #[serde(default)]
    entries: Vec<SessionIndexEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionIndexEntry {
    session_id: String,
    #[serde(default)]
    first_prompt: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    message_count: i64,
    #[serde(default)]
    modified: String,
    #[serde(default)]
    created: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CustomTitleFile {
    #[serde(default)]
    custom_title: String,
}

struct DiscoveredSession {
    id: String,
    project_dir_name: String,
    project_label: String,
    jsonl_path: PathBuf,
    sidecar_dir: Option<PathBuf>,
    index_entry: Option<SessionIndexEntry>,
}

pub fn scan_claude(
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

    let projects_dir = data_root.join("projects");
    let file_history_dir = data_root.join("file-history");
    let session_env_dir = data_root.join("session-env");

    // 1. Discover per-session file-history/<uuid> and session-env/<uuid>
    let file_history_map = list_uuid_subdirs(&file_history_dir);
    let session_env_map = list_uuid_subdirs(&session_env_dir);

    // 2. Discover sessions across projects/<encoded-project>/*.jsonl
    let mut discovered: Vec<DiscoveredSession> = Vec::new();
    let mut known_session_ids: HashSet<String> = HashSet::new();

    if projects_dir.is_dir() {
        if let Ok(proj_entries) = fs::read_dir(&projects_dir) {
            for proj_entry in proj_entries.flatten() {
                let proj_path = proj_entry.path();
                if !proj_path.is_dir() {
                    continue;
                }
                let proj_dir_name = proj_entry.file_name().to_string_lossy().to_string();
                let proj_label = decode_project_label(&proj_dir_name);
                let index_map = read_sessions_index(&proj_path);

                let Ok(items) = fs::read_dir(&proj_path) else {
                    continue;
                };
                for item in items.flatten() {
                    let p = item.path();
                    if !p.is_file() {
                        continue;
                    }
                    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext != "jsonl" {
                        continue;
                    }
                    let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    let sid = stem.to_string();
                    let sidecar_candidate = proj_path.join(&sid);
                    let sidecar_dir = if sidecar_candidate.is_dir() {
                        Some(sidecar_candidate)
                    } else {
                        None
                    };
                    known_session_ids.insert(sid.clone());
                    discovered.push(DiscoveredSession {
                        index_entry: index_map.get(&sid).cloned(),
                        id: sid,
                        project_dir_name: proj_dir_name.clone(),
                        project_label: proj_label.clone(),
                        jsonl_path: p,
                        sidecar_dir,
                    });
                }
            }
        }
    }

    // 3. Build SessionNodes in parallel
    let mut sessions: Vec<SessionNode> = discovered
        .par_iter()
        .map(|d| {
            build_claude_session_node(
                d,
                file_history_map.get(&d.id),
                session_env_map.get(&d.id),
            )
        })
        .collect();

    sessions.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));

    // 4. Identify shared caches & orphan leftovers
    let mut orphans: Vec<OrphanItem> = Vec::new();

    // 4a. Global cleanable cache/log directories
    for (dir_name, label, kind) in [
        ("paste-cache", "paste-cache/ (pasted images & text)", OrphanKind::TempMediaStorage),
        ("debug", "debug/ logs", OrphanKind::TempMediaStorage),
        ("shell-snapshots", "shell-snapshots/ cache", OrphanKind::TempMediaStorage),
        ("cache", "cache/ temporary files", OrphanKind::TempMediaStorage),
        ("telemetry", "telemetry/ logs", OrphanKind::TempMediaStorage),
        ("backups", "backups/ config snapshots", OrphanKind::TempMediaStorage),
    ] {
        let p = data_root.join(dir_name);
        if p.is_dir() {
            let (size, count, mtime) = dir_size_and_count(&p);
            if size > 0 || count > 0 {
                orphans.push(OrphanItem {
                    id: format!("claude-cache-{dir_name}"),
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

    // 4b. Unreferenced file-history/<uuid> and session-env/<uuid>
    for (sid, fh_path) in &file_history_map {
        if !known_session_ids.contains(sid) {
            let (size, count, mtime) = dir_size_and_count(fh_path);
            orphans.push(OrphanItem {
                id: format!("claude-orphan-fh-{sid}"),
                path: fh_path.to_string_lossy().to_string(),
                name: format!("file-history/{sid}"),
                kind: OrphanKind::BrainDirectory,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }
    for (sid, env_path) in &session_env_map {
        if !known_session_ids.contains(sid) {
            let (size, count, mtime) = dir_size_and_count(env_path);
            orphans.push(OrphanItem {
                id: format!("claude-orphan-env-{sid}"),
                path: env_path.to_string_lossy().to_string(),
                name: format!("session-env/{sid}"),
                kind: OrphanKind::BrainDirectory,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    orphans.sort_by(|a, b| b.size.cmp(&a.size));

    // 5. Aggregate totals, categories, and large files
    let mut conversations_db_size: u64 = 0;
    let mut attachments_size: u64 = 0;
    let mut total_attachment_files: usize = 0;
    let mut subagent_sessions: usize = 0;
    let mut category_totals: HashMap<AttachmentCategory, u64> = HashMap::new();
    let mut category_counts: HashMap<AttachmentCategory, usize> = HashMap::new();
    let mut all_files: Vec<AttachmentFile> = Vec::new();

    for s in &sessions {
        conversations_db_size = conversations_db_size.saturating_add(s.tree_db_size);
        attachments_size = attachments_size.saturating_add(s.tree_attachments_size);
        subagent_sessions += s.children.len();

        let mut stack = vec![s];
        while let Some(node) = stack.pop() {
            total_attachment_files += node.files.len();
            for cb in &node.category_breakdown {
                *category_totals.entry(cb.category).or_insert(0) += cb.size;
                *category_counts.entry(cb.category).or_insert(0) += cb.file_count;
            }
            all_files.extend(node.files.iter().cloned());
            for child in &node.children {
                stack.push(child);
            }
        }
    }

    all_files.sort_by(|a, b| b.size.cmp(&a.size));
    all_files.truncate(MAX_LARGE_FILES);

    let orphans_size: u64 = orphans.iter().map(|o| o.size).sum();
    let history_jsonl_size = fs::metadata(data_root.join("history.jsonl"))
        .map(|m| m.len())
        .unwrap_or(0);
    let total_size = conversations_db_size
        .saturating_add(attachments_size)
        .saturating_add(orphans_size)
        .saturating_add(history_jsonl_size);

    warnings.push(
        "Protected Claude paths (settings.json, skills/, plugins/, ssh/, projects/*/memory/) are permanently excluded."
            .to_string(),
    );

    let audit_categories = vec![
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
            size: *category_totals
                .get(&AttachmentCategory::Media)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::Media)
                .unwrap_or(&0),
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
            key: "orphans".to_string(),
            size: orphans_size,
            item_count: orphans.len(),
            requires_offline: false,
        },
    ];

    Ok(ScanReport {
        harness_id: "claude-code".to_string(),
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
            summaries_db_size: history_jsonl_size,
            top_level_sessions: sessions.len(),
            subagent_sessions,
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

fn build_claude_session_node(
    d: &DiscoveredSession,
    file_history_path: Option<&PathBuf>,
    session_env_path: Option<&PathBuf>,
) -> SessionNode {
    let custom_title = d.sidecar_dir.as_ref().and_then(|sd| {
        let p = sd.join("custom-title.json");
        let text = fs::read_to_string(p).ok()?;
        let parsed = serde_json::from_str::<CustomTitleFile>(&text).ok()?;
        let t = parsed.custom_title.trim().to_string();
        if t.is_empty() { None } else { Some(t) }
    });

    let index_summary = d
        .index_entry
        .as_ref()
        .map(|e| e.summary.trim().to_string())
        .filter(|s| !s.is_empty());
    let index_prompt = d
        .index_entry
        .as_ref()
        .map(|e| e.first_prompt.trim().to_string())
        .filter(|s| !s.is_empty());

    let title = custom_title
        .or(index_summary)
        .or(index_prompt)
        .or_else(|| sniff_title_from_jsonl(&d.jsonl_path))
        .unwrap_or_else(|| format!("Session {}", &d.id[..d.id.len().min(8)]));

    let jsonl_meta = fs::metadata(&d.jsonl_path).ok();
    let db_size = jsonl_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let jsonl_mtime = jsonl_meta
        .and_then(|m| m.modified().ok())
        .map(format_system_time);

    let last_modified_at = d
        .index_entry
        .as_ref()
        .map(|e| {
            if !e.modified.trim().is_empty() {
                e.modified.clone()
            } else {
                e.created.clone()
            }
        })
        .filter(|s| !s.is_empty())
        .or(jsonl_mtime);

    let mut files: Vec<AttachmentFile> = Vec::new();
    let mut cat_sizes: HashMap<AttachmentCategory, (u64, usize)> = HashMap::new();
    let mut attachments_size: u64 = 0;
    let mut children: Vec<SessionNode> = Vec::new();

    // 1. Scan sidecar directory `projects/<proj>/<session-id>/` (subagents -> children, other files -> attachments)
    if let Some(ref sd) = d.sidecar_dir {
        let subagents_dir = sd.join("subagents");
        if subagents_dir.is_dir() {
            children = scan_subagents(&subagents_dir, &d.id, &d.project_label);
        }

        for entry in WalkDir::new(sd).follow_links(false).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            // Skip subagents directory since those are modeled as child sessions
            if p.starts_with(&subagents_dir) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let rel_inner = p
                .strip_prefix(sd)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| rel_inner.clone());
            // Keep tiny custom-title.json out of casual attachment clutter unless user deletes whole session
            if name == "custom-title.json" {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg");
            let category = if rel_inner.starts_with("tool-results/") || ext == "txt" || ext == "log" {
                AttachmentCategory::SystemLogs
            } else if is_image {
                AttachmentCategory::Media
            } else {
                AttachmentCategory::ArtifactsAndData
            };
            let sz = meta.len();
            attachments_size = attachments_size.saturating_add(sz);
            let stat = cat_sizes.entry(category).or_insert((0, 0));
            stat.0 = stat.0.saturating_add(sz);
            stat.1 += 1;

            files.push(AttachmentFile {
                path: p.to_string_lossy().to_string(),
                relative_path: format!("sidecar/{rel_inner}"),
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
    }

    // 2. Scan `file-history/<session-id>/` (file edit snapshots -> SessionScratch)
    if let Some(fh) = file_history_path {
        collect_dir_as_attachments(
            fh,
            "file-history",
            AttachmentCategory::SessionScratch,
            &d.id,
            &title,
            &mut files,
            &mut cat_sizes,
            &mut attachments_size,
        );
    }

    // 3. Scan `session-env/<session-id>/` (-> SystemLogs)
    if let Some(se) = session_env_path {
        collect_dir_as_attachments(
            se,
            "session-env",
            AttachmentCategory::SystemLogs,
            &d.id,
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
    let mut tree_db = db_size;
    let mut tree_att = attachments_size;
    let mut tree_total = total_size;
    for c in &children {
        tree_db = tree_db.saturating_add(c.tree_db_size);
        tree_att = tree_att.saturating_add(c.tree_attachments_size);
        tree_total = tree_total.saturating_add(c.tree_total_size);
    }

    SessionNode {
        id: d.id.clone(),
        parent_id: None,
        title,
        preview: d
            .index_entry
            .as_ref()
            .map(|e| e.first_prompt.clone())
            .unwrap_or_default(),
        workspace_uris: vec![d.project_dir_name.clone()],
        project_label: d.project_label.clone(),
        status: "IDLE".to_string(),
        is_running: false,
        archived: false,
        pinned: false,
        starred: false,
        step_count: d.index_entry.as_ref().map(|e| e.message_count).unwrap_or(0),
        last_modified_at,
        db_path: Some(d.jsonl_path.to_string_lossy().to_string()),
        db_size,
        db_reclaimable_estimate: 0,
        brain_path: d
            .sidecar_dir
            .as_ref()
            .or(file_history_path)
            .map(|p| p.to_string_lossy().to_string()),
        attachments_size,
        total_size,
        tree_total_size: tree_total,
        tree_attachments_size: tree_att,
        tree_db_size: tree_db,
        tree_db_reclaimable_estimate: 0,
        category_breakdown: breakdown,
        files,
        children,
    }
}

fn scan_subagents(subagents_dir: &Path, parent_id: &str, project_label: &str) -> Vec<SessionNode> {
    let mut kids = Vec::new();
    let Ok(entries) = fs::read_dir(subagents_dir) else {
        return kids;
    };

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let meta = fs::metadata(&p).ok();
        let sz = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta.and_then(|m| m.modified().ok()).map(format_system_time);
        let child_id = format!("{parent_id}::subagent::{stem}");

        kids.push(SessionNode {
            id: child_id,
            parent_id: Some(parent_id.to_string()),
            title: format!("Subagent {stem}"),
            preview: String::new(),
            workspace_uris: vec![],
            project_label: project_label.to_string(),
            status: "IDLE".to_string(),
            is_running: false,
            archived: false,
            pinned: false,
            starred: false,
            step_count: 0,
            last_modified_at: mtime,
            db_path: Some(p.to_string_lossy().to_string()),
            db_size: sz,
            db_reclaimable_estimate: 0,
            brain_path: None,
            attachments_size: 0,
            total_size: sz,
            tree_total_size: sz,
            tree_attachments_size: 0,
            tree_db_size: sz,
            tree_db_reclaimable_estimate: 0,
            category_breakdown: vec![],
            files: vec![],
            children: vec![],
        });
    }

    kids.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));
    kids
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
        let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg");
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

fn read_sessions_index(project_dir: &Path) -> HashMap<String, SessionIndexEntry> {
    let mut map = HashMap::new();
    let idx_path = project_dir.join("sessions-index.json");
    let Ok(content) = fs::read_to_string(idx_path) else {
        return map;
    };
    if let Ok(parsed) = serde_json::from_str::<SessionsIndexFile>(&content) {
        for e in parsed.entries {
            if !e.session_id.is_empty() {
                map.insert(e.session_id.clone(), e);
            }
        }
    }
    map
}

/// Sniffs a concise human-readable title from the first ~40 lines of a Claude JSONL transcript.
fn sniff_title_from_jsonl(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    for line in reader.lines().take(40).flatten() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(summary) = val.get("summary").and_then(|v| v.as_str()) {
            let s = summary.trim();
            if !s.is_empty() {
                return Some(truncate_title(s, 72));
            }
        }
        if val.get("type").and_then(|v| v.as_str()) == Some("user") {
            if let Some(msg) = val.get("message") {
                if let Some(content) = msg.get("content").and_then(|v| v.as_str()) {
                    let clean = content.trim();
                    if !clean.is_empty() && !clean.starts_with("<command-") {
                        return Some(truncate_title(clean, 72));
                    }
                }
                if let Some(arr) = msg.get("content").and_then(|v| v.as_array()) {
                    for part in arr {
                        if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                            let clean = text.trim();
                            if !clean.is_empty() && !clean.starts_with("<command-") {
                                return Some(truncate_title(clean, 72));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let first_line = s.lines().next().unwrap_or(s).trim();
    let chars: Vec<char> = first_line.chars().collect();
    if chars.len() <= max_chars {
        first_line.to_string()
    } else {
        let mut out: String = chars[..max_chars].iter().collect();
        out.push('…');
        out
    }
}

fn decode_project_label(encoded: &str) -> String {
    let trimmed = encoded.trim_matches('-');
    if trimmed.is_empty() {
        return encoded.to_string();
    }
    let parts: Vec<&str> = trimmed.split('-').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        // Return last 2 meaningful segments so names like `manage-aivideo` stay clear
        parts[parts.len() - 2..].join("-")
    } else {
        trimmed.to_string()
    }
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
                map.insert(name, p);
            }
        }
    }
    map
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
