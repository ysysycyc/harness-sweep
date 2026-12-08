use crate::adapters::AdapterError;
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

#[derive(Debug, Clone)]
pub struct CodexThreadRow {
    pub id: String,
    pub rollout_path: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub cwd: String,
    pub title: String,
    pub name: String,
    pub preview: String,
    pub archived: bool,
    pub is_pinned: bool,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ThreadHistoryStat {
    pub item_count: i64,
    pub payload_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CodexDbPaths {
    pub state_db: Option<PathBuf>,
    pub history_db: Option<PathBuf>,
    pub logs_db: Option<PathBuf>,
}

/// Discovers the highest versioned SQLite files (`state_*.sqlite`, `thread_history_*.sqlite`, `logs_*.sqlite`)
/// so future Codex schema migrations remain automatically supported.
pub fn discover_codex_dbs(data_root: &Path) -> CodexDbPaths {
    CodexDbPaths {
        state_db: find_latest_versioned_sqlite(data_root, "state_"),
        history_db: find_latest_versioned_sqlite(data_root, "thread_history_"),
        logs_db: find_latest_versioned_sqlite(data_root, "logs_"),
    }
}

fn find_latest_versioned_sqlite(root: &Path, prefix: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.starts_with(prefix) || !fname.ends_with(".sqlite") {
            continue;
        }
        let middle = &fname[prefix.len()..fname.len() - ".sqlite".len()];
        if let Ok(ver) = middle.parse::<u64>() {
            if best.as_ref().map(|(v, _)| ver > *v).unwrap_or(true) {
                best = Some((ver, path));
            }
        }
    }

    best.map(|(_, p)| p)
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

fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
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

fn open_snapshot_readonly(
    db_path: &Path,
    warnings: &mut Vec<String>,
) -> Result<(Connection, Option<TempDir>), AdapterError> {
    let tmp_dir = TempDir::new()?;
    let fname = db_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("db.sqlite");
    let tmp_db = tmp_dir.path().join(fname);

    let (open_path, guard_dir) = match copy_sqlite_with_sidecars(db_path, &tmp_db) {
        Ok(()) => (tmp_db, Some(tmp_dir)),
        Err(err) => {
            warnings.push(format!(
                "Snapshot copy of {fname} failed ({err}); falling back to direct read-only open."
            ));
            (db_path.to_path_buf(), None)
        }
    };

    let conn = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| AdapterError::Database(format!("Failed to open {fname}: {e}")))?;

    Ok((conn, guard_dir))
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn column_exists(conn: &Connection, table: &str, col: &str) -> bool {
    let pragma = format!("PRAGMA table_info({table})");
    let Ok(mut stmt) = conn.prepare(&pragma) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else {
        return false;
    };
    let found = rows.flatten().any(|c| c.eq_ignore_ascii_case(col));
    found
}

/// Reads all threads and parent-child spawn edges from `state_*.sqlite`.
pub fn read_codex_threads(
    state_db: &Path,
    warnings: &mut Vec<String>,
) -> Result<HashMap<String, CodexThreadRow>, AdapterError> {
    let (conn, _guard) = open_snapshot_readonly(state_db, warnings)?;
    if !table_exists(&conn, "threads") {
        return Ok(HashMap::new());
    }

    let has_name = column_exists(&conn, "threads", "name");
    let has_preview = column_exists(&conn, "threads", "preview");
    let has_pinned = column_exists(&conn, "threads", "is_pinned");
    let has_parent = column_exists(&conn, "threads", "attached_thread_parent_id");

    let sql = format!(
        "SELECT
            id,
            coalesce(rollout_path, ''),
            coalesce(created_at, 0),
            coalesce(updated_at, 0),
            coalesce(cwd, ''),
            coalesce(title, ''),
            {},
            {},
            coalesce(archived, 0),
            {},
            {}
        FROM threads",
        if has_name { "coalesce(name, '')" } else { "''" },
        if has_preview { "coalesce(preview, '')" } else { "''" },
        if has_pinned { "coalesce(is_pinned, 0)" } else { "0" },
        if has_parent {
            "coalesce(attached_thread_parent_id, '')"
        } else {
            "''"
        },
    );

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AdapterError::Database(format!("Failed querying threads: {e}")))?;

    let mut map = HashMap::new();
    let rows = stmt
        .query_map([], |r| {
            let parent_raw: String = r.get(10)?;
            Ok(CodexThreadRow {
                id: r.get(0)?,
                rollout_path: r.get(1)?,
                created_at: r.get(2)?,
                updated_at: r.get(3)?,
                cwd: r.get(4)?,
                title: r.get(5)?,
                name: r.get(6)?,
                preview: r.get(7)?,
                archived: r.get::<_, i64>(8).unwrap_or(0) != 0,
                is_pinned: r.get::<_, i64>(9).unwrap_or(0) != 0,
                parent_id: if parent_raw.trim().is_empty() {
                    None
                } else {
                    Some(parent_raw)
                },
            })
        })
        .map_err(|e| AdapterError::Database(e.to_string()))?;

    for row in rows.flatten() {
        map.insert(row.id.clone(), row);
    }

    // Merge parent relationships from thread_spawn_edges if present
    if table_exists(&conn, "thread_spawn_edges") {
        if let Ok(mut estmt) = conn.prepare(
            "SELECT parent_thread_id, child_thread_id FROM thread_spawn_edges",
        ) {
            if let Ok(erows) = estmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (pid, cid) in erows.flatten() {
                    if let Some(t) = map.get_mut(&cid) {
                        if t.parent_id.is_none() && !pid.trim().is_empty() && pid != cid {
                            t.parent_id = Some(pid);
                        }
                    }
                }
            }
        }
    }

    Ok(map)
}

/// Reads per-thread item counts and JSON payload bytes from `thread_history_*.sqlite`.
pub fn read_thread_history_stats(
    history_db: &Path,
    warnings: &mut Vec<String>,
) -> (HashMap<String, ThreadHistoryStat>, u64) {
    let mut map = HashMap::new();
    let file_size = sqlite_bundle_size(history_db);

    let Ok((conn, _guard)) = open_snapshot_readonly(history_db, warnings) else {
        return (map, 0);
    };

    let mut total_payload: u64 = 0;
    if table_exists(&conn, "thread_items") {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT thread_id, count(*), coalesce(sum(length(item_json)), 0) FROM thread_items GROUP BY thread_id",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?.max(0) as u64,
                ))
            }) {
                for (tid, cnt, sz) in rows.flatten() {
                    total_payload = total_payload.saturating_add(sz);
                    map.insert(
                        tid,
                        ThreadHistoryStat {
                            item_count: cnt,
                            payload_bytes: sz,
                        },
                    );
                }
            }
        }
    }

    let reclaimable = estimate_shared_db_reclaimable(&conn, file_size, total_payload);
    (map, reclaimable)
}

/// Reads per-thread log byte counts and total log rows from `logs_*.sqlite`.
pub fn read_logs_stats(
    logs_db: &Path,
    warnings: &mut Vec<String>,
) -> (HashMap<String, u64>, usize, u64) {
    let mut per_thread = HashMap::new();
    let file_size = sqlite_bundle_size(logs_db);

    let Ok((conn, _guard)) = open_snapshot_readonly(logs_db, warnings) else {
        return (per_thread, 0, 0);
    };

    if !table_exists(&conn, "logs") {
        return (per_thread, 0, 0);
    }

    let total_rows: usize = conn
        .query_row("SELECT count(*) FROM logs", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as usize;

    let mut total_payload: u64 = 0;
    if let Ok(mut stmt) = conn.prepare(
        "SELECT coalesce(thread_id, ''), coalesce(sum(coalesce(length(feedback_log_body), 0) + coalesce(length(target), 0)), 0) FROM logs GROUP BY coalesce(thread_id, '')",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
        }) {
            for (tid, sz) in rows.flatten() {
                total_payload = total_payload.saturating_add(sz);
                if !tid.is_empty() {
                    per_thread.insert(tid, sz);
                }
            }
        }
    }

    let reclaimable = estimate_shared_db_reclaimable(&conn, file_size, total_payload);
    (per_thread, total_rows, reclaimable)
}

fn estimate_shared_db_reclaimable(conn: &Connection, file_size: u64, payload_bytes: u64) -> u64 {
    if file_size < 1024 * 1024 {
        return 0;
    }
    let page_size = conn
        .query_row("PRAGMA page_size;", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as u64;
    let freelist = conn
        .query_row("PRAGMA freelist_count;", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as u64;
    let freelist_bytes = page_size.saturating_mul(freelist);

    // Conservative compact estimate including secondary indexes (~1.25x payload + 512KB)
    let estimated_compact = ((payload_bytes as f64) * 1.25) as u64 + 524_288;
    let frag = file_size.saturating_sub(estimated_compact);
    let best = freelist_bytes.max(frag);
    if best >= 512 * 1024 {
        best
    } else {
        0
    }
}

/// Offline atomic deletion of threads from `state_*.sqlite`, `thread_history_*.sqlite`, and `logs_*.sqlite`.
pub fn delete_codex_threads_from_dbs(
    dbs: &CodexDbPaths,
    thread_ids: &HashSet<String>,
) -> Result<u64, AdapterError> {
    if thread_ids.is_empty() {
        return Ok(0);
    }

    let mut total_freed: u64 = 0;

    // 1. state_*.sqlite
    if let Some(ref state_db) = dbs.state_db {
        if state_db.is_file() {
            let before = sqlite_bundle_size(state_db);
            let mut conn = Connection::open(state_db).map_err(|e| {
                AdapterError::Database(format!("Failed opening state sqlite for write: {e}"))
            })?;
            let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
            let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");

            let has_threads = table_exists(&conn, "threads");
            let has_edges = table_exists(&conn, "thread_spawn_edges");
            let has_receipts = table_exists(&conn, "thread_read_receipts");
            let has_model_ids = table_exists(&conn, "session_model_ids");
            let has_att = table_exists(&conn, "thread_attachments");
            let has_tools = table_exists(&conn, "thread_dynamic_tools");

            let tx = conn
                .transaction()
                .map_err(|e| AdapterError::Database(e.to_string()))?;
            for id in thread_ids {
                if has_edges {
                    let _ = tx.execute(
                        "DELETE FROM thread_spawn_edges WHERE parent_thread_id = ?1 OR child_thread_id = ?1",
                        [id],
                    );
                }
                if has_receipts {
                    let _ = tx.execute("DELETE FROM thread_read_receipts WHERE thread_id = ?1", [id]);
                }
                if has_model_ids {
                    let _ = tx.execute("DELETE FROM session_model_ids WHERE session_id = ?1", [id]);
                }
                if has_att {
                    let _ = tx.execute("DELETE FROM thread_attachments WHERE thread_id = ?1", [id]);
                }
                if has_tools {
                    let _ = tx.execute("DELETE FROM thread_dynamic_tools WHERE thread_id = ?1", [id]);
                }
                if has_threads {
                    let _ = tx.execute("DELETE FROM threads WHERE id = ?1", [id]);
                }
            }
            tx.commit()
                .map_err(|e| AdapterError::Database(e.to_string()))?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
            drop(conn);
            total_freed = total_freed.saturating_add(before.saturating_sub(sqlite_bundle_size(state_db)));
        }
    }

    // 2. thread_history_*.sqlite
    if let Some(ref history_db) = dbs.history_db {
        if history_db.is_file() {
            let before = sqlite_bundle_size(history_db);
            let mut conn = Connection::open(history_db).map_err(|e| {
                AdapterError::Database(format!("Failed opening thread_history sqlite for write: {e}"))
            })?;
            let _ = conn.busy_timeout(std::time::Duration::from_secs(5));

            let tables = [
                "thread_items",
                "thread_turns",
                "thread_history_projection_state",
                "thread_realtime_items",
            ];
            let present: Vec<&str> = tables
                .iter()
                .copied()
                .filter(|t| table_exists(&conn, t))
                .collect();

            let tx = conn
                .transaction()
                .map_err(|e| AdapterError::Database(e.to_string()))?;
            for id in thread_ids {
                for t in &present {
                    let sql = format!("DELETE FROM {t} WHERE thread_id = ?1");
                    let _ = tx.execute(&sql, [id]);
                }
            }
            tx.commit()
                .map_err(|e| AdapterError::Database(e.to_string()))?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
            drop(conn);
            total_freed = total_freed.saturating_add(before.saturating_sub(sqlite_bundle_size(history_db)));
        }
    }

    // 3. logs_*.sqlite
    if let Some(ref logs_db) = dbs.logs_db {
        if logs_db.is_file() {
            let before = sqlite_bundle_size(logs_db);
            if let Ok(mut conn) = Connection::open(logs_db) {
                let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
                if table_exists(&conn, "logs") {
                    if let Ok(tx) = conn.transaction() {
                        for id in thread_ids {
                            let _ = tx.execute("DELETE FROM logs WHERE thread_id = ?1", [id]);
                        }
                        let _ = tx.commit();
                    }
                    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
                }
            }
            total_freed = total_freed.saturating_add(before.saturating_sub(sqlite_bundle_size(logs_db)));
        }
    }

    Ok(total_freed)
}

/// Clears all rows in `logs_*.sqlite` (`logs` table) and runs `VACUUM` while preserving schema & migrations.
pub fn clear_codex_logs_db(logs_db: &Path) -> Result<u64, AdapterError> {
    if !logs_db.is_file() {
        return Ok(0);
    }
    let before = sqlite_bundle_size(logs_db);
    let conn = Connection::open(logs_db)
        .map_err(|e| AdapterError::Database(format!("Failed opening logs sqlite: {e}")))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    if table_exists(&conn, "logs") {
        conn.execute("DELETE FROM logs", [])
            .map_err(|e| AdapterError::Database(format!("Failed clearing logs table: {e}")))?;
    }
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|e| AdapterError::Database(format!("VACUUM failed on logs db: {e}")))?;
    drop(conn);
    Ok(before.saturating_sub(sqlite_bundle_size(logs_db)))
}

/// Runs `VACUUM` on any Codex SQLite database (offline only).
pub fn vacuum_sqlite_db(db_path: &Path) -> Result<u64, AdapterError> {
    if !db_path.is_file() {
        return Ok(0);
    }
    let before = sqlite_bundle_size(db_path);
    let conn = Connection::open(db_path)
        .map_err(|e| AdapterError::Database(format!("Failed opening {:?} for VACUUM: {e}", db_path)))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|e| AdapterError::Database(format!("VACUUM failed on {:?}: {e}", db_path)))?;
    drop(conn);
    Ok(before.saturating_sub(sqlite_bundle_size(db_path)))
}
