//! One server for several sites: each site's static build, its
//! articles rendered from SQLite into the build's shell templates, the admin API for all of
//! them (the admin itself is a separate app) and the sites' own visit counter.
//!
//! The site is picked by the request's `Host`.

mod access;
mod admin;
mod articles;
mod autolink;
mod dates;
mod db;
mod dbkeep;
mod imagesize;
mod indexnow;
mod manifest;
mod markdown;
mod schedule;
mod search;
mod sites;
mod statics;
mod stats;
mod template;

use std::{
    env,
    hash::{Hash, Hasher},
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use tower_http::set_header::SetResponseHeaderLayer;

use sites::Site;

pub struct AppState {
    /// Never empty: the first site also answers unknown hosts.
    pub sites: Vec<Site>,
    /// `None`: no admin API (no `ADMIN_API_KEY`).
    pub api: Option<access::ApiKey>,
    pub db: db::Db,
    /// The visit counter; `None` with `STATS=off`.
    pub stats: Option<stats::Stats>,
    /// Rendered article/list pages, sitemaps and API answers.
    pub pages: articles::PageCache,
    /// When the next scheduled article goes out.
    pub schedule: schedule::Schedule,
    /// Article addresses waiting to be sent to IndexNow.
    pub indexnow: indexnow::IndexNow,
}

impl AppState {
    /// Changes when another process writes to the DB or a site's `_site.json`/shells change.
    pub fn fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.db.data_version().hash(&mut h);
        for s in &self.sites {
            s.fingerprint(&mut h);
        }
        h.finish()
    }
}

pub type Shared = Arc<AppState>;

struct Config {
    host: String,
    port: u16,
    /// `(host, dir)`; the host is empty for the one-site `STATIC_DIR` fallback.
    sites: Vec<(String, PathBuf)>,
    db_path: PathBuf,
    cache_mb: usize,
    /// The admin API's key (`ADMIN_API_KEY`); without it there is no admin API.
    api_key: Option<String>,
    /// `STATS_DB` (by default `visits.sqlite` next to the articles); `None` with `STATS=off`.
    stats_path: Option<PathBuf>,
    /// Where the visits' countries come from: `GEOIP_DB` (a file of one's own), else DB-IP's
    /// free database kept by the server (`GEOIP=off`: none).
    geoip: stats::geo::Source,
    /// `STATS_DAYS`: visits are kept this many days (0: for ever).
    stats_days: i64,
    /// `INDEXNOW_URL` (by default the shared endpoint); `None` with `INDEXNOW=off`.
    indexnow: Option<String>,
    workers: usize,
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl Config {
    fn from_env() -> Result<Self, String> {
        let port = match var("PORT") {
            Some(p) => p.parse().map_err(|_| format!("invalid PORT: {p}"))?,
            None => 8080,
        };
        let workers = match var("WORKERS") {
            Some(w) => w
                .parse::<usize>()
                .ok()
                .filter(|w| (1..=64).contains(w))
                .ok_or_else(|| format!("invalid WORKERS: {w}"))?,
            None => 2,
        };
        let sites = match var("SITES") {
            Some(s) => sites::parse_sites(&s)?,
            None => vec![(String::new(), var("STATIC_DIR").unwrap_or_else(|| "build".into()).into())],
        };
        let cache_mb = match var("CACHE_MB") {
            Some(c) => c.parse::<usize>().ok().filter(|c| (1..=4096).contains(c)).ok_or_else(|| format!("invalid CACHE_MB: {c}"))?,
            None => 16,
        };
        let db_path = var("DB_PATH").map_or_else(default_db_path, PathBuf::from);
        let stats_off = matches!(var("STATS").map(|v| v.to_ascii_lowercase()).as_deref(), Some("off" | "0" | "false" | "no"));
        let stats_path = (!stats_off).then(|| var("STATS_DB").map_or_else(|| db_path.with_file_name("visits.sqlite"), PathBuf::from));
        let stats_days = match var("STATS_DAYS") {
            Some(d) => d.parse::<i64>().ok().filter(|d| (0..=36_500).contains(d)).ok_or_else(|| format!("invalid STATS_DAYS: {d}"))?,
            None => 730,
        };
        let geoip = match (var("GEOIP_DB"), var("GEOIP").map(|v| v.to_ascii_lowercase())) {
            (Some(p), _) => stats::geo::Source::File(p.into()),
            (None, Some(v)) if matches!(v.as_str(), "off" | "0" | "false" | "no") => stats::geo::Source::Off,
            (None, _) => stats::geo::Source::Auto {
                path: db_path.with_file_name("dbip-country-lite.mmdb"),
                url: var("GEOIP_URL").unwrap_or_else(|| stats::geo::DBIP_URL.to_owned()),
            },
        };
        let indexnow_off = matches!(var("INDEXNOW").map(|v| v.to_ascii_lowercase()).as_deref(), Some("off" | "0" | "false" | "no"));
        let indexnow = (!indexnow_off).then(|| var("INDEXNOW_URL").unwrap_or_else(|| indexnow::ENDPOINT.to_owned()));
        Ok(Self {
            host: var("HOST").unwrap_or_else(|| "0.0.0.0".into()),
            port,
            sites,
            db_path,
            stats_path,
            geoip,
            stats_days,
            cache_mb,
            api_key: var("ADMIN_API_KEY"),
            indexnow,
            workers,
        })
    }
}

/// `data/sites.sqlite` under the folder the server is started in: a site's repository root, where
/// the Node tools of the kit use the same file.
fn default_db_path() -> PathBuf {
    "data/sites.sqlite".into()
}

fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            std::process::exit(2);
        }
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(cfg.workers)
        .max_blocking_threads(16)
        .enable_all()
        .build()
        .expect("failed to build tokio runtime");
    if let Err(e) = rt.block_on(run(cfg)) {
        eprintln!("fatal: {e}");
        std::process::exit(1);
    }
}

async fn run(cfg: Config) -> Result<(), String> {
    let db = db::Db::open(&cfg.db_path).map_err(|e| format!("cannot open database {}: {e}", cfg.db_path.display()))?;
    let api = cfg.api_key.as_deref().map(access::ApiKey::new).transpose()?;
    let stats = match &cfg.stats_path {
        Some(p) => Some(stats::Stats::open(p, cfg.geoip.clone(), cfg.stats_days).map_err(|e| format!("visit counter: {e}"))?),
        None => None,
    };
    let state: Shared = Arc::new(AppState {
        sites: cfg.sites.iter().map(|(host, dir)| Site::new(host, dir)).collect(),
        api,
        db,
        stats,
        pages: articles::PageCache::new(cfg.cache_mb * 1024 * 1024),
        schedule: schedule::Schedule::default(),
        indexnow: indexnow::IndexNow::new(cfg.indexnow.clone()),
    });

    let addr: SocketAddr = format!("{}:{}", bracket_v6(&cfg.host), cfg.port)
        .parse()
        .map_err(|_| format!("invalid HOST/PORT: {}:{}", cfg.host, cfg.port))?;
    let listener =
        tokio::net::TcpListener::bind(addr).await.map_err(|e| format!("cannot bind {addr}: {e}"))?;

    eprintln!(
        "server on http://{addr}  db={}  admin API={}  IndexNow={}  visits={}",
        std::fs::canonicalize(&cfg.db_path).unwrap_or_else(|_| cfg.db_path.clone()).display(),
        if state.api.is_some() { "on (ADMIN_API_KEY)" } else { "off (no ADMIN_API_KEY)" },
        cfg.indexnow.as_deref().map_or("off (INDEXNOW=off)", |_| "on for sites with indexNowKey"),
        match (&cfg.stats_path, &cfg.geoip) {
            (None, _) => "off (STATS=off)".to_owned(),
            (Some(p), geo) => format!(
                "{}, countries: {}",
                p.display(),
                match geo {
                    stats::geo::Source::Off => "off (GEOIP=off)".to_owned(),
                    stats::geo::Source::File(f) => format!("{} (GEOIP_DB)", f.display()),
                    stats::geo::Source::Auto { path, .. } => format!("DB-IP, kept up to date in {}", path.display()),
                }
            ),
        },
    );
    for (i, site) in state.sites.iter().enumerate() {
        let host = if site.host.is_empty() { "*" } else { &site.host };
        let note = if i == 0 { "  (also unknown hosts)" } else { "" };
        eprintln!("  {host} → {}{note}", site.dir_display());
        if !site.dir.is_dir() {
            eprintln!("  warning: {} is not a directory", site.dir.display());
        } else if let Err(e) = site.manifest.get() {
            eprintln!("  note: no articles for this site until _site.json is readable ({e})");
        }
    }

    spawn_cache_watcher(state.clone());
    spawn_backups(cfg.db_path.clone(), cfg.stats_path.clone());
    schedule::spawn(state.clone());
    indexnow::spawn(state.clone());
    axum::serve(listener, router(state.clone()).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| format!("server error: {e}"))?;

    if let Some(s) = &state.stats {
        s.flush();
    }
    state.db.checkpoint();
    eprintln!("bye");
    Ok(())
}

/// Once an hour, today's copies of the files unless they are made (`dbkeep::daily`): the
/// articles (`BACKUP_KEEP` kept) and the visits (`BACKUP_VISITS_KEEP`), unless the admin chose
/// how many (`admin::set_backups`).
fn spawn_backups(db: PathBuf, visits: Option<PathBuf>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(300)).await;
        loop {
            let (db, visits) = (db.clone(), visits.clone());
            let _ = tokio::task::spawn_blocking(move || {
                let (keep, keep_visits) = (dbkeep::keep(&db, "BACKUP_KEEP"), dbkeep::keep(&db, "BACKUP_VISITS_KEEP"));
                let files = [(Some(db), db::TABLES.name, keep), (visits, stats::TABLES.name, keep_visits)];
                for (path, name, keep) in files {
                    if let Some(p) = path
                        && let Err(e) = dbkeep::daily(&p, name, keep)
                    {
                        eprintln!("backups: cannot copy {}: {e}", p.display());
                    }
                }
            })
            .await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// Every 2 s: drop the rendered pages when the DB was written by another process (the Node
/// tools) or a site's `_site.json`/shells changed. Admin writes clear the cache themselves. And
/// let go of the search's texts nobody uses.
fn spawn_cache_watcher(st: Shared) {
    tokio::spawn(async move {
        let mut last: Option<u64> = None;
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tick.tick().await;
            let st2 = st.clone();
            let Ok(now) = tokio::task::spawn_blocking(move || st2.fingerprint()).await else { continue };
            if last.is_some_and(|l| l != now) {
                st.pages.clear();
            }
            last = Some(now);
            if st.pages.drop_idle(std::time::Instant::now()) {
                give_back();
            }
        }
    });
}

/// Gives the memory freed so far back to the system: glibc keeps small pieces for itself.
fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: a function of the glibc the program is linked with; it may be called at any time
        unsafe { malloc_trim(0) };
    }
}

/// `GET /healthz`: `ok` when the articles' database and the visits' answer within five seconds
/// (a deploy waits for it); 503 and the reason otherwise.
async fn healthz(State(st): State<Shared>) -> Response {
    let check = tokio::task::spawn_blocking(move || -> Result<(), String> {
        st.db.with(|c| c.query_row("SELECT EXISTS (SELECT 1 FROM articles)", [], |r| r.get::<_, bool>(0))).map_err(|e| format!("articles: {e}"))?;
        if let Some(stats) = &st.stats {
            stats.with_read(|c| c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))).map_err(|e| format!("visits: {e}"))?;
        }
        Ok(())
    });
    match tokio::time::timeout(Duration::from_secs(5), check).await {
        Ok(Ok(Ok(()))) => "ok".into_response(),
        Ok(Ok(Err(e))) => (StatusCode::SERVICE_UNAVAILABLE, e).into_response(),
        Ok(Err(_)) => (StatusCode::SERVICE_UNAVAILABLE, "the check failed").into_response(),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "the database does not answer in 5 seconds").into_response(),
    }
}

fn router(state: Shared) -> Router {
    // the admin API (the admin app calls it with the key) and signed draft previews
    let admin = Router::new()
        .route("/admin/api/sites", get(admin::sites))
        .route("/admin/api/stats", get(admin::stats))
        .route("/admin/api/marks", get(admin::marks))
        .route("/admin/api/backups", get(admin::backups).post(admin::set_backups))
        .route("/admin/api/articles", get(admin::list).post(admin::create))
        .route(
            "/admin/api/articles/{id}",
            get(admin::get_article).post(admin::update).delete(admin::delete),
        )
        .route("/admin/api/articles/{id}/status", post(admin::set_status))
        .route("/admin/api/articles/{id}/texts/{lang}", post(admin::save_text))
        .route("/admin/preview/{id}/{lang}", get(admin::preview))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .route("/admin/{*rest}", any(admin::not_found));
    Router::new()
        .route("/healthz", get(healthz))
        // the visit counter's beacons, from the sites' own pages
        .route("/api/e", post(stats::collect))
        // and the script that sends them: `<script defer src="/api/e.js">` on any page
        .route("/api/e.js", get(stats::client))
        .merge(admin)
        // article/list pages, then the static build; `/_site.json` and `_shell/` are refused there
        // in any spelling (`/%5Fshell/`, `//_site.json`…)
        .fallback(statics::handler)
        .with_state(state)
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        ))
        // Only the header-only directive: the sites set the rest of their CSP in a <meta> tag,
        // and both policies apply.
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("frame-ancestors 'none'"),
        ))
}

fn bracket_v6(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_owned() }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}

#[cfg(test)]
mod tests;
