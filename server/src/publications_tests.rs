use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, header},
    response::IntoResponse,
    routing::any,
};
use tower::ServiceExt;

use super::*;
use crate::{AppState, auth, db, gsc, router, seo, update};

const PATH: &str = "/api/editorial/1/news/publications";

async fn call(st: &Shared, suffix: &str, body: Option<&Value>, status: StatusCode) -> Value {
    let req = Request::builder()
        .uri(format!("{PATH}{suffix}"))
        .method(if body.is_some() { "POST" } else { "GET" })
        .header(header::HOST, "localhost")
        .header(header::ORIGIN, "http://localhost")
        .header(header::COOKIE, format!("admin={}", st.auth.test_session()))
        .body(body.map_or_else(Body::empty, |v| Body::from(v.to_string())))
        .unwrap();
    let result = router(st.clone()).oneshot(req).await.unwrap();
    assert_eq!(result.status(), status);
    assert_eq!(result.headers()[header::CACHE_CONTROL], "no-store");
    let bytes = to_bytes(result.into_body(), LIMIT).await.unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("private-"));
    serde_json::from_slice(&bytes).unwrap()
}

fn draft() -> Value {
    let text = |lang: &str| {
        json!({"lang":lang,"version":3,"title":"Title","description":"Description","body":"Original",
        "lead":"Intro","h1":"Heading","faq_items":[],"keywords":"one, two"})
    };
    json!({"article":{"site":"news","id":9,"created":"2026-03-15","type":"tips","slug":"one","status":"draft"},
        "texts":{"ru":text("ru"), "en":text("en")},"sourceLang":"ru","revisions":4,"previews":{"ru":"private-link"}})
}

#[tokio::test]
async fn release_queue_checks_the_saved_version_and_never_writes_to_the_site() {
    use StatusCode as S;

    let dir = std::env::temp_dir().join(format!("webadmin-publications-{}-{}", std::process::id(), now_secs()));
    fs::create_dir(&dir).unwrap();
    let root = dir.join("editorial");
    fs::create_dir(&root).unwrap();
    let plan = root.join("1-news.json");
    let queue_path = root.join("publications/1-news.json");
    let st = Arc::new(AppState {
        db: db::Db::open(&dir.join("admin.sqlite")).unwrap(),
        auth: auth::Auth::new(None),
        http: crate::http_client(),
        seo: seo::Runs::default(),
        gsc: gsc::Gsc::new(gsc::Store::memory(), "http://127.0.0.1:9"),
        web_dir: dir.join("web"),
        updates: update::Updates::new(dir.join("update"), String::new()),
    });
    let listen = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listen.local_addr().unwrap();
    let version = Arc::new(Mutex::new(draft()));
    let writes = Arc::new(AtomicUsize::new(0));
    let (respond, changes) = (version.clone(), writes.clone());
    let cms = Router::new().fallback(any(move |req: Request<Body>| async move {
        if req.method() != Method::GET {
            changes.fetch_add(1, Ordering::SeqCst);
        }
        assert_eq!(req.headers()[header::AUTHORIZATION], "Bearer private-key");
        assert_eq!(req.uri().path(), "/admin/api/articles/9");
        let value = respond.lock().unwrap().clone();
        if value.is_null() {
            S::NOT_FOUND.into_response()
        } else {
            Json(value).into_response()
        }
    }));
    let site = tokio::spawn(async move { axum::serve(listen, cms).await.unwrap() });
    st.db
        .with(|c| {
            c.execute(
                "INSERT INTO servers (id,name,url,key,created) VALUES (1,'Demo',?1,'private-key','2026-01-01')",
                [format!("http://{addr}")],
            )
        })
        .unwrap();
    for (method, role, host, status) in [
        ("GET", None, "localhost", S::UNAUTHORIZED),
        ("GET", Some(false), "localhost", S::FORBIDDEN),
        ("POST", Some(false), "localhost", S::FORBIDDEN),
        ("POST", Some(true), "evil.example", S::FORBIDDEN),
    ] {
        let session = role.map(|a| st.auth.test_session_as(2, a)).unwrap_or_default();
        let req = Request::builder()
            .uri(PATH)
            .method(method)
            .header(header::HOST, "localhost")
            .header(header::ORIGIN, format!("http://{host}"))
            .header(header::COOKIE, format!("admin={session}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(router(st.clone()).oneshot(req).await.unwrap().status(), status);
    }
    call(&st, "", None, S::NOT_FOUND).await;
    let active = json!({"site":"news","server":1,"available":true,"strategyEnabled":true,"automation":{"keywords":[]}});
    for (key, value) in [
        ("available", json!(false)),
        ("strategyEnabled", json!(false)),
        ("automation", json!({})),
        ("site", json!("other")),
        ("server", json!(2)),
    ] {
        let mut disabled = active.clone();
        disabled[key] = value;
        fs::write(&plan, disabled.to_string()).unwrap();
        call(&st, "?article=9", None, S::NOT_FOUND).await;
    }
    fs::write(&plan, active.to_string()).unwrap();
    fs::write(root.join("1-news.state.json"), "untouched").unwrap();
    let first = call(&st, "", None, S::OK).await;
    assert_eq!(first["total"], 0);
    assert!(!queue_path.exists());
    let view = call(&st, "?article=9", None, S::OK).await;
    let add = json!({"action":"schedule","article":9,"revision":0,"version":view["version"],"at":now_secs()+500,"reviewed":true});
    for (key, v) in [("at", json!(now_secs() - 1)), ("reviewed", json!(false)), ("status", json!("published"))] {
        let mut invalid = add.clone();
        invalid[key] = v;
        call(&st, "", Some(&invalid), S::BAD_REQUEST).await;
    }
    for (pointer, value, status) in [
        ("/article/id", json!(15), S::NOT_FOUND),
        ("/article/site", json!("other"), S::NOT_FOUND),
        ("/article/status", json!("published"), S::CONFLICT),
        ("/article/slug", json!("another"), S::CONFLICT),
        ("/article/created", json!("2026-03-16"), S::CONFLICT),
        ("/texts/en/version", json!(5), S::CONFLICT),
        ("/texts/ru/body", json!("Edited"), S::CONFLICT),
    ] {
        let mut modified = draft();
        *modified.pointer_mut(pointer).unwrap() = value;
        *version.lock().unwrap() = modified;
        call(&st, "", Some(&add), status).await;
    }
    *version.lock().unwrap() = Value::Null;
    call(&st, "", Some(&add), S::NOT_FOUND).await;
    assert!(!queue_path.exists());

    let mut same = draft();
    same["previews"]["ru"] = json!("private-refreshed");
    *version.lock().unwrap() = same;
    call(&st, "", Some(&add), S::OK).await;
    call(&st, "", Some(&add), S::CONFLICT).await;
    let mut duplicate = add.clone();
    duplicate["revision"] = json!(1);
    call(&st, "", Some(&duplicate), S::CONFLICT).await;
    let q = call(&st, "", None, S::OK).await;
    assert_eq!(q["items"][0]["status"], "scheduled");
    assert_eq!(q["total"], 1);
    let mut saved = editorial::read(&queue_path, LIMIT).unwrap();
    assert_eq!(saved["items"][0], json!({"article":9,"version":view["version"],"at":add["at"]}));
    saved["items"][0]["at"] = json!(now_secs() - 1);
    editorial::replace(&queue_path, &saved).unwrap();
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "due");
    version.lock().unwrap()["texts"]["en"]["body"] = json!("Updated translation");
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "changed");
    call(&st, "?article=9", None, S::CONFLICT).await;
    version.lock().unwrap()["article"]["status"] = json!("published");
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "different");
    *version.lock().unwrap() = draft();
    version.lock().unwrap()["article"]["status"] = json!("published");
    version.lock().unwrap()["article"]["published"] = json!("2026-03-16");
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "published");
    call(&st, "?article=9", None, S::CONFLICT).await;
    *version.lock().unwrap() = Value::Null;
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "missing");

    site.abort();
    let _ = site.await;
    let cancel = json!({"action":"cancel","article":9,"revision":1});
    // with the strategy switched off the queue takes no new dates, but can still be read and cancelled
    let mut off = active.clone();
    off["strategyEnabled"] = json!(false);
    fs::write(&plan, off.to_string()).unwrap();
    assert_eq!(call(&st, "", None, S::OK).await["total"], 1);
    let mut again = add.clone();
    again["revision"] = json!(1);
    call(&st, "", Some(&again), S::NOT_FOUND).await;
    call(&st, "", Some(&cancel), S::OK).await;
    call(&st, "", Some(&cancel), S::CONFLICT).await;
    fs::write(&plan, active.to_string()).unwrap();
    call(&st, "", Some(&add), S::BAD_GATEWAY).await;
    assert_eq!(call(&st, "", None, S::OK).await["total"], 0);
    saved["site"] = json!("elsewhere");
    editorial::replace(&queue_path, &saved).unwrap();
    call(&st, "", Some(&cancel), S::INTERNAL_SERVER_ERROR).await;
    assert_eq!(editorial::read(&queue_path, LIMIT).unwrap(), saved);
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    assert_eq!(fs::read_to_string(root.join("1-news.state.json")).unwrap(), "untouched");
    assert_eq!(fs::read_to_string(plan).unwrap(), active.to_string());
    drop(st);
    fs::remove_dir_all(dir).unwrap();
}
