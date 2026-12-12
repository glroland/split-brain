//! SQLite files with a schema version, upgraded at startup.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use rusqlite::Connection;

use crate::error::ApiError;

/// A database that is shared between requests. SQLite calls are short, so one
/// connection behind a lock, run off the async threads, is enough at this scale.
#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    /// Opens (creating if needed) and migrates a database. `migrations[n]`
    /// upgrades schema version `n` to `n + 1`, and the version is kept in
    /// SQLite's `user_version`. A database from a newer release is refused.
    pub fn open(path: &Path, migrations: &[&str]) -> Result<Self, String> {
        let mut conn =
            Connection::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .and_then(|()| conn.pragma_update(None, "foreign_keys", true))
            .map_err(|err| format!("{}: {err}", path.display()))?;
        migrate(&mut conn, migrations).map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(Self(Arc::new(Mutex::new(conn))))
    }

    pub fn open_in_memory(migrations: &[&str]) -> Self {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, migrations).unwrap();
        Self(Arc::new(Mutex::new(conn)))
    }

    /// For startup, before the server is running.
    pub fn lock_blocking(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub async fn call<T, F>(&self, work: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, ApiError> + Send + 'static,
    {
        let db = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            work(&mut conn)
        })
        .await
        .map_err(|err| {
            tracing::error!("database task failed: {err}");
            ApiError::Internal
        })?
    }
}

/// Writes a consistent copy of a database to `dest` with SQLite's backup API.
/// The copy is a single file: it does not need a write-ahead log beside it.
pub fn copy_database(source: &Connection, dest: &Path) -> Result<(), rusqlite::Error> {
    let mut target = Connection::open(dest)?;
    {
        let backup = rusqlite::backup::Backup::new(source, &mut target)?;
        backup.run_to_completion(1000, std::time::Duration::ZERO, None)?;
    }
    target.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

pub fn migrate(conn: &mut Connection, migrations: &[&str]) -> Result<(), String> {
    let current: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|err| err.to_string())?;
    if current > migrations.len() as i64 {
        return Err(format!(
            "schema version {current} is newer than this release understands ({})",
            migrations.len()
        ));
    }
    for (version, sql) in migrations.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction().map_err(|err| err.to_string())?;
        tx.execute_batch(sql)
            .map_err(|err| format!("migration {}: {err}", version + 1))?;
        tx.pragma_update(None, "user_version", version as i64 + 1)
            .map_err(|err| err.to_string())?;
        tx.commit().map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_one_version_at_a_time_and_refuses_a_newer_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, &["CREATE TABLE a(x)"]).unwrap();
        migrate(&mut conn, &["CREATE TABLE a(x)", "CREATE TABLE b(y)"]).unwrap();
        conn.execute("INSERT INTO b VALUES (1)", []).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        let error = migrate(&mut conn, &["CREATE TABLE a(x)"]).unwrap_err();
        assert!(error.contains("newer"), "{error}");
    }

    #[test]
    fn a_copy_is_a_single_complete_file() {
        let dir = std::env::temp_dir().join(format!("split-brain-copy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("a.db"), &["CREATE TABLE a(x)"]).unwrap();
        let conn = db.lock_blocking();
        conn.execute("INSERT INTO a VALUES (7)", []).unwrap();
        copy_database(&conn, &dir.join("b.db")).unwrap();
        // Written after the copy, so not in it.
        conn.execute("INSERT INTO a VALUES (8)", []).unwrap();
        let copy = Connection::open(dir.join("b.db")).unwrap();
        let rows: i64 = copy
            .query_row("SELECT COUNT(*) FROM a", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        assert!(!dir.join("b.db-wal").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_migration_leaves_the_version_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert!(migrate(&mut conn, &["CREATE TABLE a(x); NOT SQL"]).is_err());
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 0);
    }
}
