//! The admin against a small stand-in site server (its admin API and a few pages), run on a
//! random local port inside the test.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::RawQuery,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, Shared, ai, auth, db, gsc, router, seo};

const KEY: &str = "site-server-key-0123456789abcdef";

fn authed(h: &HeaderMap) -> bool {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) == Some(format!("Bearer {KEY}").as_str())
}

fn page(o: &str, lang: &str, path: &str, title: &str, extra: &str) -> Html<String> {
    let other = if lang == "en" { format!("/ru{path}") } else { path.trim_start_matches("/ru").to_owned() };
    let (en, ru) = if lang == "en" { (path.to_owned(), other) } else { (other, path.to_owned()) };
    Html(format!(
        r#"<!doctype html><html lang="{lang}"><head><title>{title}</title><meta name="description" content="A description long enough to pass the shortest length check.">
        <link rel="canonical" href="{o}{path}"><link rel="alternate" hreflang="en" href="{o}{en}"><link rel="alternate" hreflang="ru" href="{o}{ru}">
        <link rel="alternate" hreflang="x-default" href="{o}{en}"><meta property="og:title" content="t"><meta property="og:image" content="{o}/og.png"></head>
        <body><h1>{title}</h1><a href="/">home</a><a href="/a/">a</a>{extra}</body></html>"#
    ))
}

/// The stand-in server: `/admin/api/sites` and `/admin/api/echo` behind the key, and a small
/// two-language site with planted problems.
async fn site_server() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let o: &'static str = Box::leak(format!("http://{addr}").into_boxed_str());
    let app = Router::new()
        .route(
            "/admin/api/sites",
            get(move |h: HeaderMap| async move {
                if !authed(&h) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "key" }))).into_response();
                }
                Json(json!({ "sites": [{ "host": "", "manifest": { "id": "demo", "origin": o, "defaultLang": "en",
                    "languages": [{ "code": "en", "hreflang": "en" }, { "code": "ru", "hreflang": "ru" }],
                    "pages": [{ "paths": { "en": "/", "ru": "/ru/" } }] } }] }))
                .into_response()
            }),
        )
        .route(
            "/admin/api/echo",
            get(|h: HeaderMap, RawQuery(q): RawQuery| async move {
                if !authed(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let user = h.get("x-admin-user").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
                Json(json!({ "user": user, "query": q, "cookie": h.get(header::COOKIE).is_some() })).into_response()
            })
            .post(|h: HeaderMap, body: String| async move {
                if !authed(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                (StatusCode::CREATED, Json(json!({ "got": body }))).into_response()
            }),
        )
        .route("/robots.txt", get(|| async { "User-agent: *\nDisallow: /admin\n" }))
        .route(
            "/sitemap.xml",
            get(move || async move {
                format!("<urlset><url><loc>{o}/</loc></url><url><loc>{o}/ru/</loc></url><url><loc>{o}/a/</loc></url><url><loc>{o}/old/</loc></url></urlset>")
            }),
        )
        .route("/", get(move || async move { page(o, "en", "/", "Home page of the demo site", r#"<a href="/gone/">broken</a><a href="/admin/x">admin</a>"#) }))
        .route("/ru/", get(move || async move { page(o, "ru", "/ru/", "Главная страница демо", "") }))
        // the same title as the home page, and a Russian version that does not point back
        .route("/a/", get(move || async move { page(o, "en", "/a/", "Home page of the demo site", "") }))
        .route("/ru/a/", get(|| async { Html("<html lang=\"ru\"><head><title>Страница А на русском</title></head><body><h1>А</h1></body></html>") }))
        .route("/old/", get(|| async { (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, "/a/")]) }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

fn state() -> Shared {
    Arc::new(AppState {
        db: db::Db::memory(),
        auth: auth::Auth::new(None),
        http: crate::http_client(),
        seo: seo::Runs::default(),
        gsc: gsc::Gsc::new(gsc::Store::memory(), "http://127.0.0.1:9"),
        web_dir: std::env::temp_dir().join("admin-test-no-web"),
        updates: crate::update::Updates::new(test_dir("update"), String::new()),
        ai: crate::ai::Runs::default(),
    })
}

/// A request from the admin's own page, in a signed-in browser or not.
async fn call(st: &Shared, method: Method, path: &str, body: Option<Value>, signed_in: bool) -> Response {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "localhost:8090").header(header::ORIGIN, "http://localhost:8090");
    if signed_in {
        req = req.header(header::COOKIE, format!("admin={}", st.auth.test_session()));
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    router(st.clone()).oneshot(req.body(body).unwrap()).await.unwrap()
}

async fn json_of(res: Response) -> Value {
    serde_json::from_slice(&to_bytes(res.into_body(), 10 << 20).await.unwrap()).unwrap()
}

/// A new empty folder of its own for one test.
fn test_dir(what: &str) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("webadmin-test-{what}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[tokio::test]
async fn how_many_copies_are_kept_is_the_admins_choice() {
    let dir = test_dir("copies");
    std::fs::create_dir_all(dir.join("backups")).unwrap();
    let st = Arc::new(AppState { db: db::Db::open(&dir.join("admin.sqlite")).unwrap(), ..Arc::into_inner(state()).unwrap() });
    for old in ["admin-2020-01-01", "admin-2020-01-02", "search-2020-01-01"] {
        std::fs::write(dir.join("backups").join(format!("{old}.sqlite")), "copy").unwrap();
    }
    let v = json_of(call(&st, Method::GET, "/api/backups", None, true).await).await;
    assert_eq!((v["keep"].as_i64(), v["copies"].as_array().unwrap().len()), (Some(2), 3));
    assert_eq!(call(&st, Method::POST, "/api/backups", Some(json!({ "keep": 3 })), true).await.status(), StatusCode::BAD_REQUEST);
    // a manager neither sees nor changes them, the admin's or a server's
    let manager = format!("admin={}", st.auth.test_session_as(2, false));
    for path in ["/api/backups", "/api/s/1/backups", "/api/s/1/%62ackups"] {
        let req = Request::builder().uri(path).header(header::HOST, "localhost:8090").header(header::COOKIE, &manager).body(Body::empty()).unwrap();
        assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN, "{path}");
    }
    let v = json_of(call(&st, Method::POST, "/api/backups", Some(json!({ "keep": 1 })), true).await).await;
    assert_eq!((v["keep"].as_i64(), v["copies"].as_array().unwrap().len()), (Some(1), 2));
    assert_eq!(crate::backups::keep(&st), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn updates_from_git() {
    let st = state();
    let dir = test_dir("updates");
    let st = Arc::new(AppState { updates: crate::update::Updates::new(dir.clone(), "0123abc".into()), ..Arc::into_inner(st).unwrap() });
    // for admins only
    let manager = format!("admin={}", st.auth.test_session_as(2, false));
    let req = Request::builder().uri("/api/update").header(header::HOST, "localhost:8090").header(header::COOKIE, manager).body(Body::empty()).unwrap();
    assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);

    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert_eq!((v["repo"].is_null(), v["running"].as_str(), v["updater"]["alive"].as_bool()), (true, Some("0123abc"), Some(false)));
    // nothing to check without a repository; a bad address is refused
    assert_eq!(call(&st, Method::POST, "/api/update/check", None, true).await.status(), StatusCode::BAD_REQUEST);
    let res = call(&st, Method::POST, "/api/update/repo", Some(json!({ "url": "https://tok@github.com/a/b", "branch": "main" })), true).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // an address: kept for the updater, and checked at once
    let v = json_of(call(&st, Method::POST, "/api/update/repo", Some(json!({ "url": "github.com/Suren878/webadmin-web.git", "branch": "" })), true).await).await;
    assert_eq!(v["repo"], json!({ "url": "https://github.com/Suren878/webadmin-web.git", "branch": "main" }));
    let config: Value = serde_json::from_slice(&std::fs::read(dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(config["url"], "https://github.com/Suren878/webadmin-web.git");
    assert_eq!((v["pending"]["action"].as_str(), v["pending"]["branch"].as_str()), (Some("check"), Some("main")));
    // one request at a time
    assert_eq!(call(&st, Method::POST, "/api/update/check", None, true).await.status(), StatusCode::CONFLICT);

    // the updater takes it and answers; it runs
    std::fs::remove_file(dir.join("request.json")).unwrap();
    std::fs::write(dir.join("alive"), "").unwrap();
    std::fs::write(dir.join("log.txt"), (1..=100).map(|i| format!("line {i}\n")).collect::<String>()).unwrap();
    std::fs::write(dir.join("state.json"), r#"{"latest":{"commit":"89abcdef"},"behind":2,"job":null}"#).unwrap();
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert_eq!((v["updater"]["alive"].as_bool(), v["state"]["behind"].as_u64(), v["pending"].is_null()), (Some(true), Some(2), true));
    let log = v["log"].as_str().unwrap();
    assert!(log.starts_with("line 21\n") && log.ends_with("line 100"), "{log}");

    // an update needs the version the page showed
    assert_eq!(call(&st, Method::POST, "/api/update/apply", Some(json!({})), true).await.status(), StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, Method::POST, "/api/update/apply", Some(json!({ "commit": "zz; rm" })), true).await.status(), StatusCode::BAD_REQUEST);
    let v = json_of(call(&st, Method::POST, "/api/update/apply", Some(json!({ "commit": "89ABCDEF" })), true).await).await;
    assert_eq!((v["pending"]["action"].as_str(), v["pending"]["commit"].as_str()), (Some("update"), Some("89abcdef")));
    // while it runs, no second update (a check is fine)
    std::fs::remove_file(dir.join("request.json")).unwrap();
    std::fs::write(dir.join("state.json"), r#"{"job":{"phase":"running"}}"#).unwrap();
    assert_eq!(call(&st, Method::POST, "/api/update/rollback", None, true).await.status(), StatusCode::CONFLICT);
    assert_eq!(call(&st, Method::POST, "/api/update/check", None, true).await.status(), StatusCode::OK);
    assert_eq!(call(&st, Method::POST, "/api/update/nope", None, true).await.status(), StatusCode::NOT_FOUND);

    // forgetting the repository drops its request too
    let v = json_of(call(&st, Method::DELETE, "/api/update/repo", None, true).await).await;
    assert!(v["repo"].is_null() && v["pending"].is_null());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn releases_of_the_folders_own_repository_are_followed_by_themselves() {
    let dir = test_dir("releases");
    let updates = crate::update::Updates::new(dir.clone(), "0123abc".into()).version("v1.2.0".into());
    let st = Arc::new(AppState { updates, ..Arc::into_inner(state()).unwrap() });
    // until the updater has said where the folder comes from, there is no source
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert_eq!((v["repo"].is_null(), v["version"].as_str()), (true, Some("v1.2.0")));
    // then its repository (without the token in its remote) is followed by its releases, and
    // checked at once
    std::fs::write(dir.join("state.json"), json!({ "origin": "https://x-access-token:secret@github.com/someone/webadmin-fork.git", "origin_branch": "main" }).to_string()).unwrap();
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert_eq!(v["repo"], json!({ "url": "https://github.com/someone/webadmin-fork.git", "branch": "main" }));
    assert_eq!(v["track"], "releases");
    assert_eq!((v["pending"]["action"].as_str(), v["pending"]["track"].as_str()), (Some("check"), Some("releases")));
    assert!(!std::fs::read_to_string(dir.join("config.json")).unwrap().contains("secret"));
    // an update asks for the release's commit, the same way
    std::fs::remove_file(dir.join("request.json")).unwrap();
    let v = json_of(call(&st, Method::POST, "/api/update/apply", Some(json!({ "commit": "89abcdef" })), true).await).await;
    assert_eq!((v["pending"]["action"].as_str(), v["pending"]["track"].as_str()), (Some("update"), Some("releases")));
    std::fs::remove_file(dir.join("request.json")).unwrap();

    // turned off: the folder's repository is not taken again
    let v = json_of(call(&st, Method::DELETE, "/api/update/repo", None, true).await).await;
    assert!(v["repo"].is_null() && v["track"].is_null());
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert!(v["repo"].is_null() && v["pending"].is_null());
    // a source given by hand: releases unless the branch is asked for; an unknown way is refused
    let fork = json!({ "url": "https://github.com/someone/webadmin-fork", "branch": "dev", "track": "branch" });
    let v = json_of(call(&st, Method::POST, "/api/update/repo", Some(fork), true).await).await;
    assert_eq!((v["track"].as_str(), v["pending"]["track"].as_str()), (Some("branch"), Some("branch")));
    let bad = json!({ "url": "https://github.com/someone/webadmin-fork", "branch": "dev", "track": "nightly" });
    assert_eq!(call(&st, Method::POST, "/api/update/repo", Some(bad), true).await.status(), StatusCode::BAD_REQUEST);
    std::fs::remove_file(dir.join("request.json")).unwrap();
    let v = json_of(call(&st, Method::POST, "/api/update/repo", Some(json!({ "url": "https://github.com/someone/webadmin-fork", "branch": "main" })), true).await).await;
    assert_eq!(v["track"], "releases");
    // a source saved before there were releases keeps following its branch
    std::fs::write(dir.join("config.json"), json!({ "url": "https://github.com/someone/webadmin-fork", "branch": "main" }).to_string()).unwrap();
    assert_eq!(json_of(call(&st, Method::GET, "/api/update", None, true).await).await["track"], "branch");
    // where the operator gives the source, nothing is taken by itself
    for f in ["config.json", "off", "request.json"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    std::fs::write(dir.join("state.json"), json!({ "origin": "https://github.com/someone/webadmin-fork.git", "managedRepo": { "url": "https://github.com/op/admin", "branch": "stable" } }).to_string()).unwrap();
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert!(v["repo"].is_null() && v["pending"].is_null());
    let v = json_of(call(&st, Method::POST, "/api/update/repo", Some(json!({ "url": "https://github.com/op/admin", "branch": "stable" })), true).await).await;
    assert_eq!(v["track"], "branch");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn managed_update_source_preserves_working_config_and_pending_checks() {
    let dir = test_dir("managed-updates");
    let updates = crate::update::Updates::new(dir.clone(), "0123abc".into());
    let st = Arc::new(AppState { updates, ..Arc::into_inner(state()).unwrap() });
    let path = "/api/update/repo";
    let source = json!({"url":"https://github.com/example/admin","branch":"release"});
    let site = json!({"url":"https://github.com/example/site","branch":"release"});
    std::fs::write(dir.join("state.json"), json!({"managedRepo":source}).to_string()).unwrap();
    // A previous client may already have saved the address of a site.
    std::fs::write(dir.join("config.json"), site.to_string()).unwrap();
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert_eq!(v["updater"]["managedRepo"],source);
    assert_eq!(call(&st, Method::POST,"/api/update/check",None,true).await.status(),StatusCode::CONFLICT);
    assert!(!dir.join("request.json").exists());
    let mut alias = source.clone();
    alias["url"] = json!("https://github.com/example/admin.git/");
    let v = json_of(call(&st, Method::POST, path, Some(alias), true).await).await;
    assert_eq!(v["repo"],source);
    assert_eq!(v["pending"]["url"],source["url"]);
    assert_eq!(v["pending"]["action"],"check");
    let mut wrong_branch = source.clone();
    wrong_branch["branch"] = json!("dev");
    for invalid in [site,wrong_branch] {
        assert_eq!(call(&st,Method::POST,path,Some(invalid),true).await.status(),StatusCode::CONFLICT);
        let after = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
        assert_eq!(after["repo"],source);
        assert_eq!(after["pending"],v["pending"]);
    }
    let off = json_of(call(&st, Method::DELETE, path, None, true).await).await;
    assert!(off["repo"].is_null() && off["pending"].is_null());
    assert_eq!(off["updater"]["managedRepo"],source);
    let restored = json_of(call(&st, Method::POST, path, Some(source.clone()), true).await).await;
    assert_eq!(restored["repo"],source);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_repository_fixed_on_the_server_is_not_changed_from_the_page() {
    let dir = test_dir("pinned-updates");
    let st = Arc::new(AppState { updates: crate::update::Updates::new(dir.clone(), "0123abc".into()), ..Arc::into_inner(state()).unwrap() });
    let ours = "https://github.com/Suren878/webadmin-web";
    // the updater says which one; it is followed by its releases at once
    std::fs::write(dir.join("state.json"), json!({ "pinned": ours, "origin": "https://github.com/someone/else", "origin_branch": "main" }).to_string()).unwrap();
    let v = json_of(call(&st, Method::GET, "/api/update", None, true).await).await;
    assert_eq!((v["updater"]["pinnedRepo"].as_str(), v["repo"]["url"].as_str(), v["track"].as_str()), (Some(ours), Some(ours), Some("releases")));
    std::fs::remove_file(dir.join("request.json")).unwrap();
    // another one is refused, and nothing is asked of the updater; the same one written otherwise,
    // or another way of following it, is fine
    let res = call(&st, Method::POST, "/api/update/repo", Some(json!({ "url": "https://github.com/attacker/webadmin", "branch": "main" })), true).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert!(json_of(res).await["error"].as_str().unwrap().contains("UPDATER_REPO"));
    assert!(!dir.join("request.json").exists());
    let v = json_of(call(&st, Method::POST, "/api/update/repo", Some(json!({ "url": "github.com/suren878/webadmin-web.git", "branch": "dev", "track": "branch" })), true).await).await;
    assert_eq!((v["repo"]["branch"].as_str(), v["track"].as_str()), (Some("dev"), Some("branch")));
    std::fs::remove_file(dir.join("request.json")).unwrap();
    // a source saved before the repository was fixed is not used
    std::fs::write(dir.join("config.json"), json!({ "url": "https://github.com/attacker/webadmin", "branch": "main" }).to_string()).unwrap();
    assert_eq!(call(&st, Method::POST, "/api/update/apply", Some(json!({ "commit": "89abcdef" })), true).await.status(), StatusCode::CONFLICT);
    assert!(!dir.join("request.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn healthy_while_its_databases_answer() {
    let st = state();
    let res = call(&st, Method::GET, "/healthz", None, false).await;
    assert_eq!(res.status(), StatusCode::OK);
    st.db.with(|c| c.execute_batch("ALTER TABLE people RENAME TO gone")).unwrap();
    let res = call(&st, Method::GET, "/healthz", None, false).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn needs_signing_in() {
    let st = state();
    for path in ["/api/servers", "/api/sites", "/api/keys", "/api/seo", "/api/s/1/sites"] {
        assert_eq!(call(&st, Method::GET, path, None, false).await.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let v = json_of(call(&st, Method::GET, "/api/auth/state", None, false).await).await;
    assert_eq!((v["signedIn"].as_bool(), v["hasKeys"].as_bool(), v["passkeysHere"].as_bool()), (Some(false), Some(false), Some(true)));
    // writes from another site's page are refused even when signed in
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/servers")
        .header(header::HOST, "localhost:8090")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::COOKIE, format!("admin={}", st.auth.test_session()))
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    assert_eq!(call(&st, Method::GET, "/api/nope", None, true).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn servers_and_proxy() {
    let st = state();
    let addr = site_server().await;
    let url = format!("http://{addr}");

    // a wrong key, a dead address, an address with a path: refused before saving
    let res = call(&st, Method::POST, "/api/servers", Some(json!({ "name": "Demo", "url": url, "key": "wrong-key" })), true).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert!(json_of(res).await["error"].as_str().unwrap().contains("ключ"));
    let res = call(&st, Method::POST, "/api/servers", Some(json!({ "url": "http://127.0.0.1:1", "key": KEY })), true).await;
    assert!(json_of(res).await["error"].as_str().unwrap().contains("не отвечает"));
    let res = call(&st, Method::POST, "/api/servers", Some(json!({ "url": format!("{url}/admin"), "key": KEY })), true).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let v = json_of(call(&st, Method::POST, "/api/servers", Some(json!({ "name": "Demo", "url": format!("{url}/"), "key": KEY })), true).await).await;
    let id = v["id"].as_i64().unwrap();
    assert_eq!(v["sites"][0]["manifest"]["id"], "demo");
    let v = json_of(call(&st, Method::GET, "/api/servers", None, true).await).await;
    assert_eq!(v["servers"][0]["url"], url);
    assert!(!v.to_string().contains(KEY), "the key never reaches the browser");
    let v = json_of(call(&st, Method::GET, "/api/sites", None, true).await).await;
    assert_eq!(v["servers"][0]["sites"][0]["base"], url);
    assert!(!v.to_string().contains(KEY));

    // the proxy adds the key and who edits, passes the query, drops the browser's cookies
    let v = json_of(call(&st, Method::GET, &format!("/api/s/{id}/echo?site=demo&q=%D1%8F"), None, true).await).await;
    assert_eq!((v["user"].as_str(), v["query"].as_str(), v["cookie"].as_bool()), (Some("admin"), Some("site=demo&q=%D1%8F"), Some(false)));
    let res = call(&st, Method::POST, &format!("/api/s/{id}/echo"), Some(json!({ "a": 1 })), true).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(json_of(res).await["got"], "{\"a\":1}");
    for bad in ["..%2Fx", "a//b"] {
        assert_eq!(call(&st, Method::GET, &format!("/api/s/{id}/{bad}"), None, true).await.status(), StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(call(&st, Method::GET, "/api/s/999/sites", None, true).await.status(), StatusCode::NOT_FOUND);

    // renaming keeps the key; a new wrong key is refused; removing forgets the server
    assert_eq!(call(&st, Method::POST, &format!("/api/servers/{id}"), Some(json!({ "name": "Renamed" })), true).await.status(), StatusCode::OK);
    assert_eq!(call(&st, Method::POST, &format!("/api/servers/{id}"), Some(json!({ "key": "bad" })), true).await.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(call(&st, Method::GET, "/api/servers", None, true).await).await["servers"][0]["name"], "Renamed");
    assert_eq!(call(&st, Method::DELETE, &format!("/api/servers/{id}"), None, true).await.status(), StatusCode::OK);
    assert_eq!(json_of(call(&st, Method::GET, "/api/servers", None, true).await).await["servers"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn seo_walk_finds_the_planted_problems() {
    let st = state();
    let addr = site_server().await;
    let v = json_of(call(&st, Method::POST, "/api/servers", Some(json!({ "url": format!("http://{addr}"), "key": KEY })), true).await).await;
    let id = v["id"].as_i64().unwrap();
    let res = call(&st, Method::POST, &format!("/api/seo/{id}/demo/run"), None, true).await;
    assert_eq!(res.status(), StatusCode::OK);
    let mut report = Value::Null;
    for _ in 0..200 {
        let v = json_of(call(&st, Method::GET, &format!("/api/seo/{id}/demo"), None, true).await).await;
        if v["running"].is_null() && !v["report"].is_null() {
            report = v["report"].clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let issues = report["issues"].as_array().expect("a report");
    let codes: Vec<&str> = issues.iter().map(|i| i["code"].as_str().unwrap()).collect();
    let items = |code: &str| issues.iter().find(|i| i["code"] == code).map(|i| i["items"].clone()).unwrap_or(Value::Null);
    for code in ["broken_link", "redirect_in_sitemap", "title_duplicate", "hreflang_no_return", "desc_missing", "canonical_missing"] {
        assert!(codes.contains(&code), "{code} not in {codes:?}");
    }
    assert!(items("broken_link")[0]["url"].as_str().unwrap().ends_with("/gone/"));
    assert!(items("broken_link")[0]["detail"].as_str().unwrap().contains("ответ 404"));
    assert!(!report.to_string().contains("/admin/x"), "robots.txt Disallow is respected");
    assert!(report["pages"].as_u64().unwrap() >= 4, "{report}");
    assert_eq!(report["sitemap"], 4);
    assert!(report["counts"]["error"].as_u64().unwrap() >= 1);
    assert_eq!(issues[0]["severity"], "error", "worst first");
    let v = json_of(call(&st, Method::GET, "/api/seo", None, true).await).await;
    assert_eq!(v["reports"][0]["site"], "demo");
}

#[tokio::test]
async fn a_walk_that_fails_is_not_shown_as_running_for_ever() {
    let st = state();
    let addr = site_server().await;
    let v = json_of(call(&st, Method::POST, "/api/servers", Some(json!({ "url": format!("http://{addr}"), "key": KEY })), true).await).await;
    let id = v["id"].as_i64().unwrap();
    let running = || async { json_of(call(&st, Method::GET, &format!("/api/seo/{id}/demo"), None, true).await).await["running"].clone() };
    // a walk running: shown so, and not started twice
    let held = seo::hold_running(&st, id, "demo").unwrap();
    assert!(!running().await.is_null());
    assert_eq!(call(&st, Method::POST, &format!("/api/seo/{id}/demo/run"), None, true).await.status(), StatusCode::CONFLICT);
    drop(held);
    assert!(running().await.is_null());
    // one whose task panicked ends as well: the next one can start (the daily walks would
    // otherwise wait for it for ever)
    let st2 = st.clone();
    assert!(tokio::spawn(async move { let _walk = seo::hold_running(&st2, id, "demo").unwrap(); panic!("a walk that fails") }).await.is_err());
    assert!(running().await.is_null());
    let walk = seo::start(&st, id, "demo").await.unwrap();
    assert!(!running().await.is_null());
    walk.await.unwrap();
    let v = json_of(call(&st, Method::GET, &format!("/api/seo/{id}/demo"), None, true).await).await;
    assert!(v["running"].is_null() && v["report"]["timedOut"] == false, "{v}");
}

// ---------------------------------------------------------------- passkeys

use crate::passkey::testkey::Authenticator;

/// The admin's page on admin.example.com behind TLS: what its passkey requests carry.
struct Page {
    cookie: Option<String>,
}

const RP: &str = "admin.example.com";
const ORIGIN: &str = "https://admin.example.com";

fn tls_state() -> Shared {
    tls_state_under("")
}

/// The admin under a path of the domain (`/webadmin`), as behind a site's Caddy.
fn tls_state_under(base: &str) -> Shared {
    Arc::new(AppState {
        db: db::Db::memory(),
        auth: auth::Auth::new(Some(RP.into())).under(base),
        http: crate::http_client(),
        seo: seo::Runs::default(),
        gsc: gsc::Gsc::new(gsc::Store::memory(), "http://127.0.0.1:9"),
        web_dir: std::env::temp_dir().join("admin-test-no-web"),
        updates: crate::update::Updates::new(test_dir("update"), String::new()),
        ai: crate::ai::Runs::default(),
    })
}

async fn raw(st: &Shared, method: Method, host: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Response {
    // the paths of the tests are the admin's own; under a path they move there
    let base = st.auth.base();
    let mut req = Request::builder().method(method).uri(format!("{base}{path}")).header(header::HOST, host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    crate::under(base, router(st.clone())).oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap()
}

fn set_cookies(res: &Response) -> Vec<String> {
    res.headers().get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap().to_owned()).collect()
}

fn cookie_pair(set: &[String], name: &str) -> Option<String> {
    set.iter().find(|c| c.starts_with(&format!("{name}="))).map(|c| c.split(';').next().unwrap().to_owned())
}

impl Page {
    async fn send(&self, st: &Shared, method: Method, path: &str, body: &Value) -> Response {
        let mut h = vec![("x-forwarded-proto", "https"), ("origin", ORIGIN), ("content-type", "application/json")];
        if let Some(c) = &self.cookie {
            h.push(("cookie", c.as_str()));
        }
        raw(st, method, RP, path, &h, &body.to_string()).await
    }
    async fn post(&self, st: &Shared, path: &str, body: &Value) -> Response {
        self.send(st, Method::POST, path, body).await
    }
    async fn get(&self, st: &Shared, path: &str) -> Response {
        self.send(st, Method::GET, path, &json!({})).await
    }
    /// A passkey made by `a`: with the first key's link (`setup`), an invitation, or for oneself.
    async fn make_key(&self, st: &Shared, a: &Authenticator, setup: &str) -> Response {
        self.make_key_by(st, a, json!({ "setup": setup })).await
    }
    async fn make_key_by(&self, st: &Shared, a: &Authenticator, how: Value) -> Response {
        let o = self.post(st, "/api/auth/new-options", &how).await;
        if o.status() != StatusCode::OK {
            return o;
        }
        let o = json_of(o).await;
        let ch = o["challenge"].as_str().expect("options").to_owned();
        assert_eq!(o["rp"]["id"], RP);
        let mut body = a.new_key_json(&ch, RP, ORIGIN);
        for (k, v) in how.as_object().unwrap() {
            body[k] = v.clone();
        }
        body["name"] = "Ключ на Mac".into();
        self.post(st, "/api/auth/new", &body).await
    }
    async fn sign_in(&self, st: &Shared, a: &Authenticator) -> Response {
        let o = json_of(self.post(st, "/api/auth/options", &json!({})).await).await;
        assert_eq!(o["rpId"], RP);
        let ch = o["challenge"].as_str().unwrap().to_owned();
        self.post(st, "/api/auth/sign-in", &a.sign_in_json(&ch, RP, ORIGIN)).await
    }
}

#[tokio::test]
async fn passkeys_first_key_sign_in_and_out() {
    let st = &tls_state();
    let nobody = Page { cookie: None };
    let mac = Authenticator::new(b"mac-key");

    let v = json_of(nobody.get(st, "/api/auth/state").await).await;
    assert_eq!((v["hasKeys"].as_bool(), v["signedIn"].as_bool()), (Some(false), Some(false)));
    // without the one-time link nobody can make the first key
    assert_eq!(nobody.post(st, "/api/auth/new-options", &json!({})).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(nobody.post(st, "/api/auth/new-options", &json!({ "setup": "guess" })).await.status(), StatusCode::FORBIDDEN);

    // the link makes the first key and signs in
    let code = st.auth.open_setup();
    let res = nobody.make_key(st, &mac, &code).await;
    assert_eq!(res.status(), StatusCode::OK);
    let set = set_cookies(&res);
    assert!(set[0].starts_with("__Host-admin=") && set[0].contains("; Secure") && set[0].contains("HttpOnly"), "{set:?}");
    let me = Page { cookie: cookie_pair(&set, "__Host-admin") };
    let v = json_of(me.get(st, "/api/auth/state").await).await;
    assert_eq!((v["signedIn"].as_bool(), v["key"].as_str()), (Some(true), Some("Связка ключей iCloud")), "named by its maker");
    assert_eq!(me.get(st, "/api/servers").await.status(), StatusCode::OK);
    // the link works once
    assert_eq!(nobody.post(st, "/api/auth/new-options", &json!({ "setup": code })).await.status(), StatusCode::FORBIDDEN);

    // signing in with the key; someone else's key, a replayed answer, a phishing page: no
    let res = nobody.sign_in(st, &mac).await;
    assert_eq!(res.status(), StatusCode::OK);
    let session = Page { cookie: cookie_pair(&set_cookies(&res), "__Host-admin") };
    assert_eq!(session.get(st, "/api/keys").await.status(), StatusCode::OK);
    assert_eq!(nobody.sign_in(st, &Authenticator::new(b"other")).await.status(), StatusCode::UNAUTHORIZED);
    let o = json_of(nobody.post(st, "/api/auth/options", &json!({})).await).await;
    let answer = mac.sign_in_json(o["challenge"].as_str().unwrap(), RP, ORIGIN);
    assert_eq!(nobody.post(st, "/api/auth/sign-in", &answer).await.status(), StatusCode::OK);
    assert_eq!(nobody.post(st, "/api/auth/sign-in", &answer).await.status(), StatusCode::BAD_REQUEST, "a challenge works once");
    let o = json_of(nobody.post(st, "/api/auth/options", &json!({})).await).await;
    let phished = mac.sign_in_json(o["challenge"].as_str().unwrap(), RP, "https://admin-tools.example");
    assert_eq!(nobody.post(st, "/api/auth/sign-in", &phished).await.status(), StatusCode::UNAUTHORIZED);
    // over plain HTTP, or on another domain: no passkeys
    let h = [("origin", "http://admin.example.com"), ("content-type", "application/json")];
    assert_eq!(raw(st, Method::POST, RP, "/api/auth/options", &h, "{}").await.status(), StatusCode::BAD_REQUEST);
    let h = [("x-forwarded-proto", "https"), ("origin", "https://tools.example.com"), ("content-type", "application/json")];
    assert_eq!(raw(st, Method::POST, "tools.example.com", "/api/auth/options", &h, "{}").await.status(), StatusCode::BAD_REQUEST);

    // keys are renamed; the person's name goes into the sites' revisions
    let keys = json_of(me.get(st, "/api/keys").await).await;
    let mac_id = keys["keys"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(me.post(st, &format!("/api/keys/{mac_id}"), &json!({ "name": "Рабочий Mac" })).await.status(), StatusCode::OK);
    assert_eq!(json_of(me.get(st, "/api/keys").await).await["keys"][0]["name"], "Рабочий Mac");
    let my_id = json_of(me.get(st, "/api/auth/state").await).await["personId"].as_i64().unwrap();
    assert_eq!(me.post(st, &format!("/api/people/{my_id}"), &json!({ "name": "Анна" })).await.status(), StatusCode::OK);
    assert_eq!(crate::auth::person(st, &{
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, me.cookie.clone().unwrap().parse().unwrap());
        h
    }), "Анна");
    // the last key can not go; a second one can, and removing it ends its sessions
    assert_eq!(me.send(st, Method::DELETE, &format!("/api/keys/{mac_id}"), &json!({})).await.status(), StatusCode::CONFLICT);
    let phone = Authenticator::new(b"phone-key");
    assert_eq!(me.make_key_by(st, &phone, json!({})).await.status(), StatusCode::OK);
    assert_eq!(me.make_key_by(st, &phone, json!({})).await.status(), StatusCode::CONFLICT, "the same key twice");
    let res = nobody.sign_in(st, &phone).await;
    let phone_session = Page { cookie: cookie_pair(&set_cookies(&res), "__Host-admin") };
    let keys = json_of(me.get(st, "/api/keys").await).await;
    let phone_id = keys["keys"].as_array().unwrap().iter().find(|k| k["id"] != mac_id.as_str()).unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(me.send(st, Method::DELETE, &format!("/api/keys/{phone_id}"), &json!({})).await.status(), StatusCode::OK);
    assert_eq!(phone_session.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);

    // signing out ends that session only
    let res = session.post(st, "/api/auth/logout", &json!({})).await;
    assert!(set_cookies(&res).iter().any(|s| s.starts_with("__Host-admin=;") && s.contains("Max-Age=0")));
    assert_eq!(session.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(me.get(st, "/api/keys").await.status(), StatusCode::OK);
    let forged = Page { cookie: Some("__Host-admin=forged".into()) };
    assert_eq!(forged.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn under_a_path_of_the_sites_domain() {
    let st = &tls_state_under("/webadmin");
    let get = |path: &'static str| {
        let req = Request::get(path).header(header::HOST, RP).header("x-forwarded-proto", "https").body(Body::empty()).unwrap();
        crate::under("/webadmin", router(st.clone())).oneshot(req)
    };
    // the domain's root leads to the admin; outside its path nothing is the admin's
    let res = get("/").await.unwrap();
    assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(res.headers()[header::LOCATION], "/webadmin/");
    assert_eq!(get("/api/auth/state").await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(get("/webadmin/healthz").await.unwrap().status(), StatusCode::OK);
    assert_eq!(get("/webadmin/api/servers").await.unwrap().status(), StatusCode::UNAUTHORIZED);

    // the first key by the link; the session cookie goes only to /webadmin, never to the site
    let mac = Authenticator::new(b"mac-key");
    let code = st.auth.open_setup();
    let res = Page { cookie: None }.make_key(st, &mac, &code).await;
    assert_eq!(res.status(), StatusCode::OK);
    let set = set_cookies(&res);
    assert!(set[0].starts_with("__Secure-admin=") && set[0].contains("; Path=/webadmin;") && set[0].contains("; Secure"), "{set:?}");
    let me = Page { cookie: cookie_pair(&set, "__Secure-admin") };
    assert_eq!(me.get(st, "/api/servers").await.status(), StatusCode::OK);
    // a cookie of the whole domain is not this admin's
    assert_eq!(Page { cookie: me.cookie.as_ref().map(|c| c.replace("__Secure-admin", "__Host-admin")) }.get(st, "/api/servers").await.status(), StatusCode::UNAUTHORIZED);
    // signing in again and out
    let res = Page { cookie: None }.sign_in(st, &mac).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = me.post(st, "/api/auth/logout", &json!({})).await;
    assert!(set_cookies(&res).iter().any(|c| c.starts_with("__Secure-admin=;") && c.contains("Path=/webadmin") && c.contains("Max-Age=0")), "{:?}", set_cookies(&res));
    assert_eq!(me.get(st, "/api/servers").await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn weighty_actions_need_the_passkey_used_lately() {
    let st = &tls_state();
    let nobody = Page { cookie: None };
    let mac = Authenticator::new(b"mac-key");
    let res = nobody.make_key(st, &mac, &st.auth.open_setup()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let me = session_of(&res);
    let server = json!({ "url": "http://127.0.0.1:9", "key": "k" });
    let weighty = || me.post(st, "/api/servers", &server);
    let asked = |res: Response| async move { res.status() == StatusCode::FORBIDDEN && json_of(res).await["confirm"] == true };
    // just signed in: it goes through (and is refused for the server not answering, not for the key)
    assert!(!asked(weighty().await).await);
    // ten minutes on, the passkey is asked for; reading and checking are not weighty
    st.auth.test_age(std::time::Duration::from_secs(11 * 60));
    assert!(asked(weighty().await).await);
    assert_eq!(me.get(st, "/api/servers").await.status(), StatusCode::OK);
    assert!(asked(me.post(st, "/api/update/apply", &json!({ "commit": "abcdef1" })).await).await);
    assert!(!asked(me.post(st, "/api/update/check", &json!({})).await).await);
    assert!(asked(me.post(st, "/api/update/repo", &json!({ "url": "https://github.com/someone/else" })).await).await);
    assert!(asked(me.make_key_by(st, &Authenticator::new(b"phone-key"), json!({})).await).await, "a key for oneself");
    // confirming: with a key of the person signed in, a challenge for confirming, once
    assert_eq!(nobody.post(st, "/api/auth/confirm-options", &json!({})).await.status(), StatusCode::UNAUTHORIZED);
    let o = json_of(me.post(st, "/api/auth/confirm-options", &json!({})).await).await;
    assert_eq!(o["allow"].as_array().map(Vec::len), Some(1));
    let ch = o["challenge"].as_str().unwrap().to_owned();
    let stranger = Authenticator::new(b"other-key").sign_in_json(&ch, RP, ORIGIN);
    assert_eq!(me.post(st, "/api/auth/confirm", &stranger).await.status(), StatusCode::UNAUTHORIZED);
    let sign_in = json_of(nobody.post(st, "/api/auth/options", &json!({})).await).await;
    let wrong_kind = mac.sign_in_json(sign_in["challenge"].as_str().unwrap(), RP, ORIGIN);
    assert_eq!(me.post(st, "/api/auth/confirm", &wrong_kind).await.status(), StatusCode::BAD_REQUEST, "a sign-in's challenge does not confirm");
    let answer = mac.sign_in_json(&ch, RP, ORIGIN);
    assert_eq!(me.post(st, "/api/auth/confirm", &answer).await.status(), StatusCode::OK);
    assert_eq!(me.post(st, "/api/auth/confirm", &answer).await.status(), StatusCode::BAD_REQUEST, "once");
    assert!(!asked(weighty().await).await);
    // a confirmation counts for its own session only
    let other = session_of(&nobody.sign_in(st, &mac).await);
    st.auth.test_age(std::time::Duration::from_secs(11 * 60));
    let o = json_of(other.post(st, "/api/auth/confirm-options", &json!({})).await).await;
    assert_eq!(other.post(st, "/api/auth/confirm", &mac.sign_in_json(o["challenge"].as_str().unwrap(), RP, ORIGIN)).await.status(), StatusCode::OK);
    assert!(!asked(other.post(st, "/api/servers", &server).await).await);
    assert!(asked(weighty().await).await);
}

#[tokio::test]
async fn sessions_outlive_a_restart() {
    let dir = test_dir("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("admin.sqlite");
    // the admin started on its file, as after an update
    let start = || {
        let db = db::Db::open(&file).unwrap();
        let auth = auth::Auth::new(Some(RP.into())).keep_in(&file).unwrap();
        Arc::new(AppState { db, auth, ..Arc::into_inner(tls_state()).unwrap() })
    };
    let st = &start();
    let nobody = Page { cookie: None };
    let mac = Authenticator::new(b"mac-key");
    let me = session_of(&nobody.make_key(st, &mac, &st.auth.open_setup()).await);
    let phone = Authenticator::new(b"phone-key");
    assert_eq!(me.make_key_by(st, &phone, json!({})).await.status(), StatusCode::OK);
    let on_phone = session_of(&nobody.sign_in(st, &phone).await);
    let leaving = session_of(&nobody.sign_in(st, &mac).await);
    assert_eq!(leaving.post(st, "/api/auth/logout", &json!({})).await.status(), StatusCode::OK);
    // a colleague, a manager, signed in too
    let invite = json_of(me.post(st, "/api/people", &json!({ "name": "Ира", "role": "manager" })).await).await;
    let code = invite["code"].as_str().unwrap().to_owned();
    let ira = session_of(&nobody.make_key_by(st, &Authenticator::new(b"ira-key"), json!({ "invite": code })).await);
    assert_eq!(ira.get(st, "/api/servers").await.status(), StatusCode::OK);
    let ira_id = json_of(ira.get(st, "/api/auth/state").await).await["personId"].as_i64().unwrap();

    // after the restart: still signed in, with the role of now; signed out stays out
    let st = &start();
    assert_eq!(me.get(st, "/api/keys").await.status(), StatusCode::OK);
    assert_eq!(on_phone.get(st, "/api/keys").await.status(), StatusCode::OK);
    assert_eq!(leaving.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(Page { cookie: Some("__Host-admin=forged".into()) }.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(ira.get(st, "/api/people").await.status(), StatusCode::FORBIDDEN, "a manager");
    // the passkey of before the restart does not count for a weighty action: it is asked again
    let res = me.post(st, "/api/servers", &json!({ "url": "http://127.0.0.1:9", "key": "k" })).await;
    assert!(res.status() != StatusCode::FORBIDDEN, "signed in a moment ago: fresh");
    st.auth.test_age(std::time::Duration::from_secs(11 * 60));
    let res = me.post(st, "/api/servers", &json!({ "url": "http://127.0.0.1:9", "key": "k" })).await;
    assert_eq!(json_of(res).await["confirm"], true);
    let o = json_of(me.post(st, "/api/auth/confirm-options", &json!({})).await).await;
    assert_eq!(me.post(st, "/api/auth/confirm", &mac.sign_in_json(o["challenge"].as_str().unwrap(), RP, ORIGIN)).await.status(), StatusCode::OK);
    // a key removed, a person removed: their sessions end, and do not come back after a restart
    let keys = json_of(me.get(st, "/api/keys").await).await;
    let phone_id = keys["keys"].as_array().unwrap().iter().find(|k| k["id"] != json!(mac.id_b64())).unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(me.send(st, Method::DELETE, &format!("/api/keys/{phone_id}"), &json!({})).await.status(), StatusCode::OK);
    assert_eq!(me.send(st, Method::DELETE, &format!("/api/people/{ira_id}"), &json!({})).await.status(), StatusCode::OK);
    let st = &start();
    assert_eq!(me.get(st, "/api/keys").await.status(), StatusCode::OK);
    assert_eq!(on_phone.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(ira.get(st, "/api/servers").await.status(), StatusCode::UNAUTHORIZED);
    // only the SHA-256 of a cookie is kept
    let cookie = me.cookie.as_deref().unwrap().split('=').nth(1).unwrap().to_owned();
    let kept: Vec<Vec<u8>> = st.db.with(|c| c.prepare("SELECT hash FROM sessions")?.query_map([], |r| r.get(0))?.collect()).unwrap();
    assert!(kept.contains(&crate::auth::hash(&cookie).to_vec()) && !kept.iter().any(|h| h == cookie.as_bytes()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The cookie of a session from a response that signed someone in.
fn session_of(res: &Response) -> Page {
    Page { cookie: cookie_pair(&set_cookies(res), "__Host-admin") }
}

#[tokio::test]
async fn people_roles_and_invitations() {
    let st = &tls_state();
    let nobody = Page { cookie: None };

    // the first admin, by the link the server printed, with their name
    let code = st.auth.open_setup();
    let o = json_of(nobody.post(st, "/api/auth/new-options", &json!({ "setup": code, "who": "Алексей" })).await).await;
    assert_eq!((o["user"]["name"].as_str(), o["user"]["id"].as_str()), (Some("Алексей"), Some("YWRtaW4")));
    let alex_mac = Authenticator::new(b"alex-mac");
    let res = nobody.make_key_by(st, &alex_mac, json!({ "setup": code, "who": "Алексей" })).await;
    assert_eq!(res.status(), StatusCode::OK);
    let alex = session_of(&res);
    let v = json_of(alex.get(st, "/api/auth/state").await).await;
    assert_eq!((v["person"].as_str(), v["role"].as_str()), (Some("Алексей"), Some("admin")));
    let alex_id = v["personId"].as_i64().unwrap();

    // an invitation: a person, a role and a link that works once
    let res = alex.post(st, "/api/people", &json!({ "name": "Анна", "role": "manager" })).await;
    assert_eq!(res.status(), StatusCode::OK);
    let inv = json_of(res).await;
    let (anna_id, code) = (inv["id"].as_i64().unwrap(), inv["code"].as_str().unwrap().to_owned());
    assert!(inv["until"].as_i64().unwrap() > crate::util::now_secs() + 6 * 86_400);
    let v = json_of(nobody.post(st, "/api/auth/invite", &json!({ "invite": code })).await).await;
    assert_eq!((v["name"].as_str(), v["role"].as_str()), (Some("Анна"), Some("manager")));
    assert_eq!(nobody.post(st, "/api/auth/invite", &json!({ "invite": "guess" })).await.status(), StatusCode::NOT_FOUND);
    // her own user handle, so a shared device keeps both keys
    let o = json_of(nobody.post(st, "/api/auth/new-options", &json!({ "invite": code })).await).await;
    assert_eq!(o["user"]["name"], "Анна");
    assert_ne!(o["user"]["id"], "YWRtaW4");
    let phone = Authenticator::new(b"anna-phone");
    let res = nobody.make_key_by(st, &phone, json!({ "invite": code })).await;
    assert_eq!(res.status(), StatusCode::OK);
    let anna = session_of(&res);
    let v = json_of(anna.get(st, "/api/auth/state").await).await;
    assert_eq!((v["person"].as_str(), v["role"].as_str()), (Some("Анна"), Some("manager")));
    assert_eq!(nobody.make_key_by(st, &Authenticator::new(b"thief"), json!({ "invite": code })).await.status(), StatusCode::FORBIDDEN, "once");

    // a manager sees and works with the sites, but not the servers, Google or the people
    assert_eq!(anna.get(st, "/api/servers").await.status(), StatusCode::OK);
    assert_eq!(anna.get(st, "/api/sites").await.status(), StatusCode::OK);
    assert_eq!(anna.get(st, "/api/gsc").await.status(), StatusCode::OK);
    for (m, path) in [(Method::POST, "/api/servers"), (Method::POST, "/api/servers/1"), (Method::DELETE, "/api/servers/1"), (Method::POST, "/api/gsc/account"),
                      (Method::DELETE, "/api/gsc/account"), (Method::POST, "/api/gsc/1/tools"), (Method::GET, "/api/people"), (Method::POST, "/api/people")] {
        assert_eq!(anna.send(st, m.clone(), path, &json!({ "name": "X" })).await.status(), StatusCode::FORBIDDEN, "{m} {path}");
    }
    // her keys are hers: she sees and removes only her own
    let keys = json_of(anna.get(st, "/api/keys").await).await;
    assert_eq!(keys["keys"].as_array().unwrap().len(), 1);
    let alex_key = json_of(alex.get(st, "/api/keys").await).await["keys"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(anna.send(st, Method::DELETE, &format!("/api/keys/{alex_key}"), &json!({})).await.status(), StatusCode::NOT_FOUND);

    // a new role applies at once, in her open session too
    assert_eq!(alex.post(st, &format!("/api/people/{anna_id}"), &json!({ "role": "admin" })).await.status(), StatusCode::OK);
    assert_eq!(anna.get(st, "/api/people").await.status(), StatusCode::OK);
    let people = json_of(alex.get(st, "/api/people").await).await;
    assert_eq!(people["people"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap(), p["role"].as_str().unwrap(), p["keys"].as_i64().unwrap(), p["me"].as_bool().unwrap())).collect::<Vec<_>>(),
               vec![("Алексей", "admin", 1, true), ("Анна", "admin", 1, false)]);
    assert_eq!(alex.post(st, &format!("/api/people/{anna_id}"), &json!({ "role": "manager" })).await.status(), StatusCode::OK);
    assert_eq!(anna.get(st, "/api/people").await.status(), StatusCode::FORBIDDEN);
    // there is always an admin who can sign in
    assert_eq!(alex.post(st, &format!("/api/people/{alex_id}"), &json!({ "role": "manager" })).await.status(), StatusCode::CONFLICT);
    assert_eq!(alex.send(st, Method::DELETE, &format!("/api/people/{alex_id}"), &json!({})).await.status(), StatusCode::CONFLICT);
    assert_eq!(alex.post(st, &format!("/api/people/{anna_id}"), &json!({ "role": "owner" })).await.status(), StatusCode::BAD_REQUEST);

    // a lost phone: a new link adds a key to her own; the older link stops working
    let first = json_of(alex.post(st, &format!("/api/people/{anna_id}/invite"), &json!({})).await).await["code"].as_str().unwrap().to_owned();
    let second = json_of(alex.post(st, &format!("/api/people/{anna_id}/invite"), &json!({})).await).await["code"].as_str().unwrap().to_owned();
    assert_eq!(nobody.post(st, "/api/auth/invite", &json!({ "invite": first })).await.status(), StatusCode::NOT_FOUND);
    let res = nobody.make_key_by(st, &Authenticator::new(b"anna-new-phone"), json!({ "invite": second })).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_of(session_of(&res).get(st, "/api/keys").await).await["keys"].as_array().unwrap().len(), 2);
    // cancelled and outdated links
    let third = json_of(alex.post(st, &format!("/api/people/{anna_id}/invite"), &json!({})).await).await["code"].as_str().unwrap().to_owned();
    assert_eq!(alex.send(st, Method::DELETE, &format!("/api/people/{anna_id}/invite"), &json!({})).await.status(), StatusCode::OK);
    assert_eq!(nobody.post(st, "/api/auth/invite", &json!({ "invite": third })).await.status(), StatusCode::NOT_FOUND);
    let old = json_of(alex.post(st, "/api/people", &json!({ "name": "Борис", "role": "admin" })).await).await;
    st.db.with(|c| c.execute("UPDATE invites SET until = 1 WHERE person = ?1", [old["id"].as_i64().unwrap()])).unwrap();
    assert_eq!(nobody.post(st, "/api/auth/invite", &json!({ "invite": old["code"] })).await.status(), StatusCode::NOT_FOUND);
    // Борис never made a key: he does not count as an admin who can sign in
    assert_eq!(alex.post(st, &format!("/api/people/{alex_id}"), &json!({ "role": "manager" })).await.status(), StatusCode::CONFLICT);

    // removing her: her sessions end and her keys no longer open the admin
    assert_eq!(alex.send(st, Method::DELETE, &format!("/api/people/{anna_id}"), &json!({})).await.status(), StatusCode::OK);
    assert_eq!(anna.get(st, "/api/keys").await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(nobody.sign_in(st, &phone).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(nobody.sign_in(st, &alex_mac).await.status(), StatusCode::OK);
}

/// A request as `cookie`'s session.
async fn as_session(st: &Shared, cookie: &str, method: Method, path: &str, body: Option<Value>) -> Response {
    let req = Request::builder().method(method).uri(path).header(header::HOST, "localhost:8090").header(header::ORIGIN, "http://localhost:8090").header(header::COOKIE, format!("admin={cookie}"));
    router(st.clone()).oneshot(req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string()))).unwrap()).await.unwrap()
}

#[tokio::test]
async fn notes_on_the_charts() {
    let st = state();
    let (admin, anna, boris) = (st.auth.test_session_as(1, true), st.auth.test_session_as(2, false), st.auth.test_session_as(3, false));
    let at = crate::util::now_secs() - 3 * 86_400;
    let add = |who: String, text: &'static str| {
        let st = st.clone();
        async move { as_session(&st, &who, Method::POST, "/api/marks/9/pdf", Some(json!({ "at": at, "text": text }))).await }
    };
    assert_eq!(add(anna.clone(), "Запустили рекламу").await.status(), StatusCode::OK, "a manager may add notes");
    assert_eq!(add(admin.clone(), "Новая главная").await.status(), StatusCode::OK);
    assert_eq!(add(anna.clone(), "  ").await.status(), StatusCode::BAD_REQUEST);
    let bad = as_session(&st, &anna, Method::POST, "/api/marks/9/pdf", Some(json!({ "at": 5, "text": "x" }))).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST, "a date long ago");

    // the period's marks (a server that is not there adds none), oldest first; who may remove
    let list = |who: String, q: String| {
        let st = st.clone();
        async move { json_of(as_session(&st, &who, Method::GET, &format!("/api/marks/9/pdf{q}"), None).await).await["marks"].as_array().unwrap().clone() }
    };
    let marks = list(boris.clone(), String::new()).await;
    assert_eq!(marks.iter().map(|m| m["text"].as_str().unwrap()).collect::<Vec<_>>(), vec!["Запустили рекламу", "Новая главная"]);
    assert!(marks.iter().all(|m| m["kind"] == "note" && m["mine"] == false), "not Boris's");
    assert!(list(anna.clone(), String::new()).await[0]["mine"].as_bool().unwrap());
    assert!(list(admin.clone(), String::new()).await.iter().all(|m| m["mine"] == true), "an admin may remove any");
    assert!(list(admin.clone(), format!("?from={}", at + 10)).await.is_empty(), "outside the period");
    let anna_note = marks[0]["id"].as_i64().unwrap();
    let admin_note = marks[1]["id"].as_i64().unwrap();
    assert_eq!(as_session(&st, &boris, Method::DELETE, &format!("/api/marks/note/{anna_note}"), None).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(as_session(&st, &anna, Method::DELETE, &format!("/api/marks/note/{admin_note}"), None).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(as_session(&st, &anna, Method::DELETE, &format!("/api/marks/note/{anna_note}"), None).await.status(), StatusCode::OK);
    assert_eq!(as_session(&st, &admin, Method::DELETE, &format!("/api/marks/note/{admin_note}"), None).await.status(), StatusCode::OK);
    assert!(list(admin, String::new()).await.is_empty());
    assert_eq!(call(&st, Method::GET, "/api/marks/9/pdf", None, false).await.status(), StatusCode::UNAUTHORIZED);
}

/// The `revisions` each save to [`article_server`] carried.
type Sent = Arc<std::sync::Mutex<Vec<Option<i64>>>>;

/// A site server with one published article, whose text the test can read back. Like a real
/// one, it counts the saves (`revisions`) and refuses a save made on an older count (409).
async fn article_server() -> (SocketAddr, Arc<std::sync::Mutex<(Value, String)>>, Sent) {
    let text = json!({ "title": "Fix a slow PDF online — free", "description": "A slow PDF opens fast again: make it lighter in the browser, nothing is uploaded.",
        "h1": "Fix a slow PDF", "lead": "Drop the file.", "body": format!("## Why {{#why}}\n\n{{{{tool}}}}\n\n{}", "Text. ".repeat(60)), "faq_items": [{ "q": "Is it free?", "a": "Yes." }] });
    let held = Arc::new(std::sync::Mutex::new((text, String::new())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (h1, h2) = (held.clone(), held.clone());
    let sent: Sent = Arc::default();
    let (r1, r2) = (sent.clone(), sent.clone());
    let saves = move || 3 + r1.lock().unwrap().iter().filter(|r| r.is_some_and(|n| n >= 0)).count() as i64;
    let saves2 = saves.clone();
    let app = Router::new()
        .route("/admin/api/sites", get(|| async { Json(json!({ "sites": [{ "host": "", "manifest": { "id": "demo" } }] })) }))
        .route("/admin/api/articles/7", get(move || async move { Json(json!({ "article": { "id": 7, "status": "published", "published": "2026-01-01T00:00:00Z" }, "texts": { "en": h1.lock().unwrap().0 }, "revisions": saves() })) }))
        // published a week ago: its numbers are not four weeks of anything yet
        .route("/admin/api/articles/8", get(|| async { Json(json!({ "article": { "id": 8, "status": "published", "published": crate::util::rfc3339(crate::util::now_secs() - 7 * 86_400) },
            "texts": { "en": { "title": "A new guide about PDF", "description": "d", "h1": "h", "body": "b" } } })) }))
        .route(
            "/admin/api/articles/7/texts/en",
            axum::routing::post(move |h: HeaderMap, Json(v): Json<Value>| async move {
                let asked = v["revisions"].as_i64();
                if asked.is_some_and(|n| n != saves2()) {
                    // refused: counted apart, so the count stays
                    r2.lock().unwrap().push(Some(-1));
                    return (StatusCode::CONFLICT, Json(json!({ "error": "текст статьи сохранили, пока шла правка" }))).into_response();
                }
                r2.lock().unwrap().push(asked.or(Some(0)));
                let mut t = v["text"].clone();
                t["faq_items"] = t["faq"].take();
                *h2.lock().unwrap() = (t, h.get("x-admin-user").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned());
                Json(json!({ "ok": true })).into_response()
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (addr, held, sent)
}

#[tokio::test]
async fn ai_helper_edits_measures_and_takes_back() {
    let st = state();
    let (addr, held, _) = article_server().await;
    st.db.with(|c| c.execute("INSERT INTO servers (name, url, key, created) VALUES ('Demo', ?1, ?2, '2026-01-01T00:00:00Z')", rusqlite::params![format!("http://{addr}"), KEY])).unwrap();
    // Google's data: an article shown 40 times a day at the third place and clicked twice, that
    // lost its clicks eighteen days ago; and the rest of the site, steady
    let last = gsc::today() - 1;
    st.gsc.store.with(|c| {
        c.execute("INSERT INTO sites (site, property, origin, langs, default_lang, articles, first, last) VALUES ('1/demo', 'sc-domain:demo.test', 'https://demo.test', '[\"en\"]', 'en', '{\"/guides/slow/\": 7, \"/guides/new/\": 8, \"/guides/fine/\": 9, \"/guides/quiet/\": 10}', ?1, ?2)", [last - 59, last])?;
        for d in (last - 59)..=last {
            let clicks = if d > last - 18 { 0 } else { 2 };
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/guides/slow/', 'usa', 'DESKTOP', ?2, 40, 120.0)", [d, clicks])?;
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/', 'usa', 'DESKTOP', 10, 100, 200.0)", [d])?;
            // shown even more and never clicked, but published a week ago
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/guides/new/', 'usa', 'DESKTOP', 0, 80, 240.0)", [d])?;
            // tenth place, clicked as the tenth place is: not the helper's business
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/guides/fine/', 'usa', 'DESKTOP', 1, 50, 500.0)", [d])?;
            // shown, far down, never clicked: too few clicks to expect for them to tell anything
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/guides/quiet/', 'usa', 'DESKTOP', 0, 10, 180.0)", [d])?;
            c.execute("INSERT INTO queries VALUES ('1/demo', ?1, 'fix slow pdf', '/guides/slow/', 'usa', ?2, 30, 90.0)", [d, clicks])?;
        }
        Ok(())
    })
    .unwrap();

    // off until switched on; the runner comes with its own key
    let runner = |token: String, path: &'static str, body: Value| {
        let st = st.clone();
        async move { raw(&st, Method::POST, "localhost", path, &[("authorization", &format!("Bearer {token}")), ("content-type", "application/json")], &body.to_string()).await }
    };
    let token = json_of(call(&st, Method::POST, "/api/ai/token", None, true).await).await["token"].as_str().unwrap().to_owned();
    assert_eq!(runner(token.clone(), "/api/ai/runner/next", json!({})).await.status(), StatusCode::UNAUTHORIZED, "switched off");
    // a round of a helper that is off plans nothing
    ai::round(&st).await;
    assert_eq!(json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await["jobs"], json!([]));
    let v = json_of(call(&st, Method::POST, "/api/ai", Some(json!({ "enabled": true, "runner": "http://127.0.0.1:1/" })), true).await).await;
    assert_eq!((&v["enabled"], &v["auto"], &v["hasToken"], &v["runner"]), (&json!(true), &json!(false), &json!(true), &json!("http://127.0.0.1:1")), "edits wait for a person at first");
    call(&st, Method::POST, "/api/ai", Some(json!({ "auto": true })), true).await;
    assert_eq!(runner("wrong".into(), "/api/ai/runner/next", json!({})).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(call(&st, Method::POST, "/api/ai/check", None, true).await).await["open"], false);

    // the hourly round finds the site and takes the one article that may be touched: not the
    // new one, not the one clicked as its place gives, not the one with too few clicks to tell
    ai::round(&st).await;
    let v = json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await;
    assert_eq!(v["jobs"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!((&v["jobs"][0]["path"], &v["jobs"][0]["state"]), (&json!("/guides/slow/"), &json!("write")));
    // one task of a site at a time
    assert!(ai::plan(&st, 1, "demo").await.unwrap().unwrap_err().contains("уже в работе"));
    // a page nobody clicked before or after an edit: no verdict, whatever its impressions
    let e = gsc::for_ai(&st, 1, "demo", move |c, row| gsc::report::ai_effect(c, row, "/guides/new/", last - 20, &[])).await.unwrap();
    assert_eq!((&e["verdict"], &e["days"]), (&json!("unclear"), &json!(18)));
    let task = json_of(runner(token.clone(), "/api/ai/runner/next", json!({ "engines": ["claude", "codex"] })).await).await;
    assert_eq!(task["stage"], "write");
    let prompt = task["prompt"].as_str().unwrap();
    assert!(prompt.contains("fix slow pdf") && prompt.contains("Fix a slow PDF online") && prompt.contains("https://demo.test/guides/slow/"), "{prompt}");
    let id = task["id"].as_i64().unwrap();
    // taken: not given out twice
    assert_eq!(runner(token.clone(), "/api/ai/runner/next", json!({})).await.status(), StatusCode::NO_CONTENT);

    // the writer's edit passes the rules and waits for the second reader, of another engine
    let edit = json!({ "hypothesis": "В заголовке нет обещания скорости", "title": "Fix a slow PDF online: opens fast again", "faq": [{ "q": "Is it free?", "a": "Yes." }, { "q": "Why is my PDF slow?", "a": "It is heavy." }] });
    let done = json_of(runner(token.clone(), "/api/ai/runner/done", json!({ "id": id, "stage": "write", "engine": "claude", "output": format!("```json\n{edit}\n```") })).await).await;
    assert_eq!(done["state"], "review");
    assert_eq!(held.lock().unwrap().0["title"], "Fix a slow PDF online — free", "nothing on the site yet");
    let task = json_of(runner(token.clone(), "/api/ai/runner/next", json!({})).await).await;
    assert_eq!((&task["stage"], &task["avoid"]), (&json!("review"), &json!("claude")));
    assert!(task["prompt"].as_str().unwrap().contains("opens fast again"));
    let done = json_of(runner(token.clone(), "/api/ai/runner/done", json!({ "id": id, "stage": "review", "engine": "codex", "output": "{\"ok\": true, \"problems\": \"\"}" })).await).await;
    assert_eq!(done["state"], "applied");
    {
        let h = held.lock().unwrap();
        assert_eq!(h.0["title"], "Fix a slow PDF online: opens fast again");
        assert_eq!(h.0["faq_items"].as_array().unwrap().len(), 2);
        assert_eq!(h.0["body"].as_str().unwrap().matches("{{tool}}").count(), 1, "what was not changed is kept");
        assert_eq!(percent_encoding::percent_decode_str(&h.1).decode_utf8().unwrap(), "ИИ-помощник");
    }
    // an answer for a stage that has passed is refused
    assert_eq!(runner(token.clone(), "/api/ai/runner/done", json!({ "id": id, "stage": "review", "output": "{\"ok\": true}" })).await.status(), StatusCode::CONFLICT);

    // just applied: too early to judge, the edit stays
    ai::judge(&st).await;
    let v = json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await;
    assert_eq!((&v["jobs"][0]["state"], &v["jobs"][0]["verdict"], &v["totals"]["watched"]), (&json!("applied"), &json!("early"), &json!(1)));
    assert_eq!(v["jobs"][0]["changes"]["title"]["before"], "Fix a slow PDF online — free");
    assert!(v["jobs"][0]["changes"]["body"].is_null());
    // twenty days on the page has lost its clicks while the site kept its own: taken back
    st.db.with(|c| c.execute("UPDATE ai_jobs SET applied = applied - 20 * 86400", [])).unwrap();
    ai::judge(&st).await;
    let v = json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await;
    assert_eq!((&v["jobs"][0]["state"], &v["jobs"][0]["verdict"], &v["totals"]["reverted"]), (&json!("reverted"), &json!("worse"), &json!(1)));
    assert_eq!(held.lock().unwrap().0["title"], "Fix a slow PDF online — free");
    // and the article rests
    assert!(ai::plan(&st, 1, "demo").await.unwrap().unwrap_err().contains("отдыхают"));
    ai::round(&st).await;
    assert_eq!(json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await["jobs"].as_array().unwrap().len(), 1);

    // a manager sees the edits but does not rule the helper
    let res = call(&st, Method::POST, &format!("/api/ai/job/{id}/undo"), None, true).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "nothing to undo any more");
}

#[tokio::test]
async fn ai_helper_rounds_apply_and_watch_whatever_happens() {
    let st = state();
    let (addr, held, sent) = article_server().await;
    st.db.with(|c| c.execute("INSERT INTO servers (name, url, key, created) VALUES ('Demo', ?1, ?2, '2026-01-01T00:00:00Z')", rusqlite::params![format!("http://{addr}"), KEY])).unwrap();
    let last = gsc::today() - 1;
    st.gsc.store.with(|c| {
        c.execute("INSERT INTO sites (site, property, origin, langs, default_lang, articles, first, last) VALUES ('1/demo', 'sc-domain:demo.test', 'https://demo.test', '[\"en\"]', 'en', '{\"/guides/slow/\": 7}', ?1, ?2)", [last - 59, last])?;
        for d in (last - 59)..=last {
            let clicks = if d > last - 18 { 0 } else { 2 };
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/guides/slow/', 'usa', 'DESKTOP', ?2, 40, 120.0)", [d, clicks])?;
            c.execute("INSERT INTO pages VALUES ('1/demo', ?1, '/', 'usa', 'DESKTOP', 10, 100, 200.0)", [d])?;
        }
        Ok(())
    })
    .unwrap();
    let token = json_of(call(&st, Method::POST, "/api/ai/token", None, true).await).await["token"].as_str().unwrap().to_owned();
    call(&st, Method::POST, "/api/ai", Some(json!({ "enabled": true })), true).await;
    let runner = |path: &'static str, body: Value| {
        let (st, token) = (st.clone(), token.clone());
        async move { json_of(raw(&st, Method::POST, "localhost", path, &[("authorization", &format!("Bearer {token}")), ("content-type", "application/json")], &body.to_string()).await).await }
    };
    let jobs = || async { json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await["jobs"].as_array().unwrap().clone() };

    // a round is never run twice at once: one that finds another running leaves it be; and one
    // that ended however (a panic too) lets the next one run
    let running = ai::hold_round(&st).expect("no round yet");
    ai::round(&st).await;
    assert!(jobs().await.is_empty());
    assert!(ai::hold_round(&st).is_none());
    drop(running);
    let st2 = st.clone();
    assert!(tokio::spawn(async move { let _round = ai::hold_round(&st2).unwrap(); panic!("a round that fails") }).await.is_err());
    // two plans of one site at once put one task into work
    let (a, b) = tokio::join!(ai::plan(&st, 1, "demo"), ai::plan(&st, 1, "demo"));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!(a.is_ok() != b.is_ok(), "{a:?} {b:?}");
    let why = a.err().or(b.err()).unwrap();
    assert!(why.contains("подбирается") || why.contains("уже в работе"), "{why}");
    assert_eq!(jobs().await.len(), 1);
    ai::round(&st).await;
    assert_eq!(jobs().await.len(), 1, "a round now plans nothing more for the site");

    // written and checked; waits for a person
    let task = runner("/api/ai/runner/next", json!({ "engines": ["claude", "codex"] })).await;
    let id = task["id"].as_i64().unwrap();
    let edit = json!({ "hypothesis": "Заголовок", "title": "Fix a slow PDF online: opens fast again" });
    assert_eq!(runner("/api/ai/runner/done", json!({ "id": id, "stage": "write", "engine": "claude", "output": edit.to_string() })).await["state"], "review");
    runner("/api/ai/runner/next", json!({})).await;
    assert_eq!(runner("/api/ai/runner/done", json!({ "id": id, "stage": "review", "engine": "codex", "output": "{\"ok\": true}" })).await["state"], "ready");
    // the admin stopped while it was being applied, before the site was asked: the next round
    // puts it on
    let state_of = |id: i64| st.db.with(|c| c.query_row("SELECT state FROM ai_jobs WHERE id = ?1", [id], |r| r.get::<_, String>(0))).unwrap();
    st.db.with(|c| c.execute("UPDATE ai_jobs SET state = 'applying', applied = ?2 WHERE id = ?1", rusqlite::params![id, crate::util::now_secs()])).unwrap();
    assert!(json_of(call(&st, Method::POST, &format!("/api/ai/job/{id}/apply"), None, true).await).await["error"].is_string(), "being applied: not twice");
    ai::round(&st).await;
    assert_eq!(state_of(id), "applied");
    assert_eq!(held.lock().unwrap().0["title"], "Fix a slow PDF online: opens fast again");
    // saved on the count of saves it read: a person's save in between would have been kept
    assert_eq!(sent.lock().unwrap().as_slice(), [Some(3)]);
    // after the site saved it, before the task said so: applied, the site not asked again
    held.lock().unwrap().1.clear();
    st.db.with(|c| c.execute("UPDATE ai_jobs SET state = 'applying' WHERE id = ?1", [id])).unwrap();
    ai::round(&st).await;
    assert_eq!((state_of(id), held.lock().unwrap().1.as_str()), ("applied".to_owned(), ""));
    // someone changed the article meanwhile: nothing is put over their text
    held.lock().unwrap().0["title"] = json!("Fixed by hand");
    st.db.with(|c| c.execute("UPDATE ai_jobs SET state = 'applying' WHERE id = ?1", [id])).unwrap();
    ai::round(&st).await;
    assert_eq!((state_of(id), held.lock().unwrap().0["title"].clone()), ("rejected".to_owned(), json!("Fixed by hand")));

    // watched with the helper switched off: still judged, and taken back when worse
    held.lock().unwrap().0["title"] = json!("Fix a slow PDF online: opens fast again");
    st.db.with(|c| c.execute("UPDATE ai_jobs SET state = 'applied', applied = ?2 WHERE id = ?1", rusqlite::params![id, crate::util::now_secs() - 20 * 86_400])).unwrap();
    call(&st, Method::POST, "/api/ai", Some(json!({ "enabled": false })), true).await;
    ai::round(&st).await;
    assert_eq!(state_of(id), "reverted");
    assert_eq!(held.lock().unwrap().0["title"], "Fix a slow PDF online — free");
    assert_eq!(sent.lock().unwrap().last(), Some(&Some(4)), "taken back on the count it read");

    // an edit Search Console says nothing more of: since when, for the page to show
    st.db.with(|c| c.execute("UPDATE ai_jobs SET state = 'applied', applied = ?2, effect = NULL WHERE id = ?1", rusqlite::params![id, (last - 4) * 86_400])).unwrap();
    ai::judge(&st).await;
    assert!(jobs().await[0]["noDataSince"].is_null(), "the data is fresh");
    // Google's data stopped eleven days ago
    st.gsc.store.with(|c| c.execute("DELETE FROM pages WHERE day > ?1", [last - 10])).unwrap();
    ai::judge(&st).await;
    let j = &jobs().await[0];
    assert_eq!((&j["state"], &j["noDataSince"], &j["effect"]["through"]), (&json!("applied"), &json!(gsc::date_of(last - 4)), &json!(gsc::date_of(last - 10))));
    // the site is not connected to Search Console any more: what was measured stays
    st.gsc.store.with(|c| gsc::set_property_row(c, "1/demo", "", "")).unwrap();
    st.db.with(|c| c.execute("UPDATE ai_jobs SET effect = json_remove(effect, '$.noDataSince')", [])).unwrap();
    ai::judge(&st).await;
    let j = &jobs().await[0];
    assert_eq!((&j["noDataSince"], &j["effect"]["through"]), (&json!(gsc::date_of(last - 4)), &json!(gsc::date_of(last - 10))));
}

/// The articles of a stand-in site, by id: `(slug, title, tool, keywords, published, status, body)`.
type Shelf = Arc<std::sync::Mutex<std::collections::BTreeMap<i64, (String, String, Option<String>, String, String, String, String)>>>;

/// A site server with a shelf of articles: its list, each article, and saving a text.
async fn shelf_server(shelf: Shelf) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let text = |title: &str, body: &str| json!({ "title": title, "description": "A description long enough for the rules of the site.", "h1": title, "lead": "", "body": body, "faq_items": [] });
    let (s1, s2, s3) = (shelf.clone(), shelf.clone(), shelf);
    let app = Router::new()
        .route("/admin/api/sites", get(|| async { Json(json!({ "sites": [{ "host": "", "manifest": { "id": "demo" } }] })) }))
        .route(
            "/admin/api/articles",
            get(move |RawQuery(q): RawQuery| async move {
                let q = q.unwrap_or_default();
                assert!(q.contains("site=demo") && q.contains("status=published"), "{q}");
                let mut items: Vec<Value> = s1
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, a)| a.5 == "published")
                    .map(|(id, (slug, title, tool, keywords, published, status, _))| {
                        json!({ "id": id, "site": "demo", "type": "guide", "slug": slug, "tool": tool, "status": status, "published": published, "title": title, "keywords": keywords,
                                "langs": { "en": { "state": "published", "url": format!("https://demo.test/guides/{slug}/") } } })
                    })
                    .collect();
                items.sort_by(|a, b| b["published"].as_str().cmp(&a["published"].as_str()));
                let total = items.len();
                if !q.contains("page=1") {
                    items.clear();
                }
                Json(json!({ "total": total, "page": 1, "per": 200, "items": items }))
            }),
        )
        .route(
            "/admin/api/articles/{id}",
            get(move |axum::extract::Path(id): axum::extract::Path<i64>| async move {
                let Some((slug, title, tool, _, published, status, body)) = s2.lock().unwrap().get(&id).cloned() else { return StatusCode::NOT_FOUND.into_response() };
                Json(json!({ "article": { "id": id, "slug": slug, "tool": tool, "status": status, "published": published }, "texts": { "en": text(&title, &body) } })).into_response()
            }),
        )
        .route(
            "/admin/api/articles/{id}/texts/en",
            axum::routing::post(move |axum::extract::Path(id): axum::extract::Path<i64>, Json(v): Json<Value>| async move {
                if let Some(a) = s3.lock().unwrap().get_mut(&id) {
                    a.6 = v["text"]["body"].as_str().unwrap().to_owned();
                }
                Json(json!({ "ok": true }))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn ai_helper_links_a_new_article_from_the_closest_ones_once() {
    let st = state();
    let days_ago = |d: i64| crate::util::rfc3339(crate::util::now_secs() - d * 86_400);
    let body = |first: &str| format!("## How {{#how}}\n\n{{{{tool}}}}\n\n{first} It takes a few seconds.\n\nThe file never leaves your device.");
    let a = |slug: &str, title: &str, tool: Option<&str>, keywords: &str, published: String, body: String| (slug.to_owned(), title.to_owned(), tool.map(str::to_owned), keywords.to_owned(), published, "published".to_owned(), body);
    let shelf: Shelf = Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::from([
        // the new article, out for six days
        (20, a("email", "Compress a PDF for email", Some("compress"), "compress pdf for email", days_ago(6), body("Make a PDF small enough to mail."))),
        (21, a("mac", "Compress a PDF for email on a Mac", Some("compress"), "compress pdf for email mac, compress pdf for email", "2026-01-02T00:00:00Z".into(), body("Open the file on your Mac."))),
        // close, but it links to the new article already
        (22, a("before-mail", "Compress a PDF before you email it", Some("compress"), "compress pdf email", "2026-01-03T00:00:00Z".into(), body("Mail it [after this](/guides/email/)."))),
        (23, a("scans", "Email a large scanned PDF", None, "email large pdf, compress pdf for email", "2026-01-04T00:00:00Z".into(), body("Scans are heavy."))),
        (24, a("files", "Compress PDF files", Some("compress"), "compress pdf", "2026-01-05T00:00:00Z".into(), body("Drop a file."))),
        (25, a("rotate", "Rotate PDF pages", Some("rotate"), "rotate pdf", "2026-01-06T00:00:00Z".into(), body("Turn the pages."))),
        // another new article, out a day less; and one out yesterday, not new for links yet
        (26, a("windows", "Compress a PDF for email on Windows", Some("compress"), "compress pdf for email windows", days_ago(5), body("Open the file in Windows."))),
        (27, a("outlook", "Compress a PDF for email in Outlook", Some("compress"), "compress pdf for email outlook", days_ago(1), body("Open Outlook."))),
    ])));
    let addr = shelf_server(shelf.clone()).await;
    st.db.with(|c| c.execute("INSERT INTO servers (name, url, key, created) VALUES ('Demo', ?1, ?2, '2026-01-01T00:00:00Z')", rusqlite::params![format!("http://{addr}"), KEY])).unwrap();
    let last = gsc::today() - 1;
    st.gsc.store.with(|c| c.execute("INSERT INTO sites (site, property, origin, langs, default_lang, articles, first, last) VALUES ('1/demo', 'sc-domain:demo.test', 'https://demo.test', '[\"en\"]', 'en', '{}', ?1, ?2)", [last - 59, last])).unwrap();
    let token = json_of(call(&st, Method::POST, "/api/ai/token", None, true).await).await["token"].as_str().unwrap().to_owned();
    call(&st, Method::POST, "/api/ai", Some(json!({ "enabled": true, "auto": true })), true).await;
    let runner = |path: &'static str, body: Value| {
        let (st, token) = (st.clone(), token.clone());
        async move { json_of(raw(&st, Method::POST, "localhost", path, &[("authorization", &format!("Bearer {token}")), ("content-type", "application/json")], &body.to_string()).await).await }
    };
    let jobs = || async { json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await["jobs"].as_array().unwrap().clone() };
    let body_of = |id: i64| shelf.lock().unwrap()[&id].6.clone();
    // the model's link into the first sentence of the job's article, and the second reader's yes
    let link = |find: String, replace: String| {
        let runner = runner.clone();
        async move {
            let task = runner("/api/ai/runner/next", json!({ "engines": ["claude", "codex"] })).await;
            assert_eq!((&task["kind"], &task["stage"]), (&json!("link"), &json!("write")));
            let id = task["id"].as_i64().unwrap();
            let answer = json!({ "hypothesis": "Читателю статьи пригодится новая", "find": find, "replace": replace });
            let state = runner("/api/ai/runner/done", json!({ "id": id, "stage": "write", "engine": "claude", "output": answer.to_string() })).await["state"].clone();
            if state == "review" {
                let task = runner("/api/ai/runner/next", json!({})).await;
                assert!(task["prompt"].as_str().unwrap().contains("article:"), "{task}");
                let state = runner("/api/ai/runner/done", json!({ "id": id, "stage": "review", "engine": "codex", "output": "{\"ok\": true, \"problems\": \"\"}" })).await["state"].clone();
                return (task["prompt"].as_str().unwrap().to_owned(), state);
            }
            (task["prompt"].as_str().unwrap().to_owned(), state)
        }
    };

    // the oldest new article first, from the article closest to it
    let id = ai::plan(&st, 1, "demo").await.unwrap().unwrap();
    let j = &jobs().await[0];
    assert_eq!((j["id"].as_i64(), &j["kind"], &j["target"]["id"], &j["path"], &j["state"]), (Some(id), &json!("link"), &json!(20), &json!("/guides/mac/"), &json!("write")), "{j}");
    let task = runner("/api/ai/runner/next", json!({})).await;
    let prompt = task["prompt"].as_str().unwrap();
    assert!(prompt.contains("article:email") && prompt.contains("Compress a PDF for email") && prompt.contains("Open the file on your Mac.") && prompt.contains("https://demo.test/guides/mac/"), "{prompt}");
    // taken back by the runner's next call (a task is held for half an hour): put it back
    st.db.with(|c| c.execute("UPDATE ai_jobs SET taken = NULL", [])).unwrap();
    let (review, state) = link("Open the file on your Mac.".into(), "Open the file on your Mac, then [compress it for email](article:email).".into()).await;
    assert_eq!(state, "applied");
    assert!(review.contains("<before>\nOpen the file on your Mac. It takes a few seconds.\n</before>") && review.contains("[compress it for email](article:email)"), "{review}");
    assert!(body_of(21).contains("then [compress it for email](article:email)."));
    let j = &jobs().await[0];
    assert_eq!(j["changes"]["link"]["after"], "Open the file on your Mac, then [compress it for email](article:email). It takes a few seconds.");

    // the next closest: the one that links there already is passed over (it fills its place),
    // and a link that breaks the rules is refused, and not tried again
    ai::plan(&st, 1, "demo").await.unwrap().unwrap();
    let j = &jobs().await[0];
    assert_eq!((&j["target"]["id"], &j["path"]), (&json!(20), &json!("/guides/scans/")), "{j}");
    let (_, state) = link("Scans are heavy.".into(), "Scans are [heavy](article:email), see [also](https://spam.example/).".into()).await;
    assert_eq!(state, "rejected");
    assert!(jobs().await[0]["note"].as_str().unwrap().contains("spam.example"));
    assert!(!body_of(23).contains("article:"));

    // the new article has its three places (a link, one there already, one refused): now the
    // next new one. The closest to it is the first new article, out for six days: too young to be
    // measured, it is no place (its clicks grow by themselves). Then the Mac page, which has just
    // had its link: it keeps its place until its round ends, and the ones after it get the link
    for (id, path) in [(22, "/guides/before-mail/"), (24, "/guides/files/")] {
        ai::plan(&st, 1, "demo").await.unwrap().unwrap();
        let j = &jobs().await[0];
        assert_eq!((&j["target"]["id"], &j["path"]), (&json!(26), &json!(path)), "{j}");
        assert_eq!(link("It takes a few seconds.".into(), "It takes a few seconds, on [Windows](article:windows) too.".into()).await.1, "applied");
        assert!(body_of(id).contains("[Windows](article:windows)"));
    }
    assert!(body_of(22).contains("[after this](/guides/email/)"));
    assert!(!body_of(20).contains("article:windows"));
    // nothing more for now: every place of both is taken or waits
    let why = ai::plan(&st, 1, "demo").await.unwrap().unwrap_err();
    assert!(why.contains("заняты"), "{why}");
    let v = json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await;
    assert_eq!((&v["totals"]["linksWatched"], &v["totals"]["watched"], &v["totals"]["refused"]), (&json!(3), &json!(0), &json!(1)));

    // four weeks on: the pages that waited are free, and get their link to the second new article
    // (never a second one to the first); a new article taken down before its link was approved
    // gets none
    st.db.with(|c| c.execute("UPDATE ai_jobs SET created = created - 30 * 86400, applied = applied - 30 * 86400, state = CASE state WHEN 'applied' THEN 'kept' ELSE state END", [])).unwrap();
    call(&st, Method::POST, "/api/ai", Some(json!({ "auto": false })), true).await;
    let id = ai::plan(&st, 1, "demo").await.unwrap().unwrap();
    let j = &jobs().await[0];
    assert_eq!((&j["target"]["id"], &j["path"]), (&json!(26), &json!("/guides/mac/")), "{j}");
    let (_, state) = link("It takes a few seconds.".into(), "It takes a few seconds, on [Windows](article:windows) too.".into()).await;
    assert_eq!(state, "ready");
    shelf.lock().unwrap().get_mut(&26).unwrap().5 = "draft".into();
    let res = call(&st, Method::POST, &format!("/api/ai/job/{id}/apply"), None, true).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(jobs().await[0]["state"], "rejected");
    assert!(!body_of(21).contains("article:windows"));
    assert_eq!(body_of(21).matches("article:email").count(), 1);
    // and with no new article left, the helper goes back to its edits (none here)
    let why = ai::plan(&st, 1, "demo").await.unwrap().unwrap_err();
    assert!(why.contains("нет статей"), "{why}");
    let v = json_of(call(&st, Method::GET, "/api/ai/jobs/1/demo", None, true).await).await;
    assert_eq!((&v["rules"]["linksPerArticle"], &v["jobs"].as_array().unwrap().len()), (&json!(3), &5));
}

#[tokio::test]
async fn editorial_is_private_bounded_and_site_scoped() {
    let dir = test_dir("editorial");
    let file = dir.join("editorial/4-news.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let db = db::Db::open(&dir.join("admin.sqlite")).unwrap();
    let st = Arc::new(AppState { db, ..Arc::into_inner(state()).unwrap() });
    let path = "/api/editorial/4/news";
    assert_eq!(call(&st, Method::GET, path, None, false).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(call(&st, Method::GET, path, None, true).await).await, json!({"available":false}));
    let mut plan = json!({"server":4,"site":"news","available":true,"metrics":{},"tasks":[],"agents":[]});
    std::fs::write(&file, plan.to_string()).unwrap();
    let res = call(&st, Method::GET, path, None, true).await;
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(json_of(res).await, plan);
    assert_eq!(call(&st, Method::GET, "/api/editorial/4/..%2Fnews", None, true).await.status(), StatusCode::BAD_REQUEST);
    plan["site"] = "elsewhere".into();
    std::fs::write(&file, plan.to_string()).unwrap();
    assert_eq!(call(&st, Method::GET, path, None, true).await.status(), StatusCode::INTERNAL_SERVER_ERROR);
    std::fs::write(&file, vec![b' '; (1 << 20) + 1]).unwrap();
    assert_eq!(call(&st, Method::GET, path, None, true).await.status(), StatusCode::INTERNAL_SERVER_ERROR);
    drop(st);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn editorial_changes_are_private_durable_and_versioned() {
    let dir = test_dir("strategy");
    let file = dir.join("editorial/4-news.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let db = db::Db::open(&dir.join("admin.sqlite")).unwrap();
    let st = Arc::new(AppState { db, ..Arc::into_inner(state()).unwrap() });
    let path = "/api/editorial/4/news";
    let id = "fedcba0123456789abcd";
    let draft = format!("{path}/draft/{id}");
    let mut plan = json!({"server":4,"site":"news","available":true,"metrics":{},"strategyEnabled":true,
        "calendar":{"from":"2026-02-01","to":"2026-03-02"},"generatedAt":1,"articleType":"tips",
        "tasks":[{"id":id,"action":"write","title":"Photo caption","keyword":"photo metadata","date":"2026-02-15","status":"pending"},
                 {"id":"00000000000000000000","action":"review"}],"agents":[]});
    std::fs::write(&file, plan.to_string()).unwrap();
    let rev = json_of(call(&st, Method::GET, path, None, true).await).await["revision"].clone();
    let approve = json!({"id":id,"revision":rev,"date":"2026-02-28","reason":"","status":"approved"});
    assert_eq!(call(&st, Method::POST, path, Some(approve.clone()), false).await.status(), StatusCode::UNAUTHORIZED);
    for (url,method,admin,origin) in [(path,"POST",false,"localhost"),(path,"POST",true,"elsewhere"),(&draft,"GET",false,"localhost")] {
        let session = st.auth.test_session_as(2,admin);
        let req = Request::builder().method(method).uri(url).header(header::HOST, "localhost").header(header::ORIGIN,format!("http://{origin}"))
            .header(header::COOKIE,format!("admin={session}")).body(Body::from(approve.to_string())).unwrap();
        assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(),StatusCode::FORBIDDEN);
    }
    assert_eq!(call(&st, Method::GET, &draft, None, true).await.status(), StatusCode::NOT_FOUND);
    for (field,val) in [("id","00000000000000000000"),("date","2026-02-29"),("date","2026-03-03"),("status","drafted"),("status","published")] {
        let mut bad = approve.clone();
        bad[field] = json!(val);
        assert_eq!(call(&st, Method::POST, path, Some(bad), true).await.status(),StatusCode::BAD_REQUEST);
    }
    let ok = json_of(call(&st, Method::POST, path, Some(approve.clone()), true).await).await;
    assert_eq!(ok["tasks"][0]["status"],"approved");
    assert_eq!(call(&st, Method::POST, path, Some(approve), true).await.status(),StatusCode::CONFLICT);
    let initial = json_of(call(&st, Method::GET, &draft, None, true).await).await;
    assert_eq!(initial["keywords"],"photo metadata");
    assert_eq!(initial["type"],"tips");
    let profile = json!({"audience":"a","goal":"b","facts":["f"],"avoid":["no promises"],"voice":"plain","paused":true});
    let save = json!({"revision":ok["revision"],"profile":profile});
    let mut bad = save.clone();
    bad["profile"]["state"]=json!("/etc");
    assert_eq!(call(&st, Method::POST, path, Some(bad), true).await.status(),StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, Method::POST, path, Some(save), true).await.status(),StatusCode::OK);
    plan["generatedAt"] = json!(2);
    plan["tasks"][0]["draftTicket"] = json!(1);
    plan["tasks"][0]["draftReady"] = json!(true);
    std::fs::write(&file, plan.to_string()).unwrap();
    let updated = json_of(call(&st, Method::GET, path, None, true).await).await;
    assert_eq!(updated["tasks"][0]["date"],"2026-02-28");
    assert_eq!(updated["profile"],profile);
    let proposal = file.with_file_name(format!("4-news-{id}.draft.json"));
    for (ticket,status) in [(2,StatusCode::CONFLICT),(1,StatusCode::OK)] {
        std::fs::write(&proposal,json!({"server":4,"site":"news","id":id,"ticket":ticket,"body":"Text"}).to_string()).unwrap();
        let res = call(&st, Method::GET, &draft, None, true).await;
        assert_eq!(res.status(),status);
        if status == StatusCode::OK { assert_eq!(json_of(res).await["body"],"Text"); }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cms = Router::new().route("/admin/api/articles/{id}", get(|h: HeaderMap, axum::extract::Path(id): axum::extract::Path<i64>| async move {
        assert!(authed(&h));
        if id > 123 { return StatusCode::NOT_FOUND.into_response(); }
        Json(json!({"article":{"id":id,"site":if id==121 {"other"} else {"news"},"status":if id==122 {"published"} else {"draft"}}})).into_response()
    }));
    tokio::spawn(async move { axum::serve(listener, cms).await.unwrap() });
    st.db.with(|c| c.execute("INSERT INTO servers (id,name,url,key,created) VALUES (4,'Demo',?1,?2,'2026-01-01')",rusqlite::params![format!("http://{addr}"),KEY])).unwrap();
    let link = json!({"id":id,"revision":updated["revision"],"date":"2026-02-28","status":"drafted","article":123});
    for (article,status) in [(121,StatusCode::BAD_REQUEST),(122,StatusCode::BAD_REQUEST),(124,StatusCode::NOT_FOUND)] {
        let mut bad = link.clone();
        bad["article"] = json!(article);
        assert_eq!(call(&st,Method::POST,path,Some(bad),true).await.status(),status);
    }
    let done = json_of(call(&st, Method::POST, path, Some(link), true).await).await;
    assert_eq!(done["tasks"][0]["article"],123);
    assert_eq!(call(&st, Method::GET, &draft, None, true).await.status(),StatusCode::NOT_FOUND);
    drop(st);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn editorial_controls_are_admin_only_versioned_and_site_scoped() {
    use StatusCode as S;

    const PLAN: &str = "/api/editorial/4/news";
    const IMPORT: &str = "/api/editorial/4/news/keywords";
    async fn post(st: &Shared, path: &str, body: Value, expected: StatusCode) -> Value {
        let response = call(st, Method::POST, path, Some(body.clone()), true).await;
        assert_eq!(response.status(), expected, "{path} {body}");
        json_of(response).await
    }

    let dir = test_dir("editorial-controls");
    let file = dir.join("editorial/4-news.json");
    let decisions = file.with_file_name("4-news.state.json");
    let keywords = file.with_file_name("4-news.keywords.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let db = db::Db::open(&dir.join("admin.sqlite")).unwrap();
    let st = Arc::new(AppState { db, ..Arc::into_inner(state()).unwrap() });

    let mut settings = json!({
        "enabled":false,"timezone":"Europe/Berlin","dailyLimit":5,"draftLimit":1,"monthlyBudget":0,"costPerRun":0,
        "roles":{},"competitors":[],"keywords":[],"questions":[]
    });
    for role in ["index", "editor", "research", "keyword", "competitor", "architect", "overlap", "strategist", "writer", "mentions"] {
        settings["roles"][role] = json!({"enabled":false,"time":"00:00","days":[1,3,5]});
    }
    let mut plan = json!({"server":4,"site":"news","origin":"https://www.news.example/","available":true,"metrics":{},
        "tasks":[],"agents":[],"strategyEnabled":true,"generatedAt":1,"automation":settings,"runs":{}});
    std::fs::write(&file, plan.to_string()).unwrap();
    let initial = json_of(call(&st, Method::GET, PLAN, None, true).await).await;
    let rev = initial["revision"].as_u64().unwrap();
    let metrics = json!({"server":4,"site":"news","source":"Manual export","market":"DE","date":"2024-02-29","rows":[
        {"query":"Example","volume":100,"difficulty":null},{"query":"Other","volume":null,"difficulty":0}
    ]});

    settings["enabled"] = json!(true);
    settings["roles"]["keyword"] = json!({"enabled":true,"time":"23:59","days":[1,7]});
    settings["costPerRun"] = json!(0.29);
    settings["monthlyBudget"] = json!(30.25);
    settings["competitors"] = json!(["search.example","tools.other.example"]);
    let enable = json!({"revision":rev,"automation":settings});
    for (path, body) in [(PLAN, &enable), (IMPORT, &metrics)] {
        assert_eq!(call(&st, Method::POST, path, Some(body.clone()), false).await.status(), S::UNAUTHORIZED);
        for (admin, origin) in [(false, "localhost"), (true, "elsewhere")] {
            let session = st.auth.test_session_as(2, admin);
            let req = Request::builder().method(Method::POST).uri(path).header(header::HOST, "localhost")
                .header(header::ORIGIN, format!("http://{origin}")).header(header::COOKIE, format!("admin={session}"))
                .body(Body::from(body.to_string())).unwrap();
            assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(), S::FORBIDDEN);
        }
    }
    post(&st, PLAN, json!({"revision":rev,"run":"keyword"}), S::BAD_REQUEST).await;
    post(&st, PLAN, json!({"revision":rev,"automation":settings,"run":"keyword"}), S::BAD_REQUEST).await;
    for (field, value) in [
        ("/roles/keyword/time", json!("24:00")), ("/roles/keyword/time", json!("23:60")),
        ("/roles/keyword/time", json!("7:30")), ("/roles/keyword/days", json!([1,1])),
        ("/roles/keyword/days", json!([0,8])), ("/timezone", json!("UTC")),
        ("/dailyLimit", json!(21)), ("/draftLimit", json!(2)), ("/monthlyBudget", json!(-1)),
        ("/monthlyBudget", json!(1_000_001)), ("/costPerRun", json!(0.001)), ("/costPerRun", json!(0)),
        ("/costPerRun", json!(1.00000001)), ("/monthlyBudget", json!(0.000000001)),
        ("/competitors", json!(["news.example"])), ("/competitors", json!(["sub.news.example"])),
        ("/competitors", json!(["127.0.0.1"])), ("/competitors", json!(["host.internal"])),
        ("/competitors", json!(["https://search.example"])), ("/competitors", json!(["search.example","search.example"])),
    ] {
        let mut bad = settings.clone();
        *bad.pointer_mut(field).unwrap() = value;
        post(&st, PLAN, json!({"revision":rev,"automation":bad}), S::BAD_REQUEST).await;
    }
    assert!(!decisions.exists() && !keywords.exists());
    let saved = post(&st, PLAN, enable.clone(), S::OK).await;
    assert_eq!(saved["revision"], rev + 1);
    assert_eq!(saved["automation"], settings);
    post(&st, PLAN, enable, S::CONFLICT).await;

    // Duplicate requests with either an old or the latest revision cannot replace the first request.
    for role in ["unknown", "mentions"] {
        post(&st, PLAN, json!({"revision":rev+1,"run":role}), S::BAD_REQUEST).await;
    }
    let run = json!({"revision":rev+1,"run":"keyword"});
    let queued = post(&st, PLAN, run.clone(), S::OK).await;
    assert_eq!(queued["requested"], json!(["keyword"]));
    post(&st, PLAN, run, S::CONFLICT).await;
    post(&st, PLAN, json!({"revision":rev+2,"run":"keyword"}), S::BAD_REQUEST).await;
    let state: Value = serde_json::from_slice(&std::fs::read(&decisions).unwrap()).unwrap();
    assert_eq!(state["revision"], 2);
    assert_eq!(state["requests"]["keyword"]["id"], 2);

    // Replacing a host snapshot acknowledges the request and preserves the operator's settings.
    plan["generatedAt"] = json!(2);
    plan["runs"]["lastRequests"]["keyword"] = json!(2);
    std::fs::write(&file, plan.to_string()).unwrap();
    let refreshed = json_of(call(&st, Method::GET, PLAN, None, true).await).await;
    assert_eq!(refreshed["automation"], settings);
    assert_eq!(refreshed["requested"], json!([]));
    settings["enabled"] = json!(false);
    post(&st, PLAN, json!({"revision":rev+2,"automation":settings}), S::CONFLICT).await;
    let paused = post(&st, PLAN, json!({"revision":refreshed["revision"],"automation":settings}), S::OK).await;
    assert_eq!(paused["automation"]["enabled"], false);
    let rev = paused["revision"].as_u64().unwrap();
    post(&st, PLAN, json!({"revision":rev,"run":"keyword"}), S::BAD_REQUEST).await;

    let answer = json!({"question":"Как найти статью?","provider":"ChatGPT","date":"2024-01-01","answer":"  В поиске.  "});
    let mut extra = answer.clone();
    extra["id"] = json!(100);
    post(&st, PLAN, json!({"revision":rev,"observation":extra}), S::BAD_REQUEST).await;
    let added = post(&st, PLAN, json!({"revision":rev,"observation":answer}), S::OK).await;
    let id = added["observations"][0]["id"].as_u64().unwrap();
    assert_eq!(added["observations"][0]["answer"], "В поиске.");
    post(&st, PLAN, json!({"revision":rev+1,"observation":answer}), S::BAD_REQUEST).await;
    post(&st, PLAN, json!({"revision":rev+1,"observation":{"remove":id+1}}), S::BAD_REQUEST).await;
    post(&st, PLAN, json!({"revision":rev+1,"observation":{"remove":id,"answer":"unexpected"}}), S::BAD_REQUEST).await;
    let removed = post(&st, PLAN, json!({"revision":rev+1,"observation":{"remove":id}}), S::OK).await;
    assert_eq!(removed["observations"], json!([]));

    // A keyword import has its own file. A rejected replacement must leave both files intact.
    let before = std::fs::read(&decisions).unwrap();
    assert_eq!(post(&st, IMPORT, metrics.clone(), S::OK).await, json!({"ok":true}));
    for (field, value) in [
        ("/server", json!(5)), ("/site", json!("other")), ("/market", json!("de")),
        ("/date", json!("2025-02-29")), ("/date", json!("2999-01-01")), ("/source", json!(" ")),
        ("/rows", json!([])), ("/rows/1/query", json!("example")), ("/rows/1/difficulty", json!(101)),
        ("/rows/0/volume", json!(-1)), ("/rows/0/volume", Value::Null),
    ] {
        let mut bad = metrics.clone();
        *bad.pointer_mut(field).unwrap() = value;
        post(&st, IMPORT, bad, S::BAD_REQUEST).await;
    }
    assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(keywords).unwrap()).unwrap(), metrics);
    assert_eq!(std::fs::read(decisions).unwrap(), before);
    assert_eq!(json_of(call(&st, Method::GET, PLAN, None, true).await).await, removed);
    drop(st);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn site_releases_require_an_admin_and_an_exact_registered_target() {
    use std::fs;
    let dir = test_dir("site-releases");
    let st = Arc::new(AppState { updates: crate::update::Updates::new(dir.clone(), String::new()), ..Arc::into_inner(state()).unwrap() });
    st.db.with(|c| c.execute("INSERT INTO servers (id,name,url,key,created) VALUES (9,'Demo','https://demo.example',?1,'2026-01-01')", [KEY])).unwrap();
    let list = "/api/site-updates";
    let path = "/api/site-updates/9/demo";
    assert_eq!(call(&st, Method::GET, list, None, false).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_of(call(&st, Method::GET, list, None, true).await).await["items"], json!([]));
    let sites = dir.join("sites");
    fs::create_dir_all(&sites).unwrap();
    let (a,b,c) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
    let status = json!({"site":"demo","server":9,"serverUrl":"https://demo.example","repo":"https://github.com/example/demo","branch":"main",
        "current":a,"latest":b,"previous":c,"ready":true,"behind":2,"internal":"not public"});
    fs::write(sites.join("9-demo.status"), status.to_string()).unwrap();
    let apply = json!({"action":"apply","current":a,"commit":b});
    let send = |body:Value| call(&st, Method::POST, path, Some(body), true);
    for (admin,origin) in [(false,"http://localhost:8090"),(true,"https://other.example")] {
        let req = Request::builder().method(Method::POST).uri(path).header(header::HOST, "localhost:8090")
            .header(header::ORIGIN,origin).header(header::COOKIE,format!("admin={}",st.auth.test_session_as(2,admin)))
            .body(Body::from(apply.to_string())).unwrap();
        assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(),StatusCode::FORBIDDEN);
    }
    assert_eq!(send(apply.clone()).await.status(),StatusCode::CONFLICT);
    fs::write(sites.join("9-demo.alive"), "").unwrap();
    let row = &json_of(call(&st, Method::GET, list, None, true).await).await["items"][0];
    assert!(row["internal"].is_null() && row["alive"] == true && row["pending"] == false);
    assert_eq!(call(&st, Method::POST, "/api/site-updates/9/other",Some(apply.clone()),true).await.status(),StatusCode::NOT_FOUND);
    assert_eq!(send(json!({"action":"check","current":a,"repo":"override"})).await.status(),StatusCode::BAD_REQUEST);
    for bad in [json!({"action":"apply","current":c,"commit":b}), json!({"action":"apply","current":a,"commit":c}),
                json!({"action":"rollback","current":a,"commit":b})] {
        assert_eq!(send(bad).await.status(),StatusCode::CONFLICT);
    }
    let file = sites.join("9-demo.request");
    for action in [apply.clone(),json!({"action":"rollback","current":a,"commit":c}),json!({"action":"check","current":a})] {
        let id = json_of(send(action.clone()).await).await["id"].clone();
        assert_eq!(id.as_str().unwrap().len(),32);
        assert_eq!(send(apply.clone()).await.status(),StatusCode::CONFLICT);
        let got:Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(got["id"],id);
        assert_eq!(got["commit"],action["commit"]);
        assert_eq!(got["action"],action["action"]);
        fs::remove_file(&file).unwrap();
    }
    // once a day the admin asks for a check by itself: not while one waits, not twice a day,
    // not when the site's updater checked in the last day
    let daily = || crate::update::sites::daily(&st);
    fs::write(&file, "{}").unwrap();
    assert_eq!(daily(), 0);
    fs::remove_file(&file).unwrap();
    assert_eq!(daily(), 1);
    let got: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!((got["action"].as_str(), got["current"].as_str(), &got["commit"]), (Some("check"), Some(a.as_str()), &Value::Null));
    assert!(got["by"].as_str().unwrap().starts_with("WebAdmin"));
    fs::remove_file(&file).unwrap();
    assert_eq!(daily(), 0);
    st.db.with(|c| c.execute("INSERT INTO servers (id,name,url,key,created) VALUES (10,'Fresh','https://fresh.example',?1,'2026-01-01')", [KEY])).unwrap();
    let fresh = json!({"site":"demo","server":10,"serverUrl":"https://fresh.example","repo":"https://github.com/example/demo","branch":"main",
        "current":a,"checked":crate::util::now_secs() - 3600});
    fs::write(sites.join("10-demo.status"), fresh.to_string()).unwrap();
    fs::write(sites.join("10-demo.alive"), "").unwrap();
    assert_eq!(daily(), 0);
    assert!(!sites.join("10-demo.request").exists());
    st.db.with(|c| c.execute("UPDATE servers SET url='https://other.example' WHERE id=9",[])).unwrap();
    assert_eq!(send(apply).await.status(),StatusCode::NOT_FOUND);
    fs::remove_dir_all(dir).unwrap();
}
