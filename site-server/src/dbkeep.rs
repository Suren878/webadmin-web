//! What keeps a database safe from one version of the program to the next. The same file is
//! `server/src/dbkeep.rs` (the admin) and `site-server/src/dbkeep.rs` (the site server): change
//! both; a test of each checks that they are still the same.
//!
//! - The file says which version of its tables it holds (`db_version`: the version, and the
//!   oldest version a program must know to read them), written after the program's own changes.
//! - Before a program changes older tables, the file is copied
//!   (`backups/<name>-schema<N>-<unix time>.sqlite`).
//! - A program older than the tables it meets goes on when they say it can read them. Otherwise
//!   it puts back the newest copy it can read and keeps the newer file beside it
//!   (`<file>.newer-<unix time>`), or stops and says why. A rolled-back version never works on
//!   tables it does not know.
//! - A copy a day (`backups/<name>-<YYYY-MM-DD>.sqlite`), the newest `KEEP_MAX` kept at most; how
//!   many is chosen in the admin (`set_keep`) or by a variable.
//!
//! The copies are made with `VACUUM INTO`, a consistent picture that does not hold up the
//! writer. They are written under a temporary name and renamed when whole. The folder
//! (`BACKUP_DIR`, by default `backups` next to the file) and the copies are readable by the
//! program's user only: the admin's file holds the servers' keys.

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// What a program knows of the tables of one of its files.
pub struct Schema {
    /// The file's name in the copies: `admin`, `search`, `sites`, `visits`.
    pub name: &'static str,
    /// The version of the tables this program makes.
    pub version: i64,
    /// The oldest version a program must know to read the tables this one leaves: this
    /// program's own version, unless its changes left them readable by older programs.
    pub read_by: i64,
}

/// Copies made before a change of the tables that are kept, per file.
const KEEP_BEFORE: usize = 2;

/// The most daily copies kept, and how many are when nobody chose: each is as big as the file.
pub const KEEP_MAX: usize = 2;

/// Where the copies of the file go: `BACKUP_DIR`, or `backups` next to the file.
pub fn folder(db: &Path) -> PathBuf {
    match std::env::var("BACKUP_DIR") {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d.trim()),
        _ => db.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).join("backups"),
    }
}

/// Where the number chosen in the admin is: a file next to the program's main one.
fn chosen(db: &Path) -> PathBuf {
    db.with_extension("copies")
}

/// How many daily copies to keep: what was chosen in the admin (`db` is the program's main
/// file), else the variable `var`, else `KEEP_MAX`, which is also the most; `0` makes none.
pub fn keep(db: &Path, var: &str) -> usize {
    let number = |v: String| v.trim().parse::<usize>().ok();
    let n = fs::read_to_string(chosen(db)).ok().and_then(number).or_else(|| std::env::var(var).ok().and_then(number));
    n.unwrap_or(KEEP_MAX).min(KEEP_MAX)
}

/// Remembers the number chosen in the admin and removes the copies of `names` beyond it (`0`:
/// no more are made, the ones there are stay).
pub fn set_keep(db: &Path, n: usize, names: &[&str]) -> Result<(), String> {
    if n > KEEP_MAX {
        return Err(format!("at most {KEEP_MAX} copies"));
    }
    let (file, part) = (chosen(db), db.with_extension("copies.part"));
    fs::write(&part, n.to_string()).and_then(|()| fs::rename(&part, &file)).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    if n > 0 {
        for name in names {
            prune(&folder(db), name, n, daily_date);
        }
    }
    Ok(())
}

/// The copies there are of `names`, the newest first, for the admin: `daily`, or made before a
/// change of the tables; `at` in unix seconds.
pub fn copies(db: &Path, names: &[&str]) -> Vec<serde_json::Value> {
    let mut found: Vec<(i64, serde_json::Value)> = Vec::new();
    for e in fs::read_dir(folder(db)).into_iter().flatten().flatten() {
        let Ok(file) = e.file_name().into_string() else { continue };
        let Some(stem) = file.strip_suffix(".sqlite") else { continue };
        let Some((name, rest)) = names.iter().find_map(|n| Some((*n, stem.strip_prefix(n)?.strip_prefix('-')?))) else { continue };
        let daily = daily_date(rest).is_some();
        if !daily && before_time(rest).is_none() {
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        let at = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        found.push((at, serde_json::json!({ "name": name, "daily": daily, "at": at, "bytes": m.len() })));
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|f| f.1).collect()
}

/// Opens the file for the program, before its own tables and changes. When the program is older
/// than the tables, it goes on if they are readable by it, else puts back a copy it can read
/// (or stops). When the tables are older than the program's (they are about to change), the
/// file is copied first. `strict`: a copy that cannot be made stops the program; otherwise the
/// program is told of it and goes on.
pub fn open(path: &Path, s: &Schema, strict: bool) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    let found = version_of(&conn).map_err(|e| e.to_string())?;
    if let Some((v, read_by)) = found
        && v > s.version
        && read_by > s.version
    {
        drop(conn);
        put_back(path, s, v, read_by)?;
        return Connection::open(path).map_err(|e| e.to_string());
    }
    if found.is_none_or(|(v, _)| v < s.version) && has_tables(&conn).map_err(|e| e.to_string())? {
        let from = found.map_or(0, |(v, _)| v);
        match copy(&conn, path, &format!("{}-schema{from}-{}", s.name, now())) {
            Ok(_) => prune(&folder(path), s.name, KEEP_BEFORE, before_time),
            Err(e) if strict => return Err(format!("cannot copy {} before changing its tables: {e}", path.display())),
            Err(e) => eprintln!("warning: cannot copy {} before changing its tables ({e}); going on without a copy", path.display()),
        }
    }
    Ok(conn)
}

/// After the program's own tables and changes: the file holds this program's version of them
/// (a newer program's mark stays).
pub fn stamp(c: &Connection, s: &Schema) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS db_version (id INTEGER PRIMARY KEY CHECK (id = 1), version INTEGER NOT NULL,
           read_by INTEGER NOT NULL, program TEXT NOT NULL, at INTEGER NOT NULL)",
    )?;
    c.execute(
        "INSERT INTO db_version (id, version, read_by, program, at) VALUES (1, ?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET version = excluded.version, read_by = excluded.read_by, program = excluded.program, at = excluded.at
         WHERE excluded.version > db_version.version",
        rusqlite::params![s.version, s.read_by, concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION")), now()],
    )?;
    Ok(())
}

/// Today's copy of the file (`<name>-<YYYY-MM-DD>.sqlite`, the day in UTC), unless there is one;
/// the newest `keep` daily copies stay. `keep` 0: no copies. Whether one was made now.
pub fn daily(path: &Path, name: &str, keep: usize) -> Result<bool, String> {
    if keep == 0 || !path.is_file() {
        return Ok(false);
    }
    let dir = folder(path);
    let stem = format!("{name}-{}", date(now()));
    if dir.join(format!("{stem}.sqlite")).exists() {
        prune(&dir, name, keep, daily_date);
        return Ok(false);
    }
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
    c.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;
    copy(&c, path, &stem)?;
    prune(&dir, name, keep, daily_date);
    Ok(true)
}

/// The tables' version and who can read them, as the file says; none in a file from before.
fn version_of(c: &Connection) -> rusqlite::Result<Option<(i64, i64)>> {
    let has: bool = c.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'db_version')", [], |r| r.get(0))?;
    if !has {
        return Ok(None);
    }
    c.query_row("SELECT version, read_by FROM db_version WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

/// The file holds tables of its program: it is not a new one.
fn has_tables(c: &Connection) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != 'db_version')",
        [],
        |r| r.get(0),
    )
}

/// A whole copy of the file as `<stem>.sqlite` in its folder.
fn copy(c: &Connection, path: &Path, stem: &str) -> Result<PathBuf, String> {
    let dir = folder(path);
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    private(&dir, 0o700);
    let part = dir.join(format!(".{stem}.sqlite.part"));
    let _ = fs::remove_file(&part);
    let to = part.to_str().ok_or_else(|| format!("{} is not a UTF-8 path", part.display()))?;
    if let Err(e) = c.execute("VACUUM INTO ?1", [to]) {
        let _ = fs::remove_file(&part);
        return Err(e.to_string());
    }
    private(&part, 0o600);
    let done = dir.join(format!("{stem}.sqlite"));
    fs::rename(&part, &done).map_err(|e| format!("cannot rename {}: {e}", part.display()))?;
    Ok(done)
}

/// The newer tables the program cannot read go aside; the newest copy it can read takes their place.
fn put_back(path: &Path, s: &Schema, v: i64, read_by: i64) -> Result<(), String> {
    let dir = folder(path);
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let p = e.path();
        let Some(n) = p.file_name().and_then(|n| n.to_str()) else { continue };
        if !n.starts_with(&format!("{}-", s.name)) || !n.ends_with(".sqlite") {
            continue;
        }
        let readable = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|c| version_of(&c))
            .is_ok_and(|found| found.is_none_or(|(_, r)| r <= s.version));
        let Ok(at) = e.metadata().and_then(|m| m.modified()) else { continue };
        if readable && best.as_ref().is_none_or(|(t, _)| at > *t) {
            best = Some((at, p));
        }
    }
    let Some((_, from)) = best else {
        return Err(format!(
            "{} holds tables of a newer version of the program (version {v}, read from version {read_by}; this one knows {}), and {} has no copy this one can read: run the newer version again, or put back a copy by hand",
            path.display(),
            s.version,
            dir.display()
        ));
    };
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("db");
    let aside = path.with_file_name(format!("{name}.newer-{}", now()));
    fs::rename(path, &aside).map_err(|e| format!("cannot move {} aside: {e}", path.display()))?;
    for end in ["-wal", "-shm"] {
        let live = PathBuf::from(format!("{}{end}", path.display()));
        if live.exists() {
            let _ = fs::rename(&live, PathBuf::from(format!("{}{end}", aside.display())));
        }
    }
    fs::copy(&from, path).map_err(|e| format!("cannot put back {}: {e}", from.display()))?;
    private(path, 0o600);
    eprintln!(
        "{}: its tables are of a newer version of the program (version {v}); put back the copy {} — the newer file is kept as {}",
        path.display(),
        from.display(),
        aside.display()
    );
    Ok(())
}

/// Removes all but the newest `keep` copies of one kind (`order`: its sort key, none for other files).
fn prune(dir: &Path, name: &str, keep: usize, order: fn(&str) -> Option<i64>) {
    let prefix = format!("{name}-");
    let mut found: Vec<(i64, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let key = order(n.strip_prefix(&prefix)?.strip_suffix(".sqlite")?)?;
            Some((key, e.path()))
        })
        .collect();
    found.sort();
    let extra = found.len().saturating_sub(keep);
    for (_, p) in found.into_iter().take(extra) {
        let _ = fs::remove_file(p);
    }
}

/// `schema3-1766000000` → its time.
fn before_time(rest: &str) -> Option<i64> {
    let (v, t) = rest.strip_prefix("schema")?.split_once('-')?;
    v.parse::<i64>().ok()?;
    t.parse().ok()
}

/// `2026-12-21` → 20261221.
fn daily_date(rest: &str) -> Option<i64> {
    let b = rest.as_bytes();
    (b.len() == 10 && b[4] == b'-' && b[7] == b'-').then_some(())?;
    rest.replace('-', "").parse().ok()
}

/// The day of a Unix time, UTC: `2026-12-21`.
fn date(t: i64) -> String {
    // days → civil date (Howard Hinnant's algorithm)
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dbkeep-{name}-{}-{}", std::process::id(), now()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const V1: Schema = Schema { name: "t", version: 1, read_by: 1 };
    const V2: Schema = Schema { name: "t", version: 2, read_by: 1 };
    const V3: Schema = Schema { name: "t", version: 3, read_by: 3 };

    fn copies(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d.join("backups")).map(|r| r.flatten().map(|e| e.file_name().into_string().unwrap()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    fn rows(path: &Path) -> i64 {
        Connection::open(path).unwrap().query_row("SELECT count(*) FROM a", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn tables_are_copied_before_they_change_and_an_older_program_never_works_on_newer_ones() {
        let d = dir("versions");
        let path = d.join("t.sqlite");
        // a new file: nothing to copy
        let c = open(&path, &V1, true).unwrap();
        c.execute_batch("CREATE TABLE a (x)").unwrap();
        stamp(&c, &V1).unwrap();
        drop(c);
        assert!(copies(&d).is_empty());
        // the same version: no copy
        drop(open(&path, &V1, true).unwrap());
        assert!(copies(&d).is_empty());
        // a newer program copies the tables first, then marks them
        let c = open(&path, &V2, true).unwrap();
        assert!(copies(&d).iter().any(|n| n.starts_with("t-schema1-")), "{:?}", copies(&d));
        c.execute("INSERT INTO a VALUES (1)", []).unwrap();
        stamp(&c, &V2).unwrap();
        drop(c);
        // version 2 is readable by version 1: the older program goes on and leaves the mark
        let c = open(&path, &V1, true).unwrap();
        stamp(&c, &V1).unwrap();
        assert_eq!(version_of(&c).unwrap(), Some((2, 1)));
        drop(c);
        assert_eq!(rows(&path), 1);
        // version 3 is not: version 2 puts back the newest copy it can read, the newer file stays beside
        let c = open(&path, &V3, true).unwrap();
        c.execute("INSERT INTO a VALUES (2)", []).unwrap();
        stamp(&c, &V3).unwrap();
        drop(c);
        let c = open(&path, &V2, true).unwrap();
        assert_eq!(version_of(&c).unwrap(), Some((2, 1)));
        drop(c);
        assert_eq!(rows(&path), 1);
        let aside: Vec<_> = fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("t.sqlite.newer-")).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(rows(&aside[0].path()), 2);
        // with no copy it can read, it stops and says why
        let lone = d.join("lone");
        fs::create_dir_all(&lone).unwrap();
        let path = lone.join("t.sqlite");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE a (x)").unwrap();
        stamp(&c, &V3).unwrap();
        drop(c);
        let e = open(&path, &V1, true).unwrap_err();
        assert!(e.contains("newer version"), "{e}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_copy_a_day_and_the_newest_kept() {
        let d = dir("daily");
        let path = d.join("t.sqlite");
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE a (x); INSERT INTO a VALUES (1);").unwrap();
        fs::create_dir_all(d.join("backups")).unwrap();
        for old in ["t-2020-01-01.sqlite", "t-2020-01-02.sqlite", "t-2020-01-03.sqlite", "other-2020-01-01.sqlite", "t-schema0-5.sqlite"] {
            fs::write(d.join("backups").join(old), b"").unwrap();
        }
        assert!(daily(&path, "t", 2).unwrap());
        assert!(!daily(&path, "t", 2).unwrap(), "one a day");
        let today = format!("t-{}.sqlite", date(now()));
        assert_eq!(copies(&d), ["other-2020-01-01.sqlite", "t-2020-01-03.sqlite", today.as_str(), "t-schema0-5.sqlite"]);
        assert_eq!(rows(&d.join("backups").join(&today)), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(d.join("backups")).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(d.join("backups").join(&today)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(!daily(&path, "t", 0).unwrap(), "0: none");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn how_many_copies_is_chosen() {
        let d = dir("chosen");
        let path = d.join("t.sqlite");
        fs::create_dir_all(d.join("backups")).unwrap();
        for old in ["t-2020-01-01.sqlite", "t-2020-01-02.sqlite", "t-2020-01-03.sqlite", "u-2020-01-01.sqlite", "t-schema0-5.sqlite", "t-notes.sqlite"] {
            fs::write(d.join("backups").join(old), b"12345").unwrap();
        }
        assert_eq!(keep(&path, "NO_SUCH_VARIABLE"), KEEP_MAX);
        assert!(set_keep(&path, KEEP_MAX + 1, &["t"]).is_err());
        // no more copies: the ones there are stay
        set_keep(&path, 0, &["t"]).unwrap();
        assert_eq!((keep(&path, "NO_SUCH_VARIABLE"), copies(&d).len()), (0, 6));
        set_keep(&path, 1, &["t"]).unwrap();
        assert_eq!(keep(&path, "NO_SUCH_VARIABLE"), 1);
        assert_eq!(copies(&d), ["t-2020-01-03.sqlite", "t-notes.sqlite", "t-schema0-5.sqlite", "u-2020-01-01.sqlite"]);
        let told = super::copies(&path, &["t", "u"]);
        assert_eq!(told.len(), 3);
        assert_eq!(told.iter().filter(|c| c["daily"] == true && c["bytes"] == 5).count(), 2);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_766_275_200), "2025-12-21");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(daily_date("2026-12-21"), Some(20_261_221));
        assert_eq!(daily_date("schema1-5"), None);
        assert_eq!(before_time("schema1-5"), Some(5));
    }

    /// The admin and the site server keep the same file.
    #[test]
    fn the_same_in_both_programs() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let other = if here.ends_with("site-server") { "../server/src/dbkeep.rs" } else { "../site-server/src/dbkeep.rs" };
        if let Ok(theirs) = fs::read_to_string(here.join(other)) {
            assert!(theirs == include_str!("dbkeep.rs"), "{other} differs from this file: change both");
        }
    }
}
