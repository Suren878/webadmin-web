//! One admin for every site. It keeps the passkeys that open it and the list of site servers it
//! manages (their address and API key), and talks to those servers for the people signed in:
//! articles, visits (the servers count them themselves) and SEO checks (it crawls the sites).
//!
//! The interface is a single page (web/, Svelte + Vite) served from `WEB_DIR`; everything else
//! is under `/api/`. All of it can live under a path (`BASE_PATH=/webadmin`): then the admin
//! opens at `https://tools.example.com/webadmin/`, next to the site. API keys never leave this server.

mod ai;
mod auth;
mod db;
mod backups;
mod dbkeep;
mod editorial;
mod gsc;
mod marks;
mod page;
mod passkey;
mod people;
mod proxy;
mod publications;
mod seo;
mod servers;
mod update;
mod util;

use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{MethodRouter, any, get, post},
};
use tower_http::set_header::SetResponseHeaderLayer;

pub struct AppState {
    pub db: db::Db,
    pub auth: auth::Auth,
    /// For the site servers and the crawler.
    pub http: reqwest::Client,
    pub seo: seo::Runs,
    /// Google Search Console: its data and the work on it
    pub gsc: gsc::Gsc,
    pub web_dir: PathBuf,
    /// Updates of the admin itself from git, through the updater (`update.rs`)
    pub updates: update::Updates,
    /// The AI helper's round and plans in progress
    pub ai: ai::Runs,
}

pub type Shared = Arc<AppState>;

struct Config {
    host: String,
    port: u16,
    db_path: PathBuf,
    /// Search Console data (`SEARCH_DB`, default `search.sqlite` next to the database)
    search_path: PathBuf,
    web_dir: PathBuf,
    /// The admin's domain (`ADMIN_HOST`): passkeys work there over HTTPS, and on localhost.
    admin_host: Option<String>,
    /// The path it is served under (`BASE_PATH`, `/webadmin`), or empty: the domain's root.
    base: String,
    /// The folder shared with the updater (`UPDATE_DIR`, default `update` next to the database)
    update_dir: PathBuf,
    /// The commit this admin was built from (`WEBADMIN_COMMIT`, set by install.sh and the updater)
    commit: String,
    /// Its release (`WEBADMIN_VERSION`: `git describe` of that commit, set by install.sh and the updater)
    version: String,
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl Config {
    fn from_env() -> Result<Self, String> {
        let port = match var("PORT") {
            Some(p) => p.parse().map_err(|_| format!("invalid PORT: {p}"))?,
            None => 8090,
        };
        // from the repository root or from server/
        let here = |a: &str, b: &str| if Path::new("server/Cargo.toml").is_file() { PathBuf::from(a) } else { PathBuf::from(b) };
        let db_path = var("DB_PATH").map_or_else(|| here("server/data/admin.sqlite", "data/admin.sqlite"), PathBuf::from);
        Ok(Self {
            host: var("HOST").unwrap_or_else(|| "127.0.0.1".into()),
            port,
            search_path: var("SEARCH_DB").map_or_else(|| db_path.with_file_name("search.sqlite"), PathBuf::from),
            update_dir: var("UPDATE_DIR").map_or_else(|| db_path.with_file_name("update"), PathBuf::from),
            commit: var("WEBADMIN_COMMIT").unwrap_or_default(),
            version: var("WEBADMIN_VERSION").unwrap_or_default(),
            db_path,
            web_dir: var("WEB_DIR").map_or_else(|| here("web/dist", "../web/dist"), PathBuf::from),
            admin_host: var("ADMIN_HOST").map(|h| h.trim_end_matches('/').trim_start_matches("https://").to_ascii_lowercase()),
            base: base_path(var("BASE_PATH").as_deref())?,
        })
    }
}

/// `webadmin/` → `/webadmin`, `/` → `` (the root); letters, digits, `-`, `_`, `.` between slashes.
fn base_path(v: Option<&str>) -> Result<String, String> {
    let inner = v.unwrap_or("").trim().trim_matches('/');
    if inner.is_empty() {
        return Ok(String::new());
    }
    let fine = inner.split('/').all(|seg| {
        !seg.is_empty() && seg != "." && seg != ".." && seg.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    });
    if fine { Ok(format!("/{inner}")) } else { Err(format!("invalid BASE_PATH: {inner} (like /webadmin)")) }
}

fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            std::process::exit(2);
        }
    };
    if env::args().nth(1).as_deref() == Some("reset-keys") {
        std::process::exit(reset_keys(&cfg));
    }
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("tokio runtime");
    if let Err(e) = rt.block_on(run(cfg)) {
        eprintln!("fatal: {e}");
        std::process::exit(1);
    }
}

/// `webadmin reset-keys`: forgets every person and passkey, so the next start prints a new link
/// that makes the first admin's key (for when every admin lost theirs).
fn reset_keys(cfg: &Config) -> i32 {
    let gone = db::Db::open(&cfg.db_path).and_then(|db| {
        db.with(|c| {
            let tx = c.transaction()?;
            let n = tx.execute("DELETE FROM keys", [])?;
            tx.execute_batch("DELETE FROM invites; DELETE FROM people; DELETE FROM sessions;")?;
            tx.commit()?;
            Ok(n)
        })
        .map_err(|e| e.to_string())
    });
    match gone {
        Ok(n) => {
            eprintln!("removed {n} passkey(s) and everyone in the admin. Restart it: its log will have the link that makes the first admin's key.");
            0
        }
        Err(e) => {
            eprintln!("cannot reset the passkeys in {}: {e}", cfg.db_path.display());
            1
        }
    }
}

/// TLS for the outgoing requests with ring, the crypto library the passkeys use already.
pub fn tls_ready() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub fn http_client() -> reqwest::Client {
    tls_ready();
    reqwest::Client::builder()
        .user_agent(concat!("webadmin/", env!("CARGO_PKG_VERSION"), " (+https://github.com/Suren878/webadmin-web)"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(8)
        .build()
        .expect("http client")
}

async fn run(cfg: Config) -> Result<(), String> {
    let db = db::Db::open(&cfg.db_path).map_err(|e| format!("cannot open database {}: {e}", cfg.db_path.display()))?;
    let search = gsc::Store::open(&cfg.search_path).map_err(|e| format!("cannot open database {}: {e}", cfg.search_path.display()))?;
    let auth = auth::Auth::new(cfg.admin_host.clone()).under(&cfg.base).keep_in(&cfg.db_path).map_err(|e| format!("cannot read the sessions in {}: {e}", cfg.db_path.display()))?;
    let state: Shared = Arc::new(AppState {
        db,
        auth,
        http: http_client(),
        seo: seo::Runs::default(),
        gsc: gsc::Gsc::new(search, gsc::google::API),
        web_dir: cfg.web_dir.clone(),
        updates: update::Updates::new(cfg.update_dir.clone(), cfg.commit.clone()).version(cfg.version.clone()),
        ai: ai::Runs::default(),
    });
    if env::args().nth(1).as_deref() == Some("refresh-inventory") {
        let site = env::args().nth(2).ok_or("usage: webadmin refresh-inventory SERVER/SITE [PATH ...]")?;
        // a path given twice is asked about once, and counted once
        let paths: Vec<String> = env::args().skip(3).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        if paths.len() > 100 {
            return Err("at most 100 explicit URL inspections per call".into());
        }
        gsc::refresh_inventory(&state, &site).await?;
        if !paths.is_empty() {
            let count = gsc::inspect_paths(&state, &site, &paths).await?;
            eprintln!("inspected {count} of {} URLs", paths.len());
            if count != paths.len() {
                return Err("incomplete URL inspection".into());
            }
        }
        return Ok(());
    }
    let addr: SocketAddr = format!("{}:{}", if cfg.host.contains(':') && !cfg.host.starts_with('[') { format!("[{}]", cfg.host) } else { cfg.host.clone() }, cfg.port)
        .parse()
        .map_err(|_| format!("invalid HOST/PORT: {}:{}", cfg.host, cfg.port))?;
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| format!("cannot bind {addr}: {e}"))?;
    let base = &cfg.base;
    eprintln!(
        "admin on http://{addr}{base}/  db={}  web={}{}",
        std::fs::canonicalize(&cfg.db_path).unwrap_or(cfg.db_path.clone()).display(),
        cfg.web_dir.display(),
        match std::fs::read_to_string(cfg.web_dir.join("index.html")) {
            Err(_) => " (not built yet: npm run build in web/)".to_owned(),
            // built without a fixed path, the page takes BASE_PATH now (`page.rs`); built for one
            // path, it works under that one only
            Ok(page) if page.contains(page::PLACEHOLDER) => String::new(),
            Ok(page) if !page.contains(&format!("\"{base}/assets/")) => {
                format!(" (built for another BASE_PATH: BASE_PATH={} npm run build in web/)", if base.is_empty() { "\"\"" } else { base })
            }
            Ok(_) => String::new(),
        }
    );
    if state.db.with(|c| auth::count_keys(c)).is_ok_and(|n| n == 0) {
        let code = state.auth.open_setup();
        let at = cfg.admin_host.as_deref().map_or_else(|| format!("http://localhost:{}", cfg.port), |h| format!("https://{h}"));
        eprintln!("no passkey yet. Open this link (it works once, until a restart) to make the first one:");
        eprintln!("  setup link: {at}{base}/#setup={code}");
        if cfg.admin_host.is_some() {
            eprintln!("  on this computer: http://localhost:{}{base}/#setup={code}", cfg.port);
        }
    }
    gsc::start(state.clone());
    axum::serve(listener, under(&cfg.base, router(state.clone())))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| format!("server error: {e}"))?;
    state.db.checkpoint();
    state.gsc.store.checkpoint();
    eprintln!("bye");
    Ok(())
}

/// `/api/*` other than signing in: only for a signed-in browser (who it is goes along with the
/// request); changes only from the admin's own page (`Origin`), so other sites can not use a
/// signed-in browser.
async fn signed_in(State(st): State<Shared>, mut req: Request, next: Next) -> Response {
    let Some(who) = st.auth.who(req.headers()) else {
        return util::error(StatusCode::UNAUTHORIZED, "нужно войти");
    };
    if req.method() != Method::GET && req.method() != Method::HEAD && !util::same_origin(req.headers()) {
        return util::error(StatusCode::FORBIDDEN, "запрос пришёл не со страницы админки");
    }
    req.extensions_mut().insert(who);
    next.run(req).await
}

/// For admins only: the servers, Google, the people, the AI helper's settings, the updates. A
/// manager gets 403.
fn admin(m: MethodRouter<Shared>) -> MethodRouter<Shared> {
    m.route_layer(middleware::from_fn(|req: Request, next: Next| async move {
        match req.extensions().get::<auth::Who>() {
            Some(w) if w.admin => next.run(req).await,
            _ => util::error(StatusCode::FORBIDDEN, "это может только админ"),
        }
    }))
}

/// `GET /healthz`: `ok` when the admin's databases answer within five seconds (the updater waits
/// for it after an update); 503 and the reason otherwise.
async fn healthz(axum::extract::State(st): axum::extract::State<Shared>) -> Response {
    let check = tokio::task::spawn_blocking(move || -> Result<(), String> {
        st.db.with(|c| c.query_row("SELECT count(*) FROM people", [], |r| r.get::<_, i64>(0))).map_err(|e| format!("admin.sqlite: {e}"))?;
        st.gsc.store.read(|c| c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))).map_err(|e| format!("search.sqlite: {e}"))?;
        Ok(())
    });
    match tokio::time::timeout(Duration::from_secs(5), check).await {
        Ok(Ok(Ok(()))) => "ok".into_response(),
        Ok(Ok(Err(e))) => (StatusCode::SERVICE_UNAVAILABLE, e).into_response(),
        Ok(Err(_)) => (StatusCode::SERVICE_UNAVAILABLE, "the check failed").into_response(),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "the database does not answer in 5 seconds").into_response(),
    }
}

/// A weighty action (it could hand the server, its keys or the admin to someone else): the
/// passkey must have been used in the last ten minutes, else the page asks for it (`auth.rs`).
fn fresh(m: MethodRouter<Shared>) -> MethodRouter<Shared> {
    m.route_layer(middleware::from_fn(|req: Request, next: Next| async move {
        match req.extensions().get::<auth::Who>() {
            Some(w) if w.fresh => next.run(req).await,
            _ => auth::confirm_needed(),
        }
    }))
}

pub fn router(state: Shared) -> Router {
    let private = Router::new()
        .route("/api/keys", get(auth::keys))
        .route("/api/keys/{id}", post(auth::update_key).merge(fresh(axum::routing::delete(auth::remove_key))))
        .route("/api/people", admin(get(people::list).merge(fresh(post(people::add)))))
        .route("/api/people/{id}", admin(fresh(post(people::update).delete(people::remove))))
        .route("/api/people/{id}/invite", admin(fresh(post(people::reinvite)).delete(people::cancel_invite)))
        .route("/api/servers", get(servers::list).merge(admin(fresh(post(servers::add)))))
        .route("/api/servers/{id}", admin(fresh(post(servers::update).delete(servers::remove))))
        .route("/api/sites", get(servers::sites))
        .route("/api/backups", admin(get(backups::show).merge(fresh(post(backups::set)))))
        .route("/api/marks/{server}/{site}", get(marks::list).post(marks::add))
        .route("/api/marks/note/{id}", axum::routing::delete(marks::remove))
        .route("/api/s/{server}/{*rest}", any(proxy::forward))
        .route("/api/seo", get(seo::summary))
        .route("/api/seo/{server}/{site}", get(seo::get_report))
        .route("/api/seo/{server}/{site}/run", post(seo::run))
        .route("/api/ai", get(ai::status).merge(admin(fresh(post(ai::update)))))
        .route("/api/ai/token", admin(fresh(post(ai::new_token))))
        .route("/api/ai/check", admin(post(ai::check)))
        .route("/api/ai/jobs/{server}/{site}", get(ai::jobs))
        .route("/api/ai/plan/{server}/{site}", admin(post(ai::plan_now)))
        .route("/api/ai/job/{id}/{act}", admin(post(ai::act)))
        .route("/api/site-updates", admin(get(update::sites::list)))
        .route("/api/site-updates/{server}/{site}", admin(post(update::sites::act)))
        .route("/api/update", admin(get(update::status)))
        .route("/api/update/repo", admin(fresh(post(update::set_repo).delete(update::forget_repo))))
        .route("/api/update/{act}", admin(post(update::act)))
        .route("/api/gsc", get(gsc::status))
        .route("/api/editorial/{server}/{site}", get(editorial::show).merge(admin(post(editorial::edit))))
        .route("/api/editorial/{server}/{site}/publications", admin(get(publications::show).post(publications::edit)))
        .route("/api/editorial/{server}/{site}/keywords", admin(post(editorial::import_metrics)))
        .route("/api/editorial/{server}/{site}/draft/{id}", admin(get(editorial::draft)))
        .route("/api/gsc/account", admin(fresh(post(gsc::connect).delete(gsc::disconnect))))
        .route("/api/gsc/{server}/{site}", get(gsc::report).merge(admin(post(gsc::set_property))))
        .route("/api/gsc/{server}/{site}/sync", post(gsc::sync_now))
        .route("/api/gsc/{server}/{site}/opportunities", get(gsc::opportunities))
        .route("/api/gsc/{server}/{site}/page", get(gsc::page))
        .route("/api/gsc/{server}/{site}/index", get(gsc::index).post(gsc::inspect_now))
        .route("/api/gsc/{server}/{site}/changes", get(gsc::changes))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .route_layer(middleware::from_fn_with_state(state.clone(), signed_in));
    let page = page::Page::load(&state.web_dir, state.auth.base());
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/auth/state", get(auth::state))
        .route("/api/auth/options", post(auth::sign_in_options))
        .route("/api/auth/sign-in", post(auth::sign_in))
        .route("/api/auth/new-options", post(auth::new_key_options))
        .route("/api/auth/new", post(auth::new_key))
        .route("/api/auth/invite", post(auth::invite_info))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/confirm-options", post(auth::confirm_options))
        .route("/api/auth/confirm", post(auth::confirm))
        // the AI helper's runner, with its own key
        .route("/api/ai/runner/next", post(ai::next))
        .route("/api/ai/runner/done", post(ai::done))
        .merge(private)
        .route("/api/{*rest}", any(|| async { util::error(StatusCode::NOT_FOUND, "нет такого адреса") }))
        // the page: built files, and index.html for every address of the page's own router
        .fallback(move |req: Request| page.clone().serve(req))
        .with_state(state)
        .layer(middleware::from_fn(cache_rules))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::overriding(header::REFERRER_POLICY, HeaderValue::from_static("same-origin")))
        .layer(SetResponseHeaderLayer::overriding(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")))
        .layer(SetResponseHeaderLayer::overriding(HeaderName::from_static("x-robots-tag"), HeaderValue::from_static("noindex, nofollow")))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=(), publickey-credentials-get=(self), publickey-credentials-create=(self)"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; \
                 connect-src 'self'; font-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'",
            ),
        ))
}

/// The admin under a path (`/webadmin`): everything moves there, and the domain's root leads to it.
pub fn under(base: &str, app: Router) -> Router {
    if base.is_empty() {
        return app;
    }
    let home = format!("{base}/");
    Router::new().route("/", get(move || async move { Redirect::temporary(&home) })).nest_service(base, app)
}

/// Built files with a hash in their name are kept for a year; the page itself is always asked for.
async fn cache_rules(req: Request, next: Next) -> Response {
    let immutable = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    if res.headers().contains_key(header::CACHE_CONTROL) {
        return res;
    }
    let v = if immutable && res.status() == StatusCode::OK { "public, max-age=31536000, immutable" } else { "no-cache" };
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(v));
    res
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

#[cfg(test)]
mod config_tests {
    #[test]
    fn base_paths() {
        use super::base_path;
        for (v, want) in [(None, ""), (Some(""), ""), (Some("/"), ""), (Some("webadmin"), "/webadmin"), (Some("/webadmin/"), "/webadmin"), (Some("/a/b-c_d.e"), "/a/b-c_d.e")] {
            assert_eq!(base_path(v).as_deref(), Ok(want), "{v:?}");
        }
        for bad in ["/a//b", "/../x", "/a b", "/a?b", "/./a", "/адм"] {
            assert!(base_path(Some(bad)).is_err(), "{bad}");
        }
    }
}
