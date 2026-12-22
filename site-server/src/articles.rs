//! Article pages, list pages, sitemaps and `/_api/articles`, rendered from SQLite into the
//! site's shell templates (and `/_api/search`, answered by `search.rs`). Results are cached in memory per (site, path) and the cache is
//! dropped on any DB write and when `_site.json` or a shell changes.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fmt::Write as _,
    io::{Read as _, Write as _},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use axum::body::Bytes;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    autolink::{AutoLinks, Phrases},
    db::{self, Article},
    imagesize,
    manifest::{Language, Manifest, Person, Route, shell_path},
    markdown::{self, Ctx, LinkRef, TOOL_MARKER},
    sites::Site,
    template::{Vars, escape, vars},
};

// ---------------------------------------------------------------- cache

pub struct Page {
    pub status: u16,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    pub location: Option<String>,
    pub body: Bytes,
    /// `body` is gzipped: a page in the cache (`packed`), never an answer.
    gz: bool,
}

impl Page {
    pub fn new(status: u16, content_type: &'static str, cache_control: &'static str, body: impl Into<Bytes>) -> Self {
        Self { status, content_type, cache_control, location: None, body: body.into(), gz: false }
    }

    /// The same page for the cache: HTML is several times smaller gzipped, a sitemap (every
    /// address in every language) tens of times, and unpacking takes a fraction of what rendering does.
    fn packed(self: &Arc<Self>) -> Arc<Self> {
        if self.body.len() < 1024 {
            return self.clone();
        }
        Arc::new(Self { body: gzip(&self.body).into(), gz: true, location: self.location.clone(), ..**self })
    }

    fn unpacked(self: Arc<Self>) -> Arc<Self> {
        if !self.gz {
            return self;
        }
        Arc::new(Self { body: gunzip(&self.body).into(), gz: false, location: self.location.clone(), ..*self })
    }

    fn html(body: String) -> Self {
        Self::new(200, HTML, "no-cache", body)
    }

    pub fn redirect(to: String) -> Self {
        Self { location: Some(to), ..Self::new(301, TEXT, "no-cache", Bytes::new()) }
    }
}

/// For what is kept in memory (writing to memory does not fail).
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(bytes).and_then(|()| z.finish()).map(|mut v| {
        v.shrink_to_fit();
        v
    }).expect("gzip to memory")
}

/// What `gzip` made.
pub fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes).read_to_end(&mut out).expect("gzipped by this program");
    out
}

const HTML: &str = "text/html; charset=utf-8";
const TEXT: &str = "text/plain; charset=utf-8";
const XML: &str = "application/xml; charset=utf-8";
const JSON: &str = "application/json; charset=utf-8";

/// Rendered answers, cleared together on any write. Each read takes [`PageCache::generation`]
/// before it touches the DB and hands it to `put`: a write and its `clear` that land between the
/// read and the `put` would otherwise leave the answer from before the write cached for ever.
pub struct PageCache {
    pages: Fifo,
    api: Fifo,
    /// The search's prepared texts per site and language, dropped with the pages.
    corpora: Mutex<Recent<Vec<crate::search::Doc>>>,
    /// The articles' phrases for the automatic links per site and language, dropped with the pages.
    phrases: Mutex<Recent<Phrases>>,
    /// Held while texts are prepared: one language at a time, once.
    preparing: Mutex<()>,
    generation: AtomicU64,
}

type Corpus = Arc<Vec<crate::search::Doc>>;

/// What was prepared for the languages used last, within a byte budget (the last one whatever its
/// size): a big site has more of it than the server has memory, and preparing it again takes a
/// fraction of a second.
struct Recent<T> {
    cap: usize,
    /// The one used last at the end.
    kept: Vec<Kept<T>>,
}

struct Kept<T> {
    key: String,
    value: Arc<T>,
    bytes: usize,
    used: Instant,
}

/// What was prepared for a language is let go when nobody has needed it for this long.
const IDLE: Duration = Duration::from_secs(600);

impl<T> Recent<T> {
    fn new(cap: usize) -> Mutex<Self> {
        Mutex::new(Self { cap, kept: Vec::new() })
    }

    fn get(&mut self, key: &str) -> Option<Arc<T>> {
        let i = self.kept.iter().position(|k| k.key == key)?;
        let mut k = self.kept.remove(i);
        k.used = Instant::now();
        let value = k.value.clone();
        self.kept.push(k);
        Some(value)
    }

    fn put(&mut self, key: &str, value: Arc<T>, bytes: usize) {
        self.kept.retain(|k| k.key != key);
        self.kept.push(Kept { key: key.to_owned(), value, bytes, used: Instant::now() });
        while self.kept.len() > 1 && self.kept.iter().map(|k| k.bytes).sum::<usize>() > self.cap {
            self.kept.remove(0);
        }
    }

    fn drop_idle(&mut self, now: Instant) -> bool {
        let before = self.kept.len();
        self.kept.retain(|k| now.saturating_duration_since(k.used) < IDLE);
        self.kept.len() < before
    }
}

/// Which budget an answer is kept in.
#[derive(Clone, Copy)]
pub enum Shelf {
    /// Article and list pages and sitemaps: one per address.
    Pages,
    /// `/_api/*` answers: one per query string, so a burst of them must not push the pages out.
    Api,
}

/// Answers first-in first-out within a byte budget.
struct Fifo {
    cap: usize,
    inner: Mutex<CacheInner>,
}

#[derive(Default)]
struct CacheInner {
    map: HashMap<String, Arc<Page>>,
    order: VecDeque<String>,
    bytes: usize,
}

impl Fifo {
    fn new(cap: usize) -> Self {
        Self { cap, inner: Mutex::default() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CacheInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `fresh` is asked under the lock, so a `clear` either comes after the insert (and drops it)
    /// or is seen by `fresh`.
    fn put(&self, key: String, page: Arc<Page>, fresh: impl FnOnce() -> bool) {
        let size = page.body.len() + key.len() + 64;
        if size > self.cap / 4 {
            return;
        }
        let mut c = self.lock();
        if !fresh() {
            return;
        }
        if let Some(old) = c.map.insert(key.clone(), page) {
            c.bytes -= old.body.len() + key.len() + 64;
        } else {
            c.order.push_back(key);
        }
        c.bytes += size;
        while c.bytes > self.cap {
            let Some(k) = c.order.pop_front() else { break };
            if let Some(p) = c.map.remove(&k) {
                c.bytes -= p.body.len() + k.len() + 64;
            }
        }
    }
}

impl PageCache {
    /// `cap_bytes` for the answers: an eighth for the API's, the rest for the pages; and as much
    /// again for the search's texts, and half of that for the automatic links' phrases.
    pub fn new(cap_bytes: usize) -> Self {
        let api = cap_bytes / 8;
        Self { pages: Fifo::new(cap_bytes - api), api: Fifo::new(api), corpora: Recent::new(cap_bytes), phrases: Recent::new(cap_bytes / 2), preparing: Mutex::default(), generation: AtomicU64::new(0) }
    }

    fn shelf(&self, shelf: Shelf) -> &Fifo {
        match shelf {
            Shelf::Pages => &self.pages,
            Shelf::Api => &self.api,
        }
    }

    /// Take it before reading what will be cached, and pass it to `put`.
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub(crate) fn get(&self, shelf: Shelf, key: &str) -> Option<Arc<Page>> {
        let page = self.shelf(shelf).lock().map.get(key).cloned()?;
        Some(page.unpacked())
    }

    /// Keeps `page` unless the cache was cleared after `generation` was taken.
    pub(crate) fn put(&self, shelf: Shelf, key: String, page: Arc<Page>, generation: u64) {
        self.shelf(shelf).put(key, page.packed(), || self.generation() == generation);
    }

    pub fn clear(&self) {
        // first the generation, then the maps: see `Fifo::put`
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.pages.lock() = CacheInner::default();
        *self.api.lock() = CacheInner::default();
        self.corpora().kept.clear();
        self.phrases().kept.clear();
    }

    /// Lets go of what was prepared for languages not used for a while; whether there was any.
    pub fn drop_idle(&self, now: Instant) -> bool {
        let corpora = self.corpora().drop_idle(now);
        self.phrases().drop_idle(now) || corpora
    }

    fn corpora(&self) -> std::sync::MutexGuard<'_, Recent<Vec<crate::search::Doc>>> {
        self.corpora.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn phrases(&self) -> std::sync::MutexGuard<'_, Recent<Phrases>> {
        self.phrases.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The phrases of a site's articles in a language. Called with the DB's lock held, so they
    /// are made once.
    fn link_phrases(&self, c: &Connection, m: &Manifest, lang: &str, generation: u64) -> rusqlite::Result<Arc<Phrases>> {
        let key = format!("{}\0{lang}", m.id);
        if let Some(p) = self.phrases().get(&key) {
            return Ok(p);
        }
        let rows = db::link_phrases(c, &m.id, lang)?;
        let made = Arc::new(Phrases::new(rows.iter().filter_map(|(kind, slug, keywords)| Some((m.article_path(kind, slug, lang)?, keywords.as_str())))));
        let mut kept = self.phrases();
        if self.generation() == generation {
            kept.put(&key, made.clone(), made.bytes());
        }
        Ok(made)
    }

    /// The search's texts for `key`, made by `make` when they are not kept (and kept only if no
    /// `clear` came after `generation`).
    pub(crate) fn corpus<E>(&self, key: &str, generation: u64, make: impl FnOnce() -> Result<Corpus, E>) -> Result<Corpus, E> {
        if let Some(c) = self.corpora().get(key) {
            return Ok(c);
        }
        let _one = self.preparing.lock().unwrap_or_else(|e| e.into_inner());
        // made by another request meanwhile
        if let Some(c) = self.corpora().get(key) {
            return Ok(c);
        }
        let made = make()?;
        let mut corpora = self.corpora();
        if self.generation() == generation {
            let bytes = made.iter().map(crate::search::Doc::bytes).sum();
            corpora.put(key, made.clone(), bytes);
        }
        Ok(made)
    }

    #[cfg(test)]
    pub fn len(&self, shelf: Shelf) -> usize {
        self.shelf(shelf).lock().map.len()
    }
}

// ---------------------------------------------------------------- entry point

pub enum Answer {
    Page(Arc<Page>),
    /// Not an article route (or nothing there): serve the static build, then `gone`, then 404.
    Pass,
}

/// What an address asks of the DB.
enum Want {
    SitemapIndex,
    Sitemap(usize),
    Articles,
    List { lang: String, kind: String, page: i64 },
    Article { lang: String, kind: String, slug: String, canonical: bool },
}

/// Blocking: DB and template work. Drafts are not shown here (the admin's signed previews are).
pub fn answer(st: &AppState, site_idx: usize, m: &Manifest, path: &str, query: &str) -> Answer {
    let site = &st.sites[site_idx];
    if path == "/_api/search" {
        crate::schedule::catch_up(st);
        return crate::search::answer(st, site_idx, m, query);
    }
    // the address alone says whether the DB is needed: the build's own files (most requests)
    // never wait for its lock
    let want = if path == "/sitemap.xml" {
        Want::SitemapIndex
    } else if let Some(num) = path.strip_prefix("/sitemap-articles-").and_then(|r| r.strip_suffix(".xml")) {
        match num.parse::<usize>() {
            Ok(n) if n.to_string() == num => Want::Sitemap(n),
            _ => return Answer::Pass,
        }
    } else if path == "/_api/articles" {
        Want::Articles
    } else {
        match m.route(path) {
            None => return Answer::Pass,
            // made from the address: nothing to read and nothing worth a place in the cache
            Some(Route::Redirect(to)) => return Answer::Page(Arc::new(Page::redirect(to))),
            Some(Route::List { lang, kind, page }) => Want::List { lang, kind, page },
            Some(Route::Article { lang, kind, slug, canonical }) => Want::Article { lang, kind, slug, canonical },
        }
    };
    // a scheduled article whose time has come is out before anything is read (after the address
    // is known: the build's files and redirects do not wait for this either)
    crate::schedule::catch_up(st);
    let (shelf, key) = match want {
        Want::Articles => (Shelf::Api, format!("{site_idx}\0{path}?{query}")),
        _ => (Shelf::Pages, format!("{site_idx}\0{path}")),
    };
    if let Some(p) = st.pages.get(shelf, &key) {
        return Answer::Page(p);
    }
    let generation = st.pages.generation();
    let result = st.db.with(|c| {
        // made while this request waited for the DB: a burst of them makes it once
        if let Some(p) = st.pages.get(shelf, &key) {
            return Ok(Some(p));
        }
        let page = match want {
            Want::SitemapIndex => Some(sitemap_index(c, site, m)?),
            Want::Sitemap(n) => sitemap(c, m, n)?,
            Want::Articles => Some(api_articles(c, m, query)?),
            Want::List { lang, kind, page } => render_list(c, site, m, &lang, &kind, page)?.map(Page::html),
            Want::Article { lang, kind, slug, canonical } => match db::article(c, &m.id, &kind, &slug)? {
                Some(a) if a.is_published() => {
                    if canonical {
                        render_article(c, (&st.pages, generation), site, m, &lang, &a, false)?.map(Page::html)
                    } else if db::text(c, a.id, &lang)?.is_some() {
                        Some(Page::redirect(format!("{path}/")))
                    } else {
                        None
                    }
                }
                _ => None,
            },
        };
        let page = page.map(Arc::new);
        if let Some(p) = &page {
            st.pages.put(shelf, key.clone(), p.clone(), generation);
        }
        Ok(page)
    });
    match result {
        Ok(Some(page)) => Answer::Page(page),
        Ok(None) => Answer::Pass,
        Err(e) => {
            eprintln!("render error for {path}: {e}");
            Answer::Pass
        }
    }
}

/// `/admin/preview/<id>/<lang>`: the article in that language whatever its status.
pub fn preview(st: &AppState, id: i64, lang: &str) -> Result<Option<String>, String> {
    let generation = st.pages.generation();
    st.db
        .with(|c| {
            let Some(a) = db::article_by_id(c, id)? else { return Ok(None) };
            let Some((site, m)) = st.site_by_manifest_id(&a.site) else { return Ok(None) };
            if m.lang(lang).is_none() {
                return Ok(None);
            }
            render_article(c, (&st.pages, generation), site, &m, lang, &a, true)
        })
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- article

#[derive(Deserialize, Serialize, Clone)]
pub struct Faq {
    pub q: String,
    pub a: String,
}

pub fn parse_faq(raw: &str) -> Vec<Faq> {
    serde_json::from_str::<Vec<Faq>>(raw).unwrap_or_default()
}

fn markdown_ctx<'a>(
    c: &'a Connection,
    m: &'a Manifest,
    kind: &'a str,
    lang: &'a str,
) -> impl Fn(LinkRef) -> Option<String> + 'a {
    move |r| match r {
        LinkRef::Tool(id) => m.tool_path(id, lang),
        LinkRef::Article(slug) => {
            let a = db::article(c, &m.id, kind, slug).ok()??;
            if !a.is_published() {
                return None;
            }
            for l in [lang, m.default_lang.as_str()] {
                if db::text(c, a.id, l).ok()?.is_some() {
                    return m.article_path(kind, slug, l);
                }
            }
            None
        }
    }
}

/// Characters of a page title search results show whole; the site's name is added when it fits.
pub const TITLE_MAX: usize = 60;

fn render_article(
    c: &Connection,
    (pages, generation): (&PageCache, u64),
    site: &Site,
    m: &Manifest,
    lang: &str,
    a: &Article,
    draft: bool,
) -> rusqlite::Result<Option<String>> {
    let Some(language) = m.lang(lang) else { return Ok(None) };
    let Some(text) = db::text(c, a.id, lang)? else { return Ok(None) };
    let Some(shell) = site.shells.get(&shell_path(&site.dir, m, lang, "article")) else { return Ok(None) };
    let Some(path) = m.article_path(&a.kind, &a.slug, lang) else { return Ok(None) };
    let url = m.url(&path);

    let resolve = markdown_ctx(c, m, &a.kind, lang);
    let image_size = |src: &str| imagesize::local_file(&site.dir, &m.origin, src).and_then(|p| imagesize::of_file(&p));
    // the other published articles' search phrases, as links (in a draft's preview too)
    let auto_links = if m.auto_links > 0 {
        Some(AutoLinks::new(m.auto_links, &path, &text.keywords, pages.link_phrases(c, m, lang, generation)?))
    } else {
        None
    };
    let ctx = Ctx {
        tool_slot: a.tool.is_some(),
        resolve: &resolve,
        origin: &m.origin,
        image_size: &image_size,
        auto_links: auto_links.as_ref(),
    };
    let body = markdown::render(&text.body, &ctx);
    let has_marker = body.html.contains(TOOL_MARKER);
    let faq_ctx = Ctx { tool_slot: false, auto_links: None, ..ctx };
    let faq: Vec<(String, String)> =
        parse_faq(&text.faq).into_iter().map(|f| (f.q, markdown::render(&f.a, &faq_ctx).html)).collect();

    // languages with a text, in the site's order
    let metas = db::text_meta(c, &[a.id])?;
    let has: Vec<&Language> = m.languages.iter().filter(|l| metas.iter().any(|(_, t)| t.lang == l.code)).collect();
    let list = m.list_path(&a.kind, lang, 1).unwrap_or_else(|| m.home_path(lang));
    let list_title = list_title(site, m, &a.kind, lang).0;

    let mut head = String::new();
    let title = text.title.trim();
    // like the sites' own pages: "Title | Site" when that fits in what search results show
    let branded = format!("{title} | {}", m.name);
    let page_title = if branded.chars().count() <= TITLE_MAX { branded.as_str() } else { title };
    let _ = write!(head, "<title>{}</title>\n<meta name=\"description\" content=\"{}\">\n", escape(page_title), escape(&text.description));
    head.push_str(if draft {
        "<meta name=\"robots\" content=\"noindex, nofollow\">\n"
    } else {
        "<meta name=\"robots\" content=\"index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1\">\n"
    });
    let _ = writeln!(head, "<link rel=\"canonical\" href=\"{}\">", escape(&url));
    if !draft {
        for l in &has {
            if let Some(p) = m.article_path(&a.kind, &a.slug, &l.code) {
                let _ = writeln!(head, "<link rel=\"alternate\" hreflang=\"{}\" href=\"{}\">", escape(l.hreflang()), escape(&m.url(&p)));
            }
        }
        if has.iter().any(|l| l.code == m.default_lang)
            && let Some(p) = m.article_path(&a.kind, &a.slug, &m.default_lang)
        {
            let _ = writeln!(head, "<link rel=\"alternate\" hreflang=\"x-default\" href=\"{}\">", escape(&m.url(&p)));
        }
    }
    let date = a.date();
    og(&mut head, m, language, "article", title, &text.description, &url);
    // the picture shared links show: the article's first one, else the site's
    let cover = body
        .images
        .iter()
        .find(|i| !i.src.starts_with("//") && (i.src.starts_with('/') || i.src.starts_with(&m.origin)))
        .map(|i| (i.src.clone(), i.alt.clone(), i.size))
        .or_else(|| m.og_image(lang).map(|p| (p.clone(), String::new(), image_size(&p))));
    if let Some((src, alt, size)) = &cover {
        let alt = if alt.is_empty() { text.h1.as_str() } else { alt.as_str() };
        og_image(&mut head, &m.absolute(src), alt, *size);
    }
    let _ = write!(
        head,
        "<meta property=\"article:published_time\" content=\"{}\">\n<meta property=\"article:modified_time\" content=\"{}\">\n",
        escape(date),
        escape(&text.updated)
    );
    let mut org = serde_json::json!({ "@type": "Organization", "name": m.name, "url": format!("{}/", m.origin) });
    if let Some(logo) = &m.logo {
        let mut l = serde_json::json!({ "@type": "ImageObject", "url": m.absolute(logo) });
        if let Some((w, h)) = image_size(logo) {
            l["width"] = w.into();
            l["height"] = h.into();
        }
        org["logo"] = l;
    }
    // every picture of the article on this site, else the site's one
    let mut images: Vec<String> = Vec::new();
    for i in &body.images {
        let u = m.absolute(&i.src);
        if u.starts_with(&m.origin) && !images.contains(&u) {
            images.push(u);
        }
    }
    if images.is_empty()
        && let Some((src, ..)) = &cover
    {
        images.push(m.absolute(src));
    }
    // the person who writes the site's articles, else the site itself; and who checked them
    let author = m.author.as_ref().map_or_else(|| org.clone(), |p| person_ld(m, p, lang));
    let mut page = serde_json::json!({ "@type": "WebPage", "@id": url });
    if let Some(r) = &m.reviewer {
        page["reviewedBy"] = person_ld(m, r, lang);
    }
    let mut posting = serde_json::json!({
        "@type": "BlogPosting", "headline": text.h1, "name": title, "description": text.description,
        "datePublished": date, "dateModified": text.updated, "inLanguage": language.hreflang(),
        "url": url, "mainEntityOfPage": page, "author": author, "publisher": org,
        "wordCount": body.words.round() as u64,
    });
    if !images.is_empty() {
        posting["image"] = images.into();
    }
    if !text.keywords.trim().is_empty() {
        posting["keywords"] = text.keywords.trim().into();
    }
    if let Some(list_name) = Some(&list_title).filter(|t| !t.is_empty()) {
        posting["articleSection"] = list_name.as_str().into();
    }
    let mut graph = vec![
        posting,
        serde_json::json!({
            "@type": "BreadcrumbList",
            "itemListElement": [
                { "@type": "ListItem", "position": 1, "name": m.name, "item": m.url(&m.home_path(lang)) },
                { "@type": "ListItem", "position": 2, "name": list_title, "item": m.url(&list) },
                { "@type": "ListItem", "position": 3, "name": text.h1, "item": url },
            ],
        }),
    ];
    if !faq.is_empty() {
        graph.push(serde_json::json!({
            "@type": "FAQPage",
            "mainEntity": faq.iter().map(|(q, a)| serde_json::json!({
                "@type": "Question", "name": q, "acceptedAnswer": { "@type": "Answer", "text": a }
            })).collect::<Vec<_>>(),
        }));
    }
    json_ld(&mut head, serde_json::json!({ "@context": "https://schema.org", "@graph": graph }));

    let mut v = Vars::new();
    v.set("head", head)
        .set("h1", text.h1.clone())
        .set("lead", text.lead.clone())
        .set("description", text.description.clone())
        .set("title", title)
        .set("date", date)
        .set("updated", text.updated.clone())
        .set("minutes", markdown::minutes(body.words).to_string())
        .set("body", body.html)
        .set("tool", a.tool.clone().unwrap_or_default())
        .set("type", a.kind.clone())
        .set("lang", lang)
        .set("list", list)
        .flag("draft", draft);
    if body.toc.len() > 2 {
        v.list("toc", body.toc.into_iter().map(|(id, text)| vars([("id", id), ("text", text)])).collect());
    }
    v.list("faq", faq.into_iter().map(|(q, a)| vars([("q", q), ("a", a)])).collect());
    let related = db::list_page(c, &m.id, lang, &db::ListQuery { kind: Some(&a.kind), exclude: Some(a.id), ..Default::default() }, 3, 0)?;
    v.list(
        "related",
        related
            .into_iter()
            .filter_map(|r| {
                Some(vars([
                    ("href", m.article_path(&r.kind, &r.slug, lang)?),
                    ("title", r.title),
                    ("description", r.description),
                    ("tool", r.tool.unwrap_or_default()),
                ]))
            })
            .collect(),
    );
    v.list(
        "langs",
        m.languages
            .iter()
            .map(|l| {
                let href = if has.iter().any(|h| h.code == l.code) {
                    m.article_path(&a.kind, &a.slug, &l.code)
                } else {
                    m.list_path(&a.kind, &l.code, 1)
                };
                lang_item(l, href.unwrap_or_else(|| m.home_path(&l.code)), l.code == lang)
            })
            .collect(),
    );

    // the tool slot goes where the body has `{{tool}}`, else it stays where the shell has it
    let out = shell.render(&v);
    let slot = out.cuts.get("tool-slot").cloned().unwrap_or_default();
    let html = match (&a.tool, has_marker) {
        (Some(_), true) => out.finish(&[]).replacen(TOOL_MARKER, &slot, 1),
        (Some(_), false) => out.finish(&["tool-slot"]),
        (None, _) => out.finish(&[]),
    };
    Ok(Some(html.replace(TOOL_MARKER, "")))
}

fn lang_item(l: &Language, href: String, current: bool) -> Vars {
    vars([
        ("code", l.code.clone()),
        ("name", l.name.clone()),
        ("hreflang", l.hreflang().to_owned()),
        ("href", href),
        ("current", if current { "true" } else { "false" }.to_owned()),
    ])
}

fn og(head: &mut String, m: &Manifest, l: &Language, kind: &str, title: &str, description: &str, url: &str) {
    let _ = write!(
        head,
        "<meta property=\"og:type\" content=\"{kind}\">\n<meta property=\"og:site_name\" content=\"{}\">\n\
         <meta property=\"og:title\" content=\"{}\">\n<meta property=\"og:description\" content=\"{}\">\n\
         <meta property=\"og:url\" content=\"{}\">\n<meta property=\"og:locale\" content=\"{}\">\n\
         <meta name=\"twitter:card\" content=\"summary_large_image\">\n<meta name=\"twitter:title\" content=\"{}\">\n\
         <meta name=\"twitter:description\" content=\"{}\">\n",
        escape(&m.name),
        escape(title),
        escape(description),
        escape(url),
        escape(&l.hreflang().replace('-', "_")),
        escape(title),
        escape(description),
    );
}

/// The picture shared links show, with its text and size when known.
fn og_image(head: &mut String, url: &str, alt: &str, size: Option<(u32, u32)>) {
    let _ = write!(
        head,
        "<meta property=\"og:image\" content=\"{0}\">\n<meta property=\"og:image:alt\" content=\"{1}\">\n\
         <meta name=\"twitter:image\" content=\"{0}\">\n<meta name=\"twitter:image:alt\" content=\"{1}\">\n",
        escape(url),
        escape(alt),
    );
    if let Some((w, h)) = size {
        let _ = write!(head, "<meta property=\"og:image:width\" content=\"{w}\">\n<meta property=\"og:image:height\" content=\"{h}\">\n");
    }
}

/// A person in structured data: the name, their page, who they are in the page's language (else
/// the site's), their photo and their profiles elsewhere.
fn person_ld(m: &Manifest, p: &Person, lang: &str) -> serde_json::Value {
    let mut v = serde_json::json!({ "@type": "Person", "name": p.name });
    if !p.url.is_empty() {
        v["url"] = m.absolute(&p.url).into();
    }
    if let Some(d) = p.description(lang, &m.default_lang) {
        v["description"] = d.into();
    }
    if !p.image.is_empty() {
        v["image"] = m.absolute(&p.image).into();
    }
    if !p.same_as.is_empty() {
        v["sameAs"] = p.same_as.clone().into();
    }
    v
}

/// JSON-LD with `<`, `>` and `&` escaped so the text cannot close the script element.
fn json_ld(head: &mut String, value: serde_json::Value) {
    let json = value.to_string().replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026");
    let _ = writeln!(head, "<script type=\"application/ld+json\">{json}</script>");
}

/// Text of a shell snippet: tags dropped, the common entities decoded.
fn snippet_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&").trim().to_owned()
}

/// First text between `start` and `end`.
fn find_between<'a>(html: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = html.find(start)? + start.len();
    Some(&html[i..i + html[i..].find(end)?])
}

/// `(title, description)` of a type's list page in `lang`: from `_site.json`, else the list shell's
/// `title-<type>`/`description-<type>` snippets, else the shell's own `<title>`/description, else
/// the static page at that address, else the type name. Then what `<head>` must add because the
/// shell has no `<title>` or description of its own: the shell's search title in the page's
/// language (`title-<type>`), else the title.
fn list_title(site: &Site, m: &Manifest, kind: &str, lang: &str) -> (String, String, Option<String>, Option<String>) {
    let t = m.articles.get(kind);
    // the manifest's name in this very language first; its default-language name only after the
    // shell's own (translated) one, so a Russian page doesn't name its section in English
    let in_lang = |map: Option<&BTreeMap<String, String>>, l: &str| map.and_then(|x| x.get(l)).cloned().filter(|s| !s.is_empty());
    let from_manifest = |map: Option<&BTreeMap<String, String>>| in_lang(map, lang);
    let from_default = |map: Option<&BTreeMap<String, String>>| in_lang(map, &m.default_lang);
    let (html, cuts) = site
        .shells
        .get(&shell_path(&site.dir, m, lang, "list"))
        .map(|s| {
            let r = s.render(&Vars::new());
            let cuts = r.cuts.clone();
            (r.finish(&[]), cuts)
        })
        .unwrap_or_default();
    let suffix = format!(" | {}", m.name);
    let own_title = find_between(&html, "<title>", "</title>")
        .map(snippet_text)
        .map(|t| t.strip_suffix(&suffix).map(str::to_owned).unwrap_or(t))
        .filter(|s| !s.is_empty());
    let own_description = find_between(&html, "<meta name=\"description\" content=\"", "\"").map(snippet_text);
    let (has_title, has_description) = (html.contains("<title>"), own_description.is_some());
    let title = from_manifest(t.map(|t| &t.title))
        .or_else(|| cuts.get(&format!("title-{kind}")).map(|s| snippet_text(s)).filter(|s| !s.is_empty()))
        .or(own_title)
        .or_else(|| from_default(t.map(|t| &t.title)))
        .or_else(|| {
            let index = m.list_path(kind, &m.default_lang, 1)?;
            m.pages.iter().find(|p| p.route == index).map(|p| p.title.clone()).filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| kind.to_owned());
    let description = from_manifest(t.map(|t| &t.description))
        .or_else(|| cuts.get(&format!("description-{kind}")).map(|s| snippet_text(s)))
        .or(own_description)
        .or_else(|| from_default(t.map(|t| &t.description)))
        .unwrap_or_default();
    let cut = |k: &str| cuts.get(&format!("{k}-{kind}")).map(|s| snippet_text(s)).filter(|s| !s.is_empty());
    let head_title = (!has_title).then(|| cut("title").unwrap_or_else(|| title.clone()));
    let head_description = (!has_description).then(|| cut("description").unwrap_or_else(|| description.clone())).filter(|d| !d.is_empty());
    (title, description, head_title, head_description)
}

// ---------------------------------------------------------------- list

/// List shells carry their own `<title>` and description (a shell without them gets them in
/// `head`); `head` adds the canonical address, language alternates (first page of a list with its
/// own articles), `og:url`, and `noindex` when the list falls back to the default language's articles.
fn render_list(c: &Connection, site: &Site, m: &Manifest, lang: &str, kind: &str, page: i64) -> rusqlite::Result<Option<String>> {
    let (Some(_), Some(t)) = (m.lang(lang), m.articles.get(kind)) else { return Ok(None) };
    let Some(shell) = site.shells.get(&shell_path(&site.dir, m, lang, "list")) else { return Ok(None) };
    let own = db::list_count(c, &m.id, kind, lang)?;
    let fallback = own == 0 && lang != m.default_lang;
    let items_lang = if fallback { m.default_lang.as_str() } else { lang };
    let total = if fallback { db::list_count(c, &m.id, kind, items_lang)? } else { own };
    let per = t.per_page.max(1);
    let pages = ((total + per - 1) / per).max(1);
    if page > pages {
        return Ok(None);
    }
    let q = db::ListQuery { kind: Some(kind), ..Default::default() };
    let items = db::list_page(c, &m.id, items_lang, &q, per, (page - 1) * per)?;
    let path = m.list_path(kind, lang, page).expect("type exists");
    let url = m.url(&path);
    let (title, description, head_title, head_description) = list_title(site, m, kind, lang);

    let mut head = String::new();
    // a page without a title shows in search results as its address
    if let Some(t) = head_title {
        let full = if t.contains(m.name.as_str()) { t } else { format!("{t} | {}", m.name) };
        let _ = writeln!(head, "<title>{}</title>", escape(&full));
    }
    if let Some(d) = head_description {
        let _ = writeln!(head, "<meta name=\"description\" content=\"{}\">", escape(&d));
    }
    if fallback {
        head.push_str("<meta name=\"robots\" content=\"noindex, follow\">\n");
    }
    let _ = writeln!(head, "<link rel=\"canonical\" href=\"{}\">", escape(&url));
    if page == 1 && !fallback {
        let with = db::langs_with_articles(c, &m.id, kind, &m.codes())?;
        for l in m.languages.iter().filter(|l| with.contains(&l.code)) {
            let p = m.list_path(kind, &l.code, 1).expect("type exists");
            let _ = writeln!(head, "<link rel=\"alternate\" hreflang=\"{}\" href=\"{}\">", escape(l.hreflang()), escape(&m.url(&p)));
        }
        if with.contains(&m.default_lang) {
            let p = m.list_path(kind, &m.default_lang, 1).expect("type exists");
            let _ = writeln!(head, "<link rel=\"alternate\" hreflang=\"x-default\" href=\"{}\">", escape(&m.url(&p)));
        }
    }
    let _ = writeln!(head, "<meta property=\"og:url\" content=\"{}\">", escape(&url));
    if let Some(p) = m.og_image(lang) {
        let size = imagesize::local_file(&site.dir, &m.origin, &p).and_then(|f| imagesize::of_file(&f));
        og_image(&mut head, &m.absolute(&p), &title, size);
    }

    let prev = if page > 1 { m.list_path(kind, lang, page - 1) } else { None };
    let next = if page < pages { m.list_path(kind, lang, page + 1) } else { None };
    let mut v = Vars::new();
    v.set("head", head)
        .set("title", title)
        .set("description", description)
        .set("type", kind)
        .set("lang", lang)
        .flag("fallback", fallback)
        .set("prev", prev.unwrap_or_default())
        .set("next", next.unwrap_or_default())
        .set("page", page.to_string())
        .set("pages", pages.to_string());
    v.list(
        "items",
        items
            .into_iter()
            .filter_map(|i| {
                Some(vars([
                    ("href", m.article_path(&i.kind, &i.slug, items_lang)?),
                    ("title", i.title),
                    ("description", i.description),
                    ("date", i.date),
                    ("minutes", markdown::minutes(markdown::words(&i.body)).to_string()),
                    ("lang", items_lang.to_owned()),
                    ("tool", i.tool.unwrap_or_default()),
                ]))
            })
            .collect(),
    );
    v.list(
        "langs",
        m.languages.iter().map(|l| lang_item(l, m.list_path(kind, &l.code, 1).expect("type exists"), l.code == lang)).collect(),
    );
    Ok(Some(shell.render(&v).finish(&[])))
}

// ---------------------------------------------------------------- sitemaps

pub const SITEMAP_MAX_URLS: i64 = 50_000;
/// A sitemap file is made in memory for whoever asks, so it is kept far below the 50 MB search
/// engines take: a bigger site has more files, not bigger ones.
pub const SITEMAP_MAX_BYTES: i64 = 4 * 1024 * 1024;

/// Estimated bytes of `n` URLs that each carry `n` language alternates.
fn url_bytes(n: i64) -> i64 {
    n * (160 + SITEMAP_IMAGES as i64 * 100 + n * 110)
}

/// Splits articles (by id, with their number of language URLs) into sitemap files:
/// at most `max_urls` URLs and about `max_bytes` per file, never splitting one article.
/// The first file also holds `reserve` = (URLs, bytes) of the list pages.
/// Returns `(first id, last id)` per file.
pub fn partition(counts: &[(i64, i64)], max_urls: i64, max_bytes: i64, reserve: (i64, i64)) -> Vec<(i64, i64)> {
    let mut parts = Vec::new();
    let mut start: Option<i64> = None;
    let ((mut urls, mut bytes), mut last) = (reserve, 0);
    for &(id, n) in counts {
        let size = url_bytes(n);
        if let Some(s) = start
            && (urls + n > max_urls || bytes + size > max_bytes)
        {
            parts.push((s, last));
            start = None;
        }
        if start.is_none() {
            start = Some(id);
            if !parts.is_empty() {
                urls = 0;
                bytes = 0;
            }
        }
        urls += n;
        bytes += size;
        last = id;
    }
    if let Some(s) = start {
        parts.push((s, last));
    }
    parts
}

/// List pages with published articles, by type: `(type, [(lang, lastmod)])`.
fn sitemap_lists(c: &Connection, m: &Manifest) -> rusqlite::Result<Vec<(String, Vec<(String, String)>)>> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for (kind, lang, updated) in db::list_lastmod(c, &m.id, &m.codes())? {
        if !m.articles.contains_key(&kind) {
            continue;
        }
        match out.last_mut() {
            Some((k, langs)) if *k == kind => langs.push((lang, updated)),
            _ => out.push((kind, vec![(lang, updated)])),
        }
    }
    Ok(out)
}

fn sitemap_parts(c: &Connection, m: &Manifest) -> rusqlite::Result<Vec<(i64, i64)>> {
    let lists = sitemap_lists(c, m)?;
    let reserve = lists.iter().fold((0, 0), |(u, b), (_, langs)| (u + langs.len() as i64, b + url_bytes(langs.len() as i64)));
    Ok(partition(&db::sitemap_counts(c, &m.id, &m.codes())?, SITEMAP_MAX_URLS, SITEMAP_MAX_BYTES, reserve))
}

/// Images listed per address in a sitemap (each adds about 100 bytes, see `url_bytes`).
const SITEMAP_IMAGES: usize = 3;

/// One `<url>` per language with `<xhtml:link>` alternates for all of them (+ x-default) and
/// the page's own images.
fn sitemap_urls(x: &mut String, m: &Manifest, entries: &[(&Language, String, &str, Vec<String>)]) {
    let mut alternates = String::new();
    for (l, url, ..) in entries {
        let _ = write!(alternates, "<xhtml:link rel=\"alternate\" hreflang=\"{}\" href=\"{}\"/>", escape(l.hreflang()), escape(url));
    }
    if let Some((_, url, ..)) = entries.iter().find(|(l, ..)| l.code == m.default_lang) {
        let _ = write!(alternates, "<xhtml:link rel=\"alternate\" hreflang=\"x-default\" href=\"{}\"/>", escape(url));
    }
    for (_, url, lastmod, images) in entries {
        let mut pics = String::new();
        for i in images.iter().take(SITEMAP_IMAGES) {
            let _ = write!(pics, "<image:image><image:loc>{}</image:loc></image:image>", escape(i));
        }
        let _ = writeln!(x, "<url><loc>{}</loc><lastmod>{}</lastmod>{alternates}{pics}</url>", escape(url), escape(lastmod));
    }
}

/// The article's images on this site, as absolute URLs, each once.
fn own_images(m: &Manifest, body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for src in markdown::image_srcs(body) {
        let u = m.absolute(&src);
        if u.starts_with(&format!("{}/", m.origin)) && !out.contains(&u) {
            out.push(u);
        }
    }
    out
}

fn sitemap_index(c: &Connection, site: &Site, m: &Manifest) -> rusqlite::Result<Page> {
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    if site.dir.join("sitemap-pages.xml").is_file() {
        let _ = writeln!(x, "<sitemap><loc>{}</loc></sitemap>", escape(&m.url("/sitemap-pages.xml")));
    }
    for n in 1..=sitemap_parts(c, m)?.len() {
        let _ = writeln!(x, "<sitemap><loc>{}</loc></sitemap>", escape(&m.url(&format!("/sitemap-articles-{n}.xml"))));
    }
    x.push_str("</sitemapindex>\n");
    Ok(Page::new(200, XML, "public, max-age=3600", x))
}

fn sitemap(c: &Connection, m: &Manifest, n: usize) -> rusqlite::Result<Option<Page>> {
    let parts = sitemap_parts(c, m)?;
    let Some(&(from, to)) = n.checked_sub(1).and_then(|i| parts.get(i)) else { return Ok(None) };
    let mut x = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
         xmlns:xhtml=\"http://www.w3.org/1999/xhtml\" xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\">\n",
    );
    if n == 1 {
        // each type's list page in every language that has its own articles
        for (kind, langs) in sitemap_lists(c, m)? {
            let entries: Vec<(&Language, String, &str, Vec<String>)> = m
                .languages
                .iter()
                .filter_map(|l| {
                    let (_, updated) = langs.iter().find(|(code, _)| *code == l.code)?;
                    Some((l, m.url(&m.list_path(&kind, &l.code, 1)?), updated.as_str(), Vec::new()))
                })
                .collect();
            sitemap_urls(&mut x, m, &entries);
        }
    }
    db::sitemap_articles(c, &m.id, &m.codes(), (from, to), |kind, slug, rows| {
        // in the site's language order
        let entries: Vec<(&Language, String, &str, Vec<String>)> = m
            .languages
            .iter()
            .filter_map(|l| {
                let r = rows.iter().find(|r| r.lang == l.code)?;
                Some((l, m.url(&m.article_path(kind, slug, &r.lang)?), r.updated.as_str(), own_images(m, &r.body)))
            })
            .collect();
        sitemap_urls(&mut x, m, &entries);
    })?;
    x.push_str("</urlset>\n");
    Ok(Some(Page::new(200, XML, "public, max-age=3600", x)))
}

// ---------------------------------------------------------------- /_api/articles

#[derive(Serialize)]
struct ApiItem {
    href: String,
    title: String,
    description: String,
    date: String,
    #[serde(rename = "type")]
    kind: String,
    tool: String,
    lang: String,
}

/// `?type=&tool=&lang=&limit=`: latest published articles (in the default language if `lang`
/// has none). `tool` keeps only articles about that tool.
fn api_articles(c: &Connection, m: &Manifest, query: &str) -> rusqlite::Result<Page> {
    let mut kind = None;
    let mut tool = None;
    let mut lang = m.default_lang.clone();
    let mut limit = 6;
    for (k, v) in query.split('&').filter_map(|kv| kv.split_once('=')) {
        let v = percent_encoding::percent_decode_str(v).decode_utf8_lossy().replace('+', " ");
        match k {
            "type" if m.articles.contains_key(v.as_str()) => kind = Some(v),
            "tool" if !v.is_empty() && v.len() <= 64 => tool = Some(v),
            "lang" if m.lang(&v).is_some() => lang = v,
            "limit" => limit = v.parse::<i64>().map_or(limit, |l| l.clamp(1, 50)),
            _ => {}
        }
    }
    let q = db::ListQuery { kind: kind.as_deref(), tool: tool.as_deref(), exclude: None };
    let mut items = db::list_page(c, &m.id, &lang, &q, limit, 0)?;
    if items.is_empty() && lang != m.default_lang {
        lang = m.default_lang.clone();
        items = db::list_page(c, &m.id, &lang, &q, limit, 0)?;
    }
    let out: Vec<ApiItem> = items
        .into_iter()
        .filter_map(|i| {
            Some(ApiItem {
                href: m.article_path(&i.kind, &i.slug, &lang)?,
                title: i.title,
                description: i.description,
                date: i.date,
                kind: i.kind,
                tool: i.tool.unwrap_or_default(),
                lang: lang.clone(),
            })
        })
        .collect();
    Ok(Page::new(200, JSON, "public, max-age=300", serde_json::to_vec(&out).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sitemap_partition() {
        // 5 articles with 3 languages each = 15 URLs
        let counts: Vec<(i64, i64)> = (1..=5).map(|id| (id, 3)).collect();
        let none = (0, 0);
        assert_eq!(partition(&counts, 50_000, i64::MAX, none), vec![(1, 5)]);
        assert_eq!(partition(&counts, 6, i64::MAX, none), vec![(1, 2), (3, 4), (5, 5)]);
        assert_eq!(partition(&counts, 7, i64::MAX, none), vec![(1, 2), (3, 4), (5, 5)]);
        assert_eq!(partition(&counts, 9, i64::MAX, none), vec![(1, 3), (4, 5)]);
        // the byte budget splits too: one article of 3 languages ≈ 3 × (160 + 300 + 330) bytes
        assert_eq!(partition(&counts, 50_000, 5000, none), vec![(1, 2), (3, 4), (5, 5)]);
        assert!(partition(&[], 10, 10, none).is_empty());
        // an article larger than a whole file still gets its own file
        assert_eq!(partition(&[(1, 2), (2, 20), (3, 2)], 10, i64::MAX, none), vec![(1, 1), (2, 2), (3, 3)]);
        // the list pages take room in the first file only
        assert_eq!(partition(&counts, 6, i64::MAX, (3, 0)), vec![(1, 1), (2, 3), (4, 5)]);
    }

    #[test]
    fn snippets_become_text() {
        assert_eq!(snippet_text("  <span>Guides &amp; tips</span>\n"), "Guides & tips");
    }

    #[test]
    fn cache_stays_within_budget() {
        let c = PageCache::new(4000);
        let g = c.generation();
        for i in 0..20 {
            c.put(Shelf::Pages, format!("k{i}"), Arc::new(Page::html("x".repeat(500))), g);
        }
        assert!(c.len(Shelf::Pages) <= 7 && c.len(Shelf::Pages) >= 5, "{}", c.len(Shelf::Pages));
        assert!(c.get(Shelf::Pages, "k19").is_some() && c.get(Shelf::Pages, "k0").is_none());
        c.clear();
        assert_eq!(c.len(Shelf::Pages), 0);
    }

    #[test]
    fn api_answers_do_not_push_pages_out() {
        let c = PageCache::new(64 * 1024);
        let g = c.generation();
        c.put(Shelf::Pages, "/guides/a/".into(), Arc::new(Page::html("page".into())), g);
        // every query is a key of its own
        for i in 0..2000 {
            c.put(Shelf::Api, format!("q{i}"), Arc::new(Page::html("[]".repeat(50))), g);
        }
        assert!(c.get(Shelf::Pages, "/guides/a/").is_some());
        assert!(c.len(Shelf::Api) < 2000 && c.get(Shelf::Api, "q1999").is_some());
    }

    #[test]
    fn the_searchs_texts_stay_within_budget() {
        let c = PageCache::new(10_000);
        let g = c.generation();
        let texts = |n: usize| Ok::<_, ()>(Arc::new(vec![crate::search::Doc::of_bytes(n)]));
        for l in ["en", "ru", "de"] {
            c.corpus(l, g, || texts(3000)).unwrap();
        }
        // `en` is used again, so `ru` is the one to go
        c.corpus("en", g, || -> Result<Corpus, ()> { panic!("kept") }).unwrap();
        c.corpus("fr", g, || texts(3000)).unwrap();
        let kept: Vec<String> = c.corpora().kept.iter().map(|k| k.key.clone()).collect();
        assert_eq!(kept, ["de", "en", "fr"]);
        // one language bigger than the budget still works, alone
        c.corpus("ja", g, || texts(50_000)).unwrap();
        assert_eq!(c.corpora().kept.len(), 1);
        // nobody searches: nothing is kept
        assert!(!c.drop_idle(Instant::now()));
        assert!(c.drop_idle(Instant::now() + IDLE) && c.corpora().kept.is_empty());
    }

    #[test]
    fn nothing_read_before_a_clear_is_kept_after_it() {
        let c = PageCache::new(64 * 1024);
        // a render takes the generation and reads the DB; a write and its clear come; the render ends
        let g = c.generation();
        c.clear();
        c.put(Shelf::Pages, "k".into(), Arc::new(Page::html("old".into())), g);
        c.put(Shelf::Api, "a".into(), Arc::new(Page::html("old".into())), g);
        assert!(c.get(Shelf::Pages, "k").is_none() && c.get(Shelf::Api, "a").is_none());
        let made = c.corpus("en", g, || Ok::<_, ()>(Arc::new(Vec::new()))).unwrap();
        assert!(made.is_empty());
        assert!(c.corpora().kept.is_empty(), "the old texts are not kept");
        // a render that started after the clear is kept
        let g = c.generation();
        c.put(Shelf::Pages, "k".into(), Arc::new(Page::html("new".into())), g);
        assert_eq!(c.get(Shelf::Pages, "k").unwrap().body, "new");
        c.corpus("en", g, || Ok::<_, ()>(Arc::new(Vec::new()))).unwrap();
        assert_eq!(c.corpora().kept.len(), 1);
    }
}
