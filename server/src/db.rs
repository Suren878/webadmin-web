//! The admin's SQLite (`schema.sql`): people and their passkeys, site servers, last SEO checks.

use std::{path::Path, sync::Mutex, time::Duration};

use rusqlite::Connection;

pub const SCHEMA: &str = include_str!("../schema.sql");

/// The tables of `admin.sqlite` (`dbkeep`): raise `version` with a change of them.
/// 2: `sessions` (an admin of version 1 works with it: it does not know the table).
pub const TABLES: crate::dbkeep::Schema = crate::dbkeep::Schema { name: "admin", version: 2, read_by: 1 };

pub struct Db {
    conn: Mutex<Connection>,
    /// The file (none in memory), for its daily copies.
    path: Option<std::path::PathBuf>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        // a copy before its tables change; never the tables of a newer admin (`dbkeep`)
        let conn = crate::dbkeep::open(path, &TABLES, true)?;
        // the file holds the servers' API keys: readable by this user only
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        let mut db = Self::init(conn).map_err(|e| e.to_string())?;
        db.path = Some(path.to_owned());
        Ok(db)
    }

    /// The file (none in memory).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Today's copy of the file, unless there is one (`dbkeep::daily`).
    pub fn daily_copy(&self, keep: usize) -> Result<bool, String> {
        self.path.as_deref().map_or(Ok(false), |p| crate::dbkeep::daily(p, TABLES.name, keep))
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        let _ = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0));
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        add_columns(&conn)?;
        crate::dbkeep::stamp(&conn, &TABLES)?;
        Ok(Self { conn: Mutex::new(conn), path: None })
    }

    /// Blocking: call from `spawn_blocking` (or for short work at start).
    pub fn with<R>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<R>) -> rusqlite::Result<R> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }

    pub fn checkpoint(&self) {
        let _ = self.with(|c| c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);"));
    }
}

/// A database from before the people: every passkey had a holder's name (`keys.person`) and opened
/// everything. Each name becomes an admin who owns those keys; the user handle stays the one those
/// keys were made with.
fn migrate(c: &Connection) -> rusqlite::Result<()> {
    let cols: Vec<String> = c.prepare("SELECT name FROM pragma_table_info('keys')")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if !cols.iter().any(|n| n == "person") {
        return Ok(());
    }
    let tx = c.unchecked_transaction()?;
    if !cols.iter().any(|n| n == "owner") {
        tx.execute_batch("ALTER TABLE keys ADD COLUMN owner INTEGER NOT NULL DEFAULT 0")?;
    }
    let holder = "CASE WHEN trim(person) != '' THEN trim(person) ELSE 'Администратор' END";
    let names: Vec<(String, String)> = tx
        .prepare(&format!("SELECT {holder}, min(created) FROM keys GROUP BY 1 ORDER BY 2"))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (name, created) in names {
        tx.execute("INSERT INTO people (name, role, handle, created) VALUES (?1, 'admin', ?2, ?3)", rusqlite::params![name, b"admin".as_slice(), created])?;
        let id = tx.last_insert_rowid();
        tx.execute(&format!("UPDATE keys SET owner = ?1 WHERE {holder} = ?2"), rusqlite::params![id, name])?;
    }
    tx.execute_batch("ALTER TABLE keys DROP COLUMN person")?;
    tx.commit()
}

/// Columns added to a table after databases with it were made (`CREATE TABLE IF NOT EXISTS`
/// leaves an older table as it is): the AI helper's kinds of tasks; and the rule of one task of a
/// site at work at a time, which the database keeps (`ai::plan`).
fn add_columns(c: &Connection) -> rusqlite::Result<()> {
    let cols: Vec<String> = c.prepare("SELECT name FROM pragma_table_info('ai_jobs')")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if !cols.iter().any(|n| n == "kind") {
        c.execute_batch("ALTER TABLE ai_jobs ADD COLUMN kind TEXT NOT NULL DEFAULT 'edit'")?;
    }
    if !cols.iter().any(|n| n == "target") {
        c.execute_batch("ALTER TABLE ai_jobs ADD COLUMN target INTEGER")?;
    }
    // Before the rule two plans running at once could each put a task of a site into work: all
    // but the first of those end as failed (a model's answer was all they waited for).
    c.execute_batch(
        "UPDATE ai_jobs SET state = 'failed', note = 'другое задание этого сайта уже было в работе', taken = NULL
          WHERE state IN ('write', 'review', 'ready', 'applying')
            AND id NOT IN (SELECT MIN(id) FROM ai_jobs WHERE state IN ('write', 'review', 'ready', 'applying') GROUP BY server, site);
         CREATE UNIQUE INDEX IF NOT EXISTS ai_jobs_at_work ON ai_jobs (server, site) WHERE state IN ('write', 'review', 'ready', 'applying');",
    )
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    #[test]
    fn the_helpers_tasks_of_before_the_links_are_edits() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE ai_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, server INTEGER NOT NULL, site TEXT NOT NULL, article INTEGER NOT NULL, lang TEXT NOT NULL, path TEXT NOT NULL,
               input TEXT NOT NULL, before TEXT NOT NULL, after TEXT, state TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', hypothesis TEXT NOT NULL DEFAULT '', engine TEXT NOT NULL DEFAULT '', reviewer TEXT NOT NULL DEFAULT '',
               created INTEGER NOT NULL, taken INTEGER, applied INTEGER, verdict TEXT NOT NULL DEFAULT '', effect TEXT);
             INSERT INTO ai_jobs (server, site, article, lang, path, input, before, state, created) VALUES (1, 'tools', 7, 'en', '/a/', '{}', '{}', 'kept', 1);",
        )
        .unwrap();
        let db = super::Db::init(c).unwrap();
        let row: (String, Option<i64>) = db.with(|c| c.query_row("SELECT kind, target FROM ai_jobs", [], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
        assert_eq!(row, ("edit".into(), None));
        db.with(|c| super::add_columns(c)).unwrap();
    }

    #[test]
    fn one_task_of_a_site_at_work_is_kept_by_the_database() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE ai_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, server INTEGER NOT NULL, site TEXT NOT NULL, article INTEGER NOT NULL, lang TEXT NOT NULL, path TEXT NOT NULL,
               input TEXT NOT NULL, before TEXT NOT NULL, after TEXT, state TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', hypothesis TEXT NOT NULL DEFAULT '', engine TEXT NOT NULL DEFAULT '', reviewer TEXT NOT NULL DEFAULT '',
               created INTEGER NOT NULL, taken INTEGER, applied INTEGER, verdict TEXT NOT NULL DEFAULT '', effect TEXT, kind TEXT NOT NULL DEFAULT 'edit', target INTEGER);
             INSERT INTO ai_jobs (server, site, article, lang, path, input, before, state, created) VALUES
               (1, 'tools', 7, 'en', '/a/', '{}', '{}', 'write', 1), (1, 'tools', 8, 'en', '/b/', '{}', '{}', 'ready', 1), (1, 'tools', 9, 'en', '/c/', '{}', '{}', 'applied', 1),
               (1, 'tag', 7, 'en', '/a/', '{}', '{}', 'review', 1);",
        )
        .unwrap();
        // two plans that ran at once, from before the rule: the second is failed, the rest stays
        let db = super::Db::init(c).unwrap();
        db.with(|c| {
            let states: Vec<String> = c.prepare("SELECT state FROM ai_jobs ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            assert_eq!(states, ["write", "failed", "applied", "review"]);
            let second = c.execute("INSERT INTO ai_jobs (server, site, article, lang, path, input, before, state, created) VALUES (1, 'tools', 10, 'en', '/d/', '{}', '{}', 'write', 2)", []);
            assert!(matches!(second, Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation));
            // a task watched, or ended, is not at work
            c.execute("INSERT INTO ai_jobs (server, site, article, lang, path, input, before, state, created) VALUES (1, 'tools', 10, 'en', '/d/', '{}', '{}', 'applied', 2)", [])?;
            c.execute("UPDATE ai_jobs SET state = 'applying' WHERE id = 1", [])?;
            assert!(c.execute("UPDATE ai_jobs SET state = 'ready' WHERE id = 5", []).is_err());
            Ok(())
        })
        .unwrap();
        db.with(|c| super::add_columns(c)).unwrap();
    }

    #[test]
    fn keys_of_before_the_people_become_admins() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE keys (id TEXT PRIMARY KEY, public_key BLOB NOT NULL, rp_id TEXT NOT NULL, name TEXT NOT NULL, person TEXT NOT NULL DEFAULT '', created TEXT NOT NULL, used TEXT);
             INSERT INTO keys VALUES ('a', x'01', 'tools.example.com', 'Mac', 'Анна', '2026-01-01', NULL), ('b', x'02', 'tools.example.com', 'iPhone', 'Анна ', '2026-01-02', NULL),
                                     ('c', x'03', 'tools.example.com', 'Ключ', '', '2026-01-03', NULL);",
        )
        .unwrap();
        let db = super::Db::init(c).unwrap();
        db.with(|c| {
            let people: Vec<(i64, String, String)> = c.prepare("SELECT id, name, role FROM people ORDER BY id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            assert_eq!(people, vec![(1, "Анна".into(), "admin".into()), (2, "Администратор".into(), "admin".into())]);
            let owners: Vec<(String, i64)> = c.prepare("SELECT id, owner FROM keys ORDER BY id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            assert_eq!(owners, vec![("a".into(), 1), ("b".into(), 1), ("c".into(), 2)]);
            let cols: Vec<String> = c.prepare("SELECT name FROM pragma_table_info('keys')")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            assert!(!cols.contains(&"person".to_owned()));
            Ok(())
        })
        .unwrap();
        // a second start changes nothing
        db.with(|c| super::migrate(c)).unwrap();
    }
}
