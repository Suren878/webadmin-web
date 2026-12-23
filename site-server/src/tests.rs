//! Router-level tests: throwaway site folders and database, requests through the real router.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, Shared, access, articles::PageCache, db, indexnow, router, schedule, sites, statics, stats};

/// The admin API key in the tests.
const KEY: &str = "test-key-0123456789abcdef0123456789";

/// A fresh folder under the system temp dir, removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "site-server-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(dir: &Path, rel: &str, body: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

const MANIFEST: &str = r#"{ "id": "tools", "name": "Example Tools", "origin": "https://tools.example.com", "defaultLang": "en",
  "languages": [{"code":"en","name":"English","hreflang":"en","dir":"ltr"},{"code":"ru","name":"Русский","hreflang":"ru","dir":"ltr"}],
  "unknown": {"note": "a key the server does not know, ignored"},
  "articles": { "guides": {"route":"/guides/{slug}/","index":"/guides/","perPage":2},
                "blog": {"route":"/blog/{slug}/","index":"/blog/","perPage":20} },
  "tools": { "compress": {"route":"/compress-pdf/","langs":["en","ru"]} },
  "ogImage": "/og/{lang}.png", "logo": "/icon.png",
  "pages": [ {"id":"tools/compress","type":"tools","title":"Compress PDF","route":"/compress-pdf/","paths":{"en":"/compress-pdf/","ru":"/ru/compress-pdf/"}} ] }"#;

fn article_shell(lang: &str) -> String {
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><!--@@head@@--></head><body><h1>@@h1@@</h1><p class=\"lead\">@@lead@@</p>\
         <!--@@if:draft--><p class=\"draft\">DRAFT</p><!--@@end:draft-->\
         <!--@@if:toc--><nav class=\"toc\"><!--@@each:toc--><a href=\"#@@toc.id@@\">@@toc.text@@</a><!--@@end:toc--></nav><!--@@end:toc-->\
         <article><!--@@body@@--></article>\
         <!--@@cut:tool-slot--><div class=\"tool\" data-tool=\"@@tool@@\"></div><!--@@end:tool-slot-->\
         <ul class=\"langs\"><!--@@each:langs--><li><a href=\"@@langs.href@@\" data-current=\"@@langs.current@@\">@@langs.name@@</a></li><!--@@end:langs--></ul>\
         <!--@@each:faq--><dl><dt>@@faq.q@@</dt><dd><!--@@faq.a@@--></dd></dl><!--@@end:faq-->\
         <!--@@each:related--><a class=\"rel\" href=\"@@related.href@@\" data-t=\"@@related.tool@@\">@@related.title@@</a><!--@@end:related-->\
         <!--@@unknown-marker--><!--@@nope@@-->\
         <a class=\"list\" href=\"@@list@@\">list</a><span class=\"min\">@@minutes@@ min</span></body></html>"
    )
}

fn list_shell(lang: &str, title: &str) -> String {
    format!(
        "<html lang=\"{lang}\"><head><!--@@head@@--></head><body><!--@@cut:title-guides-->{title}<!--@@end:title-guides-->\
         <h1>@@title@@</h1><!--@@if:fallback--><p class=\"fallback\">fallback</p><!--@@end:fallback-->\
         <!--@@each:items--><a class=\"item\" href=\"@@items.href@@\" lang=\"@@items.lang@@\">@@items.title@@</a><!--@@end:items-->\
         <a class=\"prev\" href=\"@@prev@@\"></a><a class=\"next\" href=\"@@next@@\"></a><span class=\"page\">@@page@@/@@pages@@</span></body></html>"
    )
}

pub struct Fixture {
    pub st: Shared,
    pub tools: TempDir,
    pub photos: TempDir,
    _db: TempDir,
    pub db_path: PathBuf,
}

/// Site "tools" (with `_site.json` and shells) and site "photos" (a plain static build).
/// Two sites; with `admin`, the admin API (key [`KEY`]).
fn fixture(admin: bool) -> Fixture {
    fixture_with(admin, stats::geo::Source::Off)
}

fn fixture_with(admin: bool, geo: stats::geo::Source) -> Fixture {
    fixture_full(admin, geo, indexnow::IndexNow::off())
}

fn fixture_full(admin: bool, geo: stats::geo::Source, indexnow: indexnow::IndexNow) -> Fixture {
    let (tools, photos, dbdir) = (TempDir::new(), TempDir::new(), TempDir::new());
    write(&tools.0, "index.html", "tools home");
    write(&tools.0, "404.html", "tools 404");
    write(&tools.0, "sitemap-pages.xml", "<urlset/>");
    write(&tools.0, "_site.json", MANIFEST);
    write(&tools.0, "_site.json.br", "compressed");
    write(&tools.0, "_shell/article/index.html", &article_shell("en"));
    write(&tools.0, "ru/_shell/article/index.html", &article_shell("ru"));
    write(&tools.0, "_shell/list/index.html", &list_shell("en", "Guides &amp; tips"));
    write(&tools.0, "ru/_shell/list/index.html", &list_shell("ru", "Гайды"));
    write(&photos.0, "index.html", "photos home");
    write(&photos.0, "404.html", "photos 404");
    let db_path = dbdir.0.join("sites.sqlite");
    let st = Arc::new(AppState {
        sites: vec![sites::Site::new("tools.example.com", &tools.0), sites::Site::new("photos.example.org", &photos.0)],
        api: admin.then(|| access::ApiKey::new(KEY).unwrap()),
        db: db::Db::open(&db_path).unwrap(),
        stats: Some(stats::Stats::open(&dbdir.0.join("visits.sqlite"), geo, 730).unwrap()),
        pages: PageCache::new(8 * 1024 * 1024),
        schedule: schedule::Schedule::default(),
        indexnow,
    });
    Fixture { st, tools, photos, _db: dbdir, db_path }
}

fn text(title: &str, body: &str) -> db::TextInput {
    db::TextInput {
        title: title.into(),
        description: format!("About {title}"),
        h1: format!("{title} H1"),
        lead: "Lead".into(),
        body: body.into(),
        faq: "[]".into(),
        keywords: None,
    }
}

/// Publishes in order, so the last one is the newest.
fn add(st: &AppState, kind: &str, slug: &str, tool: Option<&str>, t: &db::TextInput, publish: bool) -> i64 {
    st.db
        .with(|c| {
            let id = db::create(c, &db::NewArticle { site: "tools", kind, slug, tool, lang: "en", text: t }, "test")?;
            if publish {
                let a = db::article_by_id(c, id)?.unwrap();
                db::set_status(c, &a, "published", None, &[])?;
                // distinct, increasing publication times
                c.execute("UPDATE articles SET published = ?2 WHERE id = ?1", rusqlite::params![id, format!("2026-11-{:02}T10:00:00Z", 10 + id)])?;
            }
            Ok(id)
        })
        .unwrap()
}

const BODY: &str = "Intro with [merge guide](article:second) and [the tool](tool:compress).\n\n\
                    ## One\n\nText.\n\n## Two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n## Three\n\n> Tip\n";

/// en: main (tool, ru text, faq), second, third (guides); post (blog); draft-one (draft).
fn seed(st: &AppState) -> (i64, i64, i64, i64, i64) {
    let mut main = text("Compress for email", BODY);
    main.faq = json!([{ "q": "Is it free?", "a": "Yes, **free**." }]).to_string();
    let a1 = add(st, "guides", "compress-pdf-for-email", Some("compress"), &main, true);
    st.db
        .with(|c| db::save_text(c, a1, "ru", "en", &text("Сжать для почты", "Текст.\n\n## Раз\n"), true, false, "test"))
        .unwrap();
    let a2 = add(st, "guides", "second", None, &text("Second", "Second body."), true);
    let a3 = add(st, "guides", "third", None, &text("Third", "Third body."), true);
    let post = add(st, "blog", "post", None, &text("Post", "Post body."), true);
    let draft = add(st, "guides", "draft-one", None, &text("Draft", "Draft body."), false);
    (a1, a2, a3, draft, post)
}

struct Req<'a> {
    method: Method,
    host: &'a str,
    path: &'a str,
    auth: bool,
    body: Option<Value>,
}

impl<'a> Req<'a> {
    fn get(host: &'a str, path: &'a str) -> Self {
        Self { method: Method::GET, host, path, auth: false, body: None }
    }
    fn auth(mut self) -> Self {
        self.auth = true;
        self
    }
    fn write(method: Method, path: &'a str, body: Value) -> Self {
        Self { method, host: "tools.example.com", path, auth: true, body: Some(body) }
    }
}

async fn send(st: &Shared, r: Req<'_>) -> Response {
    let mut req = Request::builder().method(r.method).uri(r.path).header(header::HOST, r.host);
    if r.auth {
        req = req.header(header::AUTHORIZATION, format!("Bearer {KEY}"));
    }
    let body = r.body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    router(st.clone()).oneshot(req.body(body).unwrap()).await.unwrap()
}

/// A request to `host` with any headers and a body.
async fn raw(st: &Shared, method: Method, host: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Response {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    router(st.clone()).oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap()
}

async fn get(st: &Shared, host: &str, path: &str) -> Response {
    send(st, Req::get(host, path)).await
}

async fn text_of(res: Response) -> String {
    String::from_utf8(to_bytes(res.into_body(), 1 << 22).await.unwrap().to_vec()).unwrap()
}

async fn json_of(res: Response) -> Value {
    serde_json::from_str(&text_of(res).await).unwrap()
}

fn location(res: &Response) -> &str {
    res.headers().get(header::LOCATION).map_or("", |v| v.to_str().unwrap())
}

// ---------------------------------------------------------------- hosts and static files

fn host_headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(*k, HeaderValue::from_static(v));
    }
    h
}

#[test]
fn host_selection() {
    let f = fixture(false);
    let pick = |pairs: &[(&'static str, &'static str)]| f.st.site_for(&host_headers(pairs)).host.clone();
    assert_eq!(pick(&[("host", "tools.example.com")]), "tools.example.com");
    assert_eq!(pick(&[("host", "photos.example.org")]), "photos.example.org");
    // port, case, trailing dot and www. are ignored
    assert_eq!(pick(&[("host", "photos.example.org:8443")]), "photos.example.org");
    assert_eq!(pick(&[("host", "Photos.EXAMPLE.ORG.")]), "photos.example.org");
    assert_eq!(pick(&[("host", "www.photos.example.org")]), "photos.example.org");
    // unknown or missing host → first site
    assert_eq!(pick(&[("host", "127.0.0.1:8080")]), "tools.example.com");
    assert_eq!(pick(&[("host", "[::1]:8080")]), "tools.example.com");
    assert_eq!(pick(&[("host", "evil.example")]), "tools.example.com");
    assert_eq!(pick(&[]), "tools.example.com");
    // X-Forwarded-Host only when Host names no site
    assert_eq!(pick(&[("host", "127.0.0.1:8080"), ("x-forwarded-host", "photos.example.org")]), "photos.example.org");
    assert_eq!(pick(&[("host", "tools.example.com"), ("x-forwarded-host", "photos.example.org")]), "tools.example.com");
}

#[test]
fn host_normalization() {
    assert_eq!(sites::normalize_host("TOOLS.example.com.:443"), "tools.example.com");
    assert_eq!(sites::normalize_host(" localhost:5173 "), "localhost");
    assert_eq!(sites::normalize_host("[::1]:8080"), "[::1]");
    assert_eq!(sites::normalize_host(""), "");
}

#[test]
fn sites_env() {
    let s = sites::parse_sites(" tools.example.com=/app/sites/tools , Photos.example.org=/app/sites/photos ,").unwrap();
    assert_eq!(
        s,
        vec![
            ("tools.example.com".to_owned(), PathBuf::from("/app/sites/tools")),
            ("photos.example.org".to_owned(), PathBuf::from("/app/sites/photos")),
        ]
    );
    assert!(sites::parse_sites("tools.example.com").is_err());
    assert!(sites::parse_sites("=/x").is_err());
    assert!(sites::parse_sites("a.com=").is_err());
    assert!(sites::parse_sites("a.com=/x,A.com=/y").is_err());
    assert!(sites::parse_sites(" , ").is_err());
}

#[test]
fn private_paths() {
    for p in [
        "/_shell", "/_shell/", "/%5Fshell/x", "/%5fshell/x", "//_shell/x", "/./_shell/x", "/_SHELL/x", "/_shell%2Fx",
        "/_site.json", "/_site.json.br", "/%5Fsite.json", "/_SITE.JSON",
        "/_search.json", "/_search.json.gz", "/%5Fsearch.json", "/_Search.JSON",
        "/_shell/article/index.html", "/ru/_shell/list/index.html", "/ru/%5Fshell/list/", "/guides/_shell/",
    ] {
        assert!(statics::is_private(p), "{p}");
    }
    for p in ["/", "/admin", "/_app/x.js", "/_shells/", "/site.json", "/shell/", "/guides/x/", "/search.json", "/_api/search"] {
        assert!(!statics::is_private(p), "{p}");
    }
}

#[tokio::test]
async fn healthy_while_its_databases_answer() {
    let f = fixture(false);
    let res = get(&f.st, "tools.example.com", "/healthz").await;
    assert_eq!((res.status(), text_of(res).await.as_str()), (StatusCode::OK, "ok"));
    f.st.db.with(|c| c.execute_batch("ALTER TABLE articles RENAME TO articles_gone")).unwrap();
    let res = get(&f.st, "tools.example.com", "/healthz").await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(text_of(res).await.starts_with("articles: "));
}

#[tokio::test]
async fn the_admin_chooses_how_many_copies() {
    let f = fixture(true);
    let dir = f.db_path.parent().unwrap().join("backups");
    for old in ["sites-2020-01-01", "sites-2020-01-02", "visits-2020-01-01", "visits-2020-01-02"] {
        write(&dir, &format!("{old}.sqlite"), "copy");
    }
    assert_eq!(send(&f.st, Req::get("tools.example.com", "/admin/api/backups")).await.status(), StatusCode::UNAUTHORIZED);
    let v: Value = serde_json::from_str(&text_of(send(&f.st, Req::get("tools.example.com", "/admin/api/backups").auth()).await).await).unwrap();
    assert_eq!((v["keep"].as_i64(), v["max"].as_i64(), v["copies"].as_array().unwrap().len()), (Some(2), Some(2), 4));
    let set = |n: i64| Req::write(Method::POST, "/admin/api/backups", serde_json::json!({ "keep": n }));
    assert_eq!(send(&f.st, set(3)).await.status(), StatusCode::BAD_REQUEST);
    let v: Value = serde_json::from_str(&text_of(send(&f.st, set(1)).await).await).unwrap();
    assert_eq!((v["keep"].as_i64(), v["copies"].as_array().unwrap().len()), (Some(1), 2));
    assert!(dir.join("sites-2020-01-02.sqlite").exists() && !dir.join("sites-2020-01-01.sqlite").exists());
}

#[tokio::test]
async fn each_host_gets_its_own_site() {
    let f = fixture(false);
    let res = get(&f.st, "tools.example.com", "/").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
    assert_eq!(res.headers()["cross-origin-opener-policy"], "same-origin");
    assert_eq!(res.headers()[header::CONTENT_SECURITY_POLICY], "frame-ancestors 'none'");
    assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(text_of(res).await, "tools home");

    assert_eq!(text_of(get(&f.st, "photos.example.org:443", "/").await).await, "photos home");
    assert_eq!(text_of(get(&f.st, "127.0.0.1:8080", "/").await).await, "tools home");

    let res = get(&f.st, "photos.example.org", "/nope/").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(res.headers()["cross-origin-opener-policy"], "same-origin");
    assert_eq!(text_of(res).await, "photos 404");
    // a site without _site.json has no article routes
    assert_eq!(get(&f.st, "photos.example.org", "/guides/").await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn build_internals_are_never_served() {
    let f = fixture(true);
    for path in [
        "/_site.json", "/_site.json.br", "/_shell/article/index.html", "/ru/_shell/list/index.html",
        "/%5Fsite.json", "//_shell/article/index.html", "/./_shell/list/index.html",
    ] {
        // with valid admin credentials too: these files are only read by the server itself
        let res = send(&f.st, Req::get("tools.example.com", path).auth()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(text_of(res).await, "tools 404", "{path}");
    }
}

#[tokio::test]
async fn no_redirect_to_another_site() {
    let f = fixture(true);
    for path in ["//evil.example/index.html", "//evil.example/", "/\\evil.example/index.html"] {
        let res = get(&f.st, "tools.example.com", path).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(res.headers().get(header::LOCATION).is_none(), "{path}");
    }
    // the site's own `/x/index.html` still goes to `/x/`
    let res = get(&f.st, "tools.example.com", "/index.html").await;
    assert_eq!(res.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()), Some("/"));
}

#[tokio::test]
async fn missing_pages_answer_in_the_language_of_the_address() {
    let f = fixture(false);
    write(&f.tools.0, "_shell/404/index.html", "tools 404 en");
    write(&f.tools.0, "ru/_shell/404/index.html", "tools 404 ru");
    for (path, want) in [
        ("/nope/", "tools 404 en"),
        ("/ru/nope/", "tools 404 ru"),
        ("/ru/_shell/article/index.html", "tools 404 ru"),
        // not one of the site's languages
        ("/de/nope/", "tools 404 en"),
        ("/russian/", "tools 404 en"),
    ] {
        let res = get(&f.st, "tools.example.com", path).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(text_of(res).await, want, "{path}");
    }
}

#[tokio::test]
async fn cache_headers_and_the_sites_own_immutable_folders() {
    let f = fixture(false);
    for site in [&f.tools.0, &f.photos.0] {
        write(site, "_app/immutable/app.js", "js");
        write(site, "ocr/5/eng.traineddata", "data");
        write(site, "ocr/5/index.html", "<!doctype html>ocr");
        write(site, "logo.svg", "<svg/>");
    }
    let cache = |host: &'static str, path: &'static str| {
        let st = f.st.clone();
        async move {
            let res = get(&st, host, path).await;
            assert_eq!(res.status(), StatusCode::OK, "{host}{path}");
            res.headers()[header::CACHE_CONTROL].to_str().unwrap().to_owned()
        }
    };
    const YEAR: &str = "public, max-age=31536000, immutable";
    for host in ["tools.example.com", "photos.example.org"] {
        assert_eq!(cache(host, "/_app/immutable/app.js").await, YEAR);
        // nothing else is frozen unless the site says so
        assert_eq!(cache(host, "/ocr/5/eng.traineddata").await, "public, max-age=3600");
        assert_eq!(cache(host, "/logo.svg").await, "public, max-age=3600");
        assert_eq!(cache(host, "/ocr/5/").await, "no-cache");
    }
    // the site lists its own folders in `_site.json`
    write(&f.tools.0, "_site.json", &MANIFEST.replace(r#""logo": "/icon.png","#, r#""logo": "/icon.png", "immutable": ["/ocr/", "/"],"#));
    assert_eq!(cache("tools.example.com", "/ocr/5/eng.traineddata").await, YEAR);
    // a page never, and `/` is not a folder the site may freeze
    assert_eq!(cache("tools.example.com", "/ocr/5/").await, "no-cache");
    assert_eq!(cache("tools.example.com", "/logo.svg").await, "public, max-age=3600");
    // one site's list is its own
    assert_eq!(cache("photos.example.org", "/ocr/5/eng.traineddata").await, "public, max-age=3600");
}

#[tokio::test]
async fn static_files_do_not_wait_for_the_database() {
    let f = fixture(false);
    seed(&f.st);
    write(&f.tools.0, "_app/immutable/app.js", "js");
    // something else (an admin write, a long sitemap) holds the one connection
    let (held, free) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    let st = f.st.clone();
    let holder = std::thread::spawn(move || {
        st.db.with(|_| {
            held.0.send(()).unwrap();
            let _ = free.1.recv();
            Ok(())
        })
    });
    held.1.recv().unwrap();
    let wait = std::time::Duration::from_secs(2);
    let file = tokio::time::timeout(wait, get(&f.st, "tools.example.com", "/_app/immutable/app.js")).await;
    let redirect = tokio::time::timeout(wait, get(&f.st, "tools.example.com", "/guides/page/1/")).await;
    let missing = tokio::time::timeout(wait, get(&f.st, "photos.example.org", "/app.js")).await;
    free.0.send(()).unwrap();
    holder.join().unwrap().unwrap();
    assert_eq!(text_of(file.expect("a file of the build is served without the DB")).await, "js");
    let res = redirect.expect("a redirect made from the address alone");
    assert_eq!((res.status(), location(&res)), (StatusCode::MOVED_PERMANENTLY, "/guides/"));
    assert_eq!(missing.expect("a site without articles").status(), StatusCode::NOT_FOUND);
    // and the pages that need it still work
    assert_eq!(get(&f.st, "tools.example.com", "/guides/second/").await.status(), StatusCode::OK);
}

// ---------------------------------------------------------------- articles

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b
}

#[tokio::test]
async fn article_images_and_search_head() {
    let f = fixture(false);
    seed(&f.st);
    for (rel, (w, h)) in [("img/cover.png", (1200, 675)), ("og/en.png", (1200, 630)), ("icon.png", (512, 512))] {
        let p = f.tools.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, png(w, h)).unwrap();
    }
    // no image in the text: the site's picture, with its size; the logo in the structured data
    let h = text_of(get(&f.st, "tools.example.com", "/guides/second/").await).await;
    assert!(h.contains("<meta name=\"robots\" content=\"index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1\">"), "{h}");
    assert!(h.contains("<meta property=\"og:image\" content=\"https://tools.example.com/og/en.png\">"), "{h}");
    assert!(h.contains("<meta property=\"og:image:alt\" content=\"Second H1\">"), "{h}");
    assert!(h.contains("<meta property=\"og:image:width\" content=\"1200\">\n<meta property=\"og:image:height\" content=\"630\">"), "{h}");
    assert!(h.contains("\"image\":[\"https://tools.example.com/og/en.png\"]"), "{h}");
    assert!(h.contains("\"url\":\"https://tools.example.com/icon.png\",\"width\":512"), "{h}");
    assert!(!h.contains("\"keywords\""), "{h}");

    // images in the text: sizes, lazy after the first, a figure; the first one is the picture of shared links
    let third = f.st.db.with(|c| db::article(c, "tools", "guides", "third")).unwrap().unwrap();
    let mut t = text("Third", "Intro.\n\n![A cover & more](/img/cover.png \"The cover\")\n\nMore ![x](/img/missing.webp).\n");
    t.keywords = Some("third guide, other".into());
    f.st.db.with(|c| db::save_text(c, third.id, "en", "en", &t, false, false, "test")).unwrap();
    f.st.pages.clear();
    let h = text_of(get(&f.st, "tools.example.com", "/guides/third/").await).await;
    assert!(h.contains("<figure><img src=\"/img/cover.png\" alt=\"A cover &amp; more\" width=\"1200\" height=\"675\" decoding=\"async\"><figcaption>The cover</figcaption></figure>"), "{h}");
    assert!(h.contains("<img src=\"/img/missing.webp\" alt=\"x\" loading=\"lazy\" decoding=\"async\">"), "{h}");
    assert!(h.contains("<meta property=\"og:image\" content=\"https://tools.example.com/img/cover.png\">"), "{h}");
    assert!(h.contains("<meta name=\"twitter:image:alt\" content=\"A cover &amp; more\">"), "{h}");
    assert!(h.contains("<meta property=\"og:image:height\" content=\"675\">"), "{h}");
    assert!(h.contains("\"image\":[\"https://tools.example.com/img/cover.png\",\"https://tools.example.com/img/missing.webp\"]"), "{h}");
    assert!(h.contains("\"keywords\":\"third guide, other\""), "{h}");
    assert_eq!(h.matches("og:image\"").count(), 1, "one picture: {h}");
    // keywords stay when a client sends none
    t.keywords = None;
    f.st.db.with(|c| db::save_text(c, third.id, "en", "en", &t, false, false, "test")).unwrap();
    assert_eq!(f.st.db.with(|c| db::text(c, third.id, "en")).unwrap().unwrap().keywords, "third guide, other");

    // the sitemap lists the article's own images; the list page has the site's picture
    let x = text_of(get(&f.st, "tools.example.com", "/sitemap-articles-1.xml").await).await;
    assert!(x.contains("xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\""), "{x}");
    assert!(x.contains("<image:image><image:loc>https://tools.example.com/img/cover.png</image:loc></image:image><image:image><image:loc>https://tools.example.com/img/missing.webp</image:loc></image:image></url>"), "{x}");
    let l = text_of(get(&f.st, "tools.example.com", "/guides/").await).await;
    assert!(l.contains("<meta property=\"og:image\" content=\"https://tools.example.com/og/en.png\">"), "{l}");
}

/// The structured data of an article's page.
fn json_ld_of(h: &str) -> Value {
    let s = h.split("<script type=\"application/ld+json\">").nth(1).and_then(|s| s.split("</script>").next()).expect("JSON-LD");
    serde_json::from_str(s).unwrap()
}

/// The articles' author: the person the site names (`author` in `_site.json`) with their page, a
/// line in the page's language and their profiles, and who checked the texts (`reviewedBy` of the
/// page); the site stays the publisher. A site that names no one, or names them wrongly, is the
/// author itself, as before.
#[tokio::test]
async fn article_author_is_the_sites_person() {
    let f = fixture(false);
    seed(&f.st);
    let post = |v: &Value| v["@graph"][0].clone();
    let v = json_ld_of(&text_of(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await).await);
    let site = json!({ "@type": "Organization", "name": "Example Tools", "url": "https://tools.example.com/", "logo": { "@type": "ImageObject", "url": "https://tools.example.com/icon.png" } });
    assert_eq!(post(&v)["author"], site);
    assert_eq!(post(&v)["publisher"], site);
    assert_eq!(post(&v)["mainEntityOfPage"], json!({ "@type": "WebPage", "@id": "https://tools.example.com/guides/compress-pdf-for-email/" }));

    let with = |people: &str| {
        let m = MANIFEST.replacen("\"logo\": \"/icon.png\",", &format!("\"logo\": \"/icon.png\", {people},"), 1);
        assert_ne!(m, MANIFEST);
        write(&f.tools.0, "_site.json", &m);
        f.st.pages.clear();
    };
    with(
        r#""author": { "name": " Jane Doe ", "url": "/about/", "image": "/people/jane.webp",
                      "description": { "en": "Writes the guides & tests every tool.", "ru": "Пишет руководства и проверяет каждый инструмент." },
                      "sameAs": ["https://www.linkedin.com/in/jane-doe", "javascript:alert(1)", "/about/"] },
           "reviewer": "John Roe""#,
    );
    let jane = |d: &str| {
        json!({ "@type": "Person", "name": "Jane Doe", "url": "https://tools.example.com/about/", "description": d,
                "image": "https://tools.example.com/people/jane.webp", "sameAs": ["https://www.linkedin.com/in/jane-doe"] })
    };
    let h = text_of(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await).await;
    assert!(h.contains("\\u0026 tests"), "escaped in the script: {h}");
    let v = json_ld_of(&h);
    assert_eq!(post(&v)["author"], jane("Writes the guides & tests every tool."));
    assert_eq!(post(&v)["publisher"], site);
    assert_eq!(
        post(&v)["mainEntityOfPage"],
        json!({ "@type": "WebPage", "@id": "https://tools.example.com/guides/compress-pdf-for-email/", "reviewedBy": { "@type": "Person", "name": "John Roe" } })
    );
    // in Russian, the Russian line
    let v = json_ld_of(&text_of(get(&f.st, "tools.example.com", "/ru/guides/compress-pdf-for-email/").await).await);
    assert_eq!(post(&v)["author"], jane("Пишет руководства и проверяет каждый инструмент."));

    // a person without a name, or of another shape, is no one: the site is the author again and the page still answers
    for people in [r#""author": { "url": "/about/" }, "reviewer": 7"#, r#""author": ["Jane"], "reviewer": { "name": "  " }"#] {
        with(people);
        let res = get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await;
        assert_eq!(res.status(), StatusCode::OK, "{people}");
        let v = json_ld_of(&text_of(res).await);
        assert_eq!(post(&v)["author"], site, "{people}");
        assert!(post(&v)["mainEntityOfPage"].get("reviewedBy").is_none(), "{people}");
    }
}

#[tokio::test]
async fn search_phrases_link_to_their_articles() {
    let f = fixture(false);
    seed(&f.st);
    let keywords = |slug: &str, k: &str| {
        f.st.db
            .with(|c| c.execute("UPDATE texts SET keywords = ?2 WHERE lang = 'en' AND article_id = (SELECT id FROM articles WHERE slug = ?1)", rusqlite::params![slug, k]))
            .unwrap();
    };
    keywords("second", "merge two files");
    keywords("third", "split pages apart");
    keywords("compress-pdf-for-email", "compress for email");
    keywords("post", "blog phrase words");
    keywords("draft-one", "draft phrase here");
    let mut t = text(
        "Linker",
        "## Merge two files first\n\nMerge two files, then split pages apart and compress for email. \
         Again: split pages apart, `blog phrase words`.\n\n\
         See email size limits, the draft phrase here and blog phrase words.\n\n\
         | merge two files | x |\n|---|---|\n| 1 | 2 |\n",
    );
    t.keywords = Some("email size limits".into());
    add(&f.st, "guides", "linker", None, &t, true);
    keywords("linker", "email size limits");
    let autolinks = |n: &str| {
        write(&f.tools.0, "_site.json", &MANIFEST.replacen("\"logo\": \"/icon.png\",", &format!("\"logo\": \"/icon.png\", \"autoLinks\": {n},"), 1));
        f.st.pages.clear();
    };
    let body = |h: String| h.split("<article>").nth(1).unwrap().split("</article>").next().unwrap().to_owned();
    let page = || async { body(text_of(get(&f.st, "tools.example.com", "/guides/linker/").await).await) };

    // off unless the site asks
    let h = page().await;
    assert!(!h.contains("<a "), "{h}");

    autolinks("5");
    let h = page().await;
    assert!(h.contains("<h2 id=\"merge-two-files-first\">Merge two files first</h2>"), "not in headings: {h}");
    assert!(h.contains("<a href=\"/guides/second/\">Merge two files</a>, then <a href=\"/guides/third/\">split pages apart</a> and <a href=\"/guides/compress-pdf-for-email/\">compress for email</a>"), "{h}");
    // another type of article; not in code; once per article; not to its own phrase or a draft
    assert!(h.contains("<code>blog phrase words</code>") && h.contains("and <a href=\"/blog/post/\">blog phrase words</a>."), "{h}");
    assert_eq!(h.matches("<a ").count(), 4, "{h}");
    assert!(h.contains("See email size limits, the draft phrase here"), "{h}");

    // the most a page gets
    autolinks("1");
    let h = page().await;
    assert_eq!(h.matches("<a ").count(), 1, "{h}");
    assert!(h.contains("<a href=\"/guides/second/\">Merge two files</a>"), "{h}");

    // an article the text links to already gets no second link; a page never links to itself
    autolinks("true");
    keywords("linker", "email size limits, compress for email");
    add(&f.st, "guides", "manual", None, &text("Manual", "Read [the guide](article:second). Then merge two files and split pages apart."), true);
    let manual = body(text_of(get(&f.st, "tools.example.com", "/guides/manual/").await).await);
    assert_eq!(manual.matches("/guides/second/").count(), 1, "{manual}");
    assert!(manual.contains("<a href=\"/guides/third/\">split pages apart</a>"), "{manual}");
    let h = page().await;
    assert!(!h.contains("/guides/compress-pdf-for-email/"), "the page's own phrase: {h}");
    assert_eq!(h.matches("<a ").count(), 3, "{h}");

    // a setting the server cannot read is none, and the site still answers
    autolinks("\"many\"");
    let res = get(&f.st, "tools.example.com", "/guides/linker/").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!body(text_of(res).await).contains("<a "));
}

#[tokio::test]
async fn article_page() {
    let f = fixture(false);
    seed(&f.st);
    let res = get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
    let h = text_of(res).await;
    assert!(h.starts_with("<!doctype html><html lang=\"en\"><head><title>Compress for email | Example Tools</title>"), "{h}");
    assert!(!h.contains("<!--@@") && !h.contains("@@"), "no marker left: {h}");
    assert!(h.contains("<meta name=\"description\" content=\"About Compress for email\">"), "{h}");
    assert!(h.contains("<link rel=\"canonical\" href=\"https://tools.example.com/guides/compress-pdf-for-email/\">"));
    assert!(h.contains("hreflang=\"en\" href=\"https://tools.example.com/guides/compress-pdf-for-email/\""));
    assert!(h.contains("hreflang=\"ru\" href=\"https://tools.example.com/ru/guides/compress-pdf-for-email/\""));
    assert!(h.contains("hreflang=\"x-default\" href=\"https://tools.example.com/guides/compress-pdf-for-email/\""));
    assert!(h.contains("<meta property=\"og:type\" content=\"article\">"));
    assert!(h.contains("\"@type\":\"BlogPosting\"") && h.contains("\"@type\":\"BreadcrumbList\"") && h.contains("\"@type\":\"FAQPage\""));
    assert!(h.contains("\"name\":\"Guides & tips\"") || h.contains("\"name\":\"Guides \\u0026 tips\""), "{h}");
    assert!(!h.contains("DRAFT") && !h.contains("noindex"));
    assert!(h.contains("<h1>Compress for email H1</h1>"));
    // body: links resolved, table, callout; no `{{tool}}` in the body: the slot stays in the shell's place
    assert!(h.contains("<a href=\"/guides/second/\">merge guide</a>"), "{h}");
    assert!(h.contains("<a href=\"/compress-pdf/\">the tool</a>"), "{h}");
    let slot = h.find("<div class=\"tool\" data-tool=\"compress\"></div>").expect("tool slot");
    assert!(slot > h.find("</article>").unwrap());
    assert_eq!(h.matches("data-tool=").count(), 1);
    assert!(h.contains("<th scope=\"row\" data-label=\"A\">1</th>") && h.contains("<aside class=\"callout\">"));
    // toc (3 h2), languages, FAQ, related (newest first), list link
    assert!(h.contains("<nav class=\"toc\"><a href=\"#one\">One</a><a href=\"#two\">Two</a><a href=\"#three\">Three</a></nav>"));
    assert!(h.contains("<a href=\"/guides/compress-pdf-for-email/\" data-current=\"true\">English</a>"));
    assert!(h.contains("<a href=\"/ru/guides/compress-pdf-for-email/\" data-current=\"false\">Русский</a>"));
    assert!(h.contains("<dt>Is it free?</dt><dd><p>Yes, <strong>free</strong>.</p>\n</dd>"), "{h}");
    let (third, second) = (h.find("class=\"rel\" href=\"/guides/third/\"").unwrap(), h.find("class=\"rel\" href=\"/guides/second/\"").unwrap());
    assert!(third < second);
    assert!(h.contains("href=\"/guides/third/\" data-t=\"\">"), "related.tool: {h}");
    assert!(h.contains("<a class=\"list\" href=\"/guides/\">list</a><span class=\"min\">1 min</span>"));

    // the Russian text in the Russian shell; `langs` of a missing language → its list page
    let h = text_of(get(&f.st, "tools.example.com", "/ru/guides/compress-pdf-for-email/").await).await;
    assert!(h.contains("<html lang=\"ru\">") && h.contains("<h1>Сжать для почты H1</h1>"));
    assert!(!h.contains("<nav class=\"toc\">"), "one h2 only: no toc");
    let h = text_of(get(&f.st, "tools.example.com", "/guides/second/").await).await;
    assert!(h.contains("<a href=\"/ru/guides/\" data-current=\"false\">Русский</a>"), "{h}");
    assert!(!h.contains("hreflang=\"ru\""), "{h}");
    assert!(!h.contains("data-tool"), "no tool: no slot");

    // `{{tool}}` in the body: the slot moves there, once
    let main = f.st.db.with(|c| db::article(c, "tools", "guides", "compress-pdf-for-email")).unwrap().unwrap();
    f.st.db
        .with(|c| db::save_text(c, main.id, "en", "en", &text("Compress for email", "Intro\n\n{{tool}}\n\n## A\n\nText.\n"), false, false, "test"))
        .unwrap();
    f.st.pages.clear();
    let h = text_of(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await).await;
    assert_eq!(h.matches("data-tool=").count(), 1, "{h}");
    let slot = h.find("data-tool=\"compress\"").unwrap();
    assert!(slot > h.find("Intro").unwrap() && slot < h.find("<h2 id=\"a\">").unwrap(), "{h}");
    assert!(!h.contains("{{tool}}"));

    // no Russian text → 404; missing slash → 301; unknown slug → 404
    assert_eq!(get(&f.st, "tools.example.com", "/ru/guides/second/").await.status(), StatusCode::NOT_FOUND);
    let res = get(&f.st, "tools.example.com", "/guides/second").await;
    assert_eq!((res.status(), location(&res)), (StatusCode::MOVED_PERMANENTLY, "/guides/second/"));
    let res = get(&f.st, "tools.example.com", "/guides/nope/").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(text_of(res).await, "tools 404");
}

#[tokio::test]
async fn drafts_only_through_signed_previews() {
    let f = fixture(true);
    let (a1, _, _, draft, _) = seed(&f.st);
    assert_eq!(get(&f.st, "tools.example.com", "/guides/draft-one/").await.status(), StatusCode::NOT_FOUND);
    // the API key does not open drafts on the site
    assert_eq!(send(&f.st, Req::get("tools.example.com", "/guides/draft-one/").auth()).await.status(), StatusCode::NOT_FOUND);
    // drafts are not listed
    assert!(!text_of(get(&f.st, "tools.example.com", "/guides/").await).await.contains("draft-one"));

    // the article API hands out signed preview links, one per language with a text
    let v = json_of(send(&f.st, Req::get("tools.example.com", &format!("/admin/api/articles/{draft}")).auth()).await).await;
    let link = v["previews"]["en"].as_str().unwrap().to_owned();
    assert!(link.starts_with(&format!("/admin/preview/{draft}/en?until=")) && v["previews"]["ru"].is_null(), "{v}");
    let res = get(&f.st, "tools.example.com", &link).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let h = text_of(res).await;
    assert!(h.contains("<p class=\"draft\">DRAFT</p>") && h.contains("noindex"));
    // on the other site's host too (the admin opens it on the article's own site)
    assert_eq!(get(&f.st, "photos.example.org", &link).await.status(), StatusCode::OK);
    // the preview was not cached for everyone
    assert_eq!(get(&f.st, "tools.example.com", "/guides/draft-one/").await.status(), StatusCode::NOT_FOUND);

    // without a signature, with someone else's, for another article or language, run out: no
    let forged = |from: &str, to: &str| link.replace(from, to);
    let until: i64 = link.split("until=").nth(1).unwrap().split('&').next().unwrap().parse().unwrap();
    for bad in [
        format!("/admin/preview/{draft}/en"),
        forged("sig=", "sig=00"),
        forged(&format!("/{draft}/"), &format!("/{a1}/")),
        forged("/en?", "/ru?"),
        forged(&format!("until={until}"), &format!("until={}", until + 10)),
        forged(&format!("until={until}"), "until=1000"),
    ] {
        let res = get(&f.st, "tools.example.com", &bad).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{bad}");
        assert!(text_of(res).await.contains("устарела"), "{bad}");
    }
    // a key made from another API key does not fit
    let other = access::ApiKey::new("another-key-0123456789abcdef0123").unwrap();
    assert_eq!(get(&f.st, "tools.example.com", &other.preview_path(draft, "en")).await.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn list_pages() {
    let f = fixture(false);
    seed(&f.st);
    let h = text_of(get(&f.st, "tools.example.com", "/guides/").await).await;
    // a list shell without its own <title>: the server gives it one, once
    assert_eq!(h.matches("<title>").count(), 1, "{h}");
    assert!(!h.contains("og:title"), "{h}");
    assert!(h.contains("<link rel=\"canonical\" href=\"https://tools.example.com/guides/\">"), "{h}");
    assert!(h.contains("<meta property=\"og:url\" content=\"https://tools.example.com/guides/\">"), "{h}");
    assert!(h.contains("<h1>Guides &amp; tips</h1>"), "{h}");
    let items: Vec<&str> = h.match_indices("class=\"item\" href=\"").map(|(i, _)| &h[i + 19..i + 40]).collect();
    assert_eq!(items.len(), 2, "{h}");
    assert!(items[0].starts_with("/guides/third/") && items[1].starts_with("/guides/second/"), "{items:?}");
    assert!(h.contains("<a class=\"prev\" href=\"\"></a><a class=\"next\" href=\"/guides/page/2/\"></a><span class=\"page\">1/2</span>"));
    assert!(h.contains("hreflang=\"ru\" href=\"https://tools.example.com/ru/guides/\"") && h.contains("hreflang=\"x-default\""));

    let h = text_of(get(&f.st, "tools.example.com", "/guides/page/2/").await).await;
    assert!(h.contains("href=\"/guides/compress-pdf-for-email/\"") && h.contains("<span class=\"page\">2/2</span>"));
    assert!(h.contains("<a class=\"prev\" href=\"/guides/\"></a><a class=\"next\" href=\"\"></a>"));
    assert!(h.contains("<link rel=\"canonical\" href=\"https://tools.example.com/guides/page/2/\">") && !h.contains("hreflang"));
    assert_eq!(get(&f.st, "tools.example.com", "/guides/page/3/").await.status(), StatusCode::NOT_FOUND);
    let res = get(&f.st, "tools.example.com", "/guides/page/1/").await;
    assert_eq!((res.status(), location(&res)), (StatusCode::MOVED_PERMANENTLY, "/guides/"));

    // Russian: its own article; the blog has none in Russian → the English ones, noindex
    let h = text_of(get(&f.st, "tools.example.com", "/ru/guides/").await).await;
    assert!(h.contains("<h1>Гайды</h1>") && h.contains("href=\"/ru/guides/compress-pdf-for-email/\" lang=\"ru\""));
    assert!(!h.contains("fallback"));
    let h = text_of(get(&f.st, "tools.example.com", "/ru/blog/").await).await;
    assert!(h.contains("<p class=\"fallback\">fallback</p>") && h.contains("href=\"/blog/post/\" lang=\"en\""), "{h}");
    assert!(h.contains("noindex, follow") && !h.contains("hreflang"), "{h}");
    assert!(h.contains("<h1>blog</h1>"), "no title anywhere: the type name");

    // a list shell with its own <title> and description: kept once, and its title names the list
    let own = list_shell("en", "x").replace(
        "<head><!--@@head@@-->",
        "<head><meta name=\"description\" content=\"All guides\"><!--@@head@@--><title>PDF guides | Example Tools</title>",
    );
    write(&f.tools.0, "_shell/list/index.html", &own);
    f.st.pages.clear();
    let h = text_of(get(&f.st, "tools.example.com", "/blog/").await).await;
    assert_eq!(h.matches("<title>").count(), 1, "{h}");
    assert_eq!(h.matches("name=\"description\"").count(), 1, "{h}");
    assert!(h.contains("<h1>PDF guides</h1>"), "{h}");
}

#[tokio::test]
async fn removed_articles_redirect_or_are_gone() {
    let f = fixture(true);
    let (a1, a2, a3, draft, post) = seed(&f.st);
    let del = |id: i64, body: Value| {
        let st = f.st.clone();
        async move { json_of(send(&st, Req::write(Method::DELETE, &format!("/admin/api/articles/{id}"), body)).await).await }
    };
    let redirects = |path: &'static str, to: &'static str| {
        let st = f.st.clone();
        async move {
            let res = get(&st, "tools.example.com", path).await;
            assert_eq!((res.status(), location(&res)), (StatusCode::MOVED_PERMANENTLY, to), "{path}");
        }
    };
    // warm the cache: deleting must drop it
    assert_eq!(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await.status(), StatusCode::OK);

    // default: each language goes to the tool's page in that language…
    let v = del(a1, json!({})).await;
    assert_eq!(v["gone"], 2, "en and ru");
    assert_eq!(v["targets"]["/ru/guides/compress-pdf-for-email/"], "/ru/compress-pdf/");
    redirects("/guides/compress-pdf-for-email/", "/compress-pdf/").await;
    redirects("/ru/guides/compress-pdf-for-email/", "/ru/compress-pdf/").await;
    // the old address without its slash too, in one hop
    redirects("/ru/guides/compress-pdf-for-email", "/ru/compress-pdf/").await;
    // …or, without a tool, to the type's list
    del(a2, json!({})).await;
    redirects("/guides/second/", "/guides/").await;
    // 410 only when asked for
    assert_eq!(del(post, json!({ "gone": true })).await["gone"], 1);
    let res = get(&f.st, "tools.example.com", "/blog/post/").await;
    assert_eq!(res.status(), StatusCode::GONE);
    assert_eq!(text_of(res).await, "tools 404");
    assert_eq!(get(&f.st, "tools.example.com", "/blog/post").await.status(), StatusCode::GONE);
    // an address that never was stays a 404, with the slash or without
    assert_eq!(get(&f.st, "tools.example.com", "/blog/never").await.status(), StatusCode::NOT_FOUND);
    // an explicit target gets each language's prefix
    let id = add(&f.st, "guides", "custom", None, &text("Custom", "Body."), true);
    f.st.db.with(|c| db::save_text(c, id, "ru", "en", &text("Своя", "Текст."), true, false, "test")).unwrap();
    del(id, json!({ "redirect": "/merge-pdf/" })).await;
    redirects("/guides/custom/", "/merge-pdf/").await;
    redirects("/ru/guides/custom/", "/ru/merge-pdf/").await;
    let bad = send(&f.st, Req::write(Method::DELETE, &format!("/admin/api/articles/{a3}"), json!({ "redirect": "https://evil.example/" }))).await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    // cascade: no texts or revisions left behind
    let left: (i64, i64) = f
        .st
        .db
        .with(|c| {
            c.query_row(
                "SELECT (SELECT COUNT(*) FROM texts WHERE article_id IN (?1, ?2)), (SELECT COUNT(*) FROM revisions WHERE article_id IN (?1, ?2))",
                [a1, a2],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
        .unwrap();
    assert_eq!(left, (0, 0));
    // a never-published draft leaves no gone rows
    assert_eq!(del(draft, json!({})).await["gone"], 0);
    assert_eq!(get(&f.st, "tools.example.com", "/guides/draft-one/").await.status(), StatusCode::NOT_FOUND);

    // a new slug: 301 from every old address, chains resolve in one hop
    let rename = |slug: &'static str| {
        let st = f.st.clone();
        async move {
            let res = send(&st, Req::write(Method::POST, &format!("/admin/api/articles/{a3}"), json!({ "slug": slug }))).await;
            assert_eq!(res.status(), StatusCode::OK);
        }
    };
    rename("third-v2").await;
    redirects("/guides/third/", "/guides/third-v2/").await;
    redirects("/guides/third", "/guides/third-v2/").await;
    assert_eq!(get(&f.st, "tools.example.com", "/guides/third-v2/").await.status(), StatusCode::OK);
    rename("third-v3").await;
    redirects("/guides/third/", "/guides/third-v3/").await;
    redirects("/guides/third-v2/", "/guides/third-v3/").await;
    // renaming back makes the old address live again
    rename("third").await;
    assert_eq!(get(&f.st, "tools.example.com", "/guides/third/").await.status(), StatusCode::OK);
    redirects("/guides/third-v3/", "/guides/third/").await;
    redirects("/guides/third-v2/", "/guides/third/").await;
    // and deleting it sends the whole chain to the list
    del(a3, json!({})).await;
    redirects("/guides/third/", "/guides/").await;
    redirects("/guides/third-v2/", "/guides/").await;

    // one address per page: `index.html` → its folder
    redirects("/guides/index.html", "/guides/").await;
    let res = get(&f.st, "tools.example.com", "/index.html?x=1").await;
    assert_eq!(location(&res), "/?x=1");
}

/// A big site's sitemaps: files of a few megabytes, each made once and kept (gzipped), never one
/// of tens of megabytes made again for every request.
#[tokio::test]
async fn a_big_sites_sitemaps_are_small_and_kept() {
    let f = fixture(false);
    f.st.db
        .with(|c| {
            c.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
                 INSERT INTO articles (id, site, type, slug, status, created, published) SELECT i, 'tools', 'guides', 'a-long-enough-address-' || i, 'published', '2026-11-01', '2026-11-01' FROM n;
                 INSERT INTO texts (article_id, lang, title, description, h1, body, updated)
                 SELECT a.id, l.column1, 'T', 'D', 'H', 'Text ![pic](/img/' || a.id || '.png)', '2026-11-02' FROM articles a, (VALUES ('en'), ('ru')) l;",
            )
        })
        .unwrap();
    let index = text_of(get(&f.st, "tools.example.com", "/sitemap.xml").await).await;
    let files = index.matches("/sitemap-articles-").count();
    assert!(files > 1, "{files}");
    let (mut urls, mut first) = (0, String::new());
    for n in 1..=files {
        let x = text_of(get(&f.st, "tools.example.com", &format!("/sitemap-articles-{n}.xml")).await).await;
        assert!(x.len() as i64 <= crate::articles::SITEMAP_MAX_BYTES, "{}", x.len());
        assert!(x.contains(".png</image:loc>"));
        urls += x.matches("/guides/a-long-enough-address-").count() / 4; // its own address, two languages, x-default
        if n == 1 {
            first = x;
        }
    }
    assert_eq!(urls, 10_000);
    assert_eq!(f.st.pages.len(crate::articles::Shelf::Pages), files + 1, "all of them are kept");
    // from the cache, the same
    assert_eq!(text_of(get(&f.st, "tools.example.com", "/sitemap-articles-1.xml").await).await, first);
}

#[tokio::test]
async fn sitemaps() {
    let f = fixture(false);
    seed(&f.st);
    let res = get(&f.st, "tools.example.com", "/sitemap.xml").await;
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/xml; charset=utf-8");
    let x = text_of(res).await;
    assert!(x.contains("<sitemap><loc>https://tools.example.com/sitemap-pages.xml</loc></sitemap>"), "{x}");
    assert!(x.contains("<loc>https://tools.example.com/sitemap-articles-1.xml</loc>") && !x.contains("articles-2"), "{x}");
    let x = text_of(get(&f.st, "tools.example.com", "/sitemap-articles-1.xml").await).await;
    assert_eq!(x.matches("<url>").count(), 8, "4 en + 1 ru articles, no draft; lists: guides en+ru, blog en: {x}");
    assert!(x.contains("<url><loc>https://tools.example.com/ru/guides/</loc><lastmod>"), "{x}");
    assert!(x.contains("<xhtml:link rel=\"alternate\" hreflang=\"ru\" href=\"https://tools.example.com/ru/guides/\"/>"), "{x}");
    assert!(x.contains("<url><loc>https://tools.example.com/blog/</loc>") && !x.contains("/ru/blog/"), "{x}");
    assert!(x.contains(
        "<url><loc>https://tools.example.com/ru/guides/compress-pdf-for-email/</loc><lastmod>"
    ));
    assert!(x.contains("<xhtml:link rel=\"alternate\" hreflang=\"ru\" href=\"https://tools.example.com/ru/guides/compress-pdf-for-email/\"/>"));
    assert!(x.contains("hreflang=\"x-default\" href=\"https://tools.example.com/guides/compress-pdf-for-email/\"/>"));
    assert!(!x.contains("draft-one"));
    assert_eq!(get(&f.st, "tools.example.com", "/sitemap-articles-2.xml").await.status(), StatusCode::NOT_FOUND);
    assert_eq!(get(&f.st, "tools.example.com", "/sitemap-articles-01.xml").await.status(), StatusCode::NOT_FOUND);
    // the static sitemap of a site without _site.json is untouched
    assert_eq!(get(&f.st, "photos.example.org", "/sitemap.xml").await.status(), StatusCode::NOT_FOUND);
}

const SEARCH: &str = r#"{ "pages": [
  { "lang": "en", "href": "/compress-pdf/", "type": "tools", "title": "Compress PDF online", "h1": "Compress PDF",
    "description": "Make a PDF smaller in your browser.", "headings": ["What makes a PDF big"],
    "text": "Almost always it is images: scanned pages and screenshots stored at a high resolution.",
    "faq": [{ "q": "Will the text stay sharp?", "a": "Yes." }] },
  { "lang": "ru", "href": "/ru/compress-pdf/", "type": "tools", "title": "Сжать PDF онлайн", "h1": "Сжать PDF",
    "description": "Уменьшите размер PDF прямо в браузере." }
] }"#;

#[tokio::test]
async fn search_api() {
    let f = fixture(true);
    write(&f.tools.0, "_search.json", SEARCH);
    seed(&f.st);
    // the tool's page first, then the article about it
    let res = get(&f.st, "tools.example.com", "/_api/search?q=Compress&lang=en").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "public, max-age=300");
    let v = json_of(res).await;
    let hrefs: Vec<&str> = v.as_array().unwrap().iter().map(|x| x["href"].as_str().unwrap()).collect();
    assert_eq!(hrefs, ["/compress-pdf/", "/guides/compress-pdf-for-email/"]);
    assert_eq!((v[0]["title"].as_str(), v[0]["type"].as_str()), (Some("Compress PDF"), Some("tools")));
    assert_eq!(v[1]["tool"], "compress");
    // words of the text bring a snippet; the FAQ of an article (Markdown) is searched as text
    let v = json_of(get(&f.st, "tools.example.com", "/_api/search?q=screenshots").await).await;
    assert!(v[0]["snippet"].as_str().unwrap().contains("screenshots"));
    let v = json_of(get(&f.st, "tools.example.com", "/_api/search?q=is+it+free").await).await;
    assert_eq!(v[0]["href"], "/guides/compress-pdf-for-email/");
    // the reader's language only; drafts never
    let v = json_of(get(&f.st, "tools.example.com", "/_api/search?q=%D1%81%D0%B6%D0%B0%D1%82%D1%8C&lang=ru").await).await;
    let hrefs: Vec<&str> = v.as_array().unwrap().iter().map(|x| x["href"].as_str().unwrap()).collect();
    assert_eq!(hrefs, ["/ru/compress-pdf/", "/ru/guides/compress-pdf-for-email/"]);
    assert_eq!(json_of(get(&f.st, "tools.example.com", "/_api/search?q=draft").await).await, json!([]));
    assert_eq!(json_of(get(&f.st, "tools.example.com", "/_api/search?q=").await).await, json!([]));
    // a new article is found at once (an admin write clears the cache)
    let res = send(
        &f.st,
        Req::write(Method::POST, "/admin/api/articles", json!({ "site": "tools", "type": "guides", "slug": "scan", "text": { "title": "Scan receipts", "description": "Receipts to PDF with your phone camera, in seconds.", "h1": "Scan receipts", "lead": "", "body": "Use the camera.", "faq": [] } })),
    )
    .await;
    let id = json_of(res).await["id"].as_i64().unwrap();
    send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/status"), json!({ "status": "published" }))).await;
    let v = json_of(get(&f.st, "tools.example.com", "/_api/search?q=receipts").await).await;
    assert_eq!(v[0]["href"], "/guides/scan/");
    // the build's file is the server's own
    assert_eq!(get(&f.st, "tools.example.com", "/_search.json").await.status(), StatusCode::NOT_FOUND);
    // a site without _site.json has no search
    assert_eq!(get(&f.st, "photos.example.org", "/_api/search?q=pdf").await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn latest_articles_api() {
    let f = fixture(false);
    seed(&f.st);
    let res = get(&f.st, "tools.example.com", "/_api/articles?type=guides&lang=ru&limit=5").await;
    assert_eq!(res.headers()[header::CACHE_CONTROL], "public, max-age=300");
    let v = json_of(res).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["href"], "/ru/guides/compress-pdf-for-email/");
    assert_eq!(v[0]["title"], "Сжать для почты");
    let v = json_of(get(&f.st, "tools.example.com", "/_api/articles?limit=2").await).await;
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["href"], "/blog/post/", "newest first, every type");
    // no Russian blog posts: the English ones
    let v = json_of(get(&f.st, "tools.example.com", "/_api/articles?type=blog&lang=ru").await).await;
    assert_eq!((v[0]["href"].as_str(), v[0]["lang"].as_str()), (Some("/blog/post/"), Some("en")));
    // only articles about one tool
    let v = json_of(get(&f.st, "tools.example.com", "/_api/articles?tool=compress").await).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!((v[0]["href"].as_str(), v[0]["tool"].as_str()), (Some("/guides/compress-pdf-for-email/"), Some("compress")));
    assert_eq!(json_of(get(&f.st, "tools.example.com", "/_api/articles?tool=nope").await).await, json!([]));
}

#[tokio::test]
async fn cache_follows_writes() {
    let f = fixture(true);
    let (a1, ..) = seed(&f.st);
    assert!(text_of(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await).await.contains("Compress for email H1"));
    // an edit that may be taken back (the admin's AI experiments) leaves the translations current
    let body = json!({ "text": { "title": "Tried", "description": "d", "h1": "Tried H1", "body": "b" }, "keepTranslations": true });
    let v = json_of(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{a1}/texts/en"), body)).await).await;
    assert_eq!(v["texts"]["en"]["version"], 2);
    assert_eq!(v["texts"]["ru"]["source_version"], 2);
    assert_eq!(v["langs"]["ru"]["state"], "published");
    // an admin save is visible at once
    let body = json!({ "text": { "title": "New title", "description": "d", "h1": "New H1", "body": "b" } });
    let res = send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{a1}/texts/en"), body)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json_of(res).await;
    assert_eq!(v["texts"]["en"]["version"], 3);
    assert_eq!(v["langs"]["ru"]["state"], "stale", "the source changed after the translation");
    // a stale translation is not made current by keeping translations
    let body = json!({ "text": { "title": "Again", "description": "d", "h1": "Again H1", "body": "b" }, "keepTranslations": true });
    let v = json_of(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{a1}/texts/en"), body)).await).await;
    assert_eq!(v["langs"]["ru"]["state"], "stale");
    let body = json!({ "text": { "title": "New title", "description": "d", "h1": "New H1", "body": "b" } });
    send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{a1}/texts/en"), body)).await;
    assert!(text_of(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await).await.contains("New H1"));
    // a program's save made on what it read: refused once someone saved in between
    let read = json_of(send(&f.st, Req::get("tools.example.com", &format!("/admin/api/articles/{a1}")).auth()).await).await["revisions"].as_i64().unwrap();
    let late = json!({ "text": { "title": "Late", "description": "d", "h1": "Late H1", "body": "b" }, "revisions": read - 1 });
    let res = send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{a1}/texts/en"), late)).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert!(text_of(get(&f.st, "tools.example.com", "/guides/compress-pdf-for-email/").await).await.contains("New H1"), "the person's text stays");
    let on_time = json!({ "text": { "title": "New title", "description": "d", "h1": "New H1", "body": "b" }, "revisions": read });
    assert_eq!(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{a1}/texts/en"), on_time)).await.status(), StatusCode::OK);

    // another process (the Node tools) writing: the fingerprint changes, the watcher clears
    let before = f.st.fingerprint();
    let other = rusqlite::Connection::open(&f.db_path).unwrap();
    other.execute("UPDATE texts SET h1 = 'From Node' WHERE article_id = ?1 AND lang = 'en'", [a1]).unwrap();
    assert_ne!(f.st.fingerprint(), before);
    // and a shell change too
    let before = f.st.fingerprint();
    std::thread::sleep(std::time::Duration::from_millis(20));
    write(&f.tools.0, "_shell/article/index.html", &format!("{}<!-- v2 -->", article_shell("en")));
    assert_ne!(f.st.fingerprint(), before);
}

// ---------------------------------------------------------------- admin API

#[tokio::test]
async fn admin_api_needs_the_key() {
    let f = fixture(true);
    for path in ["/admin/api/sites", "/admin/api/articles", "/admin/api/articles/1"] {
        for headers in [
            vec![],
            vec![("authorization", "Bearer wrong-key-0123456789abcdef0123")],
            vec![("authorization", &*format!("Basic {KEY}"))],
            vec![("authorization", &*format!("Bearer {}", &KEY[..KEY.len() - 1]))],
            vec![("cookie", &*format!("admin={KEY}"))],
        ] {
            let res = raw(&f.st, Method::GET, "tools.example.com", path, &headers, "").await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path} {headers:?}");
            assert_eq!(res.headers()[header::WWW_AUTHENTICATE], "Bearer");
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        }
        let res = raw(&f.st, Method::GET, "tools.example.com", &format!("{path}?key={KEY}"), &[], "").await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "not in the address");
    }
    let res = send(&f.st, Req::get("tools.example.com", "/admin/api/sites").auth()).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    // on any of the server's hosts, and on its own address
    for host in ["photos.example.org", "127.0.0.1:8080", "localhost:8080"] {
        assert_eq!(send(&f.st, Req::get(host, "/admin/api/sites").auth()).await.status(), StatusCode::OK, "{host}");
    }
    // the old admin page is gone; anything else under /admin is the site's 404
    for path in ["/admin", "/admin/", "/admin/other", "/admin/passkey/options"] {
        let res = send(&f.st, Req::get("tools.example.com", path).auth()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(text_of(res).await, "tools 404", "{path}");
    }
}

#[test]
fn api_keys_must_be_long() {
    assert!(access::ApiKey::new("short").is_err());
    assert!(access::ApiKey::new("has spaces in it 0123456789abcdef").is_err());
    assert!(access::ApiKey::new(KEY).is_ok());
}

#[tokio::test]
async fn admin_api_off_without_a_key() {
    let f = fixture(false);
    for path in ["/admin", "/admin/", "/admin/api/sites", "/admin/api/articles", "/admin/preview/1/en?until=1&sig=00"] {
        let res = send(&f.st, Req::get("photos.example.org", path).auth()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(text_of(res).await, "photos 404");
    }
}

/// Revisions name who saved them: the admin passes its user in `X-Admin-User`.
#[tokio::test]
async fn admin_writes_record_the_author() {
    let f = fixture(true);
    let (a1, ..) = seed(&f.st);
    let body = json!({ "text": { "title": "T", "description": "D", "h1": "H", "body": "B" } }).to_string();
    let auth = format!("Bearer {KEY}");
    for (user, expect) in [(Some("Анна"), "Анна"), (Some("%D0%90%D0%BD%D0%BD%D0%B0%20K"), "Анна K"), (None, "admin"), (Some("   "), "admin")] {
        let mut h = vec![("authorization", auth.as_str()), ("content-type", "application/json")];
        if let Some(u) = user {
            h.push(("x-admin-user", u));
        }
        let res = raw(&f.st, Method::POST, "tools.example.com", &format!("/admin/api/articles/{a1}/texts/en"), &h, &body).await;
        assert_eq!(res.status(), StatusCode::OK);
        let author: String = f
            .st
            .db
            .with(|c| c.query_row("SELECT author FROM revisions WHERE article_id = ?1 ORDER BY id DESC LIMIT 1", [a1], |r| r.get(0)))
            .unwrap();
        assert_eq!(author, expect);
    }
    let long = "x".repeat(200);
    assert_eq!(access::author(&host_headers(&[])), "admin");
    let mut h = HeaderMap::new();
    h.insert("x-admin-user", HeaderValue::from_str(&long).unwrap());
    assert_eq!(access::author(&h).len(), 64);
}

#[tokio::test]
async fn admin_sites_and_article_list() {
    let f = fixture(true);
    seed(&f.st);
    let v = json_of(send(&f.st, Req::get("tools.example.com", "/admin/api/sites").auth()).await).await;
    let sites = v["sites"].as_array().unwrap();
    assert_eq!(sites[0]["manifest"]["id"], "tools");
    assert_eq!(sites[0]["manifest"]["pages"][0]["paths"]["ru"], "/ru/compress-pdf/");
    assert_eq!(sites[0]["articles"]["guides"]["published"], 3);
    assert_eq!(sites[0]["articles"]["guides"]["draft"], 1);
    assert_eq!(sites[0]["langs"]["ru"]["present"], 1);
    assert!(sites[1]["manifest"].is_null() && sites[1]["error"].as_str().unwrap().contains("_site.json"));

    let list = |q: &str| {
        let st = f.st.clone();
        let path = format!("/admin/api/articles?{q}");
        async move { json_of(send(&st, Req::get("tools.example.com", &path).auth()).await).await }
    };
    let v = list("").await;
    assert_eq!(v["total"], 5);
    assert_eq!(v["items"][0]["slug"], "draft-one", "newest first (a draft by its creation date)");
    let main = v["items"].as_array().unwrap().iter().find(|i| i["slug"] == "compress-pdf-for-email").unwrap();
    assert_eq!((main["fresh"].as_i64(), main["of"].as_i64()), (Some(2), Some(2)));
    assert_eq!(main["langs"]["ru"]["url"], "https://tools.example.com/ru/guides/compress-pdf-for-email/");
    assert_eq!(main["title"], "Compress for email");

    assert_eq!(list("type=blog").await["total"], 1);
    assert_eq!(list("status=draft").await["total"], 1);
    assert_eq!(list("q=Compress").await["total"], 1);
    assert_eq!(list("q=third").await["total"], 1, "slug match");
    assert_eq!(list("q=%25").await["total"], 0, "LIKE wildcards are literal");
    assert_eq!(list("lacking=ru").await["total"], 4, "everything but the translated one");
    assert_eq!(list("lacking=en").await["total"], 0);
    assert_eq!(list("lacking=*").await["total"], 4, "any live language");
    assert_eq!(list("lacking=*&type=blog").await["total"], 1);
    let v = list("per=2&page=2").await;
    assert_eq!((v["items"].as_array().unwrap().len(), v["page"].as_i64()), (2, Some(2)));
    assert_eq!(list("site=photos").await["total"], 0);
}

#[tokio::test]
async fn admin_create_edit_publish() {
    let f = fixture(true);
    seed(&f.st);
    let new = json!({ "site": "tools", "type": "guides", "slug": "new-one", "tool": "compress",
        "text": { "title": "New", "description": "D", "h1": "New H1", "lead": "L", "body": "Body\n\n## A\n",
                  "faq": [{ "q": "Q?", "a": "A." }, { "q": "", "a": "" }] } });
    let res = send(&f.st, Req::write(Method::POST, "/admin/api/articles", new.clone())).await;
    assert_eq!(res.status(), StatusCode::OK);
    let id = json_of(res).await["id"].as_i64().unwrap();
    assert_eq!(send(&f.st, Req::write(Method::POST, "/admin/api/articles", new)).await.status(), StatusCode::CONFLICT);

    let bad = |slug: &str, tool: &str| json!({ "site": "tools", "type": "guides", "slug": slug, "tool": tool,
        "text": { "title": "T", "description": "D", "h1": "H", "body": "B" } });
    for (slug, tool) in [("Bad Slug", ""), ("-x", ""), ("ok-slug", "no-such-tool")] {
        let res = send(&f.st, Req::write(Method::POST, "/admin/api/articles", bad(slug, tool))).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{slug} {tool}");
    }

    // a draft until published
    assert_eq!(get(&f.st, "tools.example.com", "/guides/new-one/").await.status(), StatusCode::NOT_FOUND);
    let res = send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/status"), json!({ "status": "published" }))).await;
    let v = json_of(res).await;
    assert_eq!(v["article"]["status"], "published");
    assert!(v["article"]["published"].is_string());
    let h = text_of(get(&f.st, "tools.example.com", "/guides/new-one/").await).await;
    assert!(h.contains("<dt>Q?</dt>") && h.contains("data-tool=\"compress\""));

    // a translation saved from the admin
    let ru = json!({ "text": { "title": "Новая", "description": "О", "h1": "Новая H1", "body": "Текст" }, "current": true });
    let v = json_of(send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/ru"), ru)).await).await;
    assert_eq!(v["langs"]["ru"]["state"], "published");
    assert_eq!(v["texts"]["ru"]["source_version"], 1);
    assert!(text_of(get(&f.st, "tools.example.com", "/ru/guides/new-one/").await).await.contains("Новая H1"));
    let missing = json!({ "text": { "title": "", "description": "", "h1": "", "body": "" } });
    let res = send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/ru"), missing)).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = send(&f.st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/de"), json!({ "text": { "title": "x", "description": "x", "h1": "x", "body": "x" } }))).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "not a site language");

    // full article for the editor; every save left a revision
    let v = json_of(send(&f.st, Req::get("tools.example.com", &format!("/admin/api/articles/{id}")).auth()).await).await;
    assert_eq!(v["texts"]["en"]["faq_items"][0]["q"], "Q?");
    assert_eq!(v["revisions"], 2);
    assert_eq!(v["sourceLang"], "en");
    assert_eq!(send(&f.st, Req::get("tools.example.com", "/admin/api/articles/9999").auth()).await.status(), StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------- visits

const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";

async fn beacon(st: &Shared, host: &str, ip: &str, ua: &str, body: Value) -> StatusCode {
    let h = [("user-agent", ua), ("x-forwarded-for", ip), ("content-type", "text/plain;charset=UTF-8")];
    raw(st, Method::POST, host, "/api/e", &h, &body.to_string()).await.status()
}

async fn report(st: &Shared, q: &str) -> Value {
    st.stats.as_ref().unwrap().flush();
    let now = stats::now();
    let res = send(st, Req::get("tools.example.com", &format!("/admin/api/stats?site=tools&from={}&to={}&tz=180&{q}", now - 3600, now + 60)).auth()).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_of(res).await
}

fn find<'a>(list: &'a Value, key: &str, value: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|r| r[key] == value).unwrap_or_else(|| panic!("no {key}={value} in {list}"))
}

#[tokio::test]
async fn robots_that_read_pages() {
    let f = fixture(true);
    for page in ["compress-pdf", "ru/compress-pdf", "merge-pdf"] {
        write(&f.tools.0, &format!("{page}/index.html"), page);
    }
    write(&f.tools.0, "app.css", "body{}");
    let st = &f.st;
    const ASKED: &str = "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; ChatGPT-User/1.0; +https://openai.com/bot";
    const GOOGLE: &str = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";
    const TRAIN: &str = "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; GPTBot/1.2; +https://openai.com/gptbot";
    let read = |ua: &'static str, path: &'static str| async move { raw(st, Method::GET, "tools.example.com", path, &[("user-agent", ua)], "").await.status() };
    for path in ["/compress-pdf/", "/ru/compress-pdf/", "/compress-pdf/"] {
        assert_eq!(read(ASKED, path).await, StatusCode::OK);
    }
    assert_eq!(read(TRAIN, "/merge-pdf/").await, StatusCode::OK);
    assert_eq!(read(GOOGLE, "/merge-pdf/").await, StatusCode::OK);
    // not pages, pages that are not there, and people: not counted
    read(GOOGLE, "/app.css").await;
    assert_eq!(read(GOOGLE, "/nope/").await, StatusCode::NOT_FOUND);
    read(CHROME, "/merge-pdf/").await;

    let v = report(st, "parts=bots").await;
    let b = &v["bots"];
    let asked = find(&b["list"], "bot", "ChatGPT-User");
    assert_eq!((&asked["kind"], &asked["hits"], &asked["pages"]), (&json!("ai_user"), &json!(3), &json!(2)));
    assert_eq!(find(&b["list"], "bot", "Googlebot")["hits"], 1);
    assert_eq!(b["list"].as_array().unwrap().len(), 3);
    // the languages of a page together; a page people asked about comes first; no search engines
    assert_eq!(b["pages"], json!([
        { "page": "/compress-pdf/", "hits": 3, "asked": 3, "by": { "ChatGPT-User": 3 } },
        { "page": "/merge-pdf/", "hits": 1, "asked": 0, "by": { "GPTBot": 1 } },
    ]));
    let day = b["series"].as_array().unwrap().last().unwrap();
    assert_eq!((&day["search"], &day["ai"], &day["asked"]), (&json!(1), &json!(4), &json!(3)));
    assert!(v["titles"].is_object());
    // not asked for: not made
    assert!(report(st, "parts=totals").await["bots"].is_null());
}

#[tokio::test]
async fn the_counter_script_is_served() {
    let f = fixture(false);
    let res = get(&f.st, "photos.example.org", "/api/e.js").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/javascript"));
    let js = text_of(res).await;
    assert!(js.contains("window.siteStats = {") && js.contains("'/api/e'"));
    // a page view that is not a new page load says so; a prerendered page is counted when shown,
    // a page back from the back/forward cache again
    assert!(js.contains("data.c = 1") && js.contains("'prerenderingchange'") && js.contains("e.persisted"));
}

/// Only the site's own pages are counted (still answered 204, so a page learns nothing), and a
/// link from another site of the same server is a link like any other.
#[tokio::test]
async fn beacons_of_the_site_itself() {
    let f = fixture(true);
    let st = &f.st;
    let send_from = |host: &'static str, ip: &'static str, extra: &'static [(&'static str, &'static str)], body: Value| async move {
        let mut h = vec![("user-agent", CHROME), ("x-forwarded-for", ip)];
        h.extend_from_slice(extra);
        raw(st, Method::POST, host, "/api/e", &h, &body.to_string()).await.status()
    };
    let ok = StatusCode::NO_CONTENT;
    assert_eq!(send_from("tools.example.com", "198.51.1.1", &[("origin", "https://tools.example.com"), ("sec-fetch-site", "same-origin")], json!({ "t": "p", "u": "/", "r": "https://photos.example.org/x/" })).await, ok);
    assert_eq!(send_from("tools.example.com", "198.51.2.1", &[], json!({ "t": "p", "u": "/", "r": "https://www.tools.example.com/a/" })).await, ok);
    // not counted
    assert_eq!(send_from("tools.example.com", "198.51.3.1", &[("origin", "https://evil.example"), ("sec-fetch-site", "cross-site")], json!({ "t": "p", "u": "/" })).await, ok);
    assert_eq!(send_from("tools.example.com", "198.51.4.1", &[("origin", "https://photos.example.org")], json!({ "t": "p", "u": "/" })).await, ok);
    assert_eq!(send_from("mirror.example", "198.51.5.1", &[], json!({ "t": "p", "u": "/" })).await, ok);
    // whose pages are still served, as the first site's
    assert_eq!(text_of(get(st, "mirror.example", "/").await).await, "tools home");
    let v = report(st, "parts=totals,sources").await;
    assert_eq!(v["totals"]["visits"], 2);
    assert_eq!(find(&v["sources"], "source", "photos.example.org")["channel"], "referral");
    assert_eq!(find(&v["sources"], "source", "direct")["visits"], 1, "from the site itself");
    let n: i64 = st.stats.as_ref().unwrap().with_read(|c| c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))).unwrap();
    assert_eq!(n, 2, "nothing counted for photos.example.org or under the first site");
}

/// Channels and sources by the referrer and the `utm_*` tags together, in the lists and the
/// filters alike.
#[tokio::test]
async fn utm_tags_sort_visits_into_channels() {
    let f = fixture(true);
    let st = &f.st;
    let go = |ip: &'static str, body: Value| async move { assert_eq!(beacon(st, "tools.example.com", ip, CHROME, body).await, StatusCode::NO_CONTENT) };
    // the ChatGPT app sends no referrer, only its tag; Perplexity by its referrer and by its tag
    go("198.51.1.1", json!({ "t": "p", "u": "/", "q": "utm_source=chatgpt.com" })).await;
    go("198.51.1.1", json!({ "t": "e", "u": "/", "n": "download" })).await;
    go("198.51.2.1", json!({ "t": "p", "u": "/", "r": "https://www.perplexity.ai/search" })).await;
    go("198.51.3.1", json!({ "t": "p", "u": "/", "q": "utm_source=perplexity&utm_medium=referral" })).await;
    // an ad on Google, a newsletter, a tagged link from a partner, Google's search
    go("198.51.4.1", json!({ "t": "p", "u": "/", "r": "https://www.google.com/", "q": "utm_source=google&utm_medium=cpc&utm_campaign=spring" })).await;
    go("198.51.5.1", json!({ "t": "p", "u": "/", "q": "utm_source=newsletter&utm_medium=email" })).await;
    go("198.51.6.1", json!({ "t": "p", "u": "/", "q": "utm_source=partner_x" })).await;
    go("198.51.7.1", json!({ "t": "p", "u": "/", "r": "https://www.google.com/" })).await;

    let v = report(st, "parts=totals,sources,funnel").await;
    let channel = |c: &str| find(&v["channels"], "channel", c)["visits"].as_i64().unwrap();
    assert_eq!((channel("ai"), channel("paid"), channel("email"), channel("referral"), channel("search")), (3, 1, 1, 1, 1));
    assert!(v["channels"].as_array().unwrap().iter().all(|c| c["channel"] != "direct"), "{}", v["channels"]);
    let chatgpt = find(&v["sources"], "source", "ChatGPT");
    assert_eq!((chatgpt["channel"].as_str(), chatgpt["converted"].as_i64()), (Some("ai"), Some(1)));
    let perplexity = find(&v["sources"], "source", "Perplexity");
    assert_eq!((perplexity["visits"].as_i64(), &perplexity["hosts"]), (Some(2), &json!([{ "host": "www.perplexity.ai", "visits": 1 }])));
    assert_eq!(find(&v["sources"], "source", "Google")["visits"], 1, "the search, not the ad");
    assert_eq!(find(&v["sources"], "source", "Google / cpc")["channel"], "paid");
    assert_eq!(find(&v["sources"], "source", "newsletter / email")["channel"], "email");
    assert_eq!(find(&v["sources"], "source", "partner_x")["channel"], "referral");
    assert_eq!(find(&v["funnel"]["source"], "key", "ChatGPT")["n"], json!([1, 1, 1, 1]));
    // the filters sort the same way
    for (q, visits) in [("channel=ai", 3), ("source=Perplexity", 2), ("channel=paid", 1), ("channel=search", 1), ("source=Google", 1), ("channel=direct", 0)] {
        assert_eq!(report(st, &format!("parts=totals&{q}")).await["totals"]["visits"], visits, "{q}");
    }
    let v = report(st, "parts=totals,sources&channel=ai").await;
    assert_eq!(v["sources"].as_array().unwrap().len(), 2);

    // where the links were: sites, apps (one that says so, one in its own browser), tagged links
    go("198.51.8.1", json!({ "t": "p", "u": "/", "r": "android-app://org.telegram.messenger/" })).await;
    let tiktok = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 musical_ly_39.5.0 BytedanceWebview/d8a21c6";
    assert_eq!(beacon(st, "tools.example.com", "198.51.9.1", tiktok, json!({ "t": "p", "u": "/" })).await, StatusCode::NO_CONTENT);
    go("198.51.10.1", json!({ "t": "p", "u": "/" })).await;
    let v = report(st, "parts=via").await;
    let kind = |k: &str| find(&v["via"], "via", k).clone();
    let names = |k: &str| kind(k)["places"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!((kind("site")["visits"].as_i64(), kind("app")["visits"].as_i64(), kind("tagged")["visits"].as_i64(), kind("direct")["visits"].as_i64()), (Some(3), Some(2), Some(4), Some(1)));
    assert_eq!(names("site"), ["google.com", "perplexity.ai"].map(str::to_owned).into());
    assert_eq!(names("app"), ["TikTok", "Telegram"].map(str::to_owned).into());
    assert_eq!(kind("tagged")["converted"], 1, "ChatGPT's tagged link, which downloaded");
    assert_eq!(kind("direct")["places"], json!([]));
}

/// A source or channel filter is one parameter of the query however many referrers there are
/// (SQLite takes at most 32766).
#[tokio::test]
async fn a_filter_over_many_referrers() {
    let f = fixture(true);
    let st = &f.st;
    let now = stats::now();
    let c = rusqlite::Connection::open(f._db.0.join("visits.sqlite")).unwrap();
    c.execute_batch(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40000)
         INSERT INTO sessions (id, site, visitor, started, ended, pageviews, events, engaged, entry, entry_lang, exit, exit_lang, referrer, utm_source, utm_medium, utm_campaign, country, device, browser, os)
         SELECT i, 'tools', i, {now} - 100, {now} - 100, 1, 0, 0, '/', 'en', '/', 'en', 'spam' || i || '.example', '', '', '', '', 'desktop', 'Chrome', 'Windows' FROM n;"
    ))
    .unwrap();
    let v = report(st, "parts=totals&channel=referral").await;
    assert_eq!(v["totals"]["visits"], 40_000);
    assert_eq!(report(st, "parts=totals&source=spam7.example").await["totals"]["visits"], 1);
}

/// A site that names its own actions in `_site.json` (`stats`): only those are counted, its
/// funnel has its steps, its goal is the one reports are made for, and the admin gets the names.
#[tokio::test]
async fn a_site_counts_its_own_actions() {
    let f = fixture(true);
    write(
        &f.photos.0,
        "_site.json",
        r#"{"id":"photos","name":"Example Photos","origin":"https://photos.example.org","defaultLang":"en","languages":[{"code":"en"}],
            "stats":{"goal":"export_started","funnel":["files_selected","edit_started","export_started","Bad Name","files_selected"],
                     "events":{"files_selected":{"en":"Files selected","ru":"Выбрали файлы"},"share":"Shared","Not An Id":"x"}}}"#,
    );
    let st = &f.st;
    let go = |host: &'static str, ip: &'static str, body: Value| async move { assert_eq!(beacon(st, host, ip, CHROME, body).await, StatusCode::NO_CONTENT) };
    // A does every step and shares; `download` is not an action of this site
    go("photos.example.org", "198.51.100.7", json!({ "t": "p", "u": "/", "w": 1512 })).await;
    for n in ["files_selected", "edit_started", "export_started", "share", "download"] {
        go("photos.example.org", "198.51.100.7", json!({ "t": "e", "u": "/", "n": n })).await;
    }
    // B only chooses files
    go("photos.example.org", "203.0.113.5", json!({ "t": "p", "u": "/", "w": 1512 })).await;
    go("photos.example.org", "203.0.113.5", json!({ "t": "e", "u": "/", "n": "files_selected" })).await;
    // the other site keeps the common actions and takes none of these
    go("tools.example.com", "192.0.2.10", json!({ "t": "p", "u": "/", "w": 1512 })).await;
    go("tools.example.com", "192.0.2.10", json!({ "t": "e", "u": "/", "n": "files_selected" })).await;
    go("tools.example.com", "192.0.2.10", json!({ "t": "e", "u": "/", "n": "download" })).await;

    let ask = |site: &'static str, q: &'static str| async move {
        st.stats.as_ref().unwrap().flush();
        let now = stats::now();
        let res = send(st, Req::get("tools.example.com", &format!("/admin/api/stats?site={site}&from={}&to={}&{q}", now - 3600, now + 60)).auth()).await;
        assert_eq!(res.status(), StatusCode::OK);
        json_of(res).await
    };
    let v = ask("photos", "parts=totals,funnel,events").await;
    assert_eq!(v["goal"], "export_started");
    assert_eq!(v["funnel"]["steps"], json!(["files_selected", "edit_started", "export_started"]));
    assert_eq!(v["funnel"]["seen"], json!([true, true, true]));
    assert_eq!(v["funnel"]["total"], json!([2, 2, 1, 1]));
    assert_eq!((v["totals"]["visits"].as_i64(), v["totals"]["converted"].as_i64()), (Some(2), Some(1)));
    assert_eq!(v["labels"]["files_selected"]["ru"], "Выбрали файлы");
    assert_eq!(v["labels"]["share"], "Shared");
    assert!(v["labels"]["Not An Id"].is_null());
    let names: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"share") && names.contains(&"export_started") && !names.contains(&"download"), "{names:?}");
    // the period before has its funnel too (the visits above are in it here), only when asked for
    let now = stats::now();
    let later = |parts: &'static str| async move {
        let res = send(st, Req::get("tools.example.com", &format!("/admin/api/stats?site=photos&from={}&to={}&parts={parts}", now + 60, now + 3720)).auth()).await;
        json_of(res).await
    };
    let v = later("totals,funnel").await;
    assert_eq!((v["funnel"]["total"].clone(), v["previous"]["funnel"].clone()), (json!([0, 0, 0, 0]), json!([2, 2, 1, 1])));
    assert!(later("totals").await["previous"]["funnel"].is_null());
    // another period to compare with: the same hours a day earlier, as "today" asks
    let at = |prev: i64| async move {
        let res = send(st, Req::get("tools.example.com", &format!("/admin/api/stats?site=photos&from={}&to={}&prevFrom={prev}&parts=totals", now - 60, now + 60)).auth()).await;
        (res.status(), json_of(res).await)
    };
    let (status, v) = at(now - 86_460).await;
    assert_eq!((status, v["totals"]["visits"].as_i64(), v["previous"]["visits"].as_i64()), (StatusCode::OK, Some(2), Some(0)));
    let (status, v) = at(now - 180).await;
    assert_eq!((status, v["previous"]["visits"].as_i64()), (StatusCode::OK, Some(0)), "ends by from: {v}");
    assert_eq!(at(now - 100).await.0, StatusCode::BAD_REQUEST, "it would overlap");
    // another goal can still be asked for
    let v = ask("photos", "parts=totals&goal=files_selected").await;
    assert_eq!((v["goal"].as_str(), v["totals"]["converted"].as_i64()), (Some("files_selected"), Some(2)));
    // retention, asked for by name: these visitors have no number (no `v` in their beacons)
    let v = ask("photos", "parts=retention&cohort=day").await;
    assert_eq!((v["retention"]["unit"].as_str(), v["retention"]["goal"].as_str()), (Some("day"), Some("export_started")));
    assert_eq!((v["retention"]["people"]["visitors"].as_i64(), v["retention"]["people"]["unnumbered"].as_i64()), (Some(0), Some(2)));
    assert!(ask("photos", "parts=totals").await["retention"].is_null());
    let res = send(st, Req::get("tools.example.com", "/admin/api/stats?site=photos&parts=retention&cohort=year").auth()).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let v = ask("tools", "parts=totals,funnel,events").await;
    assert_eq!(v["goal"], "download");
    assert_eq!(v["funnel"]["steps"], json!(["file", "tool_run", "download"]));
    assert_eq!(v["funnel"]["total"], json!([1, 1, 1, 1]));
    assert!(v["labels"].is_null());
    let names: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["download"]);

    // the admin learns the site's actions with the site itself
    let v = json_of(send(st, Req::get("tools.example.com", "/admin/api/sites").auth()).await).await;
    let photos = &v["sites"][1]["manifest"]["stats"];
    assert_eq!(photos["goal"], "export_started");
    assert_eq!(photos["funnel"], json!(["files_selected", "edit_started", "export_started"]));
    assert_eq!(photos["events"]["files_selected"]["en"], "Files selected");
    assert!(v["sites"][0]["manifest"]["stats"].is_null());
}

#[tokio::test]
async fn funnel_paths_speed_and_marks() {
    let f = fixture(true);
    for page in ["compress-pdf", "merge-pdf", "ru/compress-pdf"] {
        write(&f.tools.0, &format!("{page}/index.html"), page);
    }
    let st = &f.st;
    let ok = StatusCode::NO_CONTENT;
    let go = |ip: &'static str, ua: &'static str, body: Value| async move { assert_eq!(beacon(st, "tools.example.com", ip, ua, body).await, ok) };
    // A, from Google: the home page, the tool, all the steps, then another tool; a fast computer
    go("198.51.100.7", CHROME, json!({ "t": "p", "u": "/", "r": "https://www.google.com/", "w": 1512 })).await;
    go("198.51.100.7", CHROME, json!({ "t": "v", "u": "/", "lcp": 1800.4, "inp": 120, "cls": 0.05, "fcp": 900, "ttfb": 300, "w": 1512 })).await;
    go("198.51.100.7", CHROME, json!({ "t": "p", "u": "/compress-pdf/", "w": 1512 })).await;
    go("198.51.100.7", CHROME, json!({ "t": "p", "u": "/compress-pdf/", "w": 1512 })).await; // a reload: not a step
    for n in ["file", "tool_run", "download"] {
        go("198.51.100.7", CHROME, json!({ "t": "e", "u": "/compress-pdf/", "n": n, "d": "compress" })).await;
    }
    go("198.51.100.7", CHROME, json!({ "t": "p", "u": "/merge-pdf/", "w": 1512 })).await;
    // B, an iPhone from Telegram on the Russian page: chose a file and left; a slow phone
    go("203.0.113.5", IPHONE, json!({ "t": "p", "u": "/ru/compress-pdf/", "r": "https://t.me/x", "w": 390, "m": 1 })).await;
    go("203.0.113.5", IPHONE, json!({ "t": "e", "u": "/ru/compress-pdf/", "n": "file", "d": "compress" })).await;
    go("203.0.113.5", IPHONE, json!({ "t": "v", "u": "/ru/compress-pdf/", "lcp": 4500, "inp": 600, "cls": 0.3, "w": 390, "m": 1 })).await;
    // C ran the tool without choosing a file (a tool with nothing to choose); D only came
    go("192.0.2.10", CHROME, json!({ "t": "p", "u": "/compress-pdf/", "w": 1920 })).await;
    go("192.0.2.10", CHROME, json!({ "t": "e", "u": "/compress-pdf/", "n": "tool_run", "d": "compress" })).await;
    go("203.0.114.20", CHROME, json!({ "t": "p", "u": "/compress-pdf/", "w": 1920 })).await;
    // not measurements: out of range, nothing measured, a page that does not exist
    go("203.0.114.20", CHROME, json!({ "t": "v", "u": "/compress-pdf/", "lcp": -5, "cls": 99 })).await;
    go("203.0.114.20", CHROME, json!({ "t": "v", "u": "/nope/", "lcp": 100 })).await;

    let v = report(st, "parts=funnel,paths,vitals").await;
    let fun = &v["funnel"];
    assert_eq!(fun["steps"], json!(["file", "tool_run", "download"]));
    assert_eq!(fun["seen"], json!([true, true, true]));
    assert_eq!(fun["total"], json!([4, 3, 2, 1]), "a run counts as a file chosen");
    // the visits where each step's own event fired: C ran the tool without choosing a file
    assert_eq!(fun["raw"], json!([2, 2, 1]));
    assert_eq!(find(&fun["page"], "key", "/compress-pdf/")["n"], json!([3, 2, 1, 0]));
    assert_eq!(find(&fun["page"], "key", "/")["n"], json!([1, 1, 1, 1]));
    assert_eq!(find(&fun["lang"], "key", "ru")["n"], json!([1, 1, 0, 0]));
    assert_eq!(find(&fun["source"], "key", "Google")["n"], json!([1, 1, 1, 1]));
    assert_eq!(find(&fun["device"], "key", "phone")["n"], json!([1, 1, 0, 0]));
    let pl = fun["pageLang"].as_array().unwrap().iter().find(|r| r["key"] == "/compress-pdf/" && r["lang"] == "ru").unwrap();
    assert_eq!(pl["n"], json!([1, 1, 0, 0]));
    assert!(v.get("pages").is_none(), "only the parts asked for");

    let paths = &v["paths"];
    let home = find(&paths["entries"], "page", "/");
    assert_eq!((home["visits"].as_i64(), home["left"].as_i64()), (Some(1), Some(0)));
    assert_eq!(home["next"], json!([{ "page": "/compress-pdf/", "n": 1 }]));
    let tool = find(&paths["entries"], "page", "/compress-pdf/");
    assert_eq!((tool["visits"].as_i64(), tool["left"].as_i64()), (Some(3), Some(3)));
    let pairs: Vec<(String, String, i64)> = paths["pairs"].as_array().unwrap().iter().map(|p| (p["from"].as_str().unwrap().into(), p["to"].as_str().unwrap().into(), p["n"].as_i64().unwrap())).collect();
    assert_eq!(pairs, vec![("/".into(), "/compress-pdf/".into(), 1), ("/compress-pdf/".into(), "/merge-pdf/".into(), 1)]);

    let vit = &v["vitals"];
    assert_eq!(vit["desktop"]["lcp"]["p75"], 1800);
    assert_eq!(vit["desktop"]["cls"]["p75"], 50, "CLS ×1000");
    assert_eq!(vit["desktop"]["lcp"]["good"], 1.0);
    assert_eq!(vit["mobile"]["lcp"]["p75"], 4500);
    assert_eq!(vit["mobile"]["inp"]["poor"], 1.0);
    assert!(vit["mobile"]["ttfb"].is_null(), "not measured");
    assert_eq!(vit["desktop"]["n"], 1, "out-of-range values are not measurements");
    let ru = find(&vit["pages"], "page", "/compress-pdf/");
    assert_eq!(ru["mobile"]["lcp"]["p75"], 4500);
    // narrowed to a device
    let v = report(st, "parts=vitals&device=phone").await;
    assert!(v["vitals"]["desktop"]["lcp"].is_null());

    // marks: published, translated, edited, a new tool block
    seed(st);
    let new = json!({ "site": "tools", "type": "guides", "slug": "marked", "tool": "compress",
        "text": { "title": "Marked", "description": "D", "h1": "H", "body": "B" } });
    let id = json_of(send(st, Req::write(Method::POST, "/admin/api/articles", new)).await).await["id"].as_i64().unwrap();
    let marks = |st| async move {
        let now = stats::now();
        let v = json_of(send(st, Req::get("tools.example.com", &format!("/admin/api/marks?site=tools&from={}&to={}", now - 600, now + 60)).auth()).await).await;
        v["marks"].as_array().unwrap().iter().filter(|m| m["page"] == "/guides/marked/").map(|m| format!("{} {}", m["kind"].as_str().unwrap(), m["lang"].as_str().unwrap())).collect::<Vec<_>>()
    };
    assert!(marks(st).await.is_empty(), "a draft is not on the site");
    send(st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/status"), json!({ "status": "published" }))).await;
    send(st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/ru"), json!({ "text": { "title": "Отмечена", "description": "О", "h1": "Н", "body": "Т" } }))).await;
    send(st, Req::write(Method::POST, &format!("/admin/api/articles/{id}/texts/en"), json!({ "text": { "title": "Marked", "description": "D2", "h1": "H", "body": "B" } }))).await;
    send(st, Req::write(Method::POST, &format!("/admin/api/articles/{id}"), json!({ "slug": "marked", "tool": null }))).await;
    let mut got = marks(st).await;
    got.sort();
    assert_eq!(got, vec!["edit en", "publish en", "tool en", "translation ru"]);
    assert_eq!(get(st, "tools.example.com", "/admin/api/marks?site=tools").await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn marks_keep_history_across_the_range_and_resolve_titles() {
    let f = fixture(true);
    let st = &f.st;
    let (a, b, _, _, _) = seed(st);
    st.db.with(|c| {
        // An older translation, two edits on one day and a translation whose
        // text has since been removed. The end of the range is exclusive.
        c.execute("DELETE FROM revisions WHERE article_id IN (?1, ?2)", [a, b])?;
        for (id, lang, sec) in [
            (a, "ru", 99), (a, "ru", 100), (a, "ru", 101), (a, "ru", 200),
            (b, "fr", 120), (b, "en", 130), (b, "en", 150),
        ] {
            c.execute(
                "INSERT INTO revisions (article_id, lang, saved, author, data)
                 VALUES (?1, ?2, datetime(?3, 'unixepoch'), 'test', '{}')",
                rusqlite::params![id, lang, sec],
            )?;
        }
        Ok(())
    }).unwrap();
    let v = json_of(send(st, Req::get("tools.example.com", "/admin/api/marks?site=tools&from=100&to=200").auth()).await).await;
    let marks = v["marks"].as_array().unwrap();
    assert_eq!(marks.len(), 3);
    for (m, (kind, lang, t, title)) in marks.iter().zip([
        ("edit", "ru", 100, "Сжать для почты"),
        ("translation", "fr", 120, "Second"),
        ("edit", "en", 150, "Second"),
    ]) {
        assert_eq!(m["kind"], kind);
        assert_eq!(m["lang"], lang);
        assert_eq!(m["t"], t);
        assert_eq!(m["title"], title);
    }
}

#[tokio::test]
async fn visits_are_counted() {
    let f = fixture(true);
    write(&f.tools.0, "compress-pdf/index.html", "compress");
    write(&f.tools.0, "ru/compress-pdf/index.html", "сжать");
    let st = &f.st;
    let ok = StatusCode::NO_CONTENT;
    // A: from Google to the home page, then the tool, uses it, stays 40 s
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, json!({ "t": "p", "u": "/", "r": "https://www.google.com/search?q=pdf", "w": 1512 })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, json!({ "t": "p", "u": "/compress-pdf/?x=1#top", "w": 1512 })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, json!({ "t": "e", "u": "/compress-pdf/", "n": "tool_run", "d": "compress" })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, json!({ "t": "x", "u": "/compress-pdf/", "s": 40, "y": 80 })).await, ok);
    // B: an iPhone from Telegram, the Russian page, leaves at once
    assert_eq!(beacon(st, "tools.example.com", "203.0.113.5", IPHONE, json!({ "t": "p", "u": "/ru/compress-pdf/", "r": "https://t.me/somechannel", "w": 390, "m": 1, "q": "utm_source=tg&utm_campaign=winter" })).await, ok);
    // C: typed the address; then a page that does not exist
    assert_eq!(beacon(st, "tools.example.com", "192.0.2.10", CHROME, json!({ "t": "p", "u": "/ru/compress-pdf/", "r": "https://tools.example.com/", "w": 1920 })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "192.0.2.10", CHROME, json!({ "t": "p", "u": "/nope/", "w": 1920 })).await, ok);
    // not counted: crawlers, events nobody defined, odd paths; not a beacon at all: 400
    assert_eq!(beacon(st, "tools.example.com", "66.249.66.1", "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)", json!({ "t": "p", "u": "/" })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, json!({ "t": "e", "u": "/", "n": "steal_cookies" })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.8", CHROME, json!({ "t": "p", "u": "//evil.example/" })).await, ok);
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, json!({ "nope": 1 })).await, StatusCode::BAD_REQUEST);
    let big = json!({ "t": "p", "u": format!("/{}", "a".repeat(5000)) });
    assert_eq!(beacon(st, "tools.example.com", "198.51.100.7", CHROME, big).await, StatusCode::PAYLOAD_TOO_LARGE);
    // another site of the server counts apart
    assert_eq!(beacon(st, "photos.example.org", "198.51.100.7", CHROME, json!({ "t": "p", "u": "/" })).await, ok);
    // no cookie is set, nothing is cached
    let res = raw(st, Method::POST, "tools.example.com", "/api/e", &[("user-agent", CHROME)], r#"{"t":"p","u":"/"}"#).await;
    assert!(res.headers().get(header::SET_COOKIE).is_none());
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");

    let v = report(st, "").await;
    let t = &v["totals"];
    assert_eq!((t["visitors"].as_i64(), t["visits"].as_i64(), t["pageviews"].as_i64()), (Some(4), Some(4), Some(6)), "{t}");
    // B and the cookie-check visit are bounces
    assert!((t["bounce"].as_f64().unwrap() - 0.5).abs() < 1e-9, "{t}");
    assert_eq!(v["previous"]["visits"], 0);

    let compress = find(&v["pages"], "page", "/compress-pdf/");
    assert_eq!((compress["visitors"].as_i64(), compress["pageviews"].as_i64()), (Some(3), Some(3)));
    assert_eq!((compress["time"].as_i64(), compress["scroll"].as_i64()), (Some(40), Some(80)));
    assert_eq!(find(&compress["langs"], "lang", "ru")["visitors"], 2);
    assert_eq!(find(&compress["langs"], "lang", "en")["visitors"], 1);
    assert_eq!(v["pages"][0]["page"], "/compress-pdf/", "the most visited first");
    assert_eq!(v["titles"]["/compress-pdf/"], "Compress PDF");
    assert_eq!(v["origin"], "https://tools.example.com");
    assert_eq!(find(&v["languages"], "code", "ru")["prefix"], "/ru");
    assert_eq!(find(&v["missing"], "path", "/nope/")["pageviews"], 1);
    assert!(v["pages"].as_array().unwrap().iter().all(|p| p["page"] != "/nope/"));
    assert_eq!(find(&v["langs"], "lang", "ru")["pageviews"], 2);

    assert_eq!(find(&v["sources"], "source", "Google")["channel"], "search");
    assert_eq!(find(&v["sources"], "source", "Telegram")["channel"], "social");
    assert_eq!(find(&v["sources"], "source", "direct")["visits"], 2, "typed in, and from the site itself");
    assert_eq!(find(&v["channels"], "channel", "search")["visits"], 1);
    assert_eq!(find(&v["campaigns"], "campaign", "winter")["source"], "tg");
    assert_eq!(find(&v["devices"], "device", "phone")["visitors"], 1);
    assert_eq!(find(&v["devices"], "device", "desktop")["visitors"], 3);
    assert_eq!(find(&v["browsers"], "browser", "Safari")["visitors"], 1);
    assert_eq!(find(&v["os"], "os", "iOS")["visitors"], 1);
    assert_eq!(find(&v["events"], "name", "tool_run")["detail"], "compress");
    assert_eq!(v["events"].as_array().unwrap().len(), 1);
    assert_eq!(find(&v["entries"], "page", "/compress-pdf/")["visits"], 2);
    assert_eq!(v["live"]["visitors"], 4);
    assert!(v["geo"].is_null(), "no country database");
    let hours = v["series"].as_array().unwrap();
    assert_eq!(v["step"], "hour");
    assert_eq!(hours.iter().map(|h| h["visits"].as_i64().unwrap()).sum::<i64>(), 4);
    assert_eq!(hours.iter().map(|h| h["pageviews"].as_i64().unwrap()).sum::<i64>(), 6);

    // filters narrow everything
    let v = report(st, "page=/compress-pdf/&lang=ru").await;
    assert_eq!(v["totals"]["visitors"], 2);
    assert_eq!(v["pages"].as_array().unwrap().len(), 1);
    assert_eq!(v["pages"][0]["langs"].as_array().unwrap().len(), 1);
    assert_eq!(report(st, "source=Google").await["totals"]["visitors"], 1);
    assert_eq!(report(st, "channel=social").await["totals"]["visitors"], 1);
    assert_eq!(report(st, "device=phone").await["totals"]["pageviews"], 1);
    assert_eq!(report(st, "event=tool_run:compress").await["totals"]["visitors"], 1);
    assert_eq!(report(st, "event=tool_run:split").await["totals"]["visitors"], 0);
    assert_eq!(report(st, "campaign=winter").await["sources"][0]["source"], "Telegram");
    let v = report(st, "parts=totals").await;
    assert!(v["pages"].is_null() && v["totals"].is_object());

    // the other site, by its host
    st.stats.as_ref().unwrap().flush();
    let now = stats::now();
    let v = json_of(send(st, Req::get("tools.example.com", &format!("/admin/api/stats?site=photos.example.org&from={}&to={}", now - 60, now + 60)).auth()).await).await;
    assert_eq!(v["totals"]["visitors"], 1);
    // the report needs the key; bad periods are refused
    assert_eq!(get(st, "tools.example.com", "/admin/api/stats?site=tools").await.status(), StatusCode::UNAUTHORIZED);
    for q in ["", "site=tools&from=10&to=5", "site=tools&step=week", "site=tools&from=0&to=99999999&step=hour"] {
        let res = send(st, Req::get("tools.example.com", &format!("/admin/api/stats?{q}")).auth()).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{q}");
    }

    // the database keeps no address and no browser string
    let path = f._db.0.join("visits.sqlite");
    let c = rusqlite::Connection::open(&path).unwrap();
    let dump: Vec<String> = c
        .prepare("SELECT quote(referrer) || quote(country) || quote(device) || quote(browser) || quote(os) || quote(entry) FROM sessions")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let all = dump.join(" ");
    assert!(!all.contains("198.51") && !all.contains("Mozilla") && !all.contains("somechannel") && !all.contains("q=pdf"), "{all}");
}

/// A file left by an older counter is not taken over.
#[test]
fn old_counter_files_are_left_alone() {
    let dir = TempDir::new();
    let p = dir.0.join("stats.sqlite");
    rusqlite::Connection::open(&p).unwrap().execute_batch("CREATE TABLE hits(day TEXT, path TEXT, views INTEGER)").unwrap();
    let err = stats::Stats::open(&p, stats::geo::Source::Off, 0).err().expect("refused");
    assert!(err.contains("older counter"), "{err}");
}

/// Visits end after 30 idle minutes, go on past midnight, and one network can not flood.
#[tokio::test]
async fn visits_sessions_and_limits() {
    let f = fixture(true);
    let st = &f.st;
    let mut h = HeaderMap::new();
    h.insert(header::HOST, HeaderValue::from_static("tools.example.com"));
    h.insert(header::USER_AGENT, HeaderValue::from_static(CHROME));
    h.insert("x-forwarded-for", HeaderValue::from_static("198.51.100.7"));
    let day = 20_000 * 86_400;
    let t0 = day - 600; // 23:50 UTC
    stats::take_for_test(st, &h, None, r#"{"t":"p","u":"/"}"#, t0);
    stats::take_for_test(st, &h, None, r#"{"t":"p","u":"/"}"#, t0 + 900); // 00:05: the same visit
    stats::take_for_test(st, &h, None, r#"{"t":"p","u":"/"}"#, t0 + 900 + 1801); // after 30 idle minutes: a new one
    let s = st.stats.as_ref().unwrap();
    s.flush();
    let count = |sql: &str| s.with_read(|c| c.query_row(sql, [], |r| r.get::<_, i64>(0))).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM sessions"), 2);
    assert_eq!(count("SELECT MAX(pageviews) FROM sessions"), 2);
    assert_eq!(count("SELECT COUNT(DISTINCT visitor) FROM sessions"), 1, "the first visit kept yesterday's visitor");
    assert_eq!(count("SELECT COUNT(*) FROM salts WHERE day IN (19999, 20000)"), 2);
    assert_eq!(count("SELECT COUNT(*) FROM salts WHERE day < 19999"), 0, "only today's and yesterday's salts are kept");

    // at most 120 beacons a minute from one network to one site
    for _ in 0..150 {
        stats::take_for_test(st, &h, None, r#"{"t":"e","u":"/","n":"download","d":"x"}"#, t0 + 7200);
    }
    s.flush();
    assert_eq!(count("SELECT COUNT(*) FROM hits WHERE kind = 1"), 120);
}


/// `cargo test --release bench_report -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_report() {
    let dir = TempDir::new();
    let s = stats::Stats::open(&dir.0.join("visits.sqlite"), stats::geo::Source::Off, 0).unwrap();
    let now = stats::now();
    let c = rusqlite::Connection::open(dir.0.join("visits.sqlite")).unwrap();
    let t = std::time::Instant::now();
    c.execute_batch(&format!(
        "BEGIN;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 300000)
         INSERT INTO sessions (id, site, visitor, started, ended, pageviews, events, engaged, entry, entry_lang, exit, exit_lang, referrer, utm_source, utm_medium, utm_campaign, country, device, browser, os, actions) SELECT i, 'tools', i % 120000, {now} - (i * 8640) % 2592000, {now} - (i * 8640) % 2592000 + 60, 1 + i % 4, i % 3, i % 200,
           '/p' || (i % 40) || '/', 'ru', '/p' || (i % 37) || '/', 'en',
           CASE i % 5 WHEN 0 THEN '' WHEN 1 THEN 'www.google.com' WHEN 2 THEN 'yandex.ru' WHEN 3 THEN 't.me' ELSE 'example' || (i % 50) || '.org' END,
           '', '', '', CASE i % 4 WHEN 0 THEN 'RU' WHEN 1 THEN 'DE' ELSE 'US' END, CASE i % 3 WHEN 0 THEN 'phone' ELSE 'desktop' END, 'Chrome', 'Windows',
           CASE WHEN i % 3 = 0 THEN 'tool_run' ELSE '' END FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000000)
         INSERT INTO hits (id, session, visitor, site, ts, kind, page, lang, name, detail, engaged, scroll)
           SELECT i, 1 + i % 300000, (1 + i % 300000) % 120000, 'tools', {now} - (i * 2592) % 2592000, CASE WHEN i % 10 = 0 THEN 1 ELSE 0 END,
           '/p' || (i % 60) || '/', CASE i % 6 WHEN 0 THEN 'en' WHEN 1 THEN 'ru' WHEN 2 THEN 'de' WHEN 3 THEN 'es' WHEN 4 THEN 'fr' ELSE 'it' END,
           CASE WHEN i % 10 = 0 THEN 'tool_run' ELSE '' END, CASE WHEN i % 10 = 0 THEN 'compress' ELSE '' END, i % 90, i % 100 FROM n;
         COMMIT; ANALYZE;"
    ))
    .unwrap();
    eprintln!("filled in {:?}", t.elapsed());
    let mut q = BTreeMap::new();
    q.insert("site".to_owned(), "tools".to_owned());
    q.insert("from".to_owned(), (now - 30 * 86_400).to_string());
    q.insert("to".to_owned(), now.to_string());
    q.insert("tz".to_owned(), "180".to_owned());
    q.insert("zone".to_owned(), "Europe/Berlin".to_owned());
    // a third of the visits did it: their target actions are looked up by visit
    q.insert("goal".to_owned(), "tool_run".to_owned());
    for extra in [None, Some(("page", "/p7/")), Some(("country", "DE")), Some(("source", "Google"))] {
        let mut q = q.clone();
        if let Some((k, v)) = extra {
            q.insert(k.to_owned(), v.to_owned());
        }
        let query = stats::Query::parse(&q, now).unwrap();
        let t = std::time::Instant::now();
        let v = stats::report(&s, &query).unwrap();
        eprintln!("{extra:?}: {:?} ({} visitors)", t.elapsed(), v["totals"]["visitors"]);
    }
}

/// Visitors with a number from the browser: new or returning, and their target actions.
#[tokio::test]
async fn visitor_numbers_and_target_actions() {
    let f = fixture(true);
    let st = &f.st;
    let headers = |ip: &'static str| {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("tools.example.com"));
        h.insert(header::USER_AGENT, HeaderValue::from_static(CHROME));
        h.insert("x-forwarded-for", HeaderValue::from_static(ip));
        h
    };
    let t0 = stats::now() - 6 * 3600;
    let (x, y, z) = (headers("198.51.100.1"), headers("198.51.100.2"), headers("192.0.2.3"));
    // X: first visit with a download, back an hour later from another network
    stats::take_for_test(st, &x, None, r#"{"t":"p","u":"/","v":"visitor-x-0001"}"#, t0);
    stats::take_for_test(st, &x, None, r#"{"t":"e","u":"/","n":"download","d":"compress:pdf","v":"visitor-x-0001"}"#, t0 + 10);
    stats::take_for_test(st, &headers("203.0.113.50"), None, r#"{"t":"p","u":"/","v":"visitor-x-0001"}"#, t0 + 3600);
    // Y: one visit, opens the tool only
    stats::take_for_test(st, &y, None, r#"{"t":"p","u":"/","v":"visitor-y-0002"}"#, t0 + 100);
    stats::take_for_test(st, &y, None, r#"{"t":"e","u":"/","n":"tool_run","d":"compress","v":"visitor-y-0002"}"#, t0 + 110);
    // Z: no number (storage blocked), and a number that is not one
    stats::take_for_test(st, &z, None, r#"{"t":"p","u":"/"}"#, t0 + 200);
    stats::take_for_test(st, &headers("203.0.113.200"), None, r#"{"t":"p","u":"/","v":"bad id!"}"#, t0 + 300);
    st.stats.as_ref().unwrap().flush();

    let report = |q: &str| {
        let st = st.clone();
        let path = format!("/admin/api/stats?site=tools&from={}&to={}&{q}", t0 - 60, t0 + 7200);
        async move { json_of(send(&st, Req::get("tools.example.com", &path).auth()).await).await }
    };
    let v = report("").await;
    let t = &v["totals"];
    assert_eq!((t["visits"].as_i64(), t["visitors"].as_i64()), (Some(5), Some(4)), "X is one visitor over two visits: {t}");
    assert_eq!((t["newVisitors"].as_i64(), t["returningVisitors"].as_i64()), (Some(2), Some(1)));
    assert_eq!((t["goals"].as_i64(), t["converted"].as_i64()), (Some(1), Some(1)), "a download is the target action");
    assert!((t["conversion"].as_f64().unwrap() - 0.2).abs() < 1e-9);
    assert_eq!(v["goal"], "download");
    assert_eq!(find(&v["visitorTypes"], "type", "new")["visits"], 2);
    assert_eq!(find(&v["visitorTypes"], "type", "returning")["visits"], 1);
    assert_eq!(find(&v["visitorTypes"], "type", "unknown")["visits"], 2);
    assert_eq!(find(&v["visitorTypes"], "type", "new")["converted"], 1);
    assert_eq!(find(&v["pages"], "page", "/")["goals"], 1, "the action is counted on its page");
    assert_eq!(find(&find(&v["pages"], "page", "/")["langs"], "lang", "en")["goals"], 1);
    assert_eq!(find(&v["langs"], "lang", "en")["goals"], 1);
    assert_eq!(find(&v["sources"], "source", "direct")["converted"], 1);
    assert_eq!(v["series"].as_array().unwrap().iter().map(|b| b["goals"].as_i64().unwrap()).sum::<i64>(), 1);
    // another target action, and only returning visitors
    assert_eq!(report("goal=tool_run").await["totals"]["converted"], 1);
    let r = report("visitor=returning").await;
    assert_eq!((r["totals"]["visits"].as_i64(), r["totals"]["visitors"].as_i64()), (Some(1), Some(1)));
    assert_eq!(report("visitor=new").await["totals"]["visits"], 2);
    // the number itself is not stored, only its hash
    let c = rusqlite::Connection::open(f._db.0.join("visits.sqlite")).unwrap();
    let n: i64 = c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
    let dump: String = c.query_row("SELECT group_concat(quote(id)) FROM users", [], |r| r.get(0)).unwrap();
    assert!(!dump.contains("visitor-x"));
    let visits: i64 = c.query_row("SELECT MAX(visits) FROM users", [], |r| r.get(0)).unwrap();
    assert_eq!(visits, 2);
}

/// A period's target actions are those of its visits (as its conversion is), and its days are
/// the reader's, also when summer time begins.
#[tokio::test]
async fn goals_go_with_their_visits_and_days_with_the_zone() {
    let f = fixture(true);
    let st = &f.st;
    let headers = |ip: &'static str| {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("tools.example.com"));
        h.insert(header::USER_AGENT, HeaderValue::from_static(CHROME));
        h.insert("x-forwarded-for", HeaderValue::from_static(ip));
        h
    };
    let take = |ip: &'static str, beacon: &str, at: i64| stats::take_for_test(st, &headers(ip), None, beacon, at);
    // 2026-03-29 00:00 UTC; Berlin goes to summer time at 01:00 UTC that night
    let d = 1_774_742_400;
    // A came at 23:55 and downloaded at 00:10, on another page
    take("198.51.100.1", r#"{"t":"p","u":"/"}"#, d - 300);
    take("198.51.100.1", r#"{"t":"e","u":"/guides/","n":"download","d":"x"}"#, d + 600);
    // B came the next day and downloaded nothing
    take("198.51.100.2", r#"{"t":"p","u":"/"}"#, d + 3600);
    // C came on the first page, went on to another, downloaded there
    take("198.51.100.3", r#"{"t":"p","u":"/"}"#, d + 7200);
    take("198.51.100.3", r#"{"t":"p","u":"/guides/"}"#, d + 7300);
    take("198.51.100.3", r#"{"t":"e","u":"/guides/","n":"download","d":"x"}"#, d + 7400);
    // D came at 22:30 UTC on the 29th: 00:30 on the 30th in Berlin
    take("198.51.100.4", r#"{"t":"p","u":"/"}"#, d + 86_400 - 5400);
    st.stats.as_ref().unwrap().flush();
    let report = |from: i64, to: i64, q: &str| {
        let st = st.clone();
        let path = format!("/admin/api/stats?site=tools&from={from}&to={to}&{q}");
        async move { json_of(send(&st, Req::get("tools.example.com", &path).auth()).await).await }
    };
    let pair = |t: &Value| (t["goals"].as_i64().unwrap(), t["converted"].as_i64().unwrap());

    // the day A came: A's download counts there, though it was done after midnight
    let before = report(d - 86_400, d, "tz=0&parts=totals").await;
    assert_eq!((before["totals"]["visits"].as_i64(), pair(&before["totals"])), (Some(1), (1, 1)));
    // the next day: one target action of the visit that did it, never more visits with one than
    // target actions
    let day = report(d, d + 86_400, "tz=0&parts=totals,series").await;
    assert_eq!((day["totals"]["visits"].as_i64(), pair(&day["totals"])), (Some(3), (1, 1)));
    assert_eq!(day["previous"]["goals"], 1, "the day before, compared, the same way");
    // the visits that saw the first page: their target actions, wherever they were done
    let page = report(d, d + 86_400, "tz=0&page=/&parts=totals").await;
    assert_eq!((page["totals"]["visits"].as_i64(), pair(&page["totals"])), (Some(3), (1, 1)));
    assert!((page["totals"]["pagesPerVisit"].as_f64().unwrap() - 4.0 / 3.0).abs() < 1e-9, "the pages of those visits: {}", page["totals"]);

    // days in Berlin around the change: midnights at 23:00 UTC, then at 22:00 UTC
    let berlin = report(d - 86_400 - 3600, d + 86_400 + 79_200, "zone=Europe/Berlin&tz=60&step=day&parts=totals,series").await;
    let points: Vec<(i64, i64)> = berlin["series"].as_array().unwrap().iter().map(|b| (b["t"].as_i64().unwrap(), b["visits"].as_i64().unwrap())).collect();
    assert_eq!(points, [(d - 86_400 - 3600, 0), (d - 3600, 3), (d + 86_400 - 7200, 1)], "D is the 30th's: {points:?}");
    // with one offset for all the report (an older admin), D would be the 29th's
    let fixed = report(d - 86_400 - 3600, d + 86_400 + 82_800, "tz=60&step=day&parts=series").await;
    assert_eq!(fixed["series"][1]["visits"], 4, "{}", fixed["series"]);
    // a zone the server does not know: the offset
    assert_eq!(report(d - 86_400 - 3600, d + 86_400 + 82_800, "zone=Mars/Olympus&tz=60&step=day&parts=series").await["series"][1]["visits"], 4);
    // the hour summer time skips is not a point of its own
    let hours = report(d - 3600, d + 7200, "zone=Europe/Berlin&step=hour&parts=series").await;
    let t: Vec<i64> = hours["series"].as_array().unwrap().iter().map(|b| b["t"].as_i64().unwrap()).collect();
    assert_eq!(t, [d - 3600, d, d + 3600]);
}

/// Countries without any setup: the server downloads the month's country database (here from a
/// stand-in for DB-IP that has only last month's), checks it and uses it.
#[tokio::test(flavor = "multi_thread")]
async fn countries_from_a_downloaded_database() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&stats::geo::test_database("DE")).unwrap();
    let body = gz.finish().unwrap();
    let (y, m, _) = crate::dates::civil_from_days(stats::now().div_euclid(86_400));
    let last = if m == 1 { format!("{}-12", y - 1) } else { format!("{y}-{:02}", m - 1) };
    let hits = Arc::new(AtomicU32::new(0));
    let (h2, wanted) = (hits.clone(), format!("dbip-{last}.mmdb.gz"));
    let app = axum::Router::new().route(
        "/db/{name}",
        axum::routing::get(move |axum::extract::Path(name): axum::extract::Path<String>| {
            let (body, h2, wanted) = (body.clone(), h2.clone(), wanted.clone());
            async move {
                h2.fetch_add(1, Ordering::Relaxed);
                if name == wanted { (StatusCode::OK, body).into_response() } else { StatusCode::NOT_FOUND.into_response() }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let dir = TempDir::new();
    let path = dir.0.join("dbip-country-lite.mmdb");
    let f = fixture_with(true, stats::geo::Source::Auto { path: path.clone(), url: format!("http://{addr}/db/dbip-{{month}}.mmdb.gz") });
    let s = f.st.stats.as_ref().unwrap();
    for _ in 0..100 {
        if s.geo_kind().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(s.geo_kind(), Some("dbip"));
    assert!(path.is_file(), "kept for next time");
    assert!(hits.load(Ordering::Relaxed) >= 2, "this month's first, then last month's");

    assert_eq!(beacon(&f.st, "tools.example.com", "198.51.100.7", CHROME, json!({ "t": "p", "u": "/" })).await, StatusCode::NO_CONTENT);
    let v = report(&f.st, "").await;
    assert_eq!(v["geo"], "dbip");
    assert_eq!(v["countries"][0]["country"], "DE");
    assert_eq!(v["live"]["countries"][0]["country"], "DE");
}


#[path = "publish_tests.rs"]
mod publish;
