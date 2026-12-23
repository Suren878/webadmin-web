//! Scheduled publication and IndexNow: articles that go out by themselves at their time, the
//! schedule taken back, and the search engines told through a stand-in IndexNow endpoint.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{Json, Router, http::StatusCode, routing::post};

use super::*;
use crate::{dates::rfc3339, schedule};

const INDEXNOW_KEY: &str = "0123456789abcdef0123456789abcdef";

fn now() -> i64 {
    schedule::now()
}

/// A new draft `slug` (en, and ru with `ru`) through the API; its id.
async fn draft(st: &Shared, slug: &str, ru: bool) -> i64 {
    let new = json!({ "site": "tools", "type": "guides", "slug": slug,
        "text": { "title": "Scheduled", "description": "D", "h1": "Scheduled H1", "body": "Body\n\n## A\n" } });
    let res = send(st, Req::write(Method::POST, "/admin/api/articles", new)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let id = json_of(res).await["id"].as_i64().unwrap();
    if ru {
        let ru = json!({ "text": { "title": "Запланирована", "description": "О", "h1": "Запланирована H1", "body": "Текст" }, "current": true });
        assert_eq!(send(st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/ru"), ru)).await.status(), StatusCode::OK);
    }
    id
}

async fn set_status(st: &Shared, id: i64, body: Value) -> Response {
    send(st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/status"), body)).await
}

async fn article(st: &Shared, id: i64) -> Value {
    json_of(send(st, Req::get("tools.example.com", &format!("/admin/api/articles/{id}")).auth()).await).await["article"].clone()
}

async fn status_of(st: &Shared, path: &str) -> StatusCode {
    get(st, "tools.example.com", path).await.status()
}

async fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..500 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test]
async fn a_scheduled_article_goes_out_on_the_second() {
    let f = fixture(true);
    seed(&f.st);
    let id = draft(&f.st, "on-time", true).await;
    let at = now() + 2;
    let v = json_of(set_status(&f.st, id, json!({ "status": "scheduled", "publish_at": at })).await).await;
    assert_eq!(v["article"]["status"], "scheduled");
    assert_eq!(v["article"]["publish_at"], rfc3339(at));
    assert!(v["article"]["published"].is_null());
    assert_eq!(json_of(send(&f.st, Req::get("tools.example.com", "/admin/api/articles?status=scheduled").auth()).await).await["total"], 1);

    // nothing of it shows before its time
    let hidden = |f: &Fixture| {
        let st = f.st.clone();
        async move {
            assert_eq!(status_of(&st, "/guides/on-time/").await, StatusCode::NOT_FOUND);
            assert_eq!(status_of(&st, "/ru/guides/on-time/").await, StatusCode::NOT_FOUND);
            assert!(!text_of(get(&st, "tools.example.com", "/guides/").await).await.contains("on-time"));
            assert!(!text_of(get(&st, "tools.example.com", "/sitemap-articles-1.xml").await).await.contains("on-time"));
            assert!(!text_of(get(&st, "tools.example.com", "/_api/articles?type=guides").await).await.contains("on-time"));
        }
    };
    hidden(&f).await;
    // a second early: still nothing
    assert!(schedule::run(&f.st, at - 1).is_empty());
    hidden(&f).await;

    // the very second it is due, the first read finds it out, with no task running
    let due = UNIX_EPOCH + Duration::from_secs(at as u64);
    tokio::time::sleep(due.duration_since(SystemTime::now()).unwrap_or_default()).await;
    assert_eq!(status_of(&f.st, "/guides/on-time/").await, StatusCode::OK);
    assert_eq!(status_of(&f.st, "/ru/guides/on-time/").await, StatusCode::OK);
    assert!(text_of(get(&f.st, "tools.example.com", "/guides/").await).await.contains("/guides/on-time/"));
    assert!(text_of(get(&f.st, "tools.example.com", "/sitemap-articles-1.xml").await).await.contains("https://tools.example.com/ru/guides/on-time/"));
    assert!(text_of(get(&f.st, "tools.example.com", "/_api/articles?type=guides").await).await.contains("on-time"));
    let a = article(&f.st, id).await;
    assert_eq!(a["status"], "published");
    // first published at the time it was scheduled for
    assert_eq!(a["published"], rfc3339(at));
    assert!(a["publish_at"].is_null());
    assert!(schedule::run(&f.st, at + 60).is_empty(), "published once");
}

#[tokio::test]
async fn the_task_publishes_by_itself() {
    let f = fixture(true);
    seed(&f.st);
    let id = draft(&f.st, "by-itself", false).await;
    schedule::spawn(f.st.clone());
    let at = now() + 1;
    assert_eq!(set_status(&f.st, id, json!({ "status": "scheduled", "publish_at": rfc3339(at) })).await.status(), StatusCode::OK);
    let st = f.st.clone();
    // without any read: the article row itself changes
    wait_for("the task", move || st.db.with(|c| Ok(db::article_by_id(c, id)?.unwrap().is_published())).unwrap()).await;
    assert!(schedule::now() >= at);
}

#[tokio::test]
async fn a_schedule_is_taken_back_or_refused() {
    let f = fixture(true);
    let (a1, ..) = seed(&f.st);
    let id = draft(&f.st, "cancelled", false).await;
    let at = now() + 600;

    // what a schedule needs
    for (body, code) in [
        (json!({ "status": "scheduled" }), StatusCode::BAD_REQUEST),
        (json!({ "status": "scheduled", "publish_at": "tomorrow" }), StatusCode::BAD_REQUEST),
        (json!({ "status": "scheduled", "publish_at": now() - 3600 }), StatusCode::BAD_REQUEST),
        (json!({ "status": "scheduled", "publish_at": 253_402_300_800_i64 }), StatusCode::BAD_REQUEST),
        (json!({ "status": "later", "publish_at": at }), StatusCode::BAD_REQUEST),
        // the text the editor checked: one save so far
        (json!({ "status": "scheduled", "publish_at": at, "revisions": 2 }), StatusCode::CONFLICT),
        (json!({ "status": "scheduled", "publish_at": at, "from": "published" }), StatusCode::CONFLICT),
    ] {
        assert_eq!(set_status(&f.st, id, body.clone()).await.status(), code, "{body}");
    }
    assert_eq!(article(&f.st, id).await["status"], "draft");
    // an article that is out cannot be scheduled
    assert_eq!(set_status(&f.st, a1, json!({ "status": "scheduled", "publish_at": at })).await.status(), StatusCode::CONFLICT);

    let ok = json!({ "status": "scheduled", "publish_at": at, "revisions": 1, "from": "draft" });
    assert_eq!(set_status(&f.st, id, ok).await.status(), StatusCode::OK);
    // cancelling: back to the drafts, and it never goes out
    let cancel = json!({ "status": "draft", "from": "scheduled" });
    let v = json_of(set_status(&f.st, id, cancel.clone()).await).await;
    assert_eq!(v["article"]["status"], "draft");
    assert!(v["article"]["publish_at"].is_null());
    assert!(schedule::run(&f.st, at + 1).is_empty());
    assert_eq!(status_of(&f.st, "/guides/cancelled/").await, StatusCode::NOT_FOUND);
    // a cancel never takes down what is already out
    assert_eq!(set_status(&f.st, a1, cancel).await.status(), StatusCode::CONFLICT);
    assert_eq!(status_of(&f.st, "/guides/compress-pdf-for-email/").await, StatusCode::OK);
    // published by hand before its time: out at once, no longer scheduled
    assert_eq!(set_status(&f.st, id, json!({ "status": "scheduled", "publish_at": at })).await.status(), StatusCode::OK);
    let v = json_of(set_status(&f.st, id, json!({ "status": "published" })).await).await;
    assert_eq!(v["article"]["status"], "published");
    assert!(v["article"]["publish_at"].is_null());
    assert_eq!(status_of(&f.st, "/guides/cancelled/").await, StatusCode::OK);
}

#[tokio::test]
async fn a_changed_article_is_not_published_unchecked() {
    let f = fixture(true);
    seed(&f.st);
    let id = draft(&f.st, "pinned", false).await;
    let at = now() + 600;
    let schedule = json!({ "status": "scheduled", "publish_at": at });

    // saved through the API: back to the drafts at once
    assert_eq!(set_status(&f.st, id, schedule.clone()).await.status(), StatusCode::OK);
    let edit = json!({ "text": { "title": "Scheduled", "description": "D", "h1": "Scheduled H1", "body": "Edited\n\n## A\n" } });
    let v = json_of(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/en"), edit)).await).await;
    assert_eq!(v["article"]["status"], "draft");
    // a new address too
    assert_eq!(set_status(&f.st, id, schedule.clone()).await.status(), StatusCode::OK);
    let v = json_of(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}"), json!({ "slug": "pinned-2" }))).await).await;
    assert_eq!(v["article"]["article"]["status"], "draft");

    // written by another program (the Node tools): caught when it is due
    assert_eq!(set_status(&f.st, id, schedule).await.status(), StatusCode::OK);
    f.st.db
        .with(|c| c.execute("INSERT INTO revisions (article_id, lang, saved, author, data) VALUES (?1, 'ru', '2026-12-01T00:00:00Z', 'import', '{}')", [id]))
        .unwrap();
    assert!(schedule::run(&f.st, at).is_empty());
    assert_eq!(article(&f.st, id).await["status"], "draft");
    assert_eq!(status_of(&f.st, "/guides/pinned-2/").await, StatusCode::NOT_FOUND);
}

#[test]
fn an_older_database_takes_scheduled_articles() {
    let dir = TempDir::new();
    let path = dir.0.join("sites.sqlite");
    {
        // the tables as they were before scheduled publication
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "PRAGMA foreign_keys=ON;
             CREATE TABLE articles (id INTEGER PRIMARY KEY, site TEXT NOT NULL, type TEXT NOT NULL, slug TEXT NOT NULL, tool TEXT, status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published')), created TEXT NOT NULL, published TEXT, UNIQUE (site, type, slug));
             CREATE TABLE texts (article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE, lang TEXT NOT NULL, title TEXT NOT NULL, description TEXT NOT NULL, h1 TEXT NOT NULL, lead TEXT NOT NULL DEFAULT '', body TEXT NOT NULL, faq TEXT NOT NULL DEFAULT '[]', version INTEGER NOT NULL DEFAULT 1, source_version INTEGER, updated TEXT NOT NULL, PRIMARY KEY (article_id, lang));
             CREATE TABLE revisions (id INTEGER PRIMARY KEY, article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE, lang TEXT NOT NULL, saved TEXT NOT NULL, author TEXT NOT NULL, data TEXT NOT NULL);
             INSERT INTO articles VALUES (1, 'tools', 'guides', 'old', NULL, 'published', '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z');
             INSERT INTO articles VALUES (2, 'tools', 'guides', 'later', NULL, 'draft', '2026-01-01T00:00:00Z', NULL);
             INSERT INTO texts (article_id, lang, title, description, h1, body, updated) VALUES (1, 'en', 'Old', 'D', 'H', 'B', '2026-01-02T00:00:00Z');
             INSERT INTO texts (article_id, lang, title, description, h1, body, updated) VALUES (2, 'en', 'Later', 'D', 'H', 'B', '2026-01-02T00:00:00Z');
             INSERT INTO revisions (article_id, lang, saved, author, data) VALUES (2, 'en', '2026-01-02T00:00:00Z', 'a', '{}');",
        )
        .unwrap();
    }
    let db = db::Db::open(&path).unwrap();
    db.with(|c| {
        let old = db::article_by_id(c, 1)?.unwrap();
        assert_eq!((old.status.as_str(), old.published.as_deref()), ("published", Some("2026-01-02T00:00:00Z")));
        assert_eq!(db::texts(c, 1)?.len(), 1);
        let later = db::article_by_id(c, 2)?.unwrap();
        db::set_status(c, &later, "scheduled", Some("2026-06-01T00:00:00Z"), &[])?;
        assert_eq!(db::due(c, crate::dates::parse_rfc3339("2026-06-01T00:00:00Z").unwrap())?.len(), 1);
        // the texts and revisions still go with their article
        c.execute("DELETE FROM articles WHERE id = 2", [])?;
        let left: i64 = c.query_row("SELECT (SELECT COUNT(*) FROM texts) + (SELECT COUNT(*) FROM revisions)", [], |r| r.get(0))?;
        assert_eq!(left, 1);
        let lists: i64 = c.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'articles_list'", [], |r| r.get(0))?;
        assert_eq!(lists, 1);
        Ok(())
    })
    .unwrap();
    drop(db);
    // opened again: nothing more to do
    db::Db::open(&path).unwrap();
}

// ---------------------------------------------------------------- IndexNow

/// A stand-in IndexNow endpoint: what it got, and what it answers (from `answers`, then 200).
struct Engine {
    url: String,
    got: Arc<Mutex<Vec<Value>>>,
}

async fn engine(answers: Vec<StatusCode>) -> Engine {
    let got: Arc<Mutex<Vec<Value>>> = Arc::default();
    let answers = Arc::new(Mutex::new(answers.into_iter()));
    let seen = got.clone();
    let app = Router::new().route(
        "/indexnow",
        post(move |Json(body): Json<Value>| {
            let (seen, answers) = (seen.clone(), answers.clone());
            async move {
                seen.lock().unwrap().push(body);
                answers.lock().unwrap().next().unwrap_or(StatusCode::OK)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/indexnow", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Engine { url, got }
}

impl Engine {
    fn urls(&self) -> Vec<String> {
        self.got.lock().unwrap().iter().flat_map(|b| b["urlList"].as_array().unwrap().iter().map(|u| u.as_str().unwrap().to_owned())).collect()
    }
    fn count(&self) -> usize {
        self.got.lock().unwrap().len()
    }
}

/// The site with an IndexNow key, sending to `endpoint` without waiting.
fn with_indexnow(endpoint: &str) -> Fixture {
    let f = fixture_full(true, stats::geo::Source::Off, indexnow::IndexNow::with_timing(Some(endpoint.to_owned()), Duration::from_millis(20), Duration::from_millis(20)));
    let keyed = MANIFEST.replace(r#""logo": "/icon.png","#, &format!(r#""logo": "/icon.png", "indexNowKey": "{INDEXNOW_KEY}","#));
    assert_ne!(keyed, MANIFEST);
    write(&f.tools.0, "_site.json", &keyed);
    indexnow::spawn(f.st.clone());
    f
}

#[tokio::test]
async fn indexnow_hears_of_published_edited_and_removed_articles() {
    let e = engine(vec![]).await;
    let f = with_indexnow(&e.url);
    seed(&f.st);
    let id = draft(&f.st, "announced", true).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(e.count(), 0, "drafts are nobody's business");

    assert_eq!(set_status(&f.st, id, json!({ "status": "published" })).await.status(), StatusCode::OK);
    wait_for("the publication", || e.count() == 1).await;
    let first = e.got.lock().unwrap()[0].clone();
    assert_eq!(first["host"], "tools.example.com");
    assert_eq!(first["key"], INDEXNOW_KEY);
    assert_eq!(first["keyLocation"], format!("https://tools.example.com/{INDEXNOW_KEY}.txt"));
    let mut urls = e.urls();
    urls.sort();
    assert_eq!(urls, ["https://tools.example.com/guides/", "https://tools.example.com/guides/announced/", "https://tools.example.com/ru/guides/", "https://tools.example.com/ru/guides/announced/"]);

    // an edit: that page
    let edit = json!({ "text": { "title": "Новое", "description": "О", "h1": "Новое H1", "body": "Иначе" } });
    assert_eq!(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/ru"), edit)).await.status(), StatusCode::OK);
    wait_for("the edit", || e.count() == 2).await;
    assert_eq!(e.got.lock().unwrap()[1]["urlList"], json!(["https://tools.example.com/ru/guides/announced/"]));

    // a new address: the old ones and the new ones
    assert_eq!(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}"), json!({ "slug": "renamed" }))).await.status(), StatusCode::OK);
    wait_for("the new address", || e.count() == 3).await;
    let moved = e.got.lock().unwrap()[2]["urlList"].clone();
    for u in ["https://tools.example.com/guides/announced/", "https://tools.example.com/guides/renamed/", "https://tools.example.com/ru/guides/renamed/"] {
        assert!(moved.as_array().unwrap().contains(&json!(u)), "{u} in {moved}");
    }

    // taken down
    assert_eq!(set_status(&f.st, id, json!({ "status": "draft" })).await.status(), StatusCode::OK);
    wait_for("the take-down", || e.count() == 4).await;
    assert!(e.got.lock().unwrap()[3]["urlList"].as_array().unwrap().contains(&json!("https://tools.example.com/guides/renamed/")));

    // published at its time
    let at = now() + 60;
    assert_eq!(set_status(&f.st, id, json!({ "status": "scheduled", "publish_at": at })).await.status(), StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(e.count(), 4, "a schedule is not a publication");
    assert_eq!(schedule::run(&f.st, at), [id]);
    wait_for("the scheduled publication", || e.count() == 5).await;
    assert!(e.got.lock().unwrap()[4]["urlList"].as_array().unwrap().contains(&json!("https://tools.example.com/ru/guides/renamed/")));

    // deleted
    assert_eq!(send(&f.st, Req::write(Method::DELETE, &format!("/admin/api/articles/{id}"), json!({}))).await.status(), StatusCode::OK);
    wait_for("the deletion", || e.count() == 6).await;
    assert!(e.got.lock().unwrap()[5]["urlList"].as_array().unwrap().contains(&json!("https://tools.example.com/guides/renamed/")));

    // many addresses go in requests of at most 10,000
    let (_, m) = f.st.site_by_manifest_id("tools").unwrap();
    f.st.indexnow.submit(&m, (0..25_000).map(|i| format!("https://tools.example.com/x/{i}/")));
    wait_for("three batches", || e.count() == 9).await;
    let sizes: Vec<usize> = e.got.lock().unwrap()[6..].iter().map(|b| b["urlList"].as_array().unwrap().len()).collect();
    assert_eq!(sizes, [10_000, 10_000, 5_000]);
}

#[tokio::test]
async fn indexnow_failures_never_stop_a_save() {
    // the engine fails twice, then takes the same addresses
    let e = engine(vec![StatusCode::SERVICE_UNAVAILABLE, StatusCode::TOO_MANY_REQUESTS]).await;
    let f = with_indexnow(&e.url);
    seed(&f.st);
    let id = draft(&f.st, "despite", false).await;
    let v = json_of(set_status(&f.st, id, json!({ "status": "published" })).await).await;
    assert_eq!(v["article"]["status"], "published");
    assert_eq!(status_of(&f.st, "/guides/despite/").await, StatusCode::OK);
    wait_for("the retries", || e.count() == 3).await;
    let got = e.got.lock().unwrap().clone();
    assert_eq!(got[0]["urlList"], got[2]["urlList"]);

    // a refusal is not retried
    let e = engine(vec![StatusCode::UNPROCESSABLE_ENTITY]).await;
    let f = with_indexnow(&e.url);
    seed(&f.st);
    let id = draft(&f.st, "refused", false).await;
    assert_eq!(set_status(&f.st, id, json!({ "status": "published" })).await.status(), StatusCode::OK);
    wait_for("the refusal", || e.count() == 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(e.count(), 1);

    // nobody answers at all: saving, publishing and taking down still work
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let nowhere = format!("http://{}/indexnow", closed.local_addr().unwrap());
    drop(closed);
    let f = with_indexnow(&nowhere);
    seed(&f.st);
    let id = draft(&f.st, "nowhere", true).await;
    assert_eq!(set_status(&f.st, id, json!({ "status": "published" })).await.status(), StatusCode::OK);
    let edit = json!({ "text": { "title": "T", "description": "D", "h1": "H", "body": "B" } });
    assert_eq!(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/en"), edit)).await.status(), StatusCode::OK);
    assert_eq!(status_of(&f.st, "/guides/nowhere/").await, StatusCode::OK);
    assert_eq!(set_status(&f.st, id, json!({ "status": "draft" })).await.status(), StatusCode::OK);
    assert_eq!(status_of(&f.st, "/guides/nowhere/").await, StatusCode::NOT_FOUND);
}
