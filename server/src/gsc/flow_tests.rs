//! Search Console end to end against stand-ins: a Google (token, properties, search data,
//! sitemaps, inspections) and a site server, both on random local ports. The key in
//! `test-key.pem` was made for these tests only.

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use ring::signature;
use rusqlite::params;
use serde_json::{Value, json};

use super::{Gsc, Params, Store, date_of, google::Key, read_site, report, sync, today};
use crate::{AppState, Shared, auth, db, seo, seo::Change};

const SITE_KEY: &str = "site-server-key-0123456789abcdef";

/// One row of the stand-in's search data.
#[derive(Clone)]
struct Fact {
    day: i64,
    query: &'static str,
    page: &'static str,
    country: &'static str,
    device: &'static str,
    clicks: f64,
    impressions: f64,
    position: f64,
}

/// Sixty days of searches, each telling of one kind of problem.
fn facts() -> Vec<Fact> {
    let last = today() - 1;
    let mut out = Vec::new();
    for d in (last - 59)..=last {
        let recent = d > last - 28;
        let f = |query, page, country, device, clicks, impressions, position| Fact { day: d, query, page, country, device, clicks, impressions, position };
        // close to the top: position 6, clicked 2%
        out.push(f("compress pdf", "https://demo.test/compress/", "usa", "DESKTOP", 2.0, 100.0, 6.0));
        // Germans shown the English page
        out.push(f("pdf komprimieren", "https://demo.test/compress/", "deu", "MOBILE", 0.0, 40.0, 9.0));
        // Russian searches, and the site has no Russian
        out.push(f("сжать pdf", "https://demo.test/compress/", "rus", "DESKTOP", 0.0, 30.0, 12.0));
        // fell from 2nd to 7th place in the last four weeks
        out.push(f("merge pdf", "https://demo.test/merge/", "usa", "DESKTOP", if recent { 5.0 } else { 30.0 }, 200.0, if recent { 7.0 } else { 2.0 }));
        // 2nd place, hardly clicked
        out.push(f("split pdf", "https://demo.test/split/", "gbr", "DESKTOP", 1.0, 150.0, 2.0));
        // a question two language versions take turns for
        out.push(f("how to compress pdf", "https://demo.test/compress/", "usa", "DESKTOP", 0.0, 10.0, 14.0));
        out.push(f("how to compress pdf", "https://demo.test/de/compress/", "usa", "DESKTOP", 0.0, 8.0, 16.0));
        // one search in two countries, each shown its own language: right, not a conflict
        out.push(f("pdf tool", "https://demo.test/compress/", "usa", "DESKTOP", 0.0, 12.0, 15.0));
        out.push(f("pdf tool", "https://demo.test/de/compress/", "deu", "DESKTOP", 0.0, 12.0, 15.0));
        // the site's own name
        out.push(f("demo pdf", "https://demo.test/", "usa", "DESKTOP", 20.0, 25.0, 1.0));
        // an anchor on a page is the page
        out.push(f("demo faq", "https://demo.test/#faq", "usa", "DESKTOP", 1.0, 2.0, 1.0));
    }
    out
}

fn aggregate(facts: &[Fact], body: &Value) -> Vec<Value> {
    let (from, to) = (body["startDate"].as_str().and_then(super::day_of).unwrap(), body["endDate"].as_str().and_then(super::day_of).unwrap());
    let dims: Vec<String> = body["dimensions"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_owned()).collect();
    let mut groups: Vec<(Vec<String>, f64, f64, f64)> = Vec::new();
    // Without pages Google counts by property: a search that showed two of the site's pages is one
    // impression (here the German page of "how to compress pdf", shown below the English one).
    let by_property = !dims.iter().any(|d| d == "page");
    for f in facts.iter().filter(|f| f.day >= from && f.day <= to && !(by_property && f.query == "how to compress pdf" && f.page.contains("/de/"))) {
        let key: Vec<String> = dims
            .iter()
            .map(|d| match d.as_str() {
                "date" => date_of(f.day),
                "query" => f.query.to_owned(),
                "page" => f.page.to_owned(),
                "country" => f.country.to_owned(),
                _ => f.device.to_owned(),
            })
            .collect();
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => {
                g.1 += f.clicks;
                g.2 += f.impressions;
                g.3 += f.position * f.impressions;
            }
            None => groups.push((key, f.clicks, f.impressions, f.position * f.impressions)),
        }
    }
    let start = body["startRow"].as_u64().unwrap_or(0) as usize;
    let limit = body["rowLimit"].as_u64().unwrap_or(1000) as usize;
    groups
        .into_iter()
        .skip(start)
        .take(limit)
        .map(|(keys, c, i, p)| json!({ "keys": keys, "clicks": c, "impressions": i, "ctr": c / i, "position": p / i }))
        .collect()
}

fn bearer(h: &HeaderMap) -> bool {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) == Some("Bearer token-1")
}

/// The stand-in Google: checks the signed request for a token, then the token on every call.
async fn google(public_key: Vec<u8>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let facts = Arc::new(facts());
    let f2 = facts.clone();
    // Search Analytics fails now and then: the load asks again
    let asked = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/token",
            post(move |body: Bytes| async move {
                let body = String::from_utf8_lossy(&body).to_string();
                let assertion = body.split('&').find_map(|kv| kv.strip_prefix("assertion=")).unwrap_or("");
                let assertion = percent_encoding::percent_decode_str(assertion).decode_utf8_lossy().to_string();
                let parts: Vec<&str> = assertion.split('.').collect();
                use base64::Engine;
                let sig = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts.get(2).unwrap_or(&"")).unwrap_or_default();
                let msg = format!("{}.{}", parts.first().unwrap_or(&""), parts.get(1).unwrap_or(&""));
                let ok = signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA256, &public_key).verify(msg.as_bytes(), &sig).is_ok();
                if !ok || !body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant%2Dtype%3Ajwt%2Dbearer") {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" }))).into_response();
                }
                Json(json!({ "access_token": "token-1", "expires_in": 3600 })).into_response()
            }),
        )
        .route(
            "/webmasters/v3/sites",
            get(|h: HeaderMap| async move {
                if !bearer(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                Json(json!({ "siteEntry": [{ "siteUrl": "sc-domain:demo.test", "permissionLevel": "siteRestrictedUser" }, { "siteUrl": "https://other.test/", "permissionLevel": "siteUnverifiedUser" }] }))
                    .into_response()
            }),
        )
        .route(
            "/webmasters/v3/sites/{prop}/searchAnalytics/query",
            post(move |h: HeaderMap, Path(prop): Path<String>, Json(body): Json<Value>| {
                let (facts, asked) = (f2.clone(), asked.clone());
                async move {
                    if !bearer(&h) || prop != "sc-domain:demo.test" {
                        return (StatusCode::FORBIDDEN, Json(json!({ "error": { "code": 403, "message": "User does not have sufficient permission for site" } }))).into_response();
                    }
                    match asked.fetch_add(1, Ordering::Relaxed) {
                        0 | 7 => return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": { "code": 503, "message": "The service is currently unavailable." } }))).into_response(),
                        1 => return (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "0")], Json(json!({ "error": { "code": 429, "message": "Quota exceeded" } }))).into_response(),
                        _ => {}
                    }
                    Json(json!({ "rows": aggregate(&facts, &body), "responseAggregationType": "byPage" })).into_response()
                }
            }),
        )
        .route(
            "/webmasters/v3/sites/{prop}/sitemaps",
            get(|h: HeaderMap| async move {
                if !bearer(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                Json(json!({ "sitemap": [{ "path": "https://demo.test/sitemap.xml", "lastDownloaded": "2026-12-01T10:00:00Z", "isPending": false, "errors": "0", "warnings": "1",
                    "contents": [{ "type": "web", "submitted": "5" }] }] }))
                .into_response()
            }),
        )
        .route(
            "/v1/urlInspection/index:inspect",
            post(|h: HeaderMap, Json(body): Json<Value>| async move {
                if !bearer(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let url = body["inspectionUrl"].as_str().unwrap_or("");
                if body["siteUrl"] != "sc-domain:demo.test" {
                    return (StatusCode::FORBIDDEN, Json(json!({ "error": { "code": 403, "message": "User does not have sufficient permission for site" } }))).into_response();
                }
                if url.ends_with("/quota/") {
                    return StatusCode::TOO_MANY_REQUESTS.into_response();
                }
                if url.ends_with("/outside/") {
                    let message = "You do not own this site, or the inspected URL is not part of this property.";
                    return (StatusCode::FORBIDDEN, Json(json!({ "error": { "code": 403, "message": message } }))).into_response();
                }
                if url.ends_with("/de/split/") {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": 400, "message": "URL not in property" } }))).into_response();
                }
                let r = if url == "https://demo.test/" || url.ends_with("/merge/") {
                    json!({ "verdict": "PASS", "coverageState": "Submitted and indexed", "lastCrawlTime": "2026-12-01T00:00:00Z", "googleCanonical": url, "userCanonical": url })
                } else if url.ends_with("/de/compress/") {
                    json!({ "verdict": "NEUTRAL", "coverageState": "Duplicate, Google chose different canonical than user", "googleCanonical": "https://demo.test/compress/", "userCanonical": url })
                } else {
                    json!({ "verdict": "NEUTRAL", "coverageState": "Crawled - currently not indexed" })
                };
                Json(json!({ "inspectionResult": { "indexStatusResult": r } })).into_response()
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

/// The stand-in site server: a site in English and German with four tools and an article.
/// What the stand-in site server was asked for its visits (`stats?…`), and whether it is down.
static STATS_ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static STATS_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

async fn site_server() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ok = |h: &HeaderMap| h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) == Some(format!("Bearer {SITE_KEY}").as_str());
    let app = Router::new()
        .route(
            "/admin/api/stats",
            get(move |h: HeaderMap, uri: axum::http::Uri| async move {
                if !ok(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                STATS_ASKED.lock().unwrap().push(uri.query().unwrap_or("").to_owned());
                if STATS_DOWN.load(Ordering::SeqCst) {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                let goal = if uri.query().unwrap_or("").contains("goal=tool_run") { "tool_run" } else { "download" };
                Json(json!({ "goal": goal, "funnel": { "steps": ["file", "tool_run", "download"], "seen": [true, true, true], "total": [1000, 500, 400, 300],
                    "pageLang": [{ "key": "/split/", "lang": "en", "n": [40, 30, 25, 20] }, { "key": "/compress/", "lang": "en", "n": [100, 10, 8, 5] }] } }))
                .into_response()
            }),
        )
        .route(
            "/admin/api/sites",
            get(move |h: HeaderMap| async move {
                if !ok(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let page = |route: &str, title: &str| {
                    json!({ "route": route, "title": title, "paths": { "en": route, "de": format!("/de{route}") } })
                };
                Json(json!({ "sites": [{ "host": "", "manifest": { "id": "demo", "name": "Demo", "origin": "https://demo.test", "defaultLang": "en",
                    "languages": [{ "code": "en" }, { "code": "de" }], "articles": { "guide": { "index": "/guides/" } },
                    "pages": [page("/", "Home"), page("/compress/", "Compress PDF"), page("/merge/", "Merge PDF"), page("/split/", "Split PDF")] } }] }))
                .into_response()
            }),
        )
        .route(
            "/admin/api/articles",
            get(move |h: HeaderMap| async move {
                if !ok(&h) {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                Json(json!({ "items": [{ "id": 7, "type": "guide", "status": "published", "title": "How to compress a PDF", "langs": {
                    "en": { "state": "published", "url": "https://demo.test/guides/how-to-compress/" },
                    "de": { "state": "draft", "url": "https://demo.test/de/guides/how-to-compress/" } } }], "total": 1, "per": 200, "page": 1 }))
                .into_response()
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

fn key_json(token_uri: &str) -> String {
    json!({ "type": "service_account", "client_email": "reader@demo-project.iam.gserviceaccount.com", "private_key": include_str!("test-key.pem"), "token_uri": token_uri }).to_string()
}

#[test]
fn keys() {
    assert!(Key::parse("{}").is_err());
    assert!(Key::parse(&key_json("https://evil.example/token")).is_err());
    let k = Key::parse(&key_json("https://oauth2.googleapis.com/token")).unwrap();
    let jwt = k.jwt(1_800_000_000).unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    use base64::Engine;
    let claims: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["iss"], "reader@demo-project.iam.gserviceaccount.com");
    assert_eq!(claims["scope"], super::google::SCOPE);
    assert_eq!(claims["exp"], 1_800_003_600);
}

#[tokio::test]
async fn from_google_to_what_to_do() {
    let key = Key::parse(&key_json("https://oauth2.googleapis.com/token")).unwrap();
    let g = google(key.public_key()).await;
    let s = site_server().await;
    let st: Shared = Arc::new(AppState {
        db: db::Db::memory(),
        auth: auth::Auth::new(None),
        http: crate::http_client(),
        seo: seo::Runs::default(),
        gsc: Gsc::new(Store::memory(), &format!("http://{g}")),
        web_dir: std::env::temp_dir(),
        updates: crate::update::Updates::new(std::env::temp_dir().join("webadmin-gsc-test-update"), String::new()),
        ai: crate::ai::Runs::default(),
    });
    st.db
        .with(|c| {
            c.execute("INSERT INTO servers (id, name, url, key, created) VALUES (1, 'demo', ?1, ?2, '')", params![format!("http://{s}"), SITE_KEY])?;
            c.execute("INSERT INTO google (id, key, email, added) VALUES (1, ?1, 'reader', '')", [key_json(&format!("http://127.0.0.1:{}/token", g.port()))])
        })
        .unwrap();

    // one round: the site gets its property, sixty days, its sitemaps, its inspections
    sync::round(&st, true).await;
    let row = st.gsc.store.with(|c| read_site(c, "1/demo")).unwrap().expect("the site was connected to its property");
    assert_eq!(row.property, "sc-domain:demo.test");
    assert_eq!(row.error, None, "Google's 503 and 429 are asked again: {:?}", row.error);
    assert_eq!(row.last, Some(today() - 1));
    assert_eq!(row.first, Some(today() - 486));
    assert_eq!(row.default_lang, "en");
    assert!(row.pages.contains(&"/de/split/".to_owned()));
    assert!(row.pages.contains(&"/guides/how-to-compress/".to_owned()), "published articles are pages");
    assert!(!row.pages.contains(&"/de/guides/how-to-compress/".to_owned()), "drafts are not");
    assert!(row.pages.contains(&"/guides/".to_owned()));
    assert!(!row.pages.contains(&"/de/guides/".to_owned()));
    assert_eq!(row.articles.get("/guides/how-to-compress/"), Some(&7));
    assert_eq!(row.sitemaps[0]["submitted"], 5);

    let (days, anchors) = st
        .gsc
        .store
        .with(|c| {
            let days: i64 = c.query_row("SELECT COUNT(DISTINCT day) FROM pages WHERE site = '1/demo'", [], |r| r.get(0))?;
            let anchors: i64 = c.query_row("SELECT COUNT(*) FROM queries WHERE page LIKE '%#%'", [], |r| r.get(0))?;
            Ok((days, anchors))
        })
        .unwrap();
    assert_eq!(days, 60);
    assert_eq!(anchors, 0);

    // the report: the last four weeks against the four before
    let p = Params { days: Some(28), ..Default::default() };
    let r = st.gsc.store.with(|c| report::report(c, &row, &p)).unwrap();
    // 28 days: 2 + 0 + 0 + 5 + 1 + 0 + 0 + 20 + 1 = 29 clicks a day
    assert_eq!(r["totals"]["clicks"], 28 * 29);
    assert_eq!(r["previous"]["clicks"], 28 * 54);
    assert_eq!(r["series"].as_array().unwrap().len(), 28);
    // the site's impressions as Search Console counts them: the search that showed two pages
    // once (589 a day by page, 581 by property); its pages still each count theirs
    assert_eq!((&r["totals"]["impressions"], &r["totalsBy"], &r["cutDays"]), (&json!(28 * 581), &json!("property"), &json!([])));
    assert_eq!(r["series"][0]["impressions"], 581);
    let by_page: i64 = r["pages"].as_array().unwrap().iter().map(|p| p["impressions"].as_i64().unwrap()).sum();
    assert_eq!(by_page, 28 * 589);
    let us = |r: &Value| r["countries"].as_array().unwrap().iter().find(|c| c["country"] == "US").unwrap()["impressions"].clone();
    assert_eq!(us(&r), json!(28 * (100 + 200 + 10 + 12 + 25 + 2)));
    let desktop = st.gsc.store.with(|c| report::report(c, &row, &Params { days: Some(28), device: Some("desktop".into()), ..Default::default() })).unwrap();
    assert_eq!((&desktop["totals"]["impressions"], &desktop["totalsBy"]), (&json!(28 * (581 - 40)), &json!("property")));
    let compress = r["pages"].as_array().unwrap().iter().find(|p| p["route"] == "/compress/").unwrap();
    assert_eq!(compress["title"], "Compress PDF");
    assert_eq!(compress["langs"].as_array().unwrap().len(), 2);
    assert_eq!(r["countries"].as_array().unwrap().iter().find(|c| c["country"] == "DE").unwrap()["impressions"], 28 * (40 + 12));
    assert!(r["queries"].as_array().unwrap().iter().any(|q| q["query"] == "merge pdf" && q["prev"]["clicks"] == 28 * 30));
    // a language only
    let de = st.gsc.store.with(|c| report::report(c, &row, &Params { days: Some(28), lang: Some("de".into()), ..Default::default() })).unwrap();
    assert_eq!((&de["totals"]["impressions"], &de["totalsBy"]), (&json!(28 * (8 + 12)), &json!("page")));

    // what to do
    // with the site's own funnel: pages that save well but are skipped in search, and pages that
    // search sends people to who do not get to the tool
    let funnel = report::Funnel::of(&serde_json::json!({ "funnel": {
        "seen": [true, true, true], "total": [1000, 500, 400, 300],
        "pageLang": [{ "key": "/split/", "lang": "en", "n": [40, 30, 25, 20] }, { "key": "/compress/", "lang": "en", "n": [100, 10, 8, 5] }]
    } }));
    let o = st.gsc.store.with(|c| report::opportunities(c, &row, &p, &Default::default(), &funnel)).unwrap();
    let snippet = o["snippet"].as_array().unwrap();
    assert!(snippet.iter().any(|x| x["path"] == "/split/" && x["conversion"] == 0.5), "{snippet:?}");
    let content = o["content"].as_array().unwrap();
    let c = content.iter().find(|x| x["path"] == "/compress/").unwrap_or_else(|| panic!("{content:?}"));
    assert_eq!((c["step"].as_str(), c["rate"].as_f64(), c["siteRate"].as_f64()), (Some("file"), Some(0.1), Some(0.5)));
    assert_eq!(o["funnel"]["conversion"], 0.3);
    let without = st.gsc.store.with(|c| report::opportunities(c, &row, &p, &Default::default(), &report::Funnel::default())).unwrap();
    assert!(without["snippet"].as_array().unwrap().is_empty() && without["content"].as_array().unwrap().is_empty() && without["funnel"].is_null());
    // through the admin: the site server is asked about the report's days, the visits from
    // search and the goal the person chose
    let ask = |days: i64, goal: Option<&str>| {
        let (st, goal) = (st.clone(), goal.map(str::to_owned));
        async move {
            let res = super::opportunities(axum::extract::State(st), Path((1, "demo".to_owned())), axum::extract::Query(Params { days: Some(days), goal, ..Default::default() })).await;
            serde_json::from_slice::<Value>(&axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap()
        }
    };
    let via = ask(28, None).await;
    let asked = STATS_ASKED.lock().unwrap().pop().unwrap();
    let last = row.final_day.unwrap();
    assert!(asked.contains("channel=search") && !asked.contains("goal="), "{asked}");
    assert!(asked.contains(&format!("from={}&to={}", (last - 27) * 86_400, (last + 1) * 86_400)), "the report's 28 days: {asked}");
    assert_eq!((&via["funnel"]["goal"], &via["funnel"]["conversion"], &via["funnel"]["channel"], &via["funnelError"]), (&json!("download"), &json!(0.3), &json!("search"), &Value::Null));
    assert_eq!((&via["range"]["from"], &via["range"]["to"]), (&json!(date_of(last - 27)), &json!(date_of(last))));
    let via = ask(7, Some("tool_run")).await;
    let asked = STATS_ASKED.lock().unwrap().pop().unwrap();
    assert!(asked.contains("goal=tool_run") && asked.contains(&format!("from={}&", (last - 6) * 86_400)), "{asked}");
    assert_eq!((&via["funnel"]["goal"], &via["funnel"]["conversion"]), (&json!("tool_run"), &json!(0.4)));
    // the site server down: said so, and not kept (asked again next time)
    STATS_DOWN.store(true, Ordering::SeqCst);
    let via = ask(14, None).await;
    assert!(via["funnel"].is_null() && via["funnelError"].as_str().is_some_and(|e| e.contains("503")), "{via}");
    assert!(via["striking"].as_array().is_some_and(|s| !s.is_empty()), "the rest of the report stays");
    STATS_DOWN.store(false, Ordering::SeqCst);
    let via = ask(14, None).await;
    assert_eq!((&via["funnelError"], &via["funnel"]["conversion"]), (&Value::Null, &json!(0.3)));
    // a whole report is kept for a while (its funnel with it); a goal of another form is not sent
    let before = STATS_ASKED.lock().unwrap().len();
    assert_eq!(ask(14, None).await, via);
    assert_eq!(STATS_ASKED.lock().unwrap().len(), before);
    ask(14, Some("x&channel=direct")).await;
    assert!(!STATS_ASKED.lock().unwrap().pop().unwrap().contains("goal="));
    let striking = o["striking"].as_array().unwrap();
    assert!(striking.iter().any(|s| s["query"] == "compress pdf" && s["route"] == "/compress/"), "{striking:?}");
    let low = o["lowCtr"].as_array().unwrap();
    assert!(low.iter().any(|l| l["path"] == "/split/"), "{low:?}");
    let drops = o["drops"].as_array().unwrap();
    let merge = drops.iter().find(|d| d["path"] == "/merge/").expect("merge lost its clicks");
    assert_eq!(merge["reason"], "position");
    assert_eq!(merge["queries"][0]["query"], "merge pdf");
    assert!(o["wrongLang"].as_array().unwrap().iter().any(|w| w["country"] == "DE" && w["lang"] == "de"), "{}", o["wrongLang"]);
    assert!(o["missingLang"].as_array().unwrap().iter().any(|m| m["lang"] == "ru"), "{}", o["missingLang"]);
    assert!(o["scripts"].as_array().unwrap().iter().any(|s| s["script"] == "кириллицей"), "{}", o["scripts"]);
    let conflict = o["conflicts"].as_array().unwrap().iter().find(|c| c["query"] == "how to compress pdf").expect("two pages for one search");
    assert_eq!(conflict["sameRoute"], true);
    assert_eq!(conflict["country"], "US");
    assert!(!o["conflicts"].as_array().unwrap().iter().any(|c| c["query"] == "pdf tool"), "each country its own language is right");
    assert!(o["ideas"].as_array().unwrap().iter().any(|i| i["query"] == "how to compress pdf" && i["question"] == true));
    assert!(!o["conflicts"].as_array().unwrap().iter().any(|c| c["query"] == "demo pdf"), "the site's own name is left out");
    assert!(o["gain"].as_f64().unwrap() > 0.0);

    // indexing: every page was asked about
    let i = st.gsc.store.with(|c| report::index(c, &row, &Params::default())).unwrap();
    assert_eq!(i["totals"]["pages"], row.pages.len());
    assert_eq!(i["totals"]["unchecked"], 0, "an address Google refuses stops nothing");
    assert_eq!(i["totals"]["indexed"], 3, "the home page and both merge pages");
    assert_eq!(i["totals"]["errors"], 1);
    assert_eq!(i["totals"]["notIndexed"], row.pages.len() - 4);
    assert!(i["items"].as_array().unwrap().iter().any(|r| r["status"] == "error" && r["path"] == "/de/split/"));
    let used = || st.gsc.store.with(|c| c.query_row("SELECT SUM(used) FROM inspection_quota WHERE property = 'sc-domain:demo.test'", [], |r| r.get::<_, i64>(0))).unwrap();
    assert_eq!(used(), row.pages.len() as i64, "each inspection is counted against Google's day");
    assert!(super::inspect_paths(&st, "1/demo", &["/unknown/".into()]).await.is_err());
    assert_eq!(super::inspect_paths(&st, "1/demo", &["/".into(), "/".into(), "/de/split/".into()]).await.unwrap(), 1);
    assert_eq!(used(), row.pages.len() as i64 + 2, "a path given twice is asked once");
    assert!(i["reasons"].as_array().unwrap().iter().any(|r| r["coverage"] == "Crawled - currently not indexed"));
    assert_eq!(i["canonicals"][0]["path"], "/de/compress/");

    // a page, and a change on it with the weeks around it
    let change = Change { path: "/split/".into(), day: today() - 20, field: "title".into(), before: "Split".into(), after: "Split PDF online".into() };
    let pg = st.gsc.store.with(|c| report::page(c, &row, &Params { path: Some("/split/".into()), days: Some(28), ..Default::default() }, &Default::default(), std::slice::from_ref(&change))).unwrap();
    assert_eq!(pg["totals"]["impressions"], 28 * 150);
    assert_eq!(pg["queries"][0]["query"], "split pdf");
    assert_eq!(pg["inspection"]["coverage"], "Crawled - currently not indexed");
    assert_eq!(pg["changes"][0]["verdict"], "same");
    assert_eq!(pg["changes"][0]["metrics"]["after"]["impressions"], 150.0);

    // A property-wide error does not turn a previous answer into a negative one.
    st.gsc.store.with(|c| {
        c.execute("UPDATE sites SET pages = ?1 WHERE site = '1/demo'", [json!(["/quota/"]).to_string()])?;
        c.execute("INSERT INTO inspected(site, page, checked, verdict) VALUES ('1/demo', '/quota/', 1, 'PASS')", [])
    }).unwrap();
    assert!(super::inspect_paths(&st, "1/demo", &["/quota/".into()]).await.is_err());
    let quota = st.gsc.store.with(|c| report::index(c, &read_site(c, "1/demo")?.unwrap(), &Params::default())).unwrap();
    assert_eq!(quota["totals"]["indexed"], 1);
    assert_eq!(quota["totals"]["stale"], 1);
    assert!(quota["inspectionError"].is_string());

    // after a 429 the rounds leave the property alone until Google's next day
    st.gsc.store.with(|c| {
        c.execute("UPDATE sites SET pages = ?1 WHERE site = '1/demo'", [json!(["/merge/", "/outside/"]).to_string()])?;
        c.execute("UPDATE inspected SET checked = 1 WHERE site = '1/demo' AND page = '/merge/'", [])
    }).unwrap();
    let inspected = |page: &str| {
        st.gsc.store.with(|c| c.query_row("SELECT checked, verdict FROM inspected WHERE site = '1/demo' AND page = ?1", [page], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))).ok()
    };
    sync::inspect(&st, "1/demo", 300).await;
    assert_eq!(inspected("/merge/"), Some((1, "PASS".to_owned())), "not asked again today");
    // a list by hand may still try; an address Google refuses with 403 is that page's error only
    assert_eq!(super::inspect_paths(&st, "1/demo", &["/merge/".into(), "/outside/".into()]).await.unwrap(), 1);
    assert!(inspected("/merge/").is_some_and(|(checked, verdict)| checked > 1 && verdict == "PASS"));
    assert_eq!(inspected("/outside/").map(|x| x.1).as_deref(), Some("ERROR"));
    // a 403 for a property the account no longer has stops the batch and keeps the answers
    st.gsc.store.with(|c| c.execute("UPDATE sites SET property = 'sc-domain:gone.test' WHERE site = '1/demo'", [])).unwrap();
    assert!(super::inspect_paths(&st, "1/demo", &["/merge/".into()]).await.is_err());
    assert_eq!(inspected("/merge/").map(|x| x.1).as_deref(), Some("PASS"));
    st.gsc.store.with(|c| c.execute("UPDATE sites SET property = 'sc-domain:demo.test' WHERE site = '1/demo'", [])).unwrap();

    // a second round loads only the last days again, and the site's own rows of the days loaded
    // before they were kept (a database of an older admin): until then the report adds up pages
    let site_days = || st.gsc.store.with(|c| c.query_row("SELECT COUNT(*) FROM site_days WHERE site = '1/demo'", [], |r| r.get::<_, i64>(0))).unwrap();
    assert_eq!(site_days(), 486);
    st.gsc.store.with(|c| c.execute_batch("DELETE FROM site_days WHERE day < (SELECT MAX(day) - 40 FROM site_days); DELETE FROM site_rows WHERE day < (SELECT MAX(day) - 40 FROM site_rows);")).unwrap();
    let old = st.gsc.store.with(|c| report::report(c, &row, &p)).unwrap();
    assert_eq!((&old["totals"]["impressions"], &old["totalsBy"]), (&json!(28 * 589), &json!("page")));
    sync::load(&st, "1/demo").await;
    let row2 = st.gsc.store.with(|c| read_site(c, "1/demo")).unwrap().unwrap();
    assert_eq!((row2.first, row2.last, row2.error.as_deref()), (row.first, row.last, None));
    assert_eq!(site_days(), 486);
    let r2 = st.gsc.store.with(|c| report::report(c, &row2, &p)).unwrap();
    assert_eq!(r2["totals"], r["totals"]);
    assert_eq!(r2["countries"], r["countries"]);

    // reports end at Google's last final day
    st.gsc.store.with(|c| c.execute("UPDATE sites SET final = ?1 WHERE site = '1/demo'", [today() - 3])).unwrap();
    let row3 = st.gsc.store.with(|c| read_site(c, "1/demo")).unwrap().unwrap();
    let r3 = st.gsc.store.with(|c| report::report(c, &row3, &p)).unwrap();
    assert_eq!(r3["range"]["to"], date_of(today() - 3));

    // A disconnected site server cannot replace a complete list with a partial one.
    st.db.with(|c| c.execute("UPDATE servers SET key = 'invalid' WHERE id = 1", [])).unwrap();
    assert!(super::refresh_inventory(&st, "1/demo").await.is_err());
    let saved = st.gsc.store.with(|c| read_site(c, "1/demo")).unwrap().unwrap();
    assert_eq!(saved.pages, row.pages);
    assert_eq!(saved.articles, row.articles);
    st.gsc.store.with(|c| c.execute("UPDATE inspected SET checked = 1 WHERE page = '/de/merge/'", [])).unwrap();
    let filter = Params { status: Some("stale".into()), lang: Some("de".into()), ..Default::default() };
    let stale = st.gsc.store.with(|c| report::index(c, &saved, &filter)).unwrap();
    assert!(stale["inventoryAt"].is_string() && stale["inventoryError"].is_string());
    assert_eq!(stale["matched"], 1);
    assert_eq!(stale["items"][0]["status"], "indexed");
    assert_eq!(stale["items"][0]["checked"], "1970-01-01T00:00:01Z");
    assert_eq!(stale["totals"]["stale"], 1);
    st.db.with(|c| c.execute("UPDATE servers SET key = ?1 WHERE id = 1", [SITE_KEY])).unwrap();

    // a site turned off by hand stays off: the next round does not connect it again
    st.gsc.store.with(|c| super::set_property_row(c, "1/demo", "", "")).unwrap();
    sync::round(&st, true).await;
    assert!(st.gsc.store.with(|c| read_site(c, "1/demo")).unwrap().is_none());
    let left: i64 = st.gsc.store.with(|c| c.query_row("SELECT COUNT(*) FROM pages WHERE site = '1/demo'", [], |r| r.get(0))).unwrap();
    assert_eq!(left, 0, "its data is gone");
}

/// A stand-in Google that lags: the days from `incomplete` on are still being counted (half their
/// clicks so far), and it says so (`firstIncompleteDate`). One day has more searches than Google
/// gives rows of a day. While `paused`, its search data waits (`waiting` counts who waits).
#[derive(Clone, Default)]
struct Lagging {
    incomplete: Arc<std::sync::atomic::AtomicI64>,
    paused: Arc<std::sync::atomic::AtomicBool>,
    waiting: Arc<AtomicUsize>,
}

const MANY: [&str; 15] = ["q1", "q2", "q3", "q4", "q5", "q6", "q7", "q8", "q9", "q10", "q11", "q12", "q13", "q14", "q15"];

impl Lagging {
    fn facts(&self) -> Vec<Fact> {
        let (last, incomplete) = (today() - 1, self.incomplete.load(Ordering::Relaxed));
        let mut out = Vec::new();
        for d in (last - 9)..=last {
            let f = |query, clicks| Fact { day: d, query, page: "https://lag.test/a/", country: "usa", device: "DESKTOP", clicks, impressions: 50.0, position: 4.0 };
            out.push(f("lag query", if d >= incomplete { 1.0 } else { 3.0 }));
            if d == last - 8 {
                out.extend(MANY.iter().map(|q| Fact { impressions: 1.0, ..f(q, 0.0) }));
            }
        }
        out
    }

    async fn serve(self) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().route("/token", post(|| async { Json(json!({ "access_token": "token-1", "expires_in": 3600 })) })).route(
            "/webmasters/v3/sites/{prop}/searchAnalytics/query",
            post(move |h: HeaderMap, Json(body): Json<Value>| {
                let me = self.clone();
                async move {
                    if !bearer(&h) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    if me.paused.load(Ordering::Relaxed) {
                        me.waiting.fetch_add(1, Ordering::Relaxed);
                        while me.paused.load(Ordering::Relaxed) {
                            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                        }
                    }
                    let rows = aggregate(&me.facts(), &body);
                    let incomplete = me.incomplete.load(Ordering::Relaxed);
                    let mut v = json!({ "rows": rows });
                    if body["dimensions"] == json!(["date"]) && incomplete < today() {
                        v["metadata"] = json!({ "firstIncompleteDate": date_of(incomplete) });
                    }
                    Json(v).into_response()
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        addr
    }
}

#[tokio::test]
async fn days_loaded_before_they_were_final_are_loaded_again() {
    let google = Lagging::default();
    let last = today() - 1;
    // Google is six days behind
    google.incomplete.store(last - 5, Ordering::Relaxed);
    let g = google.clone().serve().await;
    let st: Shared = Arc::new(AppState {
        db: db::Db::memory(),
        auth: auth::Auth::new(None),
        http: crate::http_client(),
        seo: seo::Runs::default(),
        gsc: Gsc::new(Store::memory(), &format!("http://{g}")),
        web_dir: std::env::temp_dir(),
        updates: crate::update::Updates::new(std::env::temp_dir().join("webadmin-gsc-lag-test-update"), String::new()),
        ai: crate::ai::Runs::default(),
    });
    st.db.with(|c| c.execute("INSERT INTO google (id, key, email, added) VALUES (1, ?1, 'reader', '')", [key_json(&format!("http://127.0.0.1:{}/token", g.port()))])).unwrap();
    st.gsc.store.with(|c| super::set_property_row(c, "1/lag", "sc-domain:lag.test", "https://lag.test")).unwrap();
    let clicks = |day: i64| st.gsc.store.with(|c| c.query_row("SELECT clicks FROM pages WHERE site = '1/lag' AND day = ?1", [day], |r| r.get::<_, i64>(0))).unwrap();
    let site_clicks = |day: i64| st.gsc.store.with(|c| c.query_row("SELECT clicks FROM site_days WHERE site = '1/lag' AND day = ?1", [day], |r| r.get::<_, i64>(0))).unwrap();

    sync::load(&st, "1/lag").await;
    let row = st.gsc.store.with(|c| read_site(c, "1/lag")).unwrap().unwrap();
    assert_eq!((row.last, row.final_day, row.error.as_deref()), (Some(last), Some(last - 6), None));
    assert_eq!((clicks(last - 6), clicks(last - 5), clicks(last)), (3, 1, 1));

    // Google has caught up: the days it was counting are loaded again, the ones before the last
    // four too
    google.incomplete.store(today(), Ordering::Relaxed);
    sync::load(&st, "1/lag").await;
    let row = st.gsc.store.with(|c| read_site(c, "1/lag")).unwrap().unwrap();
    assert_eq!((row.last, row.final_day, row.error.as_deref()), (Some(last), Some(last), None));
    for d in (last - 9)..=last {
        assert_eq!((clicks(d), site_clicks(d)), (3, 3), "{}", date_of(d));
    }
    let p = Params { days: Some(10), ..Default::default() };
    let r = st.gsc.store.with(|c| report::report(c, &row, &p)).unwrap();
    assert_eq!((&r["totals"]["clicks"], &r["totalsBy"]), (&json!(30), &json!("property")));
    // the day with more searches than Google gives rows of: its pages and searches lack some
    assert_eq!(r["cutDays"], json!([date_of(last - 8)]));
    let queries: i64 = st.gsc.store.with(|c| c.query_row("SELECT COUNT(*) FROM queries WHERE site = '1/lag' AND day = ?1", [last - 8], |r| r.get(0))).unwrap();
    assert_eq!(queries, 12);

    // the site is moved to another property while a load waits for Google: the load writes
    // nothing of the old one into it
    google.paused.store(true, Ordering::Relaxed);
    st.gsc.store.with(|c| c.execute("UPDATE sites SET synced = NULL", [])).unwrap();
    let st2 = st.clone();
    let loading = tokio::spawn(async move { sync::load(&st2, "1/lag").await });
    while google.waiting.load(Ordering::Relaxed) == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    st.gsc.store.with(|c| super::set_property_row(c, "1/lag", "https://lag.test/", "https://lag.test")).unwrap();
    google.paused.store(false, Ordering::Relaxed);
    loading.await.unwrap();
    let row = st.gsc.store.with(|c| read_site(c, "1/lag")).unwrap().unwrap();
    assert_eq!((row.property.as_str(), row.first, row.last, row.final_day, row.synced, row.error), ("https://lag.test/", None, None, None, None, None));
    let left: i64 = st.gsc.store.with(|c| c.query_row("SELECT (SELECT COUNT(*) FROM pages WHERE site = '1/lag') + (SELECT COUNT(*) FROM site_days WHERE site = '1/lag')", [], |r| r.get(0))).unwrap();
    assert_eq!(left, 0);
}
