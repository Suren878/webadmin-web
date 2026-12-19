use std::sync::Arc;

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

/// A stand-in site server: its article (`Null`: none), the status changes it was asked for, the
/// answers it gives them instead of changing anything (first in, first out), and what it does
/// while it changes one (`during`).
#[derive(Clone, Default)]
struct Site {
    article: Arc<Mutex<Value>>,
    writes: Arc<Mutex<Vec<Value>>>,
    answers: Arc<Mutex<Vec<StatusCode>>>,
    during: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
}

impl Site {
    fn set(&self, v: Value) {
        *self.article.lock().unwrap() = v;
    }
    fn status(&self) -> Value {
        self.article.lock().unwrap()["article"]["status"].clone()
    }
    fn writes(&self) -> Vec<Value> {
        self.writes.lock().unwrap().clone()
    }

    async fn answer(self, req: Request<Body>) -> Response {
        assert_eq!(req.headers()[header::AUTHORIZATION], "Bearer private-key");
        let (method, path) = (req.method().clone(), req.uri().path().to_owned());
        if method == Method::GET {
            assert_eq!(path, "/admin/api/articles/9");
            let value = self.article.lock().unwrap().clone();
            return if value.is_null() { StatusCode::NOT_FOUND.into_response() } else { Json(value).into_response() };
        }
        assert_eq!((method, path.as_str()), (Method::POST, "/admin/api/articles/9/status"));
        let body: Value = serde_json::from_slice(&to_bytes(req.into_body(), LIMIT).await.unwrap()).unwrap();
        self.writes.lock().unwrap().push(body.clone());
        // the answer to this change is taken before what happens during it, which may plan the
        // answer to the next one
        let planned = {
            let mut answers = self.answers.lock().unwrap();
            (!answers.is_empty()).then(|| answers.remove(0))
        };
        if let Some(f) = self.during.lock().unwrap().take() {
            f();
        }
        if let Some(code) = planned {
            return code.into_response();
        }
        let mut v = self.article.lock().unwrap();
        if v.is_null() {
            return StatusCode::NOT_FOUND.into_response();
        }
        // what the site server checks: the status now and the texts saved
        if (body["from"].is_string() && body["from"] != v["article"]["status"]) || (body["revisions"].is_u64() && body["revisions"] != v["revisions"]) {
            return StatusCode::CONFLICT.into_response();
        }
        v["article"]["status"] = body["status"].clone();
        let fields = v["article"].as_object_mut().unwrap();
        match body["publish_at"].as_i64() {
            Some(at) => fields.insert("publish_at".into(), json!(crate::util::rfc3339(at))),
            None => fields.remove("publish_at"),
        };
        Json(v.clone()).into_response()
    }
}

#[tokio::test]
async fn release_queue_schedules_the_checked_version_on_the_site() {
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
        ai: crate::ai::Runs::default(),
    });
    let listen = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listen.local_addr().unwrap();
    let cms = Site::default();
    cms.set(draft());
    let handler = cms.clone();
    let app = Router::new().fallback(any(move |req: Request<Body>| handler.clone().answer(req)));
    let site = tokio::spawn(async move { axum::serve(listen, app).await.unwrap() });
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
    assert_eq!((view["status"].as_str(), view["revisions"].as_u64()), (Some("draft"), Some(4)));
    let at = now_secs() + 500;
    let add = json!({"action":"schedule","article":9,"revision":0,"version":view["version"],"at":at,"reviewed":true});
    for (key, v) in [("at", json!(now_secs() - 1)), ("reviewed", json!(false)), ("status", json!("published"))] {
        let mut invalid = add.clone();
        invalid[key] = v;
        call(&st, "", Some(&invalid), S::BAD_REQUEST).await;
    }
    for (pointer, value, status) in [
        ("/article/id", json!(15), S::NOT_FOUND),
        ("/article/site", json!("other"), S::NOT_FOUND),
        ("/article/status", json!("published"), S::CONFLICT),
        // scheduled on the site by someone else
        ("/article/status", json!("scheduled"), S::CONFLICT),
        ("/article/slug", json!("another"), S::CONFLICT),
        ("/article/created", json!("2026-03-16"), S::CONFLICT),
        ("/texts/en/version", json!(5), S::CONFLICT),
        ("/texts/ru/body", json!("Edited"), S::CONFLICT),
    ] {
        let mut modified = draft();
        *modified.pointer_mut(pointer).unwrap() = value;
        cms.set(modified);
        call(&st, "", Some(&add), status).await;
    }
    cms.set(Value::Null);
    call(&st, "", Some(&add), S::NOT_FOUND).await;
    assert!(!queue_path.exists());
    assert!(cms.writes().is_empty(), "nothing is asked of the site before the checks pass");

    let mut same = draft();
    same["previews"]["ru"] = json!("private-refreshed");
    cms.set(same);
    // the site refuses (a text saved since the check), is too old to schedule, fails: no date
    for (answer, status) in [(S::CONFLICT, S::CONFLICT), (S::BAD_REQUEST, S::BAD_GATEWAY), (S::INTERNAL_SERVER_ERROR, S::BAD_GATEWAY)] {
        cms.answers.lock().unwrap().push(answer);
        call(&st, "", Some(&add), status).await;
        assert!(!queue_path.exists());
    }
    assert_eq!(cms.status(), "draft");
    let asked = json!({"status":"scheduled","publish_at":at,"revisions":4,"from":"draft"});
    assert_eq!(cms.writes(), vec![asked.clone(); 3]);
    cms.writes.lock().unwrap().clear();

    // scheduled on the site, then in the queue
    call(&st, "", Some(&add), S::OK).await;
    assert_eq!(cms.writes(), [asked]);
    assert_eq!(cms.status(), "scheduled");
    call(&st, "", Some(&add), S::CONFLICT).await;
    let mut duplicate = add.clone();
    duplicate["revision"] = json!(1);
    call(&st, "", Some(&duplicate), S::CONFLICT).await;
    assert_eq!(cms.writes().len(), 1, "a stale or repeated date never reaches the site");
    let q = call(&st, "", None, S::OK).await;
    assert_eq!(q["items"][0]["status"], "scheduled");
    assert_eq!(q["total"], 1);
    let mut saved = editorial::read(&queue_path, LIMIT).unwrap();
    assert_eq!(saved["items"][0], json!({"article":9,"version":view["version"],"at":add["at"]}));
    // a queued article can be looked at while it waits on the site
    let queued = call(&st, "?article=9", None, S::OK).await;
    assert_eq!((queued["status"].as_str(), queued["at"].as_i64()), (Some("scheduled"), Some(at)));
    saved["items"][0]["at"] = json!(now_secs() - 1);
    editorial::replace(&queue_path, &saved).unwrap();
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "due");
    // taken off its schedule on the site
    cms.article.lock().unwrap()["article"]["status"] = json!("draft");
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "unscheduled");
    cms.article.lock().unwrap()["texts"]["en"]["body"] = json!("Updated translation");
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "changed");
    call(&st, "?article=9", None, S::CONFLICT).await;
    cms.article.lock().unwrap()["article"]["status"] = json!("published");
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "different");
    let mut out = draft();
    out["article"]["status"] = json!("published");
    out["article"]["published"] = json!("2026-03-16");
    cms.set(out.clone());
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "published");
    call(&st, "?article=9", None, S::CONFLICT).await;
    cms.set(Value::Null);
    assert_eq!(call(&st, "", None, S::OK).await["items"][0]["status"], "missing");

    // done: an article already out stays out
    cms.set(out);
    cms.writes.lock().unwrap().clear();
    let cancel = |revision: u64| json!({"action":"cancel","article":9,"revision":revision});
    call(&st, "", Some(&cancel(1)), S::OK).await;
    call(&st, "", Some(&cancel(1)), S::CONFLICT).await;
    assert_eq!(cms.status(), "published");
    assert!(cms.writes().is_empty());

    // cancelled: back to the drafts on the site
    cms.set(draft());
    let mut again = add.clone();
    again["revision"] = json!(2);
    call(&st, "", Some(&again), S::OK).await;
    assert_eq!(cms.status(), "scheduled");
    // with the strategy switched off the queue takes no new dates, but can still be read and cancelled
    let mut off = active.clone();
    off["strategyEnabled"] = json!(false);
    fs::write(&plan, off.to_string()).unwrap();
    assert_eq!(call(&st, "", None, S::OK).await["total"], 1);
    let mut more = add.clone();
    more["revision"] = json!(3);
    call(&st, "", Some(&more), S::NOT_FOUND).await;
    // the site does not answer: the date stays, or it would still go out
    cms.answers.lock().unwrap().push(S::SERVICE_UNAVAILABLE);
    call(&st, "", Some(&cancel(3)), S::BAD_GATEWAY).await;
    assert_eq!(call(&st, "", None, S::OK).await["total"], 1);
    assert_eq!(cms.status(), "scheduled");
    call(&st, "", Some(&cancel(3)), S::OK).await;
    assert_eq!(cms.status(), "draft");
    assert_eq!(cms.writes().last().unwrap(), &json!({"status":"draft","from":"scheduled"}));
    assert_eq!(call(&st, "", None, S::OK).await["total"], 0);
    fs::write(&plan, active.to_string()).unwrap();

    // the queue changes while the site schedules: the site takes it back
    let (path, during) = (queue_path.clone(), editorial::read(&queue_path, LIMIT).unwrap());
    *cms.during.lock().unwrap() = Some(Box::new(move || {
        let mut moved = during;
        moved["revision"] = json!(9);
        editorial::replace(&path, &moved).unwrap();
    }));
    let mut raced = add.clone();
    raced["revision"] = json!(4);
    call(&st, "", Some(&raced), S::CONFLICT).await;
    assert_eq!(cms.status(), "draft");
    assert_eq!(cms.writes().last().unwrap(), &json!({"status":"draft","from":"scheduled"}));
    assert_eq!(call(&st, "", None, S::OK).await["total"], 0);
    // and the site does not take it back: the person is told the article still goes out, and when
    let (path, during, answers) = (queue_path.clone(), editorial::read(&queue_path, LIMIT).unwrap(), cms.answers.clone());
    *cms.during.lock().unwrap() = Some(Box::new(move || {
        let mut moved = during;
        moved["revision"] = json!(10);
        editorial::replace(&path, &moved).unwrap();
        // what the site answers the taking back
        answers.lock().unwrap().push(S::SERVICE_UNAVAILABLE);
    }));
    raced["revision"] = json!(9);
    let told = call(&st, "", Some(&raced), S::BAD_GATEWAY).await;
    let why = told["error"].as_str().unwrap();
    assert!(why.contains("статья 9") && why.contains("выйдет") && why.contains(&crate::util::rfc3339(raced["at"].as_i64().unwrap())[..10]), "{why}");
    assert_eq!((cms.status(), cms.writes().last().unwrap().clone()), (json!("scheduled"), json!({"status":"draft","from":"scheduled"})));
    assert_eq!(call(&st, "", None, S::OK).await["total"], 0);
    {
        // taken off the schedule by hand
        let mut v = cms.article.lock().unwrap();
        v["article"]["status"] = json!("draft");
        v["article"].as_object_mut().unwrap().remove("publish_at");
    }

    // the site is down: no new date, and no cancel of one it may still publish
    let mut last = add.clone();
    last["revision"] = json!(10);
    call(&st, "", Some(&last), S::OK).await;
    site.abort();
    let _ = site.await;
    let mut late = add.clone();
    late["revision"] = json!(11);
    late["article"] = json!(10);
    call(&st, "", Some(&late), S::BAD_GATEWAY).await;
    call(&st, "", Some(&cancel(11)), S::BAD_GATEWAY).await;
    assert_eq!(call(&st, "", None, S::OK).await["total"], 1);
    let mut saved = editorial::read(&queue_path, LIMIT).unwrap();
    saved["site"] = json!("elsewhere");
    editorial::replace(&queue_path, &saved).unwrap();
    call(&st, "", Some(&cancel(11)), S::INTERNAL_SERVER_ERROR).await;
    assert_eq!(editorial::read(&queue_path, LIMIT).unwrap(), saved);
    saved["site"] = json!("news");
    editorial::replace(&queue_path, &saved).unwrap();
    // a server removed from the admin has nothing left to cancel
    st.db.with(|c| c.execute("DELETE FROM servers WHERE id = 1", [])).unwrap();
    call(&st, "", Some(&cancel(11)), S::OK).await;
    assert_eq!(editorial::read(&queue_path, LIMIT).unwrap()["items"], json!([]));
    assert_eq!(fs::read_to_string(root.join("1-news.state.json")).unwrap(), "untouched");
    assert_eq!(fs::read_to_string(plan).unwrap(), active.to_string());
    drop(st);
    fs::remove_dir_all(dir).unwrap();
}
