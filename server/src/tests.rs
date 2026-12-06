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

use crate::{AppState, Shared, auth, db, gsc, router, seo};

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

// ---------------------------------------------------------------- passkeys

use crate::passkey::testkey::Authenticator;

/// The admin's page on admin.pdfmx.com behind TLS: what its passkey requests carry.
struct Page {
    cookie: Option<String>,
}

const RP: &str = "admin.pdfmx.com";
const ORIGIN: &str = "https://admin.pdfmx.com";

fn tls_state() -> Shared {
    Arc::new(AppState {
        db: db::Db::memory(),
        auth: auth::Auth::new(Some(RP.into())),
        http: crate::http_client(),
        seo: seo::Runs::default(),
        gsc: gsc::Gsc::new(gsc::Store::memory(), "http://127.0.0.1:9"),
        web_dir: std::env::temp_dir().join("admin-test-no-web"),
    })
}

async fn raw(st: &Shared, method: Method, host: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Response {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    router(st.clone()).oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap()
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
    async fn make_key(&self, st: &Shared, a: &Authenticator, setup: &str) -> Response {
        let o = json_of(self.post(st, "/api/auth/new-options", &json!({ "setup": setup })).await).await;
        let ch = o["challenge"].as_str().expect("options").to_owned();
        assert_eq!(o["rp"]["id"], RP);
        let mut body = a.new_key_json(&ch, RP, ORIGIN);
        body["setup"] = setup.into();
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
    let phished = mac.sign_in_json(o["challenge"].as_str().unwrap(), RP, "https://admin-pdfmx.example");
    assert_eq!(nobody.post(st, "/api/auth/sign-in", &phished).await.status(), StatusCode::UNAUTHORIZED);
    // over plain HTTP, or on another domain: no passkeys
    let h = [("origin", "http://admin.pdfmx.com"), ("content-type", "application/json")];
    assert_eq!(raw(st, Method::POST, RP, "/api/auth/options", &h, "{}").await.status(), StatusCode::BAD_REQUEST);
    let h = [("x-forwarded-proto", "https"), ("origin", "https://pdfmx.com"), ("content-type", "application/json")];
    assert_eq!(raw(st, Method::POST, "pdfmx.com", "/api/auth/options", &h, "{}").await.status(), StatusCode::BAD_REQUEST);

    // whose key it is goes into the sites' revisions
    let keys = json_of(me.get(st, "/api/keys").await).await;
    let mac_id = keys["keys"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(me.post(st, &format!("/api/keys/{mac_id}"), &json!({ "person": "Анна" })).await.status(), StatusCode::OK);
    assert_eq!(crate::auth::person(st, &{
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, me.cookie.clone().unwrap().parse().unwrap());
        h
    }), "Анна");
    // the last key can not go; a second one can, and removing it ends its sessions
    assert_eq!(me.send(st, Method::DELETE, &format!("/api/keys/{mac_id}"), &json!({})).await.status(), StatusCode::CONFLICT);
    let phone = Authenticator::new(b"phone-key");
    assert_eq!(me.make_key(st, &phone, "").await.status(), StatusCode::OK);
    assert_eq!(me.make_key(st, &phone, "").await.status(), StatusCode::CONFLICT, "the same key twice");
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
