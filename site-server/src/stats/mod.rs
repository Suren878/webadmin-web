//! The sites' own visit counter (in place of an outside analytics service).
//!
//! The page sends small beacons to `POST /api/e` on its own site (kit/src/analytics.js): a page
//! view, an event (a file chosen, a tool used, a file saved), when the reader leaves a page, how
//! long it was in front of them and how far they scrolled, and once per page load how fast it was
//! on their device (Core Web Vitals). No cookie is set.
//!
//! A visitor is a random number the page keeps in the browser's local storage (no cookie; a new
//! one after 13 months, and in Safari after 7 days without a visit, when Safari erases it),
//! stored as its hash with the site: so a returning visitor is known, and
//! each visit has its number (first, second…). Where the page can not keep it, the visitor is
//! `SHA-256(salt of the day, site, shortened IP, User-Agent)`: the salt is random, changes every
//! UTC day and is forgotten after a day. Neither the IP nor the User-Agent is stored, only the
//! coarse browser, system and kind of device, and the country (`geo.rs`).
//! A visit (session) ends after 30 minutes without activity; what a page still open sends later
//! (an event, the time on the page, a page view without a new load) goes on with it for up to
//! six hours, and only a new page load after the silence starts a new visit.
//!
//! Writes go through a channel to one thread that saves them in batches; the reports read through
//! their own connection (`query.rs`), for the admin.

pub mod bots;
pub mod geo;
mod ip;
mod query;
mod retention;
pub mod zone;
pub mod sources;
pub mod ua;

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{
    body::to_bytes,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

use crate::{
    AppState, Shared,
    articles::Answer,
    manifest::{Manifest, Route},
};

pub use query::{Query, report};

const SCHEMA: &str = include_str!("schema.sql");
/// A visit ends after this long without activity.
pub const SESSION_IDLE: i64 = 30 * 60;
/// What a page still open sends after the silence (an event, the time on the page, a page view
/// that is not a new page load) goes on with the visitor's last visit if it ended no longer ago
/// than this: a reader back at a tab left open is still on the visit that brought them.
pub const CONTINUE: i64 = 6 * 3600;
/// Beacons per minute from one network (/24 or /64) to one site before the rest are dropped.
const RATE: u32 = 120;
/// Visits going on at once, on all the sites together (usually under a kilobyte each). Past it a
/// new visitor is not counted until older visits end: what makes that many at once is a flood of
/// made-up visitors (a new number or User-Agent in each beacon), not people.
const MAX_SESSIONS: usize = 100_000;
const MAX_QUEUE: usize = 50_000;
const MAX_BODY: usize = 4096;

// ---------------------------------------------------------------- rows

struct HitRow {
    id: i64,
    session: i64,
    visitor: i64,
    site: String,
    ts: i64,
    kind: i64,
    page: String,
    lang: String,
    name: String,
    detail: String,
}

/// How fast one page load was on the reader's device: milliseconds, CLS ×1000; `None` not measured.
struct VitalRow {
    id: i64,
    site: String,
    ts: i64,
    page: String,
    lang: String,
    device: String,
    /// LCP, INP, CLS ×1000, FCP, TTFB
    m: [Option<i64>; 5],
}

#[derive(Clone)]
struct Session {
    id: i64,
    site: String,
    visitor: i64,
    started: i64,
    ended: i64,
    pageviews: i64,
    events: i64,
    engaged: i64,
    entry: String,
    entry_lang: String,
    exit: String,
    exit_lang: String,
    referrer: String,
    utm: [String; 3],
    country: String,
    device: String,
    browser: String,
    os: String,
    /// This visitor's visit number (1: the first), 0 when the visitor has no number.
    visit_no: i64,
    /// The events of the visit, comma-separated.
    actions: String,
    /// The last page views of this visit, for the time spent on them.
    recent: Vec<Viewed>,
}

/// A page view of a visit: its hit, the page and language, and when it was.
#[derive(Clone)]
struct Viewed {
    hit: i64,
    page: String,
    lang: String,
    at: i64,
}

/// The columns of a visit, as [`session_row`] reads them.
const SESSION_COLS: &str = "id, site, visitor, started, ended, pageviews, events, engaged, entry, entry_lang, exit, exit_lang, \
                            referrer, utm_source, utm_medium, utm_campaign, country, device, browser, os, visit_no, actions";

fn session_row(r: &rusqlite::Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: r.get(0)?,
        site: r.get(1)?,
        visitor: r.get(2)?,
        started: r.get(3)?,
        ended: r.get(4)?,
        pageviews: r.get(5)?,
        events: r.get(6)?,
        engaged: r.get(7)?,
        entry: r.get(8)?,
        entry_lang: r.get(9)?,
        exit: r.get(10)?,
        exit_lang: r.get(11)?,
        referrer: r.get(12)?,
        utm: [r.get(13)?, r.get(14)?, r.get(15)?],
        country: r.get(16)?,
        device: r.get(17)?,
        browser: r.get(18)?,
        os: r.get(19)?,
        visit_no: r.get(20)?,
        actions: r.get(21)?,
        recent: Vec::new(),
    })
}

/// The last page views of a saved visit (pages that are not there too), oldest first.
fn recent_views(c: &Connection, session: i64) -> rusqlite::Result<Vec<Viewed>> {
    let mut q = c.prepare_cached("SELECT id, page, lang, ts FROM hits WHERE session = ?1 AND kind IN (0, 2) ORDER BY ts DESC, id DESC LIMIT 8")?;
    let mut v = q
        .query_map([session], |r| Ok(Viewed { hit: r.get(0)?, page: r.get(1)?, lang: r.get(2)?, at: r.get(3)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    v.reverse();
    Ok(v)
}

enum Op {
    Hit(HitRow),
    Vital(VitalRow),
    /// A known robot read a page: (site, day, robot, page, language).
    Bot(String, i64, &'static str, String, String),
    Engage { hit: i64, secs: i64, scroll: i64 },
    Session(Box<Session>),
    Salt(i64, [u8; 16]),
    /// A visit of a numbered visitor began.
    User { site: String, id: i64, ts: i64 },
    /// Removes salts before this day and visits started before this time.
    Prune { day: i64, before: Option<i64> },
    Flush(SyncSender<()>),
}

struct Live {
    day: i64,
    salt: [u8; 16],
    /// Yesterday's salt: a visit that started before midnight goes on after it.
    previous: Option<[u8; 16]>,
    sessions: HashMap<(String, i64), Session>,
    /// `(network, site)` → (minute, beacons in it)
    rate: HashMap<(Vec<u8>, String), (i64, u32)>,
    swept: i64,
    /// Visits of numbered visitors seen since the start (what the database may not have yet).
    users: HashMap<(String, i64), i64>,
}

pub struct Stats {
    /// Boxed: the queue takes the room of all its places at once, 8 bytes and a mark each.
    tx: SyncSender<Box<Op>>,
    live: Mutex<Live>,
    /// Connections for the reports: one for the period's set-up and the period before, one for
    /// the visits and one for the page views, which are read at the same time.
    read: [Mutex<Connection>; 3],
    /// For looking up a returning visitor while a beacon is taken.
    lookup: Mutex<Connection>,
    /// Recent reports by their query, with when they were made.
    cache: Mutex<HashMap<String, (Instant, std::sync::Arc<serde_json::Value>)>>,
    geo: Arc<geo::Geo>,
    next_hit: AtomicI64,
    /// Beacons dropped because the queue was full.
    pub dropped: AtomicU64,
    /// Visits are kept this many days (0: for ever).
    keep_days: i64,
    /// Which headers tell the client's address (`CLIENT_IP`, see `ip.rs`).
    client_ip: ip::Mode,
    /// [`MAX_SESSIONS`], smaller in tests.
    max_sessions: usize,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).expect("system random");
    b
}

/// The tables of `visits.sqlite` (`dbkeep`): raise `version` with a change of them.
pub const TABLES: crate::dbkeep::Schema = crate::dbkeep::Schema { name: "visits", version: 1, read_by: 1 };

fn open_conn(path: &Path) -> rusqlite::Result<Connection> {
    tune(Connection::open(path)?)
}

fn tune(c: Connection) -> rusqlite::Result<Connection> {
    c.busy_timeout(Duration::from_secs(5))?;
    c.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
    c.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(c)
}

impl Stats {
    /// `geo`: where the countries come from (see `geo.rs`).
    pub fn open(path: &Path, geo: geo::Source, keep_days: i64) -> Result<Self, String> {
        let client_ip = ip::Mode::parse(std::env::var("CLIENT_IP").ok().as_deref())?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let err = |e: rusqlite::Error| format!("{}: {e}", path.display());
        // a copy before its tables change; never the tables of a newer server (`dbkeep`)
        let writer = tune(crate::dbkeep::open(path, &TABLES, false)?).map_err(err)?;
        // a file of another counter (an older one kept its own `hits`): not ours to change
        let cols: Vec<String> = writer.prepare("SELECT name FROM pragma_table_info('hits')").and_then(|mut q| q.query_map([], |r| r.get(0))?.collect()).map_err(err)?;
        if !cols.is_empty() && !cols.iter().any(|c| c == "session") {
            return Err(format!("{} holds visits of an older counter; set STATS_DB to another file", path.display()));
        }
        writer.execute_batch(SCHEMA).map_err(err)?;
        // files made before visitor numbers
        let cols: Vec<String> = writer.prepare("SELECT name FROM pragma_table_info('sessions')").and_then(|mut q| q.query_map([], |r| r.get(0))?.collect()).map_err(err)?;
        for (col, def) in [("visit_no", "INTEGER NOT NULL DEFAULT 0"), ("actions", "TEXT NOT NULL DEFAULT ''")] {
            if !cols.iter().any(|c| c == col) {
                writer.execute_batch(&format!("ALTER TABLE sessions ADD COLUMN {col} {def}")).map_err(err)?;
            }
        }
        crate::dbkeep::stamp(&writer, &TABLES).map_err(err)?;
        let reader = || -> Result<Mutex<Connection>, String> {
            let c = open_conn(path).map_err(err)?;
            c.pragma_update(None, "query_only", "ON").map_err(err)?;
            Ok(Mutex::new(c))
        };
        let read = [reader()?, reader()?, reader()?];
        let lookup = reader()?;

        let day = now().div_euclid(86_400);
        let salt_of = |d: i64| -> rusqlite::Result<Option<[u8; 16]>> {
            let v: Option<Vec<u8>> = writer.query_row("SELECT salt FROM salts WHERE day = ?1", [d], |r| r.get(0)).optional()?;
            Ok(v.and_then(|v| v.try_into().ok()))
        };
        let salt = match salt_of(day).map_err(err)? {
            Some(s) => s,
            None => {
                let s = random::<16>();
                writer.execute("INSERT OR REPLACE INTO salts (day, salt) VALUES (?1, ?2)", params![day, s.as_slice()]).map_err(err)?;
                s
            }
        };
        let previous = salt_of(day - 1).map_err(err)?;
        writer.execute("DELETE FROM salts WHERE day < ?1", [day - 1]).map_err(err)?;

        // visits still going on when the server stopped go on, with their last page views (for
        // the time the readers spend on them)
        let mut sessions = HashMap::new();
        {
            let mut q = writer.prepare(&format!("SELECT {SESSION_COLS} FROM sessions WHERE ended >= ?1")).map_err(err)?;
            let rows = q.query_map([now() - SESSION_IDLE], session_row).map_err(err)?;
            for s in rows {
                let mut s = s.map_err(err)?;
                s.recent = recent_views(&writer, s.id).map_err(err)?;
                sessions.insert((s.site.clone(), s.visitor), s);
            }
        }
        let next_hit: i64 = writer.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM hits", [], |r| r.get(0)).map_err(err)?;
        writer.execute_batch("PRAGMA optimize;").map_err(err)?;

        let geo = Arc::new(geo::Geo::new(geo));
        geo.keep();

        let (tx, rx) = mpsc::sync_channel(MAX_QUEUE);
        std::thread::Builder::new()
            .name("stats-writer".into())
            .spawn(move || write_loop(writer, rx))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            live: Mutex::new(Live { day, salt, previous, sessions, rate: HashMap::new(), swept: now(), users: HashMap::new() }),
            read,
            lookup,
            cache: Mutex::new(HashMap::new()),
            geo,
            next_hit: AtomicI64::new(next_hit),
            dropped: AtomicU64::new(0),
            keep_days,
            client_ip,
            max_sessions: MAX_SESSIONS,
        })
    }

    fn send(&self, op: Op) {
        queue(&self.tx, &self.dropped, op);
    }

    /// Waits until everything sent so far is saved (at shutdown, and in tests).
    pub fn flush(&self) {
        let (ack, done) = mpsc::sync_channel(1);
        if self.tx.send(Box::new(Op::Flush(ack))).is_ok() {
            let _ = done.recv_timeout(Duration::from_secs(10));
        }
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Blocking: one of the reports' connections.
    pub fn with_read<R>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<R>) -> rusqlite::Result<R> {
        let c = self.read[0].lock().unwrap_or_else(|e| e.into_inner());
        f(&c)
    }

    /// A report made in the last moments for the same query: for a period that goes on until
    /// now, 20 seconds; for one in the past, 10 minutes.
    fn cached(&self, key: &str, live: bool) -> Option<std::sync::Arc<serde_json::Value>> {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let (at, v) = cache.get(key)?;
        (at.elapsed() < Duration::from_secs(if live { 20 } else { 600 })).then(|| v.clone())
    }

    fn remember(&self, key: String, v: std::sync::Arc<serde_json::Value>) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= 64
            && let Some(oldest) = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone())
        {
            cache.remove(&oldest);
        }
        cache.insert(key, (Instant::now(), v));
    }

    /// Where countries come from now: `"dbip"`, `"file"`, or `None` (no database yet).
    pub fn geo_kind(&self) -> Option<&'static str> {
        self.geo.kind()
    }

    /// Visitors active in the last five minutes on `site`, with the pages they are on and the
    /// countries they are in.
    pub fn live(&self, site: &str) -> (usize, Vec<(String, String, usize)>, Vec<(String, usize)>) {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let since = now() - 300;
        let mut visitors = std::collections::HashSet::new();
        let mut pages: HashMap<(String, String), usize> = HashMap::new();
        let mut countries: HashMap<String, usize> = HashMap::new();
        for s in live.sessions.values().filter(|s| s.site == site && s.ended >= since) {
            if visitors.insert(s.visitor) {
                *countries.entry(s.country.clone()).or_default() += 1;
            }
            *pages.entry((s.exit.clone(), s.exit_lang.clone())).or_default() += 1;
        }
        let mut countries: Vec<_> = countries.into_iter().collect();
        countries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut pages: Vec<_> = pages.into_iter().map(|((p, l), n)| (p, l, n)).collect();
        pages.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        (visitors.len(), pages, countries)
    }

    /// The number of a numbered visitor's new visit: 1 for the first.
    fn visit_number(&self, seen: &mut HashMap<(String, i64), i64>, site: &str, id: i64, now: i64) -> i64 {
        let key = (site.to_owned(), id);
        let before = match seen.get(&key) {
            Some(n) => *n,
            None => self
                .lookup
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .query_row("SELECT visits FROM users WHERE site = ?1 AND id = ?2", params![site, id], |r| r.get::<_, i64>(0))
                .optional()
                .ok()
                .flatten()
                .unwrap_or(0),
        };
        if seen.len() >= 200_000 {
            // the saved counts are at most half a second behind
            seen.clear();
        }
        seen.insert(key, before + 1);
        self.send(Op::User { site: site.to_owned(), id, ts: now });
        before + 1
    }

    /// The visitor's last visit on `site` as saved (one no longer kept in memory), with its last
    /// page views; `visitors`: the visitor's ids, today's first. Blocking.
    fn last_visit(&self, site: &str, visitors: &[i64]) -> Option<Session> {
        let c = self.lookup.lock().unwrap_or_else(|e| e.into_inner());
        let (a, b) = (visitors[0], visitors.get(1).copied().unwrap_or(visitors[0]));
        let found = (|| -> rusqlite::Result<Option<Session>> {
            let sql = format!("SELECT {SESSION_COLS} FROM sessions WHERE visitor IN (?2, ?3) AND site = ?1 ORDER BY ended DESC LIMIT 1");
            let Some(mut s) = c.prepare_cached(&sql)?.query_row(params![site, a, b], session_row).optional()? else { return Ok(None) };
            s.recent = recent_views(&c, s.id)?;
            Ok(Some(s))
        })();
        found.unwrap_or_else(|e| {
            eprintln!("stats: could not read a visitor's last visit: {e}");
            None
        })
    }

    /// `cloudflare`: Cloudflare is in front, so its `CF-IPCountry` is its own and not the client's.
    fn country(&self, ip: Option<IpAddr>, headers: &HeaderMap, cloudflare: bool) -> String {
        let from_header = headers
            .get("cf-ipcountry")
            .filter(|_| cloudflare)
            .and_then(|v| v.to_str().ok())
            .filter(|v| v.len() == 2 && v.bytes().all(|b| b.is_ascii_alphabetic()) && *v != "XX" && *v != "T1")
            .map(str::to_ascii_uppercase);
        if let Some(c) = from_header {
            return c;
        }
        ip.map(|ip| self.geo.country(ip)).unwrap_or_default()
    }
}

/// A beacon's row is dropped when the writer is that far behind; what keeps the counter right
/// waits for room instead: a lost salt would make another one for the same day after a restart
/// (every visitor of the day counted twice), a lost prune would keep old rows.
fn queue(tx: &SyncSender<Box<Op>>, dropped: &AtomicU64, op: Op) {
    if matches!(op, Op::Salt(..) | Op::Prune { .. }) {
        let _ = tx.send(Box::new(op));
    } else if let Err(TrySendError::Full(_)) = tx.try_send(Box::new(op)) {
        dropped.fetch_add(1, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------- the writer

#[derive(Default)]
struct Batch {
    hits: Vec<HitRow>,
    vitals: Vec<VitalRow>,
    bots: HashMap<(String, i64, &'static str, String, String), i64>,
    engaged: Vec<(i64, i64, i64)>,
    sessions: HashMap<i64, Box<Session>>,
    salts: Vec<(i64, [u8; 16])>,
    users: Vec<(String, i64, i64)>,
    prune: Vec<(i64, Option<i64>)>,
    acks: Vec<SyncSender<()>>,
    ops: usize,
}

impl Batch {
    fn add(&mut self, op: Op) {
        self.ops += 1;
        match op {
            Op::Hit(h) => self.hits.push(h),
            Op::Vital(v) => self.vitals.push(v),
            Op::Bot(site, day, bot, page, lang) => *self.bots.entry((site, day, bot, page, lang)).or_default() += 1,
            Op::Engage { hit, secs, scroll } => self.engaged.push((hit, secs, scroll)),
            Op::Session(s) => {
                self.sessions.insert(s.id, s);
            }
            Op::Salt(d, s) => self.salts.push((d, s)),
            Op::User { site, id, ts } => self.users.push((site, id, ts)),
            Op::Prune { day, before } => self.prune.push((day, before)),
            Op::Flush(ack) => self.acks.push(ack),
        }
    }
}

fn write_loop(mut conn: Connection, rx: Receiver<Box<Op>>) {
    while let Ok(first) = rx.recv() {
        let mut batch = Batch::default();
        batch.add(*first);
        let until = Instant::now() + Duration::from_millis(500);
        while batch.ops < 2000 && batch.acks.is_empty() {
            match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(op) => batch.add(*op),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if let Err(e) = save(&mut conn, &batch) {
            eprintln!("stats: could not save {} changes: {e}", batch.ops);
        }
        for ack in batch.acks {
            let _ = ack.send(());
        }
    }
}

fn save(conn: &mut Connection, b: &Batch) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    {
        let mut q = tx.prepare_cached(
            "INSERT OR IGNORE INTO hits (id, session, visitor, site, ts, kind, page, lang, name, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for h in &b.hits {
            q.execute(params![h.id, h.session, h.visitor, h.site, h.ts, h.kind, h.page, h.lang, h.name, h.detail])?;
        }
        let mut q = tx.prepare_cached(
            "INSERT OR IGNORE INTO vitals (id, site, ts, page, lang, device, lcp, inp, cls, fcp, ttfb) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )?;
        for v in &b.vitals {
            q.execute(params![v.id, v.site, v.ts, v.page, v.lang, v.device, v.m[0], v.m[1], v.m[2], v.m[3], v.m[4]])?;
        }
        let mut q = tx.prepare_cached(
            "INSERT INTO bots (site, day, bot, page, lang, hits) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (site, day, bot, page, lang) DO UPDATE SET hits = hits + excluded.hits",
        )?;
        for ((site, day, bot, page, lang), n) in &b.bots {
            q.execute(params![site, day, bot, page, lang, n])?;
        }
        let mut q = tx.prepare_cached("UPDATE hits SET engaged = engaged + ?2, scroll = MAX(scroll, ?3) WHERE id = ?1")?;
        for (hit, secs, scroll) in &b.engaged {
            q.execute(params![hit, secs, scroll])?;
        }
        let mut q = tx.prepare_cached(
            "INSERT INTO sessions (id, site, visitor, started, ended, pageviews, events, engaged, entry, entry_lang, exit, exit_lang, \
             referrer, utm_source, utm_medium, utm_campaign, country, device, browser, os, visit_no, actions) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22) \
             ON CONFLICT (id) DO UPDATE SET ended = excluded.ended, pageviews = excluded.pageviews, events = excluded.events, \
             engaged = excluded.engaged, exit = excluded.exit, exit_lang = excluded.exit_lang, actions = excluded.actions",
        )?;
        for s in b.sessions.values() {
            q.execute(params![
                s.id, s.site, s.visitor, s.started, s.ended, s.pageviews, s.events, s.engaged, s.entry, s.entry_lang, s.exit,
                s.exit_lang, s.referrer, s.utm[0], s.utm[1], s.utm[2], s.country, s.device, s.browser, s.os, s.visit_no, s.actions
            ])?;
        }
        let mut q = tx.prepare_cached(
            "INSERT INTO users (site, id, first, last, visits) VALUES (?1, ?2, ?3, ?3, 1) \
             ON CONFLICT (site, id) DO UPDATE SET last = excluded.last, visits = visits + 1",
        )?;
        for (site, id, ts) in &b.users {
            q.execute(params![site, id, ts])?;
        }
        for (day, salt) in &b.salts {
            tx.execute("INSERT OR REPLACE INTO salts (day, salt) VALUES (?1, ?2)", params![day, salt.as_slice()])?;
        }
        for (day, before) in &b.prune {
            tx.execute("DELETE FROM salts WHERE day < ?1", [day])?;
            if let Some(t) = before {
                tx.execute("DELETE FROM hits WHERE ts < ?1", [t])?;
                tx.execute("DELETE FROM vitals WHERE ts < ?1", [t])?;
                tx.execute("DELETE FROM bots WHERE day < ?1", [t.div_euclid(86_400)])?;
                tx.execute("DELETE FROM sessions WHERE started < ?1", [t])?;
                tx.execute("DELETE FROM users WHERE last < ?1", [t])?;
            }
        }
    }
    tx.commit()
}

// ---------------------------------------------------------------- collecting

#[derive(Deserialize)]
struct Beacon {
    /// `p` page view, `e` event, `x` leaving a page, `v` how fast the page load was.
    t: String,
    /// `location.pathname`
    u: String,
    /// `document.referrer`, with the first page view of a page load.
    #[serde(default)]
    r: Option<String>,
    /// `1` on a page view in a page already loaded (a single-page app's navigation, a page
    /// brought back from the back/forward cache): not a new page load. Older scripts did not
    /// send it.
    #[serde(default)]
    c: Option<u8>,
    /// `screen.width`
    #[serde(default)]
    w: Option<u32>,
    /// the screen takes touches
    #[serde(default)]
    m: Option<u8>,
    /// the page address's `utm_*` parameters (`utm_source=x&utm_medium=y`)
    #[serde(default)]
    q: Option<String>,
    /// event name and detail (the tool, a language)
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    d: Option<String>,
    /// the visitor's number from the browser's local storage
    #[serde(default)]
    v: Option<String>,
    /// seconds the page was in front of the reader, and how far down they scrolled (%)
    #[serde(default)]
    s: Option<i64>,
    #[serde(default)]
    y: Option<i64>,
    /// Core Web Vitals of the page load (`t: "v"`): LCP, INP, FCP, TTFB in milliseconds, CLS
    #[serde(default)]
    lcp: Option<f64>,
    #[serde(default)]
    inp: Option<f64>,
    #[serde(default)]
    cls: Option<f64>,
    #[serde(default)]
    fcp: Option<f64>,
    #[serde(default)]
    ttfb: Option<f64>,
}

/// A measurement from a page: a finite number within what a browser can report.
fn measured(v: Option<f64>, scale: f64, max: f64) -> Option<i64> {
    v.filter(|v| v.is_finite() && *v >= 0.0 && *v <= max).map(|v| (v * scale).round() as i64)
}

/// IPv4 without its last byte, IPv6 to /64: a network, not a device.
fn network(ip: Option<IpAddr>) -> (Vec<u8>, Option<IpAddr>) {
    match ip {
        Some(IpAddr::V4(v4)) => {
            let mut o = v4.octets();
            o[3] = 0;
            (o.to_vec(), Some(IpAddr::from(o)))
        }
        Some(IpAddr::V6(v6)) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return network(Some(IpAddr::V4(v4)));
            }
            let mut o = v6.octets();
            o[8..].fill(0);
            (o.to_vec(), Some(IpAddr::from(o)))
        }
        None => (Vec::new(), None),
    }
}

/// A numbered visitor: the hash of the page's random number with the site (never the number).
fn user_id(site: &str, number: &str) -> Option<i64> {
    let ok = (8..=64).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok {
        return None;
    }
    let d = digest(&SHA256, format!("user\0{site}\0{number}").as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&d.as_ref()[..8]);
    Some((u64::from_be_bytes(b) >> 1) as i64)
}

fn visitor_id(salt: &[u8; 16], site: &str, net: &[u8], ua: &str) -> i64 {
    let mut input = Vec::with_capacity(16 + site.len() + net.len() + ua.len() + 3);
    input.extend_from_slice(salt);
    for part in [site.as_bytes(), net, ua.as_bytes()] {
        input.push(0);
        input.extend_from_slice(part);
    }
    let d = digest(&SHA256, &input);
    let mut b = [0u8; 8];
    b.copy_from_slice(&d.as_ref()[..8]);
    (u64::from_be_bytes(b) >> 1) as i64
}

/// A path as stored: no query or fragment, a sane length and characters.
fn clean_path(u: &str) -> Option<String> {
    let p = u.split(['?', '#']).next().unwrap_or("");
    (p.starts_with('/') && !p.starts_with("//") && p.len() <= 300 && !p.chars().any(|c| c.is_control() || c.is_whitespace()))
        .then(|| p.to_owned())
}

fn clean_text(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_owned()
}

/// `utm_source`, `utm_medium`, `utm_campaign` from `a=b&c=d`.
fn utm(q: &str) -> [String; 3] {
    let mut out: [String; 3] = Default::default();
    for kv in q.trim_start_matches('?').split('&') {
        let Some((k, v)) = kv.split_once('=') else { continue };
        let i = match k {
            "utm_source" => 0,
            "utm_medium" => 1,
            "utm_campaign" => 2,
            _ => continue,
        };
        let v = percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned();
        out[i] = clean_text(&v, 100);
    }
    out
}

/// The page exists on the site: asked for, it answers 200. A file of the build; or an article or
/// list page as the server answers it (`articles::answer`), so a removed or renamed article, a
/// draft, a language the article has no text in and `/guides/page/999/` are not pages. A page a
/// reader has just loaded is in the pages already made, and the database is read only for the
/// rest. Blocking: it may wait for the articles' database.
fn page_exists(st: &AppState, idx: usize, m: Option<&Manifest>, path: &str) -> bool {
    let site = &st.sites[idx];
    let rel = path.trim_start_matches('/');
    if rel.split('/').any(|seg| seg == ".." || seg.starts_with('_')) {
        return false;
    }
    let file = site.dir.join(rel);
    let found = if path.ends_with('/') {
        file.join("index.html").is_file()
    } else {
        file.is_file() || site.dir.join(format!("{rel}.html")).is_file()
    };
    if found {
        return true;
    }
    let Some(m) = m else { return false };
    matches!(m.route(path), Some(Route::Article { canonical: true, .. } | Route::List { .. }))
        && matches!(crate::articles::answer(st, idx, m, path, ""), Answer::Page(p) if p.status == 200)
}

/// A page was served: when a known robot asked for it, counts that (see `bots.rs`).
pub fn robot(st: &AppState, headers: &HeaderMap, path: &str) {
    let Some(stats) = &st.stats else { return };
    let Some(bot) = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).and_then(bots::of) else { return };
    let Some(path) = clean_path(path) else { return };
    let site = st.site_for(headers);
    let manifest = site.manifest.get().ok();
    let key = manifest.as_deref().map_or_else(|| if site.host.is_empty() { "site".to_owned() } else { site.host.clone() }, |m| m.id.clone());
    let (lang, page) = match manifest.as_deref() {
        Some(m) => {
            let (l, rest) = m.split_lang(&path);
            (l.code.clone(), rest.to_owned())
        }
        None => (String::new(), path),
    };
    stats.send(Op::Bot(key, now().div_euclid(86_400), bot, page, lang));
}

fn no_content() -> Response {
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// `POST /api/e` — one beacon from a page of this site. Always 204 (also when it is not counted),
/// 400 when it is not a beacon at all.
/// `GET /api/e.js` — the counter's part in the browser (`client.js`), the same for every site;
/// an empty script with the counter off, so the pages' tag still finds something.
pub async fn client(State(st): State<Shared>) -> Response {
    let body = if st.stats.is_some() { include_str!("client.js") } else { "" };
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=3600")], body).into_response()
}

pub async fn collect(State(st): State<Shared>, req: Request) -> Response {
    if st.stats.is_none() {
        return no_content();
    }
    let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let (parts, body) = req.into_parts();
    let Ok(body) = to_bytes(body, MAX_BODY).await else { return StatusCode::PAYLOAD_TOO_LARGE.into_response() };
    let Ok(b) = serde_json::from_slice::<Beacon>(&body) else { return StatusCode::BAD_REQUEST.into_response() };
    let at = now();
    // off the async threads: whether the page exists may wait for the articles' database
    let _ = tokio::task::spawn_blocking(move || {
        if let Some(stats) = &st.stats {
            take(&st, stats, &parts.headers, peer, b, at);
        }
    })
    .await;
    no_content()
}

/// The site a beacon is counted for: the one its `Host` (or `X-Forwarded-Host`) names, when the
/// page that sent it is on that site. Not counted: a beacon sent by another website
/// (`Sec-Fetch-Site: cross-site`, or an `Origin` that is not this site's host, `www.` or not), and
/// one for a host this server does not serve (its pages are still served, as the first site's).
/// A beacon with neither header (an older browser) is counted, and so is `Origin: null` (a page
/// with `Referrer-Policy: no-referrer` sends it). The one-site `STATIC_DIR` server takes any host,
/// and a host of this computer is the first site, as for its pages (local development).
fn beacon_site(st: &AppState, headers: &HeaderMap) -> Option<usize> {
    if headers.get("sec-fetch-site").is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"cross-site")) {
        return None;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(crate::sites::normalize_host).unwrap_or_default();
    let any_host = st.sites.len() == 1 && st.sites[0].host.is_empty();
    let idx = st.named_site(headers).or_else(|| (any_host || crate::sites::is_local_host(&host)).then_some(0))?;
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin.to_str().ok()?.trim();
        if origin != "null" {
            let rest = origin.split_once("://").map(|(_, r)| r)?;
            let from = crate::sites::normalize_host(rest.split('/').next().unwrap_or(""));
            let ours = crate::sites::same_host(&st.sites[idx].host, &from) || crate::sites::same_host(&host, &from);
            if !ours {
                return None;
            }
        }
    }
    Some(idx)
}

fn take(st: &AppState, stats: &Stats, headers: &HeaderMap, peer: Option<SocketAddr>, b: Beacon, now: i64) {
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    if ua::is_bot(ua, headers) {
        return;
    }
    let Some(idx) = beacon_site(st, headers) else { return };
    let Some(path) = clean_path(&b.u) else { return };
    let site = &st.sites[idx];
    let manifest = site.manifest.get().ok();
    let m = manifest.as_deref();
    match b.t.as_str() {
        "p" | "x" | "v" => {}
        // only what the site says it counts (`stats` in its settings)
        "e" if crate::manifest::accepts(m, b.n.as_deref().unwrap_or("")) => {}
        _ => return,
    }
    let key = m.map_or_else(|| if site.host.is_empty() { "site".to_owned() } else { site.host.clone() }, |m| m.id.clone());
    let client = ip::client(stats.client_ip, headers, peer);
    let (net, ip_for_geo) = network(client.ip);
    // first the limit, so a flood never reaches the files and the articles' database
    {
        let mut live = stats.live.lock().unwrap_or_else(|e| e.into_inner());
        let count = live.rate.entry((net.clone(), key.clone())).or_insert((now / 60, 0));
        if count.0 != now / 60 {
            *count = (now / 60, 0);
        }
        count.1 += 1;
        if count.1 > RATE {
            return;
        }
    }
    // files and articles are looked at without the lock
    let exists = page_exists(st, idx, m, &path);
    let (lang, page) = match m {
        Some(m) if exists => {
            let (l, rest) = m.split_lang(&path);
            (l.code.clone(), rest.to_owned())
        }
        _ => (String::new(), path.clone()),
    };
    // this site's own addresses (a link from another site of this server is a link like any other)
    let own: Vec<String> = [site.host.clone()].into_iter().chain(headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(crate::sites::normalize_host)).collect();

    let mut live = stats.live.lock().unwrap_or_else(|e| e.into_inner());
    let live = &mut *live;

    // a new day: a new salt, yesterday's kept for visits that go on past midnight
    let day = now.div_euclid(86_400);
    if day != live.day {
        live.previous = if day == live.day + 1 { Some(live.salt) } else { None };
        live.salt = random::<16>();
        live.day = day;
        stats.send(Op::Salt(day, live.salt));
        let before = (stats.keep_days > 0).then(|| now - stats.keep_days * 86_400);
        stats.send(Op::Prune { day: day - 1, before });
    }
    if now - live.swept >= 60 {
        live.sessions.retain(|_, s| now - s.ended < SESSION_IDLE);
        live.rate.retain(|_, (minute, _)| *minute == now / 60);
        live.swept = now;
        if live.sessions.len() >= stats.max_sessions {
            eprintln!("stats: {} visits going on, the most kept: new visitors are not counted", live.sessions.len());
        }
    }

    let user = b.v.as_deref().and_then(|v| user_id(&key, v));
    let visitor = user.unwrap_or_else(|| visitor_id(&live.salt, &key, &net, ua));
    // the visitor's ids: today's, and yesterday's for one without a number (a visit goes on past
    // midnight)
    let mut ids = vec![visitor];
    if user.is_none()
        && let Some(prev) = live.previous
    {
        ids.push(visitor_id(&prev, &key, &net, ua));
    }
    let mut skey = (key.clone(), visitor);
    if let Some(&old) = ids.get(1)
        && !live.sessions.contains_key(&skey)
        && live.sessions.contains_key(&(key.clone(), old))
    {
        skey = (key.clone(), old);
    }

    // Does the beacon go on with the visitor's last visit? A new page load does within
    // SESSION_IDLE of its last activity; what a page still open sends, within CONTINUE (from the
    // database when the visit is no longer kept in memory). A visit such a beacon has to start
    // anew takes where the visitor came from in their last visit: the page it was sent from was
    // opened then.
    let load = b.t == "p" && b.c != Some(1);
    let mut going = false;
    let mut came: Option<(String, [String; 3], String, String)> = None;
    match live.sessions.get(&skey) {
        Some(s) if now - s.ended < SESSION_IDLE || (!load && now - s.ended < CONTINUE) => going = true,
        Some(s) => came = Some((s.referrer.clone(), s.utm.clone(), s.entry.clone(), s.entry_lang.clone())),
        None if matches!(b.t.as_str(), "e" | "x") || (b.t == "p" && !load) => match stats.last_visit(&key, &ids) {
            Some(s) if now - s.ended < CONTINUE => {
                // see MAX_SESSIONS
                if live.sessions.len() >= stats.max_sessions {
                    return;
                }
                skey = (key.clone(), s.visitor);
                live.sessions.insert(skey.clone(), s);
                going = true;
            }
            Some(s) => came = Some((s.referrer, s.utm, s.entry, s.entry_lang)),
            None => {}
        },
        None => {}
    }

    match b.t.as_str() {
        "p" | "e" => {
            let (kind, name, detail) = if b.t == "p" {
                (if exists { 0 } else { 2 }, String::new(), String::new())
            } else {
                (1, b.n.clone().unwrap_or_default(), clean_text(b.d.as_deref().unwrap_or(""), 100))
            };
            if !going {
                // see MAX_SESSIONS; a visit that went idle is replaced, not added
                if live.sessions.len() >= stats.max_sessions && !live.sessions.contains_key(&skey) {
                    return;
                }
                let own: Vec<&str> = own.iter().map(String::as_str).collect();
                let (browser, _) = ua::browser(ua);
                let mut s = Session {
                    id: i64::from_be_bytes(random::<8>()) & i64::MAX,
                    site: key.clone(),
                    visitor: skey.1,
                    started: now,
                    ended: now,
                    pageviews: 0,
                    events: 0,
                    engaged: 0,
                    entry: page.clone(),
                    entry_lang: lang.clone(),
                    exit: page.clone(),
                    exit_lang: lang.clone(),
                    referrer: b.r.as_deref().map(|r| sources::referrer_host(r, &own)).unwrap_or_default(),
                    utm: b.q.as_deref().map(utm).unwrap_or_default(),
                    country: stats.country(ip_for_geo, headers, client.cloudflare),
                    device: ua::device(ua, b.w.unwrap_or(0), b.m == Some(1)).to_owned(),
                    browser: browser.to_owned(),
                    os: ua::os(ua).to_owned(),
                    visit_no: 0,
                    actions: String::new(),
                    recent: Vec::new(),
                };
                if s.os == "macOS" && s.device == "tablet" {
                    s.os = "iPadOS".to_owned();
                }
                if !load && let Some((referrer, utm, entry, entry_lang)) = came {
                    (s.referrer, s.utm, s.entry, s.entry_lang) = (referrer, utm, entry, entry_lang);
                }
                if let Some(id) = user {
                    s.visit_no = stats.visit_number(&mut live.users, &key, id, now);
                }
                live.sessions.insert(skey.clone(), s);
            }
            let s = live.sessions.get_mut(&skey).expect("just made");
            let id = stats.next_hit.fetch_add(1, Ordering::Relaxed);
            s.ended = now;
            if kind == 1 {
                s.events += 1;
                if !s.actions.split(',').any(|a| a == name) {
                    if !s.actions.is_empty() {
                        s.actions.push(',');
                    }
                    s.actions.push_str(&name);
                }
            } else {
                s.pageviews += 1;
                s.exit = page.clone();
                s.exit_lang = lang.clone();
                s.recent.push(Viewed { hit: id, page: page.clone(), lang: lang.clone(), at: now });
                if s.recent.len() > 8 {
                    s.recent.remove(0);
                }
            }
            stats.send(Op::Hit(HitRow { id, session: s.id, visitor: s.visitor, site: key, ts: now, kind, page, lang, name, detail }));
            stats.send(Op::Session(Box::new(s.clone())));
        }
        "v" => {
            if !exists {
                return;
            }
            let m = [measured(b.lcp, 1.0, 120_000.0), measured(b.inp, 1.0, 60_000.0), measured(b.cls, 1000.0, 10.0), measured(b.fcp, 1.0, 120_000.0), measured(b.ttfb, 1.0, 120_000.0)];
            if m.iter().all(Option::is_none) {
                return;
            }
            // the visit's device; a load whose visit is unknown, by the browser itself
            let device = live
                .sessions
                .get(&skey)
                .map(|s| s.device.clone())
                .unwrap_or_else(|| ua::device(ua, b.w.unwrap_or(0), b.m == Some(1)).to_owned());
            let id = stats.next_hit.fetch_add(1, Ordering::Relaxed);
            stats.send(Op::Vital(VitalRow { id, site: key, ts: now, page, lang, device, m }));
        }
        "x" => {
            if !going {
                return;
            }
            let Some(s) = live.sessions.get_mut(&skey) else { return };
            let Some(v) = s.recent.iter().rev().find(|v| v.page == page && v.lang == lang) else { return };
            // no more than the page has been open (and a minute for the way here)
            let secs = b.s.unwrap_or(0).clamp(0, (now - v.at + 60).clamp(0, CONTINUE));
            let scroll = b.y.unwrap_or(0).clamp(0, 100);
            let hit = v.hit;
            s.engaged += secs;
            s.ended = now;
            stats.send(Op::Engage { hit, secs, scroll });
            stats.send(Op::Session(Box::new(s.clone())));
        }
        _ => {}
    }
}

#[cfg(test)]
pub(crate) fn take_for_test(st: &AppState, headers: &HeaderMap, peer: Option<SocketAddr>, json: &str, at: i64) {
    let b: Beacon = serde_json::from_str(json).unwrap();
    take(st, st.stats.as_ref().unwrap(), headers, peer, b, at);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(clean_path("/ru/word/?utm_source=x#top"), Some("/ru/word/".into()));
        assert_eq!(clean_path("//evil.example/"), None);
        assert_eq!(clean_path("https://x/"), None);
        assert_eq!(clean_path("/a b/"), None);
        assert_eq!(utm("utm_source=news+letter&utm_medium=email&x=1&utm_campaign=%D0%B7%D0%B8%D0%BC%D0%B0"), ["news letter".to_owned(), "email".into(), "зима".into()]);
        let v4: IpAddr = "203.0.113.77".parse().unwrap();
        assert_eq!(network(Some(v4)).1, Some("203.0.113.0".parse().unwrap()));
        let v6: IpAddr = "2001:db8:1:2:3:4:5:6".parse().unwrap();
        assert_eq!(network(Some(v6)).1, Some("2001:db8:1:2::".parse().unwrap()));
        let mapped: IpAddr = "::ffff:203.0.113.77".parse().unwrap();
        assert_eq!(network(Some(mapped)).0, vec![203, 0, 113, 0]);
        let a = visitor_id(&[1; 16], "demo", &[1, 2, 3, 0], "UA");
        assert!(a >= 0);
        assert_ne!(a, visitor_id(&[2; 16], "demo", &[1, 2, 3, 0], "UA"), "another day");
        assert_ne!(a, visitor_id(&[1; 16], "tools", &[1, 2, 3, 0], "UA"), "another site");
    }

    #[test]
    fn control_messages_wait_for_room() {
        let (tx, rx) = mpsc::sync_channel(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let engage = || Op::Engage { hit: 1, secs: 1, scroll: 1 };
        queue(&tx, &dropped, engage());
        queue(&tx, &dropped, engage());
        assert_eq!(dropped.load(Ordering::Relaxed), 1, "a beacon's row is dropped when the queue is full");
        let (tx2, d2) = (tx.clone(), dropped.clone());
        let salt = std::thread::spawn(move || {
            queue(&tx2, &d2, Op::Salt(7, [7; 16]));
            queue(&tx2, &d2, Op::Prune { day: 6, before: None });
        });
        assert!(matches!(*rx.recv().unwrap(), Op::Engage { .. }));
        assert!(matches!(*rx.recv_timeout(Duration::from_secs(5)).unwrap(), Op::Salt(7, _)));
        assert!(matches!(*rx.recv_timeout(Duration::from_secs(5)).unwrap(), Op::Prune { day: 6, .. }));
        salt.join().unwrap();
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    // ------------------------------------------------------------ through `take`

    use crate::tests::TempDir;

    const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";
    const MANIFEST: &str = r#"{ "id": "tools", "name": "Example Tools", "origin": "https://tools.example.com", "defaultLang": "en",
      "languages": [{"code":"en","name":"English","hreflang":"en","dir":"ltr"},{"code":"ru","name":"Русский","hreflang":"ru","dir":"ltr"}],
      "articles": { "guides": {"route":"/guides/{slug}/","index":"/guides/","perPage":1} } }"#;

    /// One site with articles; the state is dropped before the folders.
    fn site(max_sessions: usize) -> (AppState, TempDir, TempDir) {
        let (dir, data) = (TempDir::new(), TempDir::new());
        let write = |rel: &str, body: &str| {
            let p = dir.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        };
        write("index.html", "home");
        write("_site.json", MANIFEST);
        for prefix in ["", "ru/"] {
            write(&format!("{prefix}_shell/article/index.html"), "<html><head><!--@@head@@--></head><body><h1>@@h1@@</h1><!--@@body@@--></body></html>");
            write(&format!("{prefix}_shell/list/index.html"), "<html><head><!--@@head@@--></head><body>@@title@@ @@page@@/@@pages@@</body></html>");
        }
        let mut stats = Stats::open(&data.0.join("visits.sqlite"), geo::Source::Off, 730).unwrap();
        stats.max_sessions = max_sessions;
        let st = AppState {
            sites: vec![crate::sites::Site::new("tools.example.com", &dir.0)],
            api: None,
            db: crate::db::Db::open(&data.0.join("sites.sqlite")).unwrap(),
            stats: Some(stats),
            pages: crate::articles::PageCache::new(1 << 20),
            schedule: crate::schedule::Schedule::default(),
            indexnow: crate::indexnow::IndexNow::off(),
        };
        (st, dir, data)
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("tools.example.com"));
        h.insert(header::USER_AGENT, HeaderValue::from_static(IPHONE));
        for (k, v) in pairs {
            h.insert(*k, v.parse().unwrap());
        }
        h
    }

    /// What was saved, once everything sent is.
    fn saved<R>(st: &AppState, f: impl FnOnce(&Connection) -> rusqlite::Result<R>) -> R {
        let stats = st.stats.as_ref().unwrap();
        stats.flush();
        stats.with_read(f).unwrap()
    }

    #[test]
    fn forged_headers_neither_pass_the_limit_nor_set_the_country() {
        let (st, _dir, _data) = site(MAX_SESSIONS);
        let at = now();
        // one network sending a new Cloudflare address (and country) in every beacon
        for i in 0..130 {
            let cf = format!("203.0.{i}.1");
            let h = headers(&[("x-forwarded-for", "198.51.100.7"), ("cf-connecting-ip", cf.as_str()), ("x-real-ip", cf.as_str()), ("cf-ipcountry", "VA")]);
            take_for_test(&st, &h, None, r#"{"t":"p","u":"/"}"#, at);
        }
        // and Cloudflare itself, through Caddy
        let h = headers(&[("x-forwarded-for", "172.70.1.2"), ("cf-connecting-ip", "203.0.113.9"), ("cf-ipcountry", "DE")]);
        take_for_test(&st, &h, Some("172.18.0.3:50000".parse().unwrap()), r#"{"t":"p","u":"/"}"#, at);
        let got: Vec<(String, i64)> = saved(&st, |c| {
            c.prepare("SELECT country, pageviews FROM sessions ORDER BY pageviews DESC")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        });
        assert_eq!(got, [("".to_owned(), RATE as i64), ("DE".to_owned(), 1)]);
    }

    #[test]
    fn new_visitors_past_the_cap_are_not_counted() {
        let (st, _dir, _data) = site(2);
        let at = now();
        for (ip, t) in [("198.51.100.1", at), ("203.0.113.1", at + 1), ("192.0.2.1", at + 2), ("198.51.100.1", at + 3)] {
            take_for_test(&st, &headers(&[("x-forwarded-for", ip)]), None, r#"{"t":"p","u":"/"}"#, t);
        }
        let got: (i64, i64, i64) = saved(&st, |c| {
            c.query_row("SELECT COUNT(*), SUM(pageviews), (SELECT COUNT(*) FROM hits) FROM sessions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        });
        assert_eq!(got, (2, 3, 3), "the third visitor is not counted; the first one goes on");
    }

    #[test]
    fn pages_that_are_not_there_are_not_page_views() {
        let (st, _dir, _data) = site(MAX_SESSIONS);
        for (slug, publish) in [("real", true), ("other", true), ("draft-one", false)] {
            st.db
                .with(|c| {
                    let t = crate::db::TextInput {
                        title: slug.into(),
                        description: "About it".into(),
                        h1: "H1".into(),
                        lead: String::new(),
                        body: "Text.".into(),
                        faq: "[]".into(),
                        keywords: None,
                    };
                    let id = crate::db::create(c, &crate::db::NewArticle { site: "tools", kind: "guides", slug, tool: None, lang: "en", text: &t }, "test")?;
                    if publish {
                        let a = crate::db::article_by_id(c, id)?.unwrap();
                        crate::db::set_status(c, &a, "published", None, &[])?;
                    }
                    Ok(())
                })
                .unwrap();
        }
        let at = now();
        let h = headers(&[("x-forwarded-for", "198.51.100.7")]);
        let paths = [
            "/", "/guides/real/", "/guides/", "/guides/page/2/", "/ru/guides/page/2/",
            // a removed or never written article, a draft, a language without the text, past the last page
            "/guides/nope/", "/guides/draft-one/", "/ru/guides/real/", "/guides/page/3/",
        ];
        for p in paths {
            take_for_test(&st, &h, None, &format!(r#"{{"t":"p","u":"{p}"}}"#), at);
        }
        let got: Vec<(String, String, i64)> = saved(&st, |c| {
            c.prepare("SELECT page, lang, kind FROM hits ORDER BY id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
        });
        let want: Vec<(String, String, i64)> = [
            ("/", "en", 0), ("/guides/real/", "en", 0), ("/guides/", "en", 0), ("/guides/page/2/", "en", 0), ("/guides/page/2/", "ru", 0),
            ("/guides/nope/", "", 2), ("/guides/draft-one/", "", 2), ("/ru/guides/real/", "", 2), ("/guides/page/3/", "", 2),
        ]
        .into_iter()
        .map(|(p, l, k)| (p.to_owned(), l.to_owned(), k))
        .collect();
        assert_eq!(got, want);
    }

    /// `(pageviews, events, engaged, referrer, utm_source, entry, actions, visit_no)` of the saved
    /// visits, oldest first.
    type VisitRow = (i64, i64, i64, String, String, String, String, i64);
    fn visits(st: &AppState) -> Vec<VisitRow> {
        saved(st, |c| {
            c.prepare("SELECT pageviews, events, engaged, referrer, utm_source, entry, actions, visit_no FROM sessions ORDER BY started, referrer DESC")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))?
                .collect()
        })
    }

    fn row(pv: i64, ev: i64, secs: i64, referrer: &str, utm_source: &str, entry: &str, actions: &str, visit_no: i64) -> VisitRow {
        (pv, ev, secs, referrer.into(), utm_source.into(), entry.into(), actions.into(), visit_no)
    }

    #[test]
    fn a_page_left_open_goes_on_with_its_visit() {
        let (st, dir, _data) = site(MAX_SESSIONS);
        std::fs::create_dir_all(dir.0.join("tool")).unwrap();
        std::fs::write(dir.0.join("tool/index.html"), "tool").unwrap();
        let h = headers(&[("x-forwarded-for", "198.51.100.7")]);
        let go = |json: &str, t: i64| take_for_test(&st, &h, None, json, t);
        let t0 = now();
        // from Google: chose a file, read for 31 minutes, saved the file, left the page
        go(r#"{"t":"p","u":"/","r":"https://www.google.com/","v":"reader-number-1"}"#, t0);
        go(r#"{"t":"e","u":"/","n":"file","v":"reader-number-1"}"#, t0 + 10);
        // (what is no longer kept in memory has long been saved: here, a moment ago)
        st.stats.as_ref().unwrap().flush();
        go(r#"{"t":"e","u":"/","n":"download","v":"reader-number-1"}"#, t0 + 1900);
        go(r#"{"t":"x","u":"/","s":1890,"y":100,"v":"reader-number-1"}"#, t0 + 1905);
        // back at the tab an hour later, when the visit is kept only in the database: a page of
        // the app (no new page load) and the time on it
        st.stats.as_ref().unwrap().flush();
        go(r#"{"t":"p","u":"/tool/","c":1,"v":"reader-number-1"}"#, t0 + 5500);
        go(r#"{"t":"x","u":"/tool/","s":50,"v":"reader-number-1"}"#, t0 + 5560);
        // a time beyond what the page was open for is cut to it
        go(r#"{"t":"x","u":"/tool/","s":99999,"v":"reader-number-1"}"#, t0 + 5570);
        // a new page load after the silence is a new visit
        st.stats.as_ref().unwrap().flush();
        go(r#"{"t":"p","u":"/","v":"reader-number-1"}"#, t0 + 5570 + SESSION_IDLE + 1);
        assert_eq!(
            visits(&st),
            [row(2, 2, 1890 + 50 + 130, "www.google.com", "", "/", "file,download", 1), row(1, 0, 0, "", "", "/", "", 2)]
        );
        let times: Vec<(String, i64, i64)> = saved(&st, |c| {
            c.prepare("SELECT page, engaged, scroll FROM hits WHERE kind = 0 ORDER BY ts")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
        });
        assert_eq!(times, [("/".to_owned(), 1890, 100), ("/tool/".to_owned(), 180, 0), ("/".to_owned(), 0, 0)]);
        // so the download is Google's, on the page the visit came to
        let mut q = std::collections::BTreeMap::new();
        for (k, v) in [("site", "tools".to_owned()), ("from", (t0 - 10).to_string()), ("to", (t0 + 9000).to_string()), ("parts", "totals,sources,funnel".to_owned())] {
            q.insert(k.to_owned(), v);
        }
        let query = Query::parse(&q, t0).unwrap().for_site(st.sites[0].manifest.get().ok().as_deref());
        let v = report(st.stats.as_ref().unwrap(), &query).unwrap();
        assert_eq!((v["totals"]["visits"].as_i64(), v["totals"]["converted"].as_i64()), (Some(2), Some(1)));
        let google = v["sources"].as_array().unwrap().iter().find(|s| s["source"] == "Google").unwrap();
        assert_eq!(google["converted"], 1);
        assert_eq!(v["funnel"]["total"], serde_json::json!([2, 1, 1, 1]));
    }

    #[test]
    fn a_visit_an_open_page_starts_keeps_where_the_reader_came_from() {
        let (st, _dir, _data) = site(MAX_SESSIONS);
        let h = headers(&[("x-forwarded-for", "198.51.100.7")]);
        let go = |json: &str, t: i64| take_for_test(&st, &h, None, json, t);
        let t0 = now();
        go(r#"{"t":"p","u":"/","r":"https://chatgpt.com/","q":"utm_source=chatgpt.com","v":"reader-number-2"}"#, t0);
        st.stats.as_ref().unwrap().flush();
        // seven hours later the page still open sends an action: past CONTINUE, a visit of its
        // own, but from where the page was opened
        let later = t0 + CONTINUE + 3600;
        go(r#"{"t":"e","u":"/","n":"download","v":"reader-number-2"}"#, later);
        // a reader never seen before: an action alone is a visit, a direct one
        go(r#"{"t":"e","u":"/","n":"download","v":"reader-number-3"}"#, later);
        // the time on a page of no visit going on is not counted
        go(r#"{"t":"x","u":"/","s":20,"v":"reader-number-4"}"#, later);
        assert_eq!(
            visits(&st),
            [
                row(1, 0, 0, "chatgpt.com", "chatgpt.com", "/", "", 1),
                row(0, 1, 0, "chatgpt.com", "chatgpt.com", "/", "download", 2),
                row(0, 1, 0, "", "", "/", "download", 1),
            ]
        );
    }

    #[test]
    fn a_restart_keeps_the_time_of_the_visits_going_on() {
        let (mut st, _dir, data) = site(MAX_SESSIONS);
        let h = headers(&[("x-forwarded-for", "198.51.100.7")]);
        let t0 = now();
        take_for_test(&st, &h, None, r#"{"t":"p","u":"/","v":"reader-number-5"}"#, t0);
        st.stats.as_ref().unwrap().flush();
        st.stats = Some(Stats::open(&data.0.join("visits.sqlite"), geo::Source::Off, 730).unwrap());
        take_for_test(&st, &h, None, r#"{"t":"x","u":"/","s":30,"y":60,"v":"reader-number-5"}"#, t0 + 40);
        assert_eq!(visits(&st), [row(1, 0, 30, "", "", "/", "", 1)]);
        let hit: (i64, i64) = saved(&st, |c| c.query_row("SELECT engaged, scroll FROM hits", [], |r| Ok((r.get(0)?, r.get(1)?))));
        assert_eq!(hit, (30, 60));
    }

    #[test]
    fn beacons_from_other_websites_and_hosts_are_not_counted() {
        let (mut st, _dir, _data) = site(MAX_SESSIONS);
        let t0 = now();
        let cases: &[(&[(&'static str, &str)], bool)] = &[
            (&[], true), // an older browser
            (&[("origin", "https://tools.example.com"), ("sec-fetch-site", "same-origin")], true),
            (&[("origin", "https://www.tools.example.com")], true),
            (&[("origin", "null")], true), // a page with `Referrer-Policy: no-referrer`
            (&[("host", "www.tools.example.com"), ("origin", "https://tools.example.com")], true),
            (&[("host", "localhost:5173"), ("origin", "http://localhost:5173")], true), // development
            (&[("sec-fetch-site", "cross-site")], false),
            (&[("origin", "https://evil.example")], false),
            (&[("origin", "https://tools.example.com.evil.example"), ("sec-fetch-site", "same-site")], false),
            (&[("origin", "https://blog.tools.example.com")], false),
            (&[("host", "mirror.example")], false), // a host this server does not serve
            (&[("host", "203.0.113.80")], false),
        ];
        for (i, (extra, _)) in cases.iter().enumerate() {
            let ip = format!("198.51.{i}.7");
            let mut pairs = vec![("x-forwarded-for", ip.as_str())];
            pairs.extend_from_slice(extra);
            take_for_test(&st, &headers(&pairs), None, r#"{"t":"p","u":"/"}"#, t0);
        }
        let n: i64 = saved(&st, |c| c.query_row("SELECT COUNT(*) FROM sessions WHERE site = 'tools'", [], |r| r.get(0)));
        assert_eq!(n, cases.iter().filter(|(_, ok)| *ok).count() as i64);
        assert_eq!(saved(&st, |c| c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))), n);
        // the one-site server of STATIC_DIR takes any host
        st.sites[0].host = String::new();
        take_for_test(&st, &headers(&[("x-forwarded-for", "192.0.2.1"), ("host", "mirror.example")]), None, r#"{"t":"p","u":"/"}"#, t0);
        assert_eq!(saved(&st, |c| c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))), n + 1);
    }
}
