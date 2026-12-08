use crate::adapters::AdapterError;
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[derive(Debug, Clone)]
pub struct SummaryRow {
    pub conversation_id: String,
    pub title: String,
    pub preview: String,
    pub step_count: i64,
    pub last_modified_time: String,
    pub workspace_uris: String,
    pub status: String,
    pub project_id: String,
    pub parent_conversation_id: String,
    pub nesting_depth: i64,
    pub not_fully_idle: bool,
    pub last_user_input_time: String,
}

/// Safely reads `conversation_summaries.db` without interfering with live WAL locks
/// by copying the DB (+ optional -wal/-shm) into an isolated temp directory first.
pub fn read_conversation_summaries(
    data_root: &Path,
) -> Result<(HashMap<String, SummaryRow>, Vec<String>), AdapterError> {
    let db_path = data_root.join("conversation_summaries.db");
    let mut warnings = Vec::new();
    if !db_path.exists() {
        return Ok((HashMap::new(), warnings));
    }

    let tmp_dir = TempDir::new()?;
    let tmp_db = tmp_dir.path().join("conversation_summaries.db");

    let open_path = match copy_sqlite_with_sidecars(&db_path, &tmp_db) {
        Ok(()) => tmp_db,
        Err(err) => {
            warnings.push(format!(
                "Snapshot copy of conversation_summaries.db failed ({err}); falling back to direct read-only open."
            ));
            db_path
        }
    };

    let conn = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| AdapterError::Database(format!("Failed to open conversation_summaries.db: {e}")))?;

    let mut map = HashMap::new();

    // Check table existence defensively across AGY versions
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='conversation_summaries')",
            [],
            |row| row.get(0),
        )
        .unwrap_or(false);

    if !has_table {
        return Ok((map, warnings));
    }

    let sql = "
        SELECT
            conversation_id,
            coalesce(title, ''),
            coalesce(preview, ''),
            coalesce(step_count, 0),
            coalesce(CAST(last_modified_time AS TEXT), ''),
            coalesce(workspace_uris, ''),
            coalesce(status, ''),
            coalesce(project_id, ''),
            coalesce(parent_conversation_id, ''),
            coalesce(nesting_depth, 0),
            coalesce(not_fully_idle, 0),
            coalesce(CAST(last_user_input_time AS TEXT), '')
        FROM conversation_summaries
    ";

    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!(
                "conversation_summaries schema mismatch ({e}); proceeding with filesystem-only metadata."
            ));
            return Ok((map, warnings));
        }
    };

    let rows = stmt
        .query_map([], |row| {
            let not_idle_int: i64 = row.get(10).unwrap_or(0);
            Ok(SummaryRow {
                conversation_id: row.get(0)?,
                title: row.get(1)?,
                preview: row.get(2)?,
                step_count: row.get(3)?,
                last_modified_time: row.get(4)?,
                workspace_uris: row.get(5)?,
                status: row.get(6)?,
                project_id: row.get(7)?,
                parent_conversation_id: row.get(8)?,
                nesting_depth: row.get(9)?,
                not_fully_idle: not_idle_int != 0,
                last_user_input_time: row.get(11)?,
            })
        })
        .map_err(|e| AdapterError::Database(e.to_string()))?;

    for row in rows.flatten() {
        map.insert(row.conversation_id.clone(), row);
    }

    // Also pull parent mappings from conversation_parents if populated
    let has_parents_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='conversation_parents')",
            [],
            |row| row.get(0),
        )
        .unwrap_or(false);

    if has_parents_table {
        if let Ok(mut pstmt) =
            conn.prepare("SELECT conversation_id, parent_id FROM conversation_parents")
        {
            if let Ok(prows) = pstmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (cid, pid) in prows.flatten() {
                    if let Some(entry) = map.get_mut(&cid) {
                        if entry.parent_conversation_id.is_empty() && !pid.is_empty() {
                            entry.parent_conversation_id = pid;
                        }
                    }
                }
            }
        }
    }

    Ok((map, warnings))
}

/// Estimates bytes reclaimable by running SQLite `VACUUM` on a conversation `.db`.
/// Antigravity uses 32KB pages which often suffer heavy internal B-tree fragmentation
/// even when `freelist_count == 0`, so we combine freelist + payload density estimation.
pub fn estimate_db_reclaimable_bytes(db_path: &Path, file_size: u64) -> u64 {
    // Skip tiny databases (< 1 MiB) to keep scanning super fast
    const MIN_ESTIMATE_BYTES: u64 = 1024 * 1024;
    if file_size < MIN_ESTIMATE_BYTES {
        return 0;
    }

    let Ok(conn) = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return 0;
    };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(120));

    let page_size: u64 = conn
        .query_row("PRAGMA page_size;", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as u64;
    let freelist_count: u64 = conn
        .query_row("PRAGMA freelist_count;", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as u64;
    let freelist_bytes = page_size.saturating_mul(freelist_count);

    // Sum real blob payloads across known Antigravity trajectory tables
    let mut payload_total: u64 = 0;
    let queries = [
        "SELECT coalesce(sum(coalesce(length(metadata),0)+coalesce(length(error_details),0)+coalesce(length(permissions),0)+coalesce(length(task_details),0)+coalesce(length(render_info),0)+coalesce(length(step_payload),0)), 0) FROM steps",
        "SELECT coalesce(sum(coalesce(length(data),0)), 0) FROM gen_metadata",
        "SELECT coalesce(sum(coalesce(length(data),0)), 0) FROM executor_metadata",
        "SELECT coalesce(sum(coalesce(length(data),0)), 0) FROM parent_references",
        "SELECT coalesce(sum(coalesce(length(data),0)), 0) FROM trajectory_metadata_blob",
        "SELECT coalesce(sum(coalesce(length(data),0)), 0) FROM battle_mode_infos",
    ];

    let mut matched_any = false;
    for q in queries {
        if let Ok(val) = conn.query_row(q, [], |r| r.get::<_, i64>(0)) {
            matched_any = true;
            payload_total = payload_total.saturating_add(val.max(0) as u64);
        }
    }

    if !matched_any {
        return freelist_bytes;
    }

    // Compact SQLite file is roughly payload * 1.08 + 256 KiB baseline overhead
    let estimated_compact = ((payload_total as f64) * 1.08) as u64 + 262_144;
    let fragmentation_reclaim = file_size.saturating_sub(estimated_compact);

    let best = freelist_bytes.max(fragmentation_reclaim);
    // Only report meaningful reclaim (>= 512 KiB)
    if best >= 512 * 1024 {
        best
    } else {
        0
    }
}

/// Removes deleted session rows from `conversation_summaries.db` atomically (offline only).
pub fn delete_summaries_entries(
    data_root: &Path,
    session_ids: &HashSet<String>,
) -> Result<usize, AdapterError> {
    if session_ids.is_empty() {
        return Ok(0);
    }

    let db_path = data_root.join("conversation_summaries.db");
    if !db_path.exists() {
        return Ok(0);
    }

    let mut conn = Connection::open(&db_path)
        .map_err(|e| AdapterError::Database(format!("Cannot open conversation_summaries.db for write: {e}")))?;
    conn.busy_timeout(std::time::Duration::from_secs(3))
        .map_err(|e| AdapterError::Database(e.to_string()))?;

    let has_summaries = table_exists(&conn, "conversation_summaries");
    let has_fts = table_exists(&conn, "conversations_fts");
    let has_parents = table_exists(&conn, "conversation_parents");

    let tx = conn
        .transaction()
        .map_err(|e| AdapterError::Database(format!("Failed to start transaction: {e}")))?;

    let mut removed_rows = 0usize;
    for id in session_ids {
        if has_summaries {
            let n = tx
                .execute(
                    "DELETE FROM conversation_summaries WHERE conversation_id = ?1",
                    [id],
                )
                .map_err(|e| AdapterError::Database(e.to_string()))?;
            removed_rows += n;
        }
        if has_fts {
            let _ = tx.execute(
                "DELETE FROM conversations_fts WHERE conversation_id = ?1",
                [id],
            );
        }
        if has_parents {
            let _ = tx.execute(
                "DELETE FROM conversation_parents WHERE conversation_id = ?1 OR parent_id = ?1",
                [id],
            );
        }
    }

    tx.commit()
        .map_err(|e| AdapterError::Database(format!("Failed to commit summary deletion: {e}")))?;

    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok(removed_rows)
}

/// Runs `VACUUM` on a single conversation SQLite database (offline only) and returns bytes freed.
pub fn vacuum_conversation_db(db_path: &Path) -> Result<u64, AdapterError> {
    if !db_path.exists() {
        return Ok(0);
    }

    let before = sqlite_bundle_size(db_path);
    let conn = Connection::open(db_path)
        .map_err(|e| AdapterError::Database(format!("Failed to open {:?} for VACUUM: {e}", db_path)))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| AdapterError::Database(e.to_string()))?;

    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|e| AdapterError::Database(format!("VACUUM failed on {:?}: {e}", db_path)))?;
    drop(conn);

    let after = sqlite_bundle_size(db_path);
    Ok(before.saturating_sub(after))
}

pub fn sqlite_bundle_size(db_path: &Path) -> u64 {
    let mut total = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    for suffix in ["-wal", "-shm"] {
        let sidecar = sidecar_path(db_path, suffix);
        if let Ok(meta) = fs::metadata(&sidecar) {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn sidecar_path(db_path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    std::path::PathBuf::from(os)
}

fn copy_sqlite_with_sidecars(src_db: &Path, dst_db: &Path) -> std::io::Result<()> {
    fs::copy(src_db, dst_db)?;
    for suffix in ["-wal", "-shm"] {
        let src_sidecar = sidecar_path(src_db, suffix);
        if src_sidecar.exists() {
            let dst_sidecar = sidecar_path(dst_db, suffix);
            let _ = fs::copy(src_sidecar, dst_sidecar);
        }
    }
    Ok(())
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )
    .unwrap_or(false)
}
