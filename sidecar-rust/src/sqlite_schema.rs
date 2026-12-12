//! Schema versions for the local SQLite files (sessions, mail cache), kept in
//! `PRAGMA user_version`.
//!
//! Each store lists its migrations in order: step `i` takes a file from
//! version `i` to `i + 1`. Step 0 is the base schema written with
//! `IF NOT EXISTS`, so files made before versioning (version 0) are adopted
//! as they are. A file from a newer zWork (a version past the list) is not
//! touched: opening it fails with a clear message instead of writing to a
//! layout this build doesn't know.

use rusqlite::Connection;

/// Bring `conn` up to `migrations.len()`, one step per transaction.
pub fn migrate(conn: &mut Connection, what: &str, migrations: &[&str]) -> Result<(), String> {
    let known = migrations.len() as i64;
    let found: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if found > known {
        return Err(format!(
            "The {what} file was made by a newer version of zWork (format {found}; this version reads up to {known}). Update zWork to open it."
        ));
    }
    for (step, sql) in migrations.iter().enumerate().skip(found as usize) {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(sql).map_err(|e| format!("{what} upgrade to format {}: {e}", step + 1))?;
        tx.pragma_update(None, "user_version", step as i64 + 1).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEPS: &[&str] = &[
        "CREATE TABLE IF NOT EXISTS t (a TEXT);",
        "ALTER TABLE t ADD COLUMN b TEXT NOT NULL DEFAULT '';",
    ];

    fn version(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn steps_run_in_order_and_only_once() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, "test", STEPS).unwrap();
        assert_eq!(version(&conn), 2);
        conn.execute("INSERT INTO t (a, b) VALUES ('x', 'y')", []).unwrap();
        // Running again changes nothing (the ALTER would fail if re-run).
        migrate(&mut conn, "test", STEPS).unwrap();
        assert_eq!(version(&conn), 2);
    }

    #[test]
    fn a_file_from_before_versioning_is_adopted() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (a TEXT); INSERT INTO t VALUES ('kept');").unwrap();
        migrate(&mut conn, "test", STEPS).unwrap();
        let row: (String, String) = conn.query_row("SELECT a, b FROM t", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(row, ("kept".into(), "".into()));
    }

    #[test]
    fn a_newer_file_is_refused_and_left_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE future (z TEXT); PRAGMA user_version = 7;").unwrap();
        let err = migrate(&mut conn, "mail cache", STEPS).unwrap_err();
        assert!(err.contains("newer version of zWork") && err.contains("format 7"), "{err}");
        assert_eq!(version(&conn), 7);
        let has_t: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 't'", [], |r| r.get(0)).unwrap();
        assert_eq!(has_t, 0, "nothing was written");
    }

    #[test]
    fn a_failed_step_rolls_back() {
        let mut conn = Connection::open_in_memory().unwrap();
        let bad: &[&str] = &["CREATE TABLE t (a TEXT);", "CREATE TABLE u (x); THIS IS NOT SQL;"];
        assert!(migrate(&mut conn, "test", bad).is_err());
        assert_eq!(version(&conn), 1);
        let has_u: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'u'", [], |r| r.get(0)).unwrap();
        assert_eq!(has_u, 0);
    }
}
