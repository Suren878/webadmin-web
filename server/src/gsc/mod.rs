//! Google Search Console in the admin. A service account's key (kept in the admin's database)
//! reads each site's property: what people searched for, which pages Google showed, how often
//! they were clicked and at what position, by day, country and device. The admin loads it once
//! a day into its own `search.sqlite` (Google keeps 16 months; the admin keeps everything), asks
//! Google whether each page is indexed (URL Inspection), and turns it into reports and a list of
//! what to do (`report.rs`).

mod countries;
pub mod google;
pub mod report;
mod inventory;
mod sync;

pub use inventory::refresh_inventory;
pub use sync::inspect_paths;

use std::{
    collections::HashMap,
    path::Path as FsPath,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::Response,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Shared, servers,
    util::{blocking, db_error, error, json_ok, now_rfc3339, now_secs, parse, rfc3339},
};
use google::{Google, Key};

const SCHEMA: &str = include_str!("schema.sql");

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- days

/// Days since 1970-01-01 of a `YYYY-MM-DD` date.
pub fn day_of(date: &str) -> Option<i64> {
    let mut it = date.get(..10)?.split('-');
    let (y, m, d): (i64, i64, i64) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

pub fn date_of(day: i64) -> String {
    rfc3339(day * 86_400)[..10].to_owned()
}

pub fn today() -> i64 {
    now_secs().div_euclid(86_400)
}

// ---------------------------------------------------------------- the store

/// The tables of `search.sqlite` (`dbkeep`): raise `version` with a change of them.
pub const TABLES: crate::dbkeep::Schema = crate::dbkeep::Schema { name: "search", version: 1, read_by: 1 };

pub struct Store {
    conn: Mutex<Connection>,
    /// The file (none in memory), for its daily copies.
    path: Option<std::path::PathBuf>,
    /// for reports, so that they neither wait for a load nor hold it up (WAL lets both be); a
    /// few, so that one long report (a year of a big site) does not hold up the others
    read: Vec<Mutex<Connection>>,
    next_read: std::sync::atomic::AtomicUsize,
}

/// How many reports may read at once.
const READERS: usize = 4;

impl Store {
    pub fn open(path: &FsPath) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        // a copy before its tables change; never the tables of a newer admin (`dbkeep`)
        let conn = crate::dbkeep::open(path, &TABLES, true)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        let mut store = Self::init(conn).map_err(|e| e.to_string())?;
        store.path = Some(path.to_owned());
        for _ in 0..READERS {
            let read = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
            read.busy_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())?;
            store.read.push(Mutex::new(read));
        }
        Ok(store)
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.busy_timeout(Duration::from_secs(10))?;
        let _ = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0));
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        // columns added after the first release
        let _ = conn.execute("ALTER TABLE sites ADD COLUMN final INTEGER", []);
        crate::dbkeep::stamp(&conn, &TABLES)?;
        Ok(Self { conn: Mutex::new(conn), path: None, read: Vec::new(), next_read: Default::default() })
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<R>) -> rusqlite::Result<R> {
        f(&mut lock(&self.conn))
    }

    /// Today's copy of the file, unless there is one (`dbkeep::daily`).
    pub fn daily_copy(&self, keep: usize) -> Result<bool, String> {
        self.path.as_deref().map_or(Ok(false), |p| crate::dbkeep::daily(p, TABLES.name, keep))
    }

    /// Reading only (reports): on a connection of their own where there are some, a free one
    /// if one is free, else waiting for one in turn.
    pub fn read<R>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<R>) -> rusqlite::Result<R> {
        if self.read.is_empty() {
            return self.with(f);
        }
        for r in &self.read {
            match r.try_lock() {
                Ok(mut c) => return f(&mut c),
                Err(std::sync::TryLockError::Poisoned(e)) => return f(&mut e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => {}
            }
        }
        let i = self.next_read.fetch_add(1, Ordering::Relaxed) % self.read.len();
        f(&mut lock(&self.read[i]))
    }

    pub fn checkpoint(&self) {
        let _ = self.with(|c| c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);"));
    }
}

/// A site's row: its property and what the admin knows of it.
#[derive(Clone, Debug, Default)]
pub struct SiteRow {
    pub site: String,
    pub property: String,
    pub origin: String,
    pub langs: Vec<String>,
    pub default_lang: String,
    pub pages: Vec<String>,
    pub titles: HashMap<String, String>,
    pub articles: HashMap<String, i64>,
    pub sitemaps: Value,
    pub first: Option<i64>,
    pub last: Option<i64>,
    /// the last day of Google's final data (the days after it still change)
    pub final_day: Option<i64>,
    pub synced: Option<i64>,
    pub error: Option<String>,
}

impl SiteRow {
    /// `/de/compress-pdf/` → (`de`, `/compress-pdf/`); the default language has no prefix.
    pub fn split(&self, path: &str) -> (String, String) {
        if !path.starts_with('/') {
            return (String::new(), path.to_owned());
        }
        let rest = &path[1..];
        let (seg, after) = rest.split_once('/').unwrap_or((rest, ""));
        if !seg.is_empty() && seg != self.default_lang && self.langs.iter().any(|l| l == seg) {
            return (seg.to_owned(), format!("/{after}"));
        }
        (self.default_lang.clone(), path.to_owned())
    }

    /// A page's address on the site.
    pub fn url(&self, path: &str) -> String {
        if path.starts_with('/') { format!("{}{path}", self.origin) } else { path.to_owned() }
    }
}

const SITE_COLS: &str = "site, property, origin, langs, default_lang, pages, titles, articles, sitemaps, first, last, synced, error, final";

fn site_row(r: &rusqlite::Row) -> rusqlite::Result<SiteRow> {
    let j = |i: usize| -> rusqlite::Result<Value> { Ok(serde_json::from_str(&r.get::<_, String>(i)?).unwrap_or(Value::Null)) };
    Ok(SiteRow {
        site: r.get(0)?,
        property: r.get(1)?,
        origin: r.get(2)?,
        langs: serde_json::from_value(j(3)?).unwrap_or_default(),
        default_lang: r.get(4)?,
        pages: serde_json::from_value(j(5)?).unwrap_or_default(),
        titles: serde_json::from_value(j(6)?).unwrap_or_default(),
        articles: serde_json::from_value(j(7)?).unwrap_or_default(),
        sitemaps: j(8)?,
        first: r.get(9)?,
        last: r.get(10)?,
        synced: r.get(11)?,
        error: r.get(12)?,
        final_day: r.get(13)?,
    })
}

/// A connected site (a site turned off keeps a row with no property, and is not one).
pub fn read_site(c: &Connection, site: &str) -> rusqlite::Result<Option<SiteRow>> {
    c.query_row(&format!("SELECT {SITE_COLS} FROM sites WHERE site = ?1 AND property != ''"), [site], site_row).optional()
}

pub fn all_sites(c: &Connection) -> rusqlite::Result<Vec<SiteRow>> {
    let mut q = c.prepare(&format!("SELECT {SITE_COLS} FROM sites WHERE property != '' ORDER BY site"))?;
    q.query_map([], site_row)?.collect()
}

/// Every site the admin has decided about: connected, or turned off by hand.
pub fn all_keys(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut q = c.prepare("SELECT site FROM sites")?;
    q.query_map([], |r| r.get(0))?.collect()
}

/// The store off the async threads (it may wait for a long write).
pub async fn store<T: Send + 'static>(st: &Shared, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static) -> Result<T, String> {
    let st = st.clone();
    match tokio::task::spawn_blocking(move || st.gsc.store.with(f)).await {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(e) => Err(format!("внутренняя ошибка: {e}")),
    }
}

/// A load or an inspection in progress: shown while it lives, gone however it ends.
pub struct Job {
    st: Shared,
    key: String,
}

impl Job {
    pub fn start(st: &Shared, key: &str, stage: &str) -> Option<Job> {
        st.gsc.begin(key, stage).then(|| Job { st: st.clone(), key: key.to_owned() })
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.st.gsc.changed();
        self.st.gsc.end(&self.key);
        self.st.gsc.changed();
    }
}

pub fn save_info(c: &Connection, r: &SiteRow) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE sites SET origin = ?2, langs = ?3, default_lang = ?4, pages = ?5, titles = ?6, articles = ?7 WHERE site = ?1 AND property != ''",
        params![
            r.site,
            r.origin,
            json!(r.langs).to_string(),
            r.default_lang,
            json!(r.pages).to_string(),
            json!(r.titles).to_string(),
            json!(r.articles).to_string()
        ],
    )
}

// ---------------------------------------------------------------- the admin's side

#[derive(Clone, Serialize, Default)]
pub struct Progress {
    pub stage: String,
    pub done: usize,
    pub total: usize,
}

pub struct Gsc {
    pub store: Store,
    api: String,
    google: Mutex<Option<Arc<Google>>>,
    /// loads and inspections in progress, by `<site>` and `<site>#index`
    progress: Mutex<HashMap<String, Progress>>,
    cache: Mutex<HashMap<String, (u64, Arc<Value>)>>,
    generation: AtomicU64,
    properties: Mutex<Option<(i64, Result<Vec<(String, String)>, String>)>>,
}

impl Gsc {
    pub fn new(store: Store, api: &str) -> Self {
        Self {
            store,
            api: api.to_owned(),
            google: Mutex::new(None),
            progress: Mutex::new(HashMap::new()),
            cache: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(1),
            properties: Mutex::new(None),
        }
    }

    /// The client for the saved key, if one is saved.
    pub async fn google(&self, st: &Shared) -> Option<Arc<Google>> {
        if let Some(g) = lock(&self.google).clone() {
            return Some(g);
        }
        let st2 = st.clone();
        let key: String = blocking(move || st2.db.with(|c| c.query_row("SELECT key FROM google WHERE id = 1", [], |r| r.get(0)).optional())).await.ok()?.ok()??;
        let g = Arc::new(Google::new(st.http.clone(), Key::parse(&key).ok()?, &self.api));
        *lock(&self.google) = Some(g.clone());
        Some(g)
    }

    fn forget(&self) {
        *lock(&self.google) = None;
        *lock(&self.properties) = None;
    }

    /// The data changed: reports are made again.
    pub fn changed(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn cached(&self, key: &str) -> Option<Arc<Value>> {
        let g = self.generation();
        lock(&self.cache).get(key).filter(|(gen_, _)| *gen_ == g).map(|(_, v)| v.clone())
    }

    /// Keeps a report under the generation of the data it was made from: if the data changed
    /// meanwhile, it is never served.
    fn keep(&self, key: String, g: u64, v: Arc<Value>) {
        // one person looks at a few reports at a time: a short memory is enough
        let mut c = lock(&self.cache);
        if c.len() > 64 {
            c.retain(|_, (gen_, _)| *gen_ == g);
            if c.len() > 64 {
                c.clear();
            }
        }
        c.insert(key, (g, v));
    }

    /// Marks work on `key` started; false when it is running already.
    pub fn begin(&self, key: &str, stage: &str) -> bool {
        let mut p = lock(&self.progress);
        if p.contains_key(key) {
            return false;
        }
        p.insert(key.to_owned(), Progress { stage: stage.to_owned(), done: 0, total: 0 });
        drop(p);
        // reports cached before show no progress
        self.changed();
        true
    }

    pub fn step(&self, key: &str, f: impl FnOnce(&mut Progress)) {
        if let Some(p) = lock(&self.progress).get_mut(key) {
            f(p);
        }
    }

    pub fn end(&self, key: &str) {
        lock(&self.progress).remove(key);
    }

    pub fn running(&self, key: &str) -> Option<Progress> {
        lock(&self.progress).get(key).cloned()
    }

    /// The account's properties (asked of Google at most every ten minutes).
    async fn properties(&self, g: &Google, fresh: bool) -> Result<Vec<(String, String)>, String> {
        if !fresh
            && let Some((at, v)) = lock(&self.properties).as_ref()
            && now_secs() - at < 600
        {
            return v.clone();
        }
        let v = g.sites().await.map_err(|e| e.message);
        *lock(&self.properties) = Some((now_secs(), v.clone()));
        v
    }
}

/// The site's key in the admin's addresses: `<server>/<site>`.
fn key_of(server: i64, site: &str) -> String {
    format!("{server}/{site}")
}

fn site_json(st: &Shared, r: &SiteRow) -> Value {
    json!({
        "site": r.site, "property": r.property, "origin": r.origin,
        "first": r.first.map(date_of), "last": r.last.map(date_of), "final": r.final_day.map(date_of),
        "synced": r.synced.map(rfc3339), "error": r.error,
        "progress": st.gsc.running(&r.site), "inspecting": st.gsc.running(&format!("{}#index", r.site)),
    })
}

/// `GET /api/gsc` — the account, its properties, and each connected site.
pub async fn status(State(st): State<Shared>) -> Response {
    let st2 = st.clone();
    let res = blocking(move || {
        let account = st2.db.with(|c| c.query_row("SELECT email, added FROM google WHERE id = 1", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional())?;
        let sites = st2.gsc.store.with(|c| all_sites(c))?;
        Ok::<_, rusqlite::Error>((account, sites))
    })
    .await;
    let (account, sites) = match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    let (mut properties, mut properties_error) = (Vec::new(), None);
    if account.is_some()
        && let Some(g) = st.gsc.google(&st).await
    {
        match st.gsc.properties(&g, false).await {
            Ok(p) => properties = p,
            Err(e) => properties_error = Some(e),
        }
    }
    json_ok(&json!({
        "account": account.map(|(email, added)| json!({ "email": email, "added": added })),
        "properties": properties.iter().map(|(u, p)| json!({ "url": u, "permission": p })).collect::<Vec<_>>(),
        "propertiesError": properties_error,
        "sites": sites.iter().map(|r| site_json(&st, r)).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct AccountIn {
    key: String,
}

/// `POST /api/gsc/account` `{ key }` — the service account's JSON key, checked with Google first.
pub async fn connect(State(st): State<Shared>, body: Bytes) -> Response {
    let input: AccountIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let key = match Key::parse(&input.key) {
        Ok(k) => k,
        Err(e) => return error(StatusCode::BAD_REQUEST, &e),
    };
    let g = Arc::new(Google::new(st.http.clone(), key.clone(), &st.gsc.api));
    let properties = match g.sites().await {
        Ok(p) => p,
        Err(e) => return error(StatusCode::BAD_REQUEST, &e.message),
    };
    let (st2, text, email) = (st.clone(), input.key.trim().to_owned(), key.email.clone());
    match blocking(move || st2.db.with(|c| c.execute("INSERT OR REPLACE INTO google (id, key, email, added) VALUES (1, ?1, ?2, ?3)", params![text, email, now_rfc3339()]))).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    }
    *lock(&st.gsc.google) = Some(g);
    *lock(&st.gsc.properties) = Some((now_secs(), Ok(properties.clone())));
    let st2 = st.clone();
    tokio::spawn(async move { sync::round(&st2, true).await });
    json_ok(&json!({ "email": key.email, "properties": properties.iter().map(|(u, p)| json!({ "url": u, "permission": p })).collect::<Vec<_>>() }))
}

/// `DELETE /api/gsc/account` — forgets the key; loaded data stays.
pub async fn disconnect(State(st): State<Shared>) -> Response {
    let st2 = st.clone();
    match blocking(move || st2.db.with(|c| c.execute("DELETE FROM google WHERE id = 1", []))).await {
        Ok(Ok(_)) => {
            st.gsc.forget();
            json_ok(&json!({ "ok": true }))
        }
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct PropertyIn {
    #[serde(default)]
    property: String,
}

/// The origin of a site, from its server's manifest.
async fn origin_of(st: &Shared, server: i64, site: &str) -> Result<String, Response> {
    let s = servers::find(st, server).await?;
    let sites = servers::sites_of(st, &s).await.map_err(|e| error(StatusCode::BAD_GATEWAY, &e))?;
    sites
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["manifest"]["id"] == site)
        .and_then(|x| x["manifest"]["origin"].as_str())
        .map(|o| o.trim_end_matches('/').to_owned())
        .filter(|o| !o.is_empty())
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "у сервера нет такого сайта (или в его _site.json нет адреса)"))
}

/// Connects a site to a property, or (`property` empty) turns it off and drops its data; a site
/// turned off keeps an empty row, so that it is not connected again by itself.
pub fn set_property_row(c: &Connection, site: &str, property: &str, origin: &str) -> rusqlite::Result<()> {
    let same = c.query_row("SELECT property FROM sites WHERE site = ?1", [site], |r| r.get::<_, String>(0)).optional()?.is_some_and(|p| p == property);
    if !same {
        for t in ["pages", "queries", "site_days", "site_rows", "inspected", "index_status", "sites"] {
            c.execute(&format!("DELETE FROM {t} WHERE site = ?1"), [site])?;
        }
    }
    c.execute("INSERT INTO sites (site, property, origin) VALUES (?1, ?2, ?3) ON CONFLICT (site) DO UPDATE SET property = ?2, origin = ?3", params![site, property, origin])?;
    Ok(())
}

/// Everything of a server's sites (the server was removed from the admin).
pub fn forget_server(c: &Connection, server: i64) -> rusqlite::Result<()> {
    let like = format!("{server}/%");
    for t in ["pages", "queries", "site_days", "site_rows", "inspected", "index_status", "sites"] {
        c.execute(&format!("DELETE FROM {t} WHERE site LIKE ?1"), [&like])?;
    }
    Ok(())
}

/// `POST /api/gsc/{server}/{site}` `{ property }` — which property the site is ("" — none).
pub async fn set_property(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, body: Bytes) -> Response {
    let input: PropertyIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let key = key_of(server, &site);
    if st.gsc.running(&key).is_some() || st.gsc.running(&format!("{key}#index")).is_some() {
        return error(StatusCode::CONFLICT, "сейчас идёт загрузка данных Google для этого сайта: дождитесь её конца");
    }
    let property = input.property.trim().to_owned();
    let origin = if property.is_empty() {
        String::new()
    } else {
        let Some(g) = st.gsc.google(&st).await else {
            return error(StatusCode::CONFLICT, "сначала подключите Google Search Console (ключ сервисного аккаунта)");
        };
        match st.gsc.properties(&g, true).await {
            Ok(list) if list.iter().any(|(u, _)| *u == property) => {}
            Ok(_) => return error(StatusCode::BAD_REQUEST, "у сервисного аккаунта нет такого ресурса Search Console"),
            Err(e) => return error(StatusCode::BAD_GATEWAY, &e),
        }
        match origin_of(&st, server, &site).await {
            Ok(o) => o,
            Err(r) => return r,
        }
    };
    let (st2, k2, p2) = (st.clone(), key.clone(), property.clone());
    match blocking(move || st2.gsc.store.with(|c| set_property_row(c, &k2, &p2, &origin))).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    }
    st.gsc.changed();
    if !property.is_empty() {
        let st2 = st.clone();
        tokio::spawn(async move { sync::load(&st2, &key).await });
    }
    json_ok(&json!({ "ok": true }))
}

/// `POST /api/gsc/{server}/{site}/sync` — loads the new days now.
pub async fn sync_now(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    let key = key_of(server, &site);
    if st.gsc.running(&key).is_some() {
        return json_ok(&json!({ "started": false, "running": true }));
    }
    let st2 = st.clone();
    tokio::spawn(async move { sync::load(&st2, &key).await });
    json_ok(&json!({ "started": true }))
}

/// `POST /api/gsc/{server}/{site}/index` — asks Google about the pages not asked about lately.
pub async fn inspect_now(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    let key = key_of(server, &site);
    if st.gsc.running(&format!("{key}#index")).is_some() {
        return json_ok(&json!({ "started": false, "running": true }));
    }
    let st2 = st.clone();
    tokio::spawn(async move { sync::inspect(&st2, &key, 600).await });
    json_ok(&json!({ "started": true }))
}

#[derive(Deserialize, Default, Clone)]
pub struct Params {
    pub status: Option<String>,
    pub offset: Option<usize>,
    #[serde(default)]
    pub days: Option<i64>,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub route: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub parts: Option<String>,
    /// the site's event that counts as the goal, for the funnel of «Что улучшить» (the site's own
    /// when none is given)
    #[serde(default)]
    pub goal: Option<String>,
}

impl Params {
    fn cache_key(&self, what: &str, site: &str) -> String {
        format!(
            "{what}|{site}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.status, self.offset, self.days, self.lang, self.country, self.device, self.route, self.path, self.q, self.parts, self.goal
        )
    }
}

/// The site's funnel by page and language from its server, for the days of the report (`from`
/// to `to`, both included) and the visits search brought, to `goal` (the site's own when none).
/// An empty one when the site counts no visits; an error when its server does not answer.
async fn funnel_of(st: &Shared, server: i64, site: &str, (from, to): (i64, i64), goal: Option<&str>) -> Result<report::Funnel, String> {
    let s = crate::servers::find(st, server).await.map_err(|_| "сервер сайта не найден".to_owned())?;
    let enc = |x: &str| percent_encoding::utf8_percent_encode(x, percent_encoding::NON_ALPHANUMERIC).to_string();
    // the site server's `to` is the first second left out
    let mut path = format!("stats?site={}&from={}&to={}&parts=funnel&channel=search&limit=300", enc(site), from * 86_400, (to + 1) * 86_400);
    // an event's id: lower-case letters, digits and `_` (`site-server/README.md`)
    if let Some(g) = goal.filter(|g| !g.is_empty() && g.len() <= 64 && g.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')) {
        path.push_str(&format!("&goal={g}"));
    }
    match crate::servers::call(st, &s, axum::http::Method::GET, &path, "", None).await {
        Ok((axum::http::StatusCode::OK, _, body)) => serde_json::from_slice::<Value>(&body).map(|v| report::Funnel::of(&v)).map_err(|_| "сервер сайта ответил непонятно".to_owned()),
        Ok((code, _, _)) => Err(format!("сервер сайта ответил {}", code.as_u16())),
        Err(_) => Err("сервер сайта не отвечает".to_owned()),
    }
}

/// Runs a report off the async threads, with the site's row and the cache.
async fn reply(st: &Shared, server: i64, site: &str, what: &'static str, p: Params) -> Response {
    let key = key_of(server, site);
    let mut ck = p.cache_key(what, &key);
    // CLI refreshes run in another process. Bound the age of the index cache
    // without an extra database round trip for every filter or page.
    if what == "index" {
        ck.push_str(&format!("|{}", now_secs() / 30));
    }
    // the site's visits (its funnel) change without Search Console's data changing
    if what == "opportunities" {
        ck.push_str(&format!("|{}", now_secs() / 600));
    }
    if let Some(v) = st.gsc.cached(&ck) {
        return json_ok(&*v);
    }
    // what the last SEO check read on each page (titles), for the reports that show it
    let meta = if matches!(what, "opportunities" | "page") { crate::seo::page_meta(st, server, site).await } else { HashMap::new() };
    let changes = if matches!(what, "changes" | "page") { crate::seo::changes(st, server, site).await } else { Vec::new() };
    let generation = st.gsc.generation();
    // the site's own funnel by page, for what to do with pages that search sends people to: on
    // the report's days; one the site's server did not give is said, and the report not kept
    let (mut funnel, mut funnel_error) = (report::Funnel::default(), None);
    if what == "opportunities" {
        let (st2, key2, days) = (st.clone(), key.clone(), p.days.unwrap_or(28));
        let days = blocking(move || st2.gsc.store.read(|c| read_site(c, &key2)?.map_or(Ok(None), |row| report::period(c, &row, days)))).await;
        if let Ok(Ok(Some(days))) = days {
            match funnel_of(st, server, site, days, p.goal.as_deref()).await {
                Ok(f) => funnel = f,
                Err(e) => funnel_error = Some(e),
            }
        }
    }
    let st2 = st.clone();
    let res = blocking(move || {
        st2.gsc.store.read(|c| {
            let Some(row) = read_site(c, &key)? else { return Ok(None) };
            let v = match what {
                "report" => report::report(c, &row, &p)?,
                "opportunities" => report::opportunities(c, &row, &p, &meta, &funnel)?,
                "page" => report::page(c, &row, &p, &meta, &changes)?,
                "index" => report::index(c, &row, &p)?,
                _ => report::changes(c, &row, &changes)?,
            };
            Ok(Some((v, row)))
        })
    })
    .await;
    match res {
        Ok(Ok(Some((mut v, row)))) => {
            v["site"] = site_json(st, &row);
            if let Some(e) = &funnel_error {
                v["funnelError"] = json!(e);
            }
            let v = Arc::new(v);
            // Progress changes during both Search Analytics and URL Inspection.
            if funnel_error.is_none() && st.gsc.running(&key_of(server, site)).is_none() && st.gsc.running(&format!("{server}/{site}#index")).is_none() {
                st.gsc.keep(ck, generation, v.clone());
            }
            json_ok(&*v)
        }
        Ok(Ok(None)) => json_ok(&json!({ "connected": false })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// For the AI helper: the site as Google's data knows it, with a reading of that data.
pub async fn for_ai<T: Send + 'static>(st: &Shared, server: i64, site: &str, f: impl FnOnce(&rusqlite::Connection, &SiteRow) -> rusqlite::Result<T> + Send + 'static) -> Option<T> {
    let (st2, key) = (st.clone(), key_of(server, site));
    blocking(move || {
        st2.gsc.store.read(|c| {
            let Some(row) = read_site(c, &key)? else { return Ok(None) };
            f(c, &row).map(Some)
        })
    })
    .await
    .ok()?
    .ok()?
}

/// `GET /api/gsc/{server}/{site}?days=28&lang=&country=&device=&route=&q=&parts=` — totals,
/// days, pages, queries, countries, devices and languages.
pub async fn report(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, Query(p): Query<Params>) -> Response {
    reply(&st, server, &site, "report", p).await
}

/// `GET /api/gsc/{server}/{site}/opportunities?days=28` — what to do, the biggest gain first.
pub async fn opportunities(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, Query(p): Query<Params>) -> Response {
    reply(&st, server, &site, "opportunities", p).await
}

/// `GET /api/gsc/{server}/{site}/page?path=/de/x/&days=90` — one page.
pub async fn page(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, Query(p): Query<Params>) -> Response {
    if p.path.as_deref().is_none_or(str::is_empty) {
        return error(StatusCode::BAD_REQUEST, "нужен адрес страницы (path)");
    }
    reply(&st, server, &site, "page", p).await
}

/// `GET /api/gsc/{server}/{site}/index` — indexing by language, from Google's inspections.
pub async fn index(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, Query(p): Query<Params>) -> Response {
    reply(&st, server, &site, "index", p).await
}

/// `GET /api/gsc/{server}/{site}/changes` — titles and descriptions changed, and what followed.
pub async fn changes(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    reply(&st, server, &site, "changes", Params::default()).await
}

/// The work that comes back by itself, each kind on its own, so that one slow kind (a site
/// that takes an hour to walk, Google answering slowly) never holds up the others: Search
/// Console's new days and indexing every quarter of an hour (new sites once an hour), the SEO
/// walks due once an hour, the AI helper's round once an hour, the sites' daily look for a new
/// version (`update::sites::daily`), the daily copies of the admin's files (`dbkeep`).
pub fn start(st: Shared) {
    every(st.clone(), "search console: the round", Duration::from_secs(20), Duration::from_secs(15 * 60), |st, tick| async move { sync::round(&st, tick % 4 == 0).await });
    every(st.clone(), "seo: the daily walks", Duration::from_secs(60), Duration::from_secs(3600), |st, _| async move { crate::seo::auto(&st).await });
    every(st.clone(), "site updates: the daily checks", Duration::from_secs(120), Duration::from_secs(3600), |st, _| async move {
        let _ = crate::util::blocking(move || crate::update::sites::daily(&st)).await;
    });
    every(st.clone(), "backups: the daily copies", Duration::from_secs(300), Duration::from_secs(3600), |st, _| async move {
        let _ = crate::util::blocking(move || backups(&st)).await;
    });
    every(st, "ai: the hourly round", Duration::from_secs(90), Duration::from_secs(3600), |st, _| async move { crate::ai::hourly(&st).await });
}

/// Today's copies of the admin's files (`BACKUP_KEEP` of them kept, 7 by default; 0: none).
fn backups(st: &Shared) {
    let keep = crate::dbkeep::keep("BACKUP_KEEP", 7);
    for (name, made) in [("admin.sqlite", st.db.daily_copy(keep)), ("search.sqlite", st.gsc.store.daily_copy(keep))] {
        if let Err(e) = made {
            eprintln!("backups: cannot copy {name}: {e}");
        }
    }
}

/// Runs `job` after `first`, then `pause` after each run ends (its runs never overlap); each run
/// in a task of its own, so that one that fails (a panic) is told of and the next still comes.
fn every<F, Fut>(st: Shared, what: &'static str, first: Duration, pause: Duration, job: F)
where
    F: Fn(Shared, u64) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        tokio::time::sleep(first).await;
        for tick in 0u64.. {
            if let Err(e) = tokio::spawn(job(st.clone(), tick)).await {
                eprintln!("{what} failed: {e}");
            }
            tokio::time::sleep(pause).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days() {
        assert_eq!(day_of("1970-01-01"), Some(0));
        assert_eq!(day_of("2026-12-04"), Some(20_791));
        assert_eq!(date_of(20_791), "2026-12-04");
        assert_eq!(day_of("2024-02-29").map(date_of).as_deref(), Some("2024-02-29"));
        assert_eq!(day_of("2026-13-01"), None);
    }

    #[test]
    fn paths() {
        let r = SiteRow { langs: vec!["en".into(), "de".into(), "zh-tw".into()], default_lang: "en".into(), origin: "https://x.com".into(), ..Default::default() };
        assert_eq!(r.split("/de/compress-pdf/"), ("de".into(), "/compress-pdf/".into()));
        assert_eq!(r.split("/de/"), ("de".into(), "/".into()));
        assert_eq!(r.split("/zh-tw/a/"), ("zh-tw".into(), "/a/".into()));
        assert_eq!(r.split("/compress-pdf/"), ("en".into(), "/compress-pdf/".into()));
        assert_eq!(r.split("/en/x/"), ("en".into(), "/en/x/".into()));
        assert_eq!(r.url("/a/"), "https://x.com/a/");
    }

    #[test]
    fn reports_read_side_by_side() {
        let dir = std::env::temp_dir().join(format!("webadmin-readers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir.join("search.sqlite")).unwrap();
        store.with(|c| c.execute("INSERT INTO site_days (site, day, clicks, impressions, pos) VALUES ('1/a', 1, 2, 3, 4.0)", [])).unwrap();
        let count = |c: &mut Connection| c.query_row("SELECT COUNT(*) FROM site_days", [], |r| r.get::<_, i64>(0));
        // a report reading while others read: each on a connection of its own (with one, the
        // second would wait for the first for ever)
        let n = store.read(|_| store.read(|_| store.read(|_| store.read(|c| count(c))))).unwrap();
        assert_eq!(n, 1);
        // all of them busy: the next one waits for one of them
        std::thread::scope(|s| {
            let held = store.read.iter().map(|r| r.lock().unwrap()).collect::<Vec<_>>();
            let waiting = s.spawn(|| store.read(|c| count(c)).unwrap());
            std::thread::sleep(Duration::from_millis(50));
            assert!(!waiting.is_finished());
            drop(held);
            assert_eq!(waiting.join().unwrap(), 1);
        });
        // a reader cannot write
        assert!(store.read(|c| c.execute("DELETE FROM site_days", [])).is_err());
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod flow_tests;
