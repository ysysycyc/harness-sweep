use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessDescriptor {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_path: Option<String>,
    pub detected: bool,
    pub implemented: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cmdline_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessGuardStatus {
    pub is_running: bool,
    pub blocking_processes: Vec<ProcessInfo>,
    pub can_delete_sessions: bool,
    pub can_vacuum_db: bool,
    pub can_clean_inactive_attachments: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttachmentCategory {
    SystemLogs,
    SessionScratch,
    Media,
    ArtifactsAndData,
    BrowserSandbox,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentFile {
    pub path: String,
    pub relative_path: String,
    pub name: String,
    pub extension: String,
    pub size: u64,
    pub modified_at: Option<String>,
    pub category: AttachmentCategory,
    pub is_previewable_image: bool,
    pub session_id: String,
    pub session_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryBreakdown {
    pub category: AttachmentCategory,
    pub size: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNode {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub preview: String,
    pub workspace_uris: Vec<String>,
    pub project_label: String,
    pub status: String,
    pub is_running: bool,
    pub archived: bool,
    pub pinned: bool,
    pub starred: bool,
    pub step_count: i64,
    pub last_modified_at: Option<String>,
    pub db_path: Option<String>,
    pub db_size: u64,
    pub db_reclaimable_estimate: u64,
    pub brain_path: Option<String>,
    pub attachments_size: u64,
    pub total_size: u64,
    /// Aggregated size including all descendant subagent sessions
    pub tree_total_size: u64,
    pub tree_attachments_size: u64,
    pub tree_db_size: u64,
    pub tree_db_reclaimable_estimate: u64,
    pub category_breakdown: Vec<CategoryBreakdown>,
    pub files: Vec<AttachmentFile>,
    pub children: Vec<SessionNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OrphanKind {
    BrainDirectory,
    TempMediaStorage,
    AnnotationFile,
    PresenceLock,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub kind: OrphanKind,
    pub size: u64,
    pub file_count: usize,
    pub modified_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditCategorySummary {
    pub key: String,
    pub size: u64,
    pub item_count: usize,
    pub requires_offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanTotals {
    pub total_size: u64,
    pub conversations_db_size: u64,
    pub db_reclaimable_estimate: u64,
    pub brain_attachments_size: u64,
    pub orphans_size: u64,
    pub summaries_db_size: u64,
    pub top_level_sessions: usize,
    pub subagent_sessions: usize,
    pub running_sessions: usize,
    pub total_attachment_files: usize,
    pub excluded_project_scratch_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub harness_id: String,
    pub data_root: String,
    pub scanned_at: String,
    pub scan_duration_ms: u64,
    pub process_guard: ProcessGuardStatus,
    pub totals: ScanTotals,
    pub sessions: Vec<SessionNode>,
    pub orphans: Vec<OrphanItem>,
    pub large_files: Vec<AttachmentFile>,
    pub category_totals: HashMap<AttachmentCategory, u64>,
    pub audit_categories: Vec<AuditCategorySummary>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CleanupMode {
    /// Keep conversation history; remove selected attachments, orphans, and optionally VACUUM DBs
    SlimKeepSession,
    /// Permanently remove entire sessions (cascading subagents) + selected orphans/files
    DeleteEntireSession,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupRequest {
    pub harness_id: String,
    pub data_root: String,
    pub mode: CleanupMode,
    /// Top-level or child session IDs selected for full deletion (used in DeleteEntireSession mode)
    pub session_ids_to_delete: Vec<String>,
    /// Specific attachment file paths to delete permanently (used in SlimKeepSession or mixed selection)
    pub attachment_paths: Vec<String>,
    /// Orphan file/directory paths to delete permanently
    pub orphan_paths: Vec<String>,
    /// Session IDs whose conversation .db should be VACUUMed (offline only)
    pub session_ids_to_vacuum: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupActionEntry {
    pub target: String,
    pub action: String,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSkippedEntry {
    pub target: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResult {
    pub mode: CleanupMode,
    pub freed_bytes: u64,
    pub deleted_sessions: usize,
    pub deleted_files: usize,
    pub deleted_orphans: usize,
    pub vacuumed_dbs: usize,
    pub succeeded: Vec<CleanupActionEntry>,
    pub skipped: Vec<CleanupSkippedEntry>,
    pub errors: Vec<String>,
}
