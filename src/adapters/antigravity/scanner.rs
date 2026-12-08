use crate::adapters::antigravity::pbtxt::{parse_annotation_file, AnnotationMeta};
use crate::adapters::antigravity::sqlite::{
    estimate_db_reclaimable_bytes, read_conversation_summaries, sqlite_bundle_size, SummaryRow,
};
use crate::adapters::AdapterError;
use crate::models::{
    AttachmentCategory, AttachmentFile, AuditCategorySummary, CategoryBreakdown, OrphanItem,
    OrphanKind, ProcessGuardStatus, ScanReport, ScanTotals, SessionNode,
};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

const MAX_LARGE_FILES: usize = 200;

pub fn scan_antigravity(
    data_root: &Path,
    process_guard: ProcessGuardStatus,
) -> Result<ScanReport, AdapterError> {
    if !data_root.is_dir() {
        return Err(AdapterError::InvalidDataRoot(
            data_root.to_string_lossy().to_string(),
        ));
    }

    let started = Instant::now();
    let (summaries, mut warnings) = read_conversation_summaries(data_root)?;

    let conversations_dir = data_root.join("conversations");
    let brain_dir = data_root.join("brain");
    let annotations_dir = data_root.join("annotations");
    let presence_dir = data_root.join("presence");

    // 1. Discover conversation files (.db or legacy .pb)
    let mut conv_files: HashMap<String, PathBuf> = HashMap::new();
    if conversations_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&conversations_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "db" || ext == "pb" {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        // Prefer .db over .pb if both somehow exist
                        if ext == "db" || !conv_files.contains_key(stem) {
                            conv_files.insert(stem.to_string(), path);
                        }
                    }
                }
            }
        }
    }

    // 2. Discover annotations/*.pbtxt
    let mut annotation_files: HashMap<String, PathBuf> = HashMap::new();
    if annotations_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&annotations_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path.extension().and_then(|e| e.to_str()) == Some("pbtxt")
                {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        annotation_files.insert(stem.to_string(), path);
                    }
                }
            }
        }
    }

    // 3. Discover presence/*.lock
    let mut presence_files: HashMap<String, PathBuf> = HashMap::new();
    if presence_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&presence_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path.extension().and_then(|e| e.to_str()) == Some("lock")
                {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        presence_files.insert(stem.to_string(), path);
                    }
                }
            }
        }
    }

    // 4. Discover brain/<uuid> directories and non-UUID tempmediaStorage
    let mut brain_dirs: HashMap<String, PathBuf> = HashMap::new();
    let mut temp_media_path: Option<PathBuf> = None;
    if brain_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&brain_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name == "tempmediaStorage" {
                    temp_media_path = Some(path);
                } else {
                    brain_dirs.insert(name, path);
                }
            }
        }
    }

    // Active session IDs = union of conversations files and summary rows
    let mut known_session_ids: HashSet<String> = HashSet::new();
    for id in conv_files.keys() {
        known_session_ids.insert(id.clone());
    }
    for id in summaries.keys() {
        known_session_ids.insert(id.clone());
    }

    // 5. Identify orphan items (directories/files whose session no longer exists)
    let mut orphans: Vec<OrphanItem> = Vec::new();
    for (id, bpath) in &brain_dirs {
        if !known_session_ids.contains(id) {
            let (size, count, mtime) = dir_size_and_count(bpath);
            orphans.push(OrphanItem {
                id: format!("orphan-brain-{id}"),
                path: bpath.to_string_lossy().to_string(),
                name: format!("brain/{id}"),
                kind: OrphanKind::BrainDirectory,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    if let Some(ref tm_path) = temp_media_path {
        let (size, count, mtime) = dir_size_and_count(tm_path);
        if size > 0 || count > 0 {
            orphans.push(OrphanItem {
                id: "orphan-tempmedia".to_string(),
                path: tm_path.to_string_lossy().to_string(),
                name: "brain/tempmediaStorage".to_string(),
                kind: OrphanKind::TempMediaStorage,
                size,
                file_count: count,
                modified_at: mtime,
            });
        }
    }

    for (id, apath) in &annotation_files {
        if !known_session_ids.contains(id) {
            let meta = fs::metadata(apath).ok();
            orphans.push(OrphanItem {
                id: format!("orphan-annot-{id}"),
                path: apath.to_string_lossy().to_string(),
                name: format!("annotations/{id}.pbtxt"),
                kind: OrphanKind::AnnotationFile,
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                file_count: 1,
                modified_at: meta.and_then(|m| m.modified().ok()).map(format_system_time),
            });
        }
    }

    for (id, ppath) in &presence_files {
        if !known_session_ids.contains(id) {
            let meta = fs::metadata(ppath).ok();
            orphans.push(OrphanItem {
                id: format!("orphan-presence-{id}"),
                path: ppath.to_string_lossy().to_string(),
                name: format!("presence/{id}.lock"),
                kind: OrphanKind::PresenceLock,
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                file_count: 1,
                modified_at: meta.and_then(|m| m.modified().ok()).map(format_system_time),
            });
        }
    }

    orphans.sort_by(|a, b| b.size.cmp(&a.size));

    // 6. Scan each session in parallel with rayon
    let session_id_list: Vec<String> = known_session_ids.into_iter().collect();
    let flat_nodes: Vec<SessionNode> = session_id_list
        .par_iter()
        .map(|id| {
            build_flat_session_node(
                id,
                summaries.get(id),
                conv_files.get(id),
                brain_dirs.get(id),
                annotation_files.get(id),
            )
        })
        .collect();

    // 7. Compute global totals, category totals, and large files before building hierarchy
    let mut conversations_db_size: u64 = 0;
    let mut db_reclaimable_estimate: u64 = 0;
    let mut brain_attachments_size: u64 = 0;
    let mut running_sessions: usize = 0;
    let mut total_attachment_files: usize = 0;
    let mut category_totals: HashMap<AttachmentCategory, u64> = HashMap::new();
    let mut category_counts: HashMap<AttachmentCategory, usize> = HashMap::new();
    let mut all_files: Vec<AttachmentFile> = Vec::new();
    let mut vacuum_candidate_count: usize = 0;

    for node in &flat_nodes {
        conversations_db_size = conversations_db_size.saturating_add(node.db_size);
        db_reclaimable_estimate =
            db_reclaimable_estimate.saturating_add(node.db_reclaimable_estimate);
        if node.db_reclaimable_estimate > 0 {
            vacuum_candidate_count += 1;
        }
        brain_attachments_size = brain_attachments_size.saturating_add(node.attachments_size);
        if node.is_running {
            running_sessions += 1;
        }
        total_attachment_files += node.files.len();

        for cb in &node.category_breakdown {
            *category_totals.entry(cb.category).or_insert(0) += cb.size;
            *category_counts.entry(cb.category).or_insert(0) += cb.file_count;
        }
        all_files.extend(node.files.iter().cloned());
    }

    all_files.sort_by(|a, b| b.size.cmp(&a.size));
    all_files.truncate(MAX_LARGE_FILES);

    // 8. Build parent-child session tree (attach subagent sessions under parent sessions)
    let (tree_sessions, subagent_count) = build_session_tree(flat_nodes);
    let top_level_count = tree_sessions.len();

    let orphans_size: u64 = orphans.iter().map(|o| o.size).sum();
    let summaries_db_size = sqlite_bundle_size(&data_root.join("conversation_summaries.db"));
    let total_size = conversations_db_size
        .saturating_add(brain_attachments_size)
        .saturating_add(orphans_size)
        .saturating_add(summaries_db_size);

    // Explicitly note that top-level `data_root/scratch/` is NEVER touched or recursively scanned
    let project_scratch_dir = data_root.join("scratch");
    if project_scratch_dir.is_dir() {
        warnings.push(
            "Top-level scratch/ project directory is permanently excluded from scanning and cleanup."
                .to_string(),
        );
    }

    let audit_categories = vec![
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
            key: "browserSandbox".to_string(),
            size: *category_totals
                .get(&AttachmentCategory::BrowserSandbox)
                .unwrap_or(&0),
            item_count: *category_counts
                .get(&AttachmentCategory::BrowserSandbox)
                .unwrap_or(&0),
            requires_offline: false,
        },
        AuditCategorySummary {
            key: "orphans".to_string(),
            size: orphans_size,
            item_count: orphans.len(),
            requires_offline: false,
        },
        AuditCategorySummary {
            key: "dbFragmentation".to_string(),
            size: db_reclaimable_estimate,
            item_count: vacuum_candidate_count,
            requires_offline: true,
        },
    ];

    Ok(ScanReport {
        harness_id: "antigravity".to_string(),
        data_root: data_root.to_string_lossy().to_string(),
        scanned_at: Utc::now().to_rfc3339(),
        scan_duration_ms: started.elapsed().as_millis() as u64,
        process_guard,
        totals: ScanTotals {
            total_size,
            conversations_db_size,
            db_reclaimable_estimate,
            brain_attachments_size,
            orphans_size,
            summaries_db_size,
            top_level_sessions: top_level_count,
            subagent_sessions: subagent_count,
            running_sessions,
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

fn build_flat_session_node(
    id: &str,
    summary: Option<&SummaryRow>,
    conv_path: Option<&PathBuf>,
    brain_path: Option<&PathBuf>,
    annot_path: Option<&PathBuf>,
) -> SessionNode {
    let annot: AnnotationMeta = annot_path
        .map(|p| parse_annotation_file(p))
        .unwrap_or_default();

    let summary_title = summary
        .map(|s| s.title.trim().to_string())
        .filter(|s| !s.is_empty());
    let title = annot
        .title
        .clone()
        .or(summary_title)
        .unwrap_or_else(|| format!("Session {}", &id[..id.len().min(8)]));

    let preview = summary.map(|s| s.preview.clone()).unwrap_or_default();
    let status = summary
        .map(|s| s.status.clone())
        .unwrap_or_else(|| "UNKNOWN".to_string());

    let is_running = summary
        .map(|s| {
            let st = s.status.to_ascii_uppercase();
            st.contains("RUNNING") || st.contains("ACTIVE") || s.not_fully_idle
        })
        .unwrap_or(false);

    let parent_id = summary
        .map(|s| s.parent_conversation_id.trim().to_string())
        .filter(|p| !p.is_empty() && p != id);

    let workspace_uris = parse_workspace_uris(
        summary
            .map(|s| s.workspace_uris.as_str())
            .unwrap_or(""),
    );
    let project_label = derive_project_label(
        &workspace_uris,
        summary.map(|s| s.project_id.as_str()).unwrap_or(""),
    );

    let (db_size, db_reclaimable_estimate, db_mtime) = if let Some(cp) = conv_path {
        let size = sqlite_bundle_size(cp);
        let is_sqlite = cp
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("db"))
            .unwrap_or(false);
        let reclaimable = if is_sqlite {
            estimate_db_reclaimable_bytes(cp, size)
        } else {
            0
        };
        let mtime = fs::metadata(cp)
            .and_then(|m| m.modified())
            .ok()
            .map(format_system_time);
        (size, reclaimable, mtime)
    } else {
        (0, 0, None)
    };

    let (files, category_breakdown, attachments_size) = if let Some(bp) = brain_path {
        scan_brain_files(bp, id, &title)
    } else {
        (Vec::new(), Vec::new(), 0)
    };

    let last_modified_at = summary
        .map(|s| s.last_modified_time.trim().to_string())
        .filter(|s| !s.is_empty())
        .or(db_mtime);

    let total_size = db_size.saturating_add(attachments_size);

    SessionNode {
        id: id.to_string(),
        parent_id,
        title,
        preview,
        workspace_uris,
        project_label,
        status,
        is_running,
        archived: annot.archived,
        pinned: annot.pinned,
        starred: annot.starred,
        step_count: summary.map(|s| s.step_count).unwrap_or(0),
        last_modified_at,
        db_path: conv_path.map(|p| p.to_string_lossy().to_string()),
        db_size,
        db_reclaimable_estimate,
        brain_path: brain_path.map(|p| p.to_string_lossy().to_string()),
        attachments_size,
        total_size,
        tree_total_size: total_size,
        tree_attachments_size: attachments_size,
        tree_db_size: db_size,
        tree_db_reclaimable_estimate: db_reclaimable_estimate,
        category_breakdown,
        files,
        children: Vec::new(),
    }
}

fn scan_brain_files(
    brain_path: &Path,
    session_id: &str,
    session_title: &str,
) -> (Vec<AttachmentFile>, Vec<CategoryBreakdown>, u64) {
    let mut files = Vec::new();
    let mut cat_sizes: HashMap<AttachmentCategory, (u64, usize)> = HashMap::new();
    let mut total = 0u64;

    for entry in WalkDir::new(brain_path).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let size = meta.len();
        let rel = path
            .strip_prefix(brain_path)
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

        let (category, is_previewable_image) = classify_attachment(&rel, &ext);
        total = total.saturating_add(size);

        let entry_stat = cat_sizes.entry(category).or_insert((0, 0));
        entry_stat.0 = entry_stat.0.saturating_add(size);
        entry_stat.1 += 1;

        files.push(AttachmentFile {
            path: path.to_string_lossy().to_string(),
            relative_path: rel,
            name,
            extension: ext,
            size,
            modified_at: meta.modified().ok().map(format_system_time),
            category,
            is_previewable_image,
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

pub fn classify_attachment(relative_path: &str, ext: &str) -> (AttachmentCategory, bool) {
    let lower = relative_path.to_ascii_lowercase();
    let is_image = matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg");
    let is_media = is_image || matches!(ext, "mp4" | "mov" | "webm" | "avi" | "mkv" | "mp3" | "wav");

    if lower.starts_with(".system_generated/") {
        (AttachmentCategory::SystemLogs, false)
    } else if lower.starts_with("scratch/") {
        (AttachmentCategory::SessionScratch, is_image)
    } else if lower.starts_with("browser_sandbox/") {
        (AttachmentCategory::BrowserSandbox, is_image)
    } else if is_media {
        (AttachmentCategory::Media, is_image)
    } else {
        (AttachmentCategory::ArtifactsAndData, false)
    }
}

fn build_session_tree(flat_nodes: Vec<SessionNode>) -> (Vec<SessionNode>, usize) {
    let mut by_id: HashMap<String, SessionNode> = flat_nodes
        .into_iter()
        .map(|n| (n.id.clone(), n))
        .collect();

    let all_ids: HashSet<String> = by_id.keys().cloned().collect();

    // Map parent_id -> child_ids (only when parent actually exists to avoid dropping orphans)
    let mut children_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut attached_children: HashSet<String> = HashSet::new();

    for (id, node) in &by_id {
        if let Some(ref pid) = node.parent_id {
            if all_ids.contains(pid) && !would_create_cycle(id, pid, &by_id) {
                children_map
                    .entry(pid.clone())
                    .or_default()
                    .push(id.clone());
                attached_children.insert(id.clone());
            }
        }
    }

    let root_ids: Vec<String> = by_id
        .keys()
        .filter(|id| !attached_children.contains(*id))
        .cloned()
        .collect();

    let subagent_count = attached_children.len();

    fn assemble(
        id: &str,
        by_id: &mut HashMap<String, SessionNode>,
        children_map: &HashMap<String, Vec<String>>,
    ) -> Option<SessionNode> {
        let mut node = by_id.remove(id)?;
        let mut child_nodes = Vec::new();
        if let Some(cids) = children_map.get(id) {
            for cid in cids {
                if let Some(child) = assemble(cid, by_id, children_map) {
                    child_nodes.push(child);
                }
            }
        }
        child_nodes.sort_by(|a, b| b.tree_total_size.cmp(&a.tree_total_size));

        let mut tree_total = node.total_size;
        let mut tree_att = node.attachments_size;
        let mut tree_db = node.db_size;
        let mut tree_reclaim = node.db_reclaimable_estimate;
        for c in &child_nodes {
            tree_total = tree_total.saturating_add(c.tree_total_size);
            tree_att = tree_att.saturating_add(c.tree_attachments_size);
            tree_db = tree_db.saturating_add(c.tree_db_size);
            tree_reclaim = tree_reclaim.saturating_add(c.tree_db_reclaimable_estimate);
        }

        node.tree_total_size = tree_total;
        node.tree_attachments_size = tree_att;
        node.tree_db_size = tree_db;
        node.tree_db_reclaimable_estimate = tree_reclaim;
        node.children = child_nodes;
        Some(node)
    }

    let mut roots = Vec::new();
    for rid in root_ids {
        if let Some(root) = assemble(&rid, &mut by_id, &children_map) {
            roots.push(root);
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
        if id == child_id {
            return true;
        }
        depth += 1;
        if depth > 32 {
            return true;
        }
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

fn parse_workspace_uris(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(vec) = serde_json::from_str::<Vec<String>>(trimmed) {
        return vec;
    }
    trimmed
        .split([',', '\n'])
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn derive_project_label(uris: &[String], project_id: &str) -> String {
    if let Some(first) = uris.first() {
        let cleaned = first.trim_end_matches('/');
        if let Some(last) = cleaned.rsplit(['/', '\\']).next() {
            if !last.is_empty() {
                return last.to_string();
            }
        }
    }
    if !project_id.trim().is_empty() {
        return project_id.to_string();
    }
    String::new()
}

fn format_system_time(st: SystemTime) -> String {
    let dt: DateTime<Utc> = st.into();
    dt.to_rfc3339()
}
