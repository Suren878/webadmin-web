//! One admin for every site. It keeps the passkeys that open it and the list of site servers it
//! manages (their address and API key), and talks to those servers for the people signed in:
//! articles, visits (the servers count them themselves) and SEO checks (it crawls the sites).
//!
//! The interface is a single page (web/, Svelte + Vite) served from `WEB_DIR`; everything else
//! is under `/api/`. API keys never leave this server.

mod auth;
mod db;
mod gsc;
mod passkey;
mod proxy;
mod seo;
mod servers;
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
    response::Response,
    routing::{any, get, post},
};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

pub struct AppState {
    pub db: db::Db,
    pub auth: auth::Auth,
    /// For the site servers and the crawler.
    pub http: reqwest::Client,
    pub seo: seo::Runs,
    /// Google Search Console: its data and the work on it
    pub gsc: gsc::Gsc,
    pub web_dir: PathBuf,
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
            db_path,
            web_dir: var("WEB_DIR").map_or_else(|| here("web/dist", "../web/dist"), PathBuf::from),
            admin_host: var("ADMIN_HOST").map(|h| h.trim_end_matches('/').trim_start_matches("https://").to_ascii_lowercase()),
        })
    }
}

fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            std::process::exit(2);
        }
    };
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("tokio runtime");
    if let Err(e) = rt.block_on(run(cfg)) {
        eprintln!("fatal: {e}");
        std::process::exit(1);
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
        .user_agent(concat!("webadmin/", env!("CARGO_PKG_VERSION"), " (+https://github.com/Suren878/webadmin)"))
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
    let state: Shared = Arc::new(AppState {
        db,
        auth: auth::Auth::new(cfg.admin_host.clone()),
        http: http_client(),
        seo: seo::Runs::default(),
        gsc: gsc::Gsc::new(search, gsc::google::API),
        web_dir: cfg.web_dir.clone(),
    });
    let addr: SocketAddr = format!("{}:{}", if cfg.host.contains(':') && !cfg.host.starts_with('[') { format!("[{}]", cfg.host) } else { cfg.host.clone() }, cfg.port)
        .parse()
        .map_err(|_| format!("invalid HOST/PORT: {}:{}", cfg.host, cfg.port))?;
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| format!("cannot bind {addr}: {e}"))?;
    eprintln!(
        "admin on http://{addr}  db={}  web={}{}",
        std::fs::canonicalize(&cfg.db_path).unwrap_or(cfg.db_path.clone()).display(),
        cfg.web_dir.display(),
        if cfg.web_dir.join("index.html").is_file() { "" } else { " (not built yet: npm run build in web/)" }
    );
    if state.db.with(|c| auth::count_keys(c)).is_ok_and(|n| n == 0) {
        let code = state.auth.open_setup();
        let at = cfg.admin_host.as_deref().map_or_else(|| format!("http://localhost:{}", cfg.port), |h| format!("https://{h}"));
        eprintln!("no passkey yet. Open this link (it works once, until a restart) to make the first one:");
        eprintln!("  {at}/#setup={code}");
        if cfg.admin_host.is_some() {
            eprintln!("  on this computer: http://localhost:{}/#setup={code}", cfg.port);
        }
    }
    gsc::start(state.clone());
    axum::serve(listener, router(state.clone()))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| format!("server error: {e}"))?;
    state.db.checkpoint();
    state.gsc.store.checkpoint();
    eprintln!("bye");
    Ok(())
}

/// `/api/*` other than signing in: only for a signed-in browser; changes only from the admin's
/// own page (`Origin`), so other sites can not use a signed-in browser.
async fn signed_in(State(st): State<Shared>, req: Request, next: Next) -> Response {
    if !st.auth.signed_in(req.headers()) {
        return util::error(StatusCode::UNAUTHORIZED, "нужно войти");
    }
    if req.method() != Method::GET && req.method() != Method::HEAD && !util::same_origin(req.headers()) {
        return util::error(StatusCode::FORBIDDEN, "запрос пришёл не со страницы админки");
    }
    next.run(req).await
}

pub fn router(state: Shared) -> Router {
    let private = Router::new()
        .route("/api/keys", get(auth::keys))
        .route("/api/keys/{id}", post(auth::update_key).delete(auth::remove_key))
        .route("/api/servers", get(servers::list).post(servers::add))
        .route("/api/servers/{id}", post(servers::update).delete(servers::remove))
        .route("/api/sites", get(servers::sites))
        .route("/api/s/{server}/{*rest}", any(proxy::forward))
        .route("/api/seo", get(seo::summary))
        .route("/api/seo/{server}/{site}", get(seo::get_report))
        .route("/api/seo/{server}/{site}/run", post(seo::run))
        .route("/api/gsc", get(gsc::status))
        .route("/api/gsc/account", post(gsc::connect).delete(gsc::disconnect))
        .route("/api/gsc/{server}/{site}", get(gsc::report).post(gsc::set_property))
        .route("/api/gsc/{server}/{site}/sync", post(gsc::sync_now))
        .route("/api/gsc/{server}/{site}/opportunities", get(gsc::opportunities))
        .route("/api/gsc/{server}/{site}/page", get(gsc::page))
        .route("/api/gsc/{server}/{site}/index", get(gsc::index).post(gsc::inspect_now))
        .route("/api/gsc/{server}/{site}/changes", get(gsc::changes))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .route_layer(middleware::from_fn_with_state(state.clone(), signed_in));
    let web = ServeDir::new(&state.web_dir).append_index_html_on_directories(true).precompressed_br().precompressed_gzip();
    let index = ServeFile::new(state.web_dir.join("index.html"));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/api/auth/state", get(auth::state))
        .route("/api/auth/options", post(auth::sign_in_options))
        .route("/api/auth/sign-in", post(auth::sign_in))
        .route("/api/auth/new-options", post(auth::new_key_options))
        .route("/api/auth/new", post(auth::new_key))
        .route("/api/auth/logout", post(auth::logout))
        .merge(private)
        .route("/api/{*rest}", any(|| async { util::error(StatusCode::NOT_FOUND, "нет такого адреса") }))
        // the page: built files, and index.html for every address of the page's own router
        .fallback_service(web.fallback(index))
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
