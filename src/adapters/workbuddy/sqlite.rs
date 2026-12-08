use crate::adapters::AdapterError;
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

#[derive(Debug, Clone)]
pub struct WorkBuddySessionRow {
    pub id: String,
    pub cwd: String,
    pub title: String,
    pub custom_title: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub soft_deleted: bool,
    pub transport: String,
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
        let src = sidecar_path(src_db, suffix);
        if src.exists() {
            let _ = fs::copy(src, sidecar_path(dst_db, suffix));
        }
    }
    Ok(())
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

/// WAL-safe snapshot reader for `~/.workbuddy/workbuddy.db`.
pub fn read_workbuddy_sessions(
    data_root: &Path,
    warnings: &mut Vec<String>,
) -> Result<HashMap<String, WorkBuddySessionRow>, AdapterError> {
    let db_path = data_root.join("workbuddy.db");
    if !db_path.is_file() {
        return Ok(HashMap::new());
    }

    let tmp_dir = TempDir::new()?;
    let tmp_db = tmp_dir.path().join("workbuddy.db");
    let open_path = match copy_sqlite_with_sidecars(&db_path, &tmp_db) {
        Ok(()) => tmp_db,
        Err(err) => {
            warnings.push(format!(
                "Snapshot copy of workbuddy.db failed ({err}); falling back to direct read-only open."
            ));
            db_path
        }
    };

    let conn = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| AdapterError::Database(format!("Failed opening workbuddy.db: {e}")))?;

    if !table_exists(&conn, "sessions") {
        return Ok(HashMap::new());
    }

    let has_custom_title = column_exists(&conn, "sessions", "custom_title");
    let has_deleted_at = column_exists(&conn, "sessions", "deleted_at");
    let has_transport = column_exists(&conn, "sessions", "transport");

    let sql = format!(
        "SELECT
            id,
            coalesce(cwd, ''),
            coalesce(title, ''),
            {},
            coalesce(status, ''),
            coalesce(created_at, 0),
            coalesce(updated_at, 0),
            {},
            {}
        FROM sessions",
        if has_custom_title {
            "coalesce(custom_title, '')"
        } else {
            "''"
        },
        if has_deleted_at {
            "coalesce(deleted_at, -1)"
        } else {
            "-1"
        },
        if has_transport {
            "coalesce(transport, 'local')"
        } else {
            "'local'"
        },
    );

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AdapterError::Database(format!("Failed querying workbuddy sessions: {e}")))?;

    let mut map = HashMap::new();
    let rows = stmt
        .query_map([], |r| {
            let deleted_at: i64 = r.get(7).unwrap_or(-1);
            Ok(WorkBuddySessionRow {
                id: r.get(0)?,
                cwd: r.get(1)?,
                title: r.get(2)?,
                custom_title: r.get(3)?,
                status: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
                soft_deleted: deleted_at > 0,
                transport: r.get(8)?,
            })
        })
        .map_err(|e| AdapterError::Database(e.to_string()))?;

    for row in rows.flatten() {
        map.insert(row.id.clone(), row);
    }

    Ok(map)
}

/// Offline transactional removal of deleted sessions from `workbuddy.db` + `VACUUM`.
pub fn delete_workbuddy_sessions_from_db(
    data_root: &Path,
    session_ids: &HashSet<String>,
) -> Result<u64, AdapterError> {
    if session_ids.is_empty() {
        return Ok(0);
    }
    let db_path = data_root.join("workbuddy.db");
    if !db_path.is_file() {
        return Ok(0);
    }

    let before = sqlite_bundle_size(&db_path);
    let mut conn = Connection::open(&db_path)
        .map_err(|e| AdapterError::Database(format!("Cannot open workbuddy.db for write: {e}")))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));

    let has_sessions = table_exists(&conn, "sessions");
    let has_usage = table_exists(&conn, "session_usage");
    let has_interrupts = table_exists(&conn, "session_turn_interruptions");
    let has_switches = table_exists(&conn, "session_model_switch_events");

    let tx = conn
        .transaction()
        .map_err(|e| AdapterError::Database(e.to_string()))?;
    for id in session_ids {
        if has_usage {
            let _ = tx.execute("DELETE FROM session_usage WHERE session_id = ?1", [id]);
        }
        if has_interrupts {
            let _ = tx.execute(
                "DELETE FROM session_turn_interruptions WHERE session_id = ?1",
                [id],
            );
        }
        if has_switches {
            let _ = tx.execute(
                "DELETE FROM session_model_switch_events WHERE session_id = ?1",
                [id],
            );
        }
        if has_sessions {
            let _ = tx.execute("DELETE FROM sessions WHERE id = ?1", [id]);
        }
    }
    tx.commit()
        .map_err(|e| AdapterError::Database(e.to_string()))?;

    let _ = conn.execute_batch(
        "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
    );
    drop(conn);

    Ok(before.saturating_sub(sqlite_bundle_size(&db_path)))
}
