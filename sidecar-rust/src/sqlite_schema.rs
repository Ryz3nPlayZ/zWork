//! Schema versions for the local SQLite files (sessions, mail cache), kept in
//! `PRAGMA user_version`.
//!
//! Each store lists its migrations in order: step `i` takes a file from
//! version `i` to `i + 1`. Step 0 is the base schema written with
//! `IF NOT EXISTS`, so files made before versioning (version 0) are adopted
//! as they are. A file from a newer zWork (a version past the list) is not
//! touched: opening it fails with a clear message instead of writing to a
//! layout this build doesn't know.

use rusqlite::{Connection, TransactionBehavior};

/// Bring `conn` up to `migrations.len()`, one step per transaction. Each step
/// reads the version inside a write-locked (IMMEDIATE) transaction, so two
/// processes opening the same file can't both run the same step.
pub fn migrate(conn: &mut Connection, what: &str, migrations: &[&str]) -> Result<(), String> {
    let known = migrations.len() as i64;
    // Already current (every open but the first): skip the write lock, so
    // opening doesn't wait behind another process's writes.
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())? == known {
        return Ok(());
    }
    loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let found: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        if found > known {
            return Err(format!(
                "The {what} file was made by a newer version of zWork (format {found}; this version reads up to {known}). Update zWork to open it."
            ));
        }
        if found == known {
            return Ok(());
        }
        tx.execute_batch(migrations[found as usize]).map_err(|e| format!("{what} upgrade to format {}: {e}", found + 1))?;
        tx.pragma_update(None, "user_version", found + 1).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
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

    #[test]
    fn two_openers_of_one_file_run_each_step_once() {
        let dir = std::env::temp_dir().join(format!("zwork-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        let open = || {
            let c = Connection::open(&path).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
            c
        };
        let (mut a, mut b) = (open(), open());
        // b is mid-upgrade holding the write lock; a must wait, then see b's
        // version rather than re-run the ALTER (which would fail).
        let tx = b.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
        tx.execute_batch(&STEPS.concat()).unwrap();
        tx.pragma_update(None, "user_version", 2).unwrap();
        let t = std::thread::spawn(move || migrate(&mut a, "test", STEPS).map(|_| version(&a)));
        std::thread::sleep(std::time::Duration::from_millis(100));
        tx.commit().unwrap();
        assert_eq!(t.join().unwrap(), Ok(2));
        migrate(&mut b, "test", STEPS).unwrap();
        assert_eq!(version(&b), 2);
        drop(b);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_current_file_opens_while_another_holds_the_write_lock() {
        let dir = std::env::temp_dir().join(format!("zwork-migrate-current-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        let mut a = Connection::open(&path).unwrap();
        migrate(&mut a, "test", STEPS).unwrap();
        let mut b = Connection::open(&path).unwrap();
        let tx = b.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
        // No busy timeout on a: taking the write lock would fail at once.
        assert_eq!(migrate(&mut a, "test", STEPS), Ok(()));
        drop(tx);
        drop((a, b));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
