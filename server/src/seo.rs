//! SEO checks: the admin walks a site the way a search engine does (robots.txt, the sitemap, then
//! every link it finds on the site's pages) and reports what would hurt it in search: pages that
//! do not open, broken links, missing or duplicate titles and descriptions, headings, canonical
//! addresses, language versions (hreflang) that do not point back, untranslated pages, and more.
//!
//! A site of a server on this computer (`*.localhost`) is walked through the server's own address;
//! the links on its pages name the site's real domain and are mapped back to it.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    net::{SocketAddr, ToSocketAddrs},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
use reqwest::Url;
use rusqlite::{OptionalExtension, params};
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::{
    Shared, servers,
    util::{blocking, db_error, error, json_ok, now_rfc3339},
};

const MAX_PAGES: usize = 3000;
const MAX_EXTERNAL: usize = 300;
const PARALLEL: usize = 6;
const MAX_ITEMS: usize = 500;
/// How long a walk reads the site's pages, and then the links to other sites: what is left after
/// that is left out (the report says so, `timedOut`), so that one slow site does not hold up the
/// others' walks for hours.
const PAGES_FOR: Duration = Duration::from_secs(40 * 60);
const EXTERNAL_FOR: Duration = Duration::from_secs(10 * 60);
/// The most a walk may take in all, whatever it waits for: then it is given up, nothing saved.
const WALK_FOR: Duration = Duration::from_secs(90 * 60);

/// Walks in progress, by `(server, site)`.
#[derive(Default)]
pub struct Runs {
    running: Mutex<HashMap<(i64, String), Progress>>,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    pub started: String,
    pub done: usize,
    pub found: usize,
    pub stage: &'static str,
}

/// A walk shown as running for as long as it lives, however it ends (a panic, a deadline).
struct Running {
    st: Shared,
    key: (i64, String),
}

impl Running {
    /// `None` when a walk of the site is running already.
    fn start(st: &Shared, key: (i64, String)) -> Option<Self> {
        let mut running = st.seo.running.lock().unwrap_or_else(|e| e.into_inner());
        if running.contains_key(&key) {
            return None;
        }
        running.insert(key.clone(), Progress { started: now_rfc3339(), done: 0, found: 0, stage: "начало" });
        Some(Self { st: st.clone(), key })
    }
}

/// A walk of the site shown as running, as `start` holds it (a test of what ends one).
#[cfg(test)]
pub fn hold_running(st: &Shared, server: i64, site: &str) -> Option<impl Drop + Send + 'static> {
    Running::start(st, (server, site.to_owned()))
}

impl Drop for Running {
    fn drop(&mut self) {
        self.st.seo.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
        self.st.gsc.changed();
    }
}

impl Runs {
    fn set(&self, key: &(i64, String), f: impl FnOnce(&mut Progress)) {
        if let Some(p) = self.running.lock().unwrap_or_else(|e| e.into_inner()).get_mut(key) {
            f(p);
        }
    }
    fn get(&self, key: &(i64, String)) -> Option<Progress> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
    }
}

// ---------------------------------------------------------------- pages

#[derive(Default, Clone, Debug)]
struct PageInfo {
    title: Option<String>,
    description: Option<String>,
    h1: Vec<String>,
    canonical: Option<String>,
    robots: Option<String>,
    lang: Option<String>,
    /// `(hreflang, absolute url)`
    alternates: Vec<(String, String)>,
    og_title: bool,
    og_image: bool,
    images_without_alt: usize,
    /// article images without `width` and `height` (the page jumps while they load)
    images_without_size: usize,
    /// the first skipped heading level: `H2 → H4 «text»`
    heading_skip: Option<String>,
    links: Vec<String>,
    jsonld_errors: usize,
    http_assets: usize,
    /// the `@type`s of the page's structured data
    schema: Vec<String>,
    /// headings that are questions
    questions: usize,
    /// `dateModified` of the structured data (or `article:modified_time`), as written
    modified: Option<String>,
}

#[derive(Default, Debug)]
struct Fetched {
    status: u16,
    location: Option<String>,
    ms: u64,
    bytes: usize,
    html: Option<PageInfo>,
    error: Option<String>,
}

fn sel(s: &'static str) -> &'static Selector {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static Selector>>> = OnceLock::new();
    let mut m = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    m.entry(s).or_insert_with(|| Box::leak(Box::new(Selector::parse(s).expect("selector"))))
}

fn text(el: scraper::ElementRef) -> String {
    el.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a page says about itself; links made absolute against `url`.
fn read_page(body: &str, url: &Url) -> PageInfo {
    let doc = Html::parse_document(body);
    let attr = |s: &'static str, a: &str| doc.select(sel(s)).next().and_then(|e| e.value().attr(a)).map(|v| v.trim().to_owned());
    let abs = |h: &str| {
        url.join(h.trim()).ok().map(|mut u| {
            u.set_fragment(None);
            u.to_string()
        })
    };
    let mut p = PageInfo {
        title: doc.select(sel("head title")).next().map(text),
        description: attr("meta[name=description]", "content"),
        h1: doc.select(sel("h1")).map(text).collect(),
        canonical: attr("link[rel=canonical]", "href").and_then(|h| abs(&h)),
        robots: attr("meta[name=robots]", "content"),
        lang: attr("html", "lang").filter(|l| !l.is_empty()),
        og_title: doc.select(sel("meta[property='og:title']")).next().is_some(),
        og_image: doc.select(sel("meta[property='og:image']")).next().is_some(),
        ..Default::default()
    };
    for e in doc.select(sel("link[rel=alternate][hreflang]")) {
        if let (Some(l), Some(h)) = (e.value().attr("hreflang"), e.value().attr("href"))
            && let Some(u) = abs(h)
        {
            p.alternates.push((l.trim().to_owned(), u));
        }
    }
    for e in doc.select(sel("img")) {
        if e.value().attr("alt").is_none() {
            p.images_without_alt += 1;
        }
        if e.value().attr("src").is_some_and(|s| s.starts_with("http://")) {
            p.http_assets += 1;
        }
    }
    // in an article's text an image says what it shows: an empty alt counts as none
    for e in doc.select(sel("article img")) {
        if e.value().attr("alt").is_some_and(|a| a.trim().is_empty()) {
            p.images_without_alt += 1;
        }
        if e.value().attr("width").is_none() || e.value().attr("height").is_none() {
            p.images_without_size += 1;
        }
    }
    let mut prev = 0;
    for e in doc.select(sel("h1, h2, h3, h4, h5, h6")) {
        let level = e.value().name()[1..].parse::<usize>().unwrap_or(1);
        if prev > 0 && level > prev + 1 && p.heading_skip.is_none() {
            p.heading_skip = Some(format!("H{prev} → H{level} «{}»", text(e)));
        }
        prev = level;
    }
    let mut seen = HashSet::new();
    for e in doc.select(sel("a[href]")) {
        let h = e.value().attr("href").unwrap_or("").trim();
        if h.is_empty() || ["#", "mailto:", "tel:", "javascript:", "data:", "blob:"].iter().any(|p| h.starts_with(p)) {
            continue;
        }
        if let Some(u) = abs(h)
            && seen.insert(u.clone())
        {
            p.links.push(u);
        }
    }
    for e in doc.select(sel("script[type='application/ld+json']")) {
        match serde_json::from_str::<Value>(&e.text().collect::<String>()) {
            Ok(v) => schema_of(&v, &mut p, 0),
            Err(_) => p.jsonld_errors += 1,
        }
    }
    if p.modified.is_none() {
        p.modified = attr("meta[property='article:modified_time']", "content");
    }
    p.questions = doc.select(sel("h2, h3, summary, dt")).filter(|e| text(*e).ends_with('?')).count();
    p
}

/// The types and the date of a block of structured data, through `@graph` and nested things.
fn schema_of(v: &Value, p: &mut PageInfo, depth: usize) {
    if depth > 6 {
        return;
    }
    match v {
        Value::Array(a) => a.iter().for_each(|x| schema_of(x, p, depth + 1)),
        Value::Object(o) => {
            let types: Vec<&str> = match o.get("@type") {
                Some(Value::String(t)) => vec![t],
                Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            for t in types {
                if !p.schema.iter().any(|x| x == t) && p.schema.len() < 30 {
                    p.schema.push(t.to_owned());
                }
            }
            if p.modified.is_none()
                && let Some(d) = o.get("dateModified").and_then(Value::as_str)
            {
                p.modified = Some(d.to_owned());
            }
            o.values().filter(|x| x.is_array() || x.is_object()).for_each(|x| schema_of(x, p, depth + 1));
        }
        _ => {}
    }
}

/// The robots AI services answer people with (their search index, and the fetch at the moment
/// of a question). Closing them takes the site out of those answers; the training robots
/// (GPTBot, ClaudeBot, Google-Extended) are another matter and a site's own choice.
const AI_ROBOTS: &[&str] = &["OAI-SearchBot", "ChatGPT-User", "Claude-SearchBot", "Claude-User", "PerplexityBot", "Perplexity-User"];

/// Which of `AI_ROBOTS` robots.txt closes the site to: the rules they obey (a group of their
/// own, else `*`) do not let them read its home page.
fn ai_closed(robots: &Robots) -> Vec<&'static str> {
    AI_ROBOTS.iter().copied().filter(|r| !robots.allowed(r, "/")).collect()
}

/// The robot whose rules the walk keeps to: it checks the site as Google's crawler sees it (a
/// site without a group for it gives it the rules of `*`).
const CRAWLER: &str = "Googlebot";

/// robots.txt as RFC 9309 reads it: groups of rules, each for the run of `User-agent` lines
/// before them, and the sitemaps it names.
#[derive(Default)]
struct Robots {
    /// the robots a group names (lower case, `*` for all) and its rules: `(allow, pattern)`, the
    /// pattern with its percent-encoding made the same as a path's
    groups: Vec<(Vec<String>, Vec<(bool, String)>)>,
    sitemaps: Vec<String>,
}

impl Robots {
    fn parse(txt: &str) -> Self {
        let mut r = Robots::default();
        // whether the last group has rules: a `User-agent` line after them begins another group
        let mut ruled = true;
        for line in txt.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "user-agent" => {
                    if ruled {
                        r.groups.push((Vec::new(), Vec::new()));
                        ruled = false;
                    }
                    // the product token: `Googlebot/2.1 (+…)` names `googlebot`
                    let name: String = if v.starts_with('*') { "*".into() } else { v.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '-' || *c == '_').collect() };
                    if !name.is_empty()
                        && let Some(g) = r.groups.last_mut()
                    {
                        g.0.push(name.to_ascii_lowercase());
                    }
                }
                "allow" | "disallow" => {
                    // a rule before any `User-agent` belongs to no group; an empty one allows all
                    ruled = true;
                    if !v.is_empty()
                        && let Some(g) = r.groups.last_mut()
                    {
                        g.1.push((k == "allow", normalize(v)));
                    }
                }
                "sitemap" if !v.is_empty() => r.sitemaps.push(v.to_owned()),
                _ => {}
            }
        }
        r
    }

    /// Whether `agent` may read `path` (with its query, if any). Its rules are those of every
    /// group that names it, else those of `*`; the longest pattern that matches decides, `Allow`
    /// when an `Allow` and a `Disallow` are as long; with none that matches, it may.
    fn allowed(&self, agent: &str, path: &str) -> bool {
        let agent = agent.to_ascii_lowercase();
        // a group of its own, even one without rules, is the agent's; `*` is for the others
        let who = if self.groups.iter().any(|g| g.0.contains(&agent)) { agent.as_str() } else { "*" };
        let rules = self.groups.iter().filter(|g| g.0.iter().any(|n| n == who)).flat_map(|g| &g.1);
        let path = normalize(if path.is_empty() { "/" } else { path });
        let mut best: Option<(usize, bool)> = None;
        for (allow, pattern) in rules {
            if matches(pattern.as_bytes(), path.as_bytes()) && best.is_none_or(|(len, a)| pattern.len() > len || (pattern.len() == len && *allow && !a)) {
                best = Some((pattern.len(), *allow));
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// A path or a pattern with its percent-encoding made one way (RFC 9309, 2.2.2): letters,
/// digits and `-._~` written out, every other escape in upper case, other bytes outside ASCII
/// escaped. `*` and `$` stay what they are; written `%2A` and `%24` they stay letters.
fn normalize(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(b.len());
    let hex = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).and_then(|&x| hex(x)), b.get(i + 2).and_then(|&x| hex(x)))
        {
            let v = (h * 16 + l) as u8;
            if v.is_ascii_alphanumeric() || b"-._~".contains(&v) {
                out.push(v as char);
            } else {
                out.push_str(&format!("%{v:02X}"));
            }
            i += 3;
            continue;
        }
        if c.is_ascii_graphic() {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
        i += 1;
    }
    out
}

/// Whether a pattern matches the start of a path: `*` stands for any run of characters, and a `$`
/// at the end for the end of the path.
fn matches(pattern: &[u8], path: &[u8]) -> bool {
    let (pattern, whole) = match pattern.strip_suffix(b"$") {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    // where in the path the pattern read so far may end, in order
    let mut ends = vec![0];
    for &c in pattern {
        if c == b'*' {
            ends = (ends[0]..=path.len()).collect();
        } else {
            ends = ends.into_iter().filter(|&i| path.get(i) == Some(&c)).map(|i| i + 1).collect();
            if ends.is_empty() {
                return false;
            }
        }
    }
    !whole || ends.last() == Some(&path.len())
}

/// The year and month of a date as written (`2025-03-…`), in months since year 0.
fn months_of(date: &str) -> Option<i64> {
    let mut it = date.get(..7)?.split('-');
    let (y, m): (i64, i64) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    (1..=12).contains(&m).then_some(y * 12 + m - 1)
}

async fn fetch(client: reqwest::Client, url: String, parse: bool) -> (String, Fetched) {
    let t = Instant::now();
    let mut f = Fetched::default();
    match client.get(&url).header("accept", "text/html,*/*;q=0.8").send().await {
        Err(e) => {
            f.error = Some(if e.is_timeout() {
                "не ответил за 30 секунд".into()
            } else if e.is_connect() {
                "не удалось подключиться".into()
            } else {
                e.to_string()
            });
        }
        Ok(res) => {
            f.status = res.status().as_u16();
            f.location = res
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .and_then(|l| Url::parse(&url).ok()?.join(l).ok())
                .map(|u| u.to_string());
            let html = res.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("text/html"));
            if parse && html && f.status == 200 {
                match capped(res, 8 * 1024 * 1024).await {
                    Ok(body) => {
                        f.bytes = body.len();
                        if let Ok(u) = Url::parse(&url) {
                            f.html = Some(tokio::task::spawn_blocking(move || read_page(&body, &u)).await.unwrap_or_default());
                        }
                    }
                    Err(e) => f.error = Some(e),
                }
            } else {
                f.bytes = res.content_length().unwrap_or(0) as usize;
            }
        }
    }
    f.ms = t.elapsed().as_millis() as u64;
    (url, f)
}

// ---------------------------------------------------------------- the walk

struct Site {
    id: String,
    origin: String,
    /// where pages are fetched from (`origin` itself, or the server on this computer)
    base: String,
    languages: Vec<String>,
    /// every static page's address in every language, from the site's manifest
    pages: Vec<String>,
}

/// The client for one walk. A site on this computer (`http://demo.localhost:8080`) is reached
/// at its server's address; any other site at its own.
fn client_for(server_url: &str, base: &str) -> reqwest::Client {
    crate::tls_ready();
    let mut b = reqwest::Client::builder()
        .user_agent(concat!("webadmin-seo/", env!("CARGO_PKG_VERSION"), " (+https://github.com/Suren878/webadmin-web)"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(PARALLEL);
    if let (Ok(bu), Ok(su)) = (Url::parse(base), Url::parse(server_url))
        && let (Some(bh), Some(sh)) = (bu.host_str(), su.host_str())
        && servers::is_local(sh)
        && bu.scheme() == "http"
        && (bh == "localhost" || bh.ends_with(".localhost"))
        && bh != sh
    {
        let port = su.port_or_known_default().unwrap_or(80);
        let host = if sh == "localhost" || sh.ends_with(".localhost") { "127.0.0.1" } else { sh };
        if let Some(addr) = (host, port).to_socket_addrs().ok().and_then(|mut a| a.next()) {
            b = b.resolve(bh, SocketAddr::new(addr.ip(), port));
        }
    }
    b.build().expect("http client")
}

struct Walk {
    site: Site,
    client: reqwest::Client,
    results: HashMap<String, Fetched>,
    /// who links to an address (the first few pages)
    linked_from: HashMap<String, Vec<String>>,
    in_sitemap: HashSet<String>,
    robots: Robots,
    externals: HashMap<String, Vec<String>>,
}

impl Walk {
    /// The site's own address for a URL (`https://tools.example.com/x/`), when it belongs to the site.
    fn own(&self, u: &str) -> Option<String> {
        let mut url = Url::parse(u).ok()?;
        url.set_fragment(None);
        url.set_query(None);
        let s = url.to_string();
        for root in [&self.site.origin, &self.site.base] {
            if let Some(rest) = s.strip_prefix(root.as_str())
                && (rest.is_empty() || rest.starts_with('/'))
            {
                return Some(format!("{}{}", self.site.origin, if rest.is_empty() { "/" } else { rest }));
            }
        }
        None
    }

    fn fetch_url(&self, own: &str) -> String {
        own.replacen(&self.site.origin, &self.site.base, 1)
    }

    fn allowed(&self, own: &str) -> bool {
        let path = own.get(self.site.origin.len()..).unwrap_or("/");
        self.robots.allowed(CRAWLER, path)
    }
}

fn locs(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<loc>") {
        rest = &rest[i + 5..];
        let Some(j) = rest.find("</loc>") else { break };
        out.push(rest[..j].trim().replace("&amp;", "&"));
        rest = &rest[j + 6..];
    }
    out
}

async fn text_of(client: &reqwest::Client, url: &str) -> Option<(u16, String)> {
    let res = client.get(url).send().await.ok()?;
    let status = res.status().as_u16();
    // a sitemap is at most 50 MB
    Some((status, capped(res, 52 * 1024 * 1024).await.unwrap_or_default()))
}

/// A body as text, read up to `limit` bytes (the rest is not waited for).
async fn capped(mut res: reqwest::Response, limit: usize) -> Result<String, String> {
    if res.content_length().is_some_and(|n| n as usize > limit) {
        return Err(format!("больше {} МБ", limit / 1024 / 1024));
    }
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        buf.extend_from_slice(&chunk);
        if buf.len() > limit {
            return Err(format!("больше {} МБ", limit / 1024 / 1024));
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// An address the admin does not knock on when it checks links to other sites: this computer,
/// the local network, the cloud's metadata service.
fn private_host(url: &str) -> bool {
    let Some(host) = Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())) else { return true };
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => private_ip(ip),
        Err(_) => host == "localhost" || [".localhost", ".local", ".internal", ".lan", ".home.arpa"].iter().any(|s| host.ends_with(s)) || !host.contains('.'),
    }
}

/// An address of this computer, its networks or the cloud's metadata service (an IPv4 address
/// written as IPv6, `::ffff:127.0.0.1`, too).
fn private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        std::net::IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => private_ip(v4.into()),
            None => ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

/// Names of other sites resolved without the private addresses: a link may name a host whose
/// DNS points inside (`internal.example.com` → 10.0.0.5), and the walk would knock there.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.filter(|a| !private_ip(a.ip())).collect();
            if addrs.is_empty() {
                return Err(format!("{host}: only private addresses").into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// The client for the links to other sites: their own addresses, public ones only.
fn external_client() -> reqwest::Client {
    crate::tls_ready();
    reqwest::Client::builder()
        .user_agent(concat!("webadmin-seo/", env!("CARGO_PKG_VERSION"), " (+https://github.com/Suren878/webadmin-web)"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(PublicOnly)
        .build()
        .expect("http client")
}

struct Issue {
    code: &'static str,
    url: String,
    detail: String,
}

fn issue(list: &mut Vec<Issue>, code: &'static str, url: &str, detail: impl Into<String>) {
    list.push(Issue { code, url: url.to_owned(), detail: detail.into() });
}

/// `(severity, title, what to do)` for each kind of problem.
fn about(code: &str) -> (&'static str, &'static str, &'static str) {
    match code {
        "no_sitemap" => ("error", "Нет карты сайта", "Поисковики находят страницы по sitemap.xml: он должен открываться и быть указан в robots.txt."),
        "no_robots" => ("warning", "Нет robots.txt", "Файл robots.txt должен открываться в корне сайта."),
        "robots_no_sitemap" => ("notice", "В robots.txt не указана карта сайта", "Добавьте строку Sitemap: с полным адресом sitemap.xml."),
        "broken" => ("error", "Страницы не открываются", "Адрес из карты сайта отвечает ошибкой. Исправьте страницу или уберите её из карты."),
        "broken_link" => ("error", "Битые ссылки", "Ссылки на сайте ведут на несуществующие страницы."),
        "unreachable" => ("error", "Сайт не ответил", "Страница не загрузилась: сервер не ответил или оборвал соединение."),
        "redirect_in_sitemap" => ("warning", "Перенаправления в карте сайта", "В sitemap.xml должны быть конечные адреса страниц, а не те, что перенаправляют."),
        "redirect_link" => ("notice", "Ссылки на перенаправления", "Ссылки ведут на адрес, который перенаправляет дальше: лучше ссылаться сразу на конечный."),
        "noindex_in_sitemap" => ("error", "Закрытые от индекса страницы в карте сайта", "Страница в sitemap.xml, но запрещена к индексации (noindex)."),
        "title_missing" => ("error", "Нет заголовка (title)", "У каждой страницы должен быть свой <title>."),
        "title_long" => ("warning", "Слишком длинные заголовки", "Поисковики показывают около 60 символов title, остальное обрезают."),
        "title_short" => ("notice", "Слишком короткие заголовки", "В title меньше 15 символов: добавьте, о чём страница."),
        "title_duplicate" => ("warning", "Одинаковые заголовки", "У разных страниц одного языка одинаковый title: поисковик не поймёт, какую показывать."),
        "desc_missing" => ("warning", "Нет описания (description)", "Без meta description поисковик сам выберет кусок текста для сниппета."),
        "desc_long" => ("notice", "Слишком длинные описания", "В сниппете видно около 160 символов description."),
        "desc_short" => ("notice", "Слишком короткие описания", "В description меньше 50 символов."),
        "desc_duplicate" => ("warning", "Одинаковые описания", "У разных страниц одного языка одинаковый description."),
        "h1_missing" => ("warning", "Нет заголовка H1", "На странице должен быть один главный заголовок <h1>."),
        "h1_multiple" => ("notice", "Несколько H1", "На странице больше одного <h1>."),
        "canonical_missing" => ("warning", "Нет канонического адреса", "Укажите <link rel=canonical>, чтобы у страницы был один адрес в поиске."),
        "canonical_other" => ("warning", "Канонический адрес ведёт на другую страницу", "Страница из карты сайта называет канонической другую: в поиск попадёт та."),
        "canonical_broken" => ("error", "Канонический адрес не открывается", "Адрес из rel=canonical отвечает ошибкой или перенаправляет."),
        "lang_missing" => ("warning", "Не указан язык страницы", "Добавьте атрибут lang к <html>."),
        "hreflang_missing" => ("warning", "Нет ссылок на другие языки", "У сайта несколько языков, а страница не указывает свои версии (hreflang)."),
        "hreflang_no_return" => ("warning", "Языковые версии не ссылаются обратно", "Если A указывает B как перевод, B должна указывать A: иначе поисковик игнорирует связь."),
        "hreflang_broken" => ("error", "hreflang ведёт на нерабочий адрес", "Языковая версия отвечает ошибкой или перенаправляет."),
        "hreflang_no_default" => ("notice", "Нет x-default", "Укажите hreflang=\"x-default\" для читателей на других языках."),
        "hreflang_no_self" => ("notice", "Страница не указывает саму себя в hreflang", "Список языковых версий должен включать и саму страницу."),
        "untranslated" => ("notice", "Нет перевода на некоторые языки", "Страница есть не на всех языках сайта."),
        "not_in_sitemap" => ("notice", "Страницы не в карте сайта", "Страница открывается и индексируется, но её нет в sitemap.xml."),
        "img_alt" => ("warning", "Картинки без alt", "У картинок нет текстового описания (alt) или в статье оно пустое: поиск по картинкам и экранные дикторы не поймут, что на них."),
        "img_size" => ("notice", "Картинки без размеров", "У картинок в статьях нет width и height: страница прыгает, пока они грузятся (CLS)."),
        "heading_skip" => ("notice", "Пропущен уровень заголовка", "После H2 сразу H4 и т. п.: поисковикам и экранным дикторам труднее понять структуру страницы."),
        "og_missing" => ("notice", "Нет картинки или заголовка для соцсетей", "Без og:title и og:image ссылка в соцсетях и мессенджерах выглядит пустой."),
        "ai_closed" => ("warning", "Сайт закрыт для ИИ-поиска", "robots.txt запрещает весь сайт роботам, через которых ChatGPT, Claude и Perplexity находят и читают страницы для ответов: в их ответы сайт не попадёт."),
        "schema_missing" => ("notice", "Нет структурированных данных", "На странице нет JSON-LD: поисковикам и ИИ труднее понять, что это (инструмент, статья, инструкция)."),
        "faq_no_schema" => ("notice", "Вопросы без разметки FAQ", "На странице есть вопросы и ответы, но нет разметки FAQPage: ответ на вопрос труднее взять готовым."),
        "date_old" => ("notice", "Давно не обновлялись", "Страница называет дату обновления старше полутора лет: на свежие вопросы поиск и ИИ предпочитают свежие страницы."),
        "jsonld_invalid" => ("error", "Ошибка в структурированных данных", "JSON-LD на странице не разбирается: поисковик его не прочтёт."),
        "http_assets" => ("warning", "Ресурсы по http://", "Картинки по незащищённому адресу на странице по https."),
        "slow" => ("notice", "Медленные страницы", "Страница отвечала дольше 1,5 секунды."),
        "heavy" => ("notice", "Тяжёлые страницы", "HTML страницы больше 1 МБ."),
        "external_broken" => ("notice", "Битые ссылки на другие сайты", "Ссылки на внешние сайты ведут на несуществующие страницы."),
        _ => ("notice", "Другое", ""),
    }
}

async fn walk(st: &Shared, key: &(i64, String), server: &servers::Server, site: Site) -> Value {
    let started = Instant::now();
    let client = client_for(&server.url, &site.base);
    let mut w = Walk {
        site,
        client,
        results: HashMap::new(),
        linked_from: HashMap::new(),
        in_sitemap: HashSet::new(),
        robots: Robots::default(),
        externals: HashMap::new(),
    };
    let mut issues: Vec<Issue> = Vec::new();
    let home = format!("{}/", w.site.origin);

    // robots.txt and the sitemap
    st.seo.set(key, |p| p.stage = "robots.txt и карта сайта");
    let robots = text_of(&w.client, &format!("{}/robots.txt", w.site.base)).await;
    let mut sitemaps = Vec::new();
    match &robots {
        Some((200, txt)) => {
            w.robots = Robots::parse(txt);
            sitemaps = w.robots.sitemaps.iter().filter_map(|u| w.own(u)).collect();
            if w.robots.sitemaps.is_empty() {
                issue(&mut issues, "robots_no_sitemap", &format!("{}/robots.txt", w.site.origin), "");
            }
            let closed = ai_closed(&w.robots);
            if !closed.is_empty() {
                issue(&mut issues, "ai_closed", &format!("{}/robots.txt", w.site.origin), closed.join(", "));
            }
        }
        _ => issue(&mut issues, "no_robots", &format!("{}/robots.txt", w.site.origin), robots.as_ref().map_or("не ответил".to_owned(), |r| format!("ответ {}", r.0))),
    }
    if sitemaps.is_empty() {
        sitemaps.push(format!("{}/sitemap.xml", w.site.origin));
    }
    let mut queue: VecDeque<String> = VecDeque::new();
    let mut seen_maps = HashSet::new();
    let mut maps: VecDeque<String> = sitemaps.into_iter().collect();
    let mut sitemap_ok = false;
    while let Some(m) = maps.pop_front() {
        if seen_maps.len() > 200 || !seen_maps.insert(m.clone()) {
            continue;
        }
        let Some((status, xml)) = text_of(&w.client, &w.fetch_url(&m)).await else { continue };
        if status != 200 {
            continue;
        }
        sitemap_ok = true;
        let index = xml.contains("<sitemapindex");
        for loc in locs(&xml) {
            let Some(own) = w.own(&loc) else { continue };
            if index {
                maps.push_back(own);
            } else if w.in_sitemap.insert(own.clone()) {
                queue.push_back(own);
            }
        }
    }
    if !sitemap_ok {
        issue(&mut issues, "no_sitemap", &format!("{}/sitemap.xml", w.site.origin), "");
    }
    queue.push_back(home);
    for p in &w.site.pages {
        queue.push_back(format!("{}{p}", w.site.origin));
    }

    // every page, and every page they link to, until the time for pages is up
    let mut queued: HashSet<String> = HashSet::new();
    queue.retain(|u| queued.insert(u.clone()));
    let mut set: JoinSet<(String, Fetched)> = JoinSet::new();
    let mut own_of: HashMap<String, String> = HashMap::new();
    let mut timed_out = false;
    loop {
        if !timed_out && started.elapsed() >= PAGES_FOR {
            // what is being read is waited for (each read has its own timeout), nothing more is
            timed_out = true;
        }
        while !timed_out && set.len() < PARALLEL && w.results.len() + set.len() < MAX_PAGES {
            let Some(own) = queue.pop_front() else { break };
            let url = w.fetch_url(&own);
            own_of.insert(url.clone(), own);
            set.spawn(fetch(w.client.clone(), url, true));
        }
        let Some(done) = set.join_next().await else { break };
        let Ok((url, f)) = done else { continue };
        let own = own_of.remove(&url).unwrap_or(url);
        let mut next: Vec<String> = Vec::new();
        if let Some(h) = &f.html {
            for l in &h.links {
                match w.own(l) {
                    Some(o) => {
                        let from = w.linked_from.entry(o.clone()).or_default();
                        if from.len() < 5 && !from.contains(&own) {
                            from.push(own.clone());
                        }
                        next.push(o);
                    }
                    None if l.starts_with("http") && !private_host(l) => {
                        let from = w.externals.entry(l.clone()).or_default();
                        if from.len() < 3 && !from.contains(&own) {
                            from.push(own.clone());
                        }
                    }
                    None => {}
                }
            }
            next.extend(h.alternates.iter().filter_map(|(_, u)| w.own(u)));
            next.extend(h.canonical.iter().filter_map(|u| w.own(u)));
        }
        if let Some(loc) = f.location.as_deref().and_then(|l| w.own(l)) {
            next.push(loc);
        }
        for n in next {
            if w.allowed(&n) && queued.insert(n.clone()) {
                queue.push_back(n);
            }
        }
        w.results.insert(own, f);
        let (done, found) = (w.results.len(), queued.len());
        st.seo.set(key, |p| {
            p.done = done;
            p.found = found;
            p.stage = "страницы";
        });
    }
    let capped = !queue.is_empty();

    // links to other sites: each once, a few at a time
    st.seo.set(key, |p| p.stage = "ссылки на другие сайты");
    let mut ext_results: HashMap<String, Fetched> = HashMap::new();
    let mut set: JoinSet<(String, Fetched)> = JoinSet::new();
    let mut it = w.externals.keys().take(MAX_EXTERNAL).cloned().collect::<Vec<_>>().into_iter();
    let outside = external_client();
    let links_from = Instant::now();
    loop {
        while set.len() < 4 {
            if links_from.elapsed() >= EXTERNAL_FOR {
                timed_out |= it.len() > 0;
                break;
            }
            let Some(u) = it.next() else { break };
            set.spawn(fetch(outside.clone(), u, false));
        }
        let Some(done) = set.join_next().await else { break };
        if let Ok((u, f)) = done {
            ext_results.insert(u, f);
        }
    }

    st.seo.set(key, |p| p.stage = "проверки");
    check_all(&w, &mut issues, &ext_results);

    // the report: problems grouped by kind, worst first
    let mut groups: BTreeMap<&'static str, Vec<&Issue>> = BTreeMap::new();
    for i in &issues {
        groups.entry(i.code).or_default().push(i);
    }
    let rank = |s: &str| match s {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    };
    let mut list: Vec<Value> = groups
        .iter()
        .map(|(code, items)| {
            let (severity, title, help) = about(code);
            json!({ "code": code, "severity": severity, "title": title, "help": help, "count": items.len(),
                    "items": items.iter().take(MAX_ITEMS).map(|i| json!({ "url": i.url, "detail": i.detail })).collect::<Vec<_>>() })
        })
        .collect();
    list.sort_by(|a, b| {
        rank(a["severity"].as_str().unwrap_or(""))
            .cmp(&rank(b["severity"].as_str().unwrap_or("")))
            .then_with(|| b["count"].as_u64().cmp(&a["count"].as_u64()))
    });
    let mut counts: BTreeMap<&str, usize> = BTreeMap::from([("error", 0), ("warning", 0), ("notice", 0)]);
    for i in &issues {
        *counts.entry(about(i.code).0).or_insert(0) += 1;
    }
    let mut langs: BTreeMap<String, usize> = BTreeMap::new();
    for (u, f) in &w.results {
        if indexable(f, u)
            && let Some(l) = f.html.as_ref().and_then(|h| h.lang.clone())
        {
            *langs.entry(l).or_default() += 1;
        }
    }
    let mut slow: Vec<(&String, &Fetched)> = w.results.iter().filter(|(_, f)| f.html.is_some()).collect();
    slow.sort_by(|a, b| b.1.ms.cmp(&a.1.ms));
    let ms: Vec<u64> = w.results.values().filter(|f| f.html.is_some()).map(|f| f.ms).collect();
    // what each indexable page says of itself, by path: for the search reports, and to notice
    // what changed since the last check
    let mut meta: BTreeMap<String, [String; 3]> = BTreeMap::new();
    for (u, f) in &w.results {
        if f.status == 200
            && indexable(f, u)
            && let (Some(h), Some(path)) = (&f.html, u.strip_prefix(w.site.origin.as_str()))
        {
            let clean = |s: &Option<String>| s.as_deref().map(str::trim).unwrap_or("").to_owned();
            meta.insert(if path.is_empty() { "/".to_owned() } else { path.to_owned() }, [clean(&h.title), clean(&h.description), h.h1.first().cloned().unwrap_or_default()]);
        }
    }
    json!({
        "site": w.site.id, "origin": w.site.origin, "base": w.site.base,
        "finished": now_rfc3339(), "seconds": started.elapsed().as_secs(),
        "pages": ms.len(), "urls": w.results.len(), "sitemap": w.in_sitemap.len(), "external": ext_results.len(),
        "averageMs": if ms.is_empty() { 0 } else { ms.iter().sum::<u64>() / ms.len() as u64 },
        "capped": capped, "timedOut": timed_out, "counts": counts, "issues": list,
        "langs": langs.iter().map(|(l, n)| json!({ "lang": l, "pages": n })).collect::<Vec<_>>(),
        "slowest": slow.iter().take(10).map(|(u, f)| json!({ "url": u, "ms": f.ms, "bytes": f.bytes })).collect::<Vec<_>>(),
        "meta": meta,
    })
}

/// How wide a text is in search results: Chinese, Japanese and Korean letters count twice, as
/// the snippet limits are in pixels.
fn width(s: &str) -> usize {
    s.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 => 2,
            _ => 1,
        })
        .sum()
}

/// `63 симв.`, or for wide scripts `35 симв. (как 70)`.
fn length(s: &str) -> String {
    let (n, w) = (s.chars().count(), width(s));
    if w == n { format!("{n} симв.") } else { format!("{n} симв. (как {w})") }
}

fn indexable(f: &Fetched, url: &str) -> bool {
    let Some(h) = &f.html else { return false };
    !h.robots.as_deref().is_some_and(|r| r.to_ascii_lowercase().contains("noindex")) && h.canonical.as_deref().is_none_or(|c| c == url)
}

fn check_all(w: &Walk, issues: &mut Vec<Issue>, externals: &HashMap<String, Fetched>) {
    let mut urls: Vec<&String> = w.results.keys().collect();
    urls.sort();
    let multi_lang = w.site.languages.len() > 1;
    let this_month = months_of(&crate::util::rfc3339(crate::util::now_secs())).unwrap_or(0);
    let mut titles: HashMap<(String, String), Vec<&String>> = HashMap::new();
    let mut descs: HashMap<(String, String), Vec<&String>> = HashMap::new();
    for url in &urls {
        let f = &w.results[*url];
        let from = w.linked_from.get(*url);
        if let Some(e) = &f.error {
            issue(issues, "unreachable", url, e.clone());
            continue;
        }
        match f.status {
            200 => {}
            301 | 302 | 303 | 307 | 308 => {
                let to = f.location.clone().unwrap_or_default();
                if w.in_sitemap.contains(*url) {
                    issue(issues, "redirect_in_sitemap", url, format!("→ {to}"));
                } else if let Some(from) = from {
                    issue(issues, "redirect_link", url, format!("→ {to}; ссылаются: {}", from.join(", ")));
                }
                continue;
            }
            s => {
                if w.in_sitemap.contains(*url) {
                    issue(issues, "broken", url, format!("ответ {s}"));
                }
                if let Some(from) = from {
                    issue(issues, "broken_link", url, format!("ответ {s}; ссылаются: {}", from.join(", ")));
                } else if !w.in_sitemap.contains(*url) {
                    issue(issues, "broken", url, format!("ответ {s}"));
                }
                continue;
            }
        }
        let Some(h) = &f.html else { continue };
        let lang = h.lang.clone().unwrap_or_default();
        let noindex = h.robots.as_deref().is_some_and(|r| r.to_ascii_lowercase().contains("noindex"));
        if noindex && w.in_sitemap.contains(*url) {
            issue(issues, "noindex_in_sitemap", url, "");
        }
        if f.ms > 1500 {
            issue(issues, "slow", url, format!("{:.1} с", f.ms as f64 / 1000.0));
        }
        if f.bytes > 1_000_000 {
            issue(issues, "heavy", url, format!("{:.1} МБ", f.bytes as f64 / 1e6));
        }
        if h.jsonld_errors > 0 {
            issue(issues, "jsonld_invalid", url, format!("блоков с ошибкой: {}", h.jsonld_errors));
        }
        if h.http_assets > 0 {
            issue(issues, "http_assets", url, format!("{}", h.http_assets));
        }
        if h.lang.is_none() {
            issue(issues, "lang_missing", url, "");
        }
        if !noindex && h.canonical.as_deref().is_none_or(|c| c == *url) {
            if h.schema.is_empty() && h.jsonld_errors == 0 {
                issue(issues, "schema_missing", url, "");
            }
            if h.questions >= 2 && !h.schema.iter().any(|t| t == "FAQPage" || t == "QAPage") {
                issue(issues, "faq_no_schema", url, format!("вопросов на странице: {}", h.questions));
            }
            if let Some(d) = &h.modified
                && let Some(m) = months_of(d)
                && this_month - m >= 18
            {
                issue(issues, "date_old", url, format!("обновлялась {}", d.get(..10).unwrap_or(d)));
            }
        }
        if noindex {
            continue;
        }
        match &h.canonical {
            None => issue(issues, "canonical_missing", url, ""),
            Some(c) if c != *url && w.in_sitemap.contains(*url) => issue(issues, "canonical_other", url, format!("→ {c}")),
            Some(_) => {}
        }
        if let Some(c) = h.canonical.as_deref().and_then(|c| w.own(c))
            && c != **url
            && w.results.get(&c).is_some_and(|cf| cf.status != 200)
        {
            issue(issues, "canonical_broken", url, c);
        }
        if !indexable(f, url) {
            continue;
        }
        if !w.in_sitemap.is_empty() && !w.in_sitemap.contains(*url) {
            issue(issues, "not_in_sitemap", url, "");
        }
        match h.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            None => issue(issues, "title_missing", url, ""),
            Some(t) => {
                let n = width(t);
                if n > 60 {
                    issue(issues, "title_long", url, format!("{}: {t}", length(t)));
                } else if n < 15 {
                    issue(issues, "title_short", url, format!("{}: {t}", length(t)));
                }
                titles.entry((lang.clone(), t.to_owned())).or_default().push(url);
            }
        }
        match h.description.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            None => issue(issues, "desc_missing", url, ""),
            Some(d) => {
                let n = width(d);
                if n > 160 {
                    issue(issues, "desc_long", url, length(d));
                } else if n < 50 {
                    issue(issues, "desc_short", url, format!("{}: {d}", length(d)));
                }
                descs.entry((lang.clone(), d.to_owned())).or_default().push(url);
            }
        }
        match h.h1.len() {
            0 => issue(issues, "h1_missing", url, ""),
            1 => {}
            n => issue(issues, "h1_multiple", url, format!("{n}: {}", h.h1.join(" · "))),
        }
        if h.images_without_alt > 0 {
            issue(issues, "img_alt", url, format!("{}", h.images_without_alt));
        }
        if h.images_without_size > 0 {
            issue(issues, "img_size", url, format!("{}", h.images_without_size));
        }
        if let Some(skip) = &h.heading_skip {
            issue(issues, "heading_skip", url, skip.clone());
        }
        if !h.og_title || !h.og_image {
            let miss: Vec<&str> = [(!h.og_title).then_some("og:title"), (!h.og_image).then_some("og:image")].into_iter().flatten().collect();
            issue(issues, "og_missing", url, miss.join(", "));
        }
        // language versions
        if !multi_lang {
            continue;
        }
        if h.alternates.is_empty() {
            issue(issues, "hreflang_missing", url, "");
            continue;
        }
        if !h.alternates.iter().any(|(l, _)| l.eq_ignore_ascii_case("x-default")) {
            issue(issues, "hreflang_no_default", url, "");
        }
        if !h.alternates.iter().any(|(_, u)| w.own(u).as_deref() == Some(url.as_str())) {
            issue(issues, "hreflang_no_self", url, "");
        }
        let mut have: HashSet<String> = HashSet::new();
        for (l, alt) in &h.alternates {
            let Some(alt) = w.own(alt) else { continue };
            have.insert(l.to_ascii_lowercase());
            if alt == **url || l.eq_ignore_ascii_case("x-default") {
                continue;
            }
            match w.results.get(&alt) {
                Some(af) if af.status != 200 => issue(issues, "hreflang_broken", url, format!("{l} → {alt} (ответ {})", af.status)),
                Some(af) => {
                    if let Some(ah) = &af.html
                        && !ah.alternates.iter().any(|(_, u)| w.own(u).as_deref() == Some(url.as_str()))
                    {
                        issue(issues, "hreflang_no_return", url, format!("{l}: {alt}"));
                    }
                }
                None => {}
            }
        }
        let missing: Vec<&str> = w.site.languages.iter().filter(|l| !have.contains(&l.to_ascii_lowercase())).map(String::as_str).collect();
        if !missing.is_empty() && missing.len() < w.site.languages.len() {
            issue(issues, "untranslated", url, missing.join(", "));
        }
    }
    for ((_, t), list) in &titles {
        if list.len() > 1 {
            for u in list {
                issue(issues, "title_duplicate", u, format!("«{t}» — ещё на {} стр.", list.len() - 1));
            }
        }
    }
    for ((_, d), list) in &descs {
        if list.len() > 1 {
            let short: String = d.chars().take(70).collect();
            for u in list {
                issue(issues, "desc_duplicate", u, format!("«{short}…» — ещё на {} стр.", list.len() - 1));
            }
        }
    }
    let mut ext: Vec<(&String, &Fetched)> = externals.iter().collect();
    ext.sort_by(|a, b| a.0.cmp(b.0));
    for (u, f) in ext {
        let from = w.externals.get(u).map(|v| v.join(", ")).unwrap_or_default();
        if matches!(f.status, 404 | 410) || (f.status == 0 && f.error.as_deref() == Some("не удалось подключиться")) {
            let what = if f.status == 0 { "не открывается".to_owned() } else { format!("ответ {}", f.status) };
            issue(issues, "external_broken", u, format!("{what}; ссылаются: {from}"));
        }
    }
}

// ---------------------------------------------------------------- handlers

/// The site of a server as the walk needs it, from the server's manifest.
async fn site_of(st: &Shared, server: &servers::Server, id: &str) -> Result<Site, Response> {
    let sites = servers::sites_of(st, server).await.map_err(|e| error(StatusCode::BAD_GATEWAY, &e))?;
    let s = sites
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["manifest"]["id"] == id || s["host"] == id)
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "у сервера нет такого сайта"))?;
    let m = &s["manifest"];
    let origin = m["origin"]
        .as_str()
        .map(|o| o.trim_end_matches('/').to_owned())
        .filter(|o| !o.is_empty())
        .ok_or_else(|| error(StatusCode::CONFLICT, "у сайта нет _site.json с адресом (origin)"))?;
    let base = s["base"].as_str().unwrap_or(&origin).trim_end_matches('/').to_owned();
    let languages: Vec<String> =
        m["languages"].as_array().into_iter().flatten().filter_map(|l| l["hreflang"].as_str().filter(|h| !h.is_empty()).or(l["code"].as_str()).map(str::to_owned)).collect();
    let mut pages = Vec::new();
    for p in m["pages"].as_array().into_iter().flatten() {
        for (_, path) in p["paths"].as_object().into_iter().flatten() {
            if let Some(path) = path.as_str() {
                pages.push(path.to_owned());
            }
        }
    }
    Ok(Site { id: id.to_owned(), base: if base.is_empty() { origin.clone() } else { base }, origin, languages, pages })
}

/// What a page said of itself at the last check.
#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub title: String,
    pub description: String,
    pub h1: String,
}

/// A title, description or H1 that changed between two checks.
#[derive(Clone, Debug)]
pub struct Change {
    pub path: String,
    pub day: i64,
    pub field: String,
    pub before: String,
    pub after: String,
}

fn meta_of(report: &Value) -> HashMap<String, Meta> {
    report["meta"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(path, v)| {
            let s = |i: usize| v[i].as_str().unwrap_or("").to_owned();
            (path.clone(), Meta { title: s(0), description: s(1), h1: s(2) })
        })
        .collect()
}

/// Saves a finished check: what changed on the pages since the last one, and how many of each
/// problem there were then.
fn save(c: &rusqlite::Connection, server: i64, site: &str, mut report: Value) -> rusqlite::Result<()> {
    let old: Option<Value> = c
        .query_row("SELECT report FROM seo WHERE server = ?1 AND site = ?2", params![server, site], |r| r.get::<_, String>(0))
        .optional()?
        .and_then(|r| serde_json::from_str(&r).ok());
    if let Some(old) = &old {
        let before: BTreeMap<String, u64> = old["issues"].as_array().into_iter().flatten().filter_map(|i| Some((i["code"].as_str()?.to_owned(), i["count"].as_u64()?))).collect();
        report["before"] = json!({ "finished": old["finished"], "counts": old["counts"], "issues": before });
        let (was, now) = (meta_of(old), meta_of(&report));
        let day = crate::util::now_secs().div_euclid(86_400);
        for (path, m) in &now {
            let Some(o) = was.get(path) else { continue };
            for (field, a, b) in [("title", &o.title, &m.title), ("description", &o.description, &m.description), ("h1", &o.h1, &m.h1)] {
                if a != b && !a.is_empty() && !b.is_empty() {
                    c.execute(
                        "INSERT OR REPLACE INTO seo_changes (server, site, path, day, field, before, after) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![server, site, path, day, field, a, b],
                    )?;
                }
            }
        }
    }
    c.execute("INSERT OR REPLACE INTO seo (server, site, finished, report) VALUES (?1, ?2, ?3, ?4)", params![server, site, now_rfc3339(), report.to_string()])?;
    Ok(())
}

/// Starts a check of a site in the background (one at a time per site); its handle, to wait for
/// it. It is shown as running until it ends, however it ends (`Running`), and it ends by
/// `WALK_FOR` at the latest.
pub async fn start(st: &Shared, server: i64, site: &str) -> Result<tokio::task::JoinHandle<()>, Response> {
    let s = servers::find(st, server).await?;
    let target = site_of(st, &s, site).await?;
    let key = (server, site.to_owned());
    let Some(running) = Running::start(st, key.clone()) else { return Err(error(StatusCode::CONFLICT, "проверка этого сайта уже идёт")) };
    let st2 = st.clone();
    Ok(tokio::spawn(async move {
        let _running = running;
        let Ok(report) = tokio::time::timeout(WALK_FOR, walk(&st2, &key, &s, target)).await else {
            eprintln!("seo: the walk of {key:?} took longer than {} minutes and was given up", WALK_FOR.as_secs() / 60);
            return;
        };
        let (st3, k2) = (st2.clone(), key.clone());
        let saved = blocking(move || st3.db.with(|c| save(c, k2.0, &k2.1, report))).await;
        if !matches!(saved, Ok(Ok(_))) {
            eprintln!("seo: could not save the report of {key:?}");
        }
    }))
}

/// `POST /api/seo/{server}/{site}/run` — starts a check (one at a time per site).
pub async fn run(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    match start(&st, server, &site).await {
        Ok(_) => json_ok(&json!({ "started": true })),
        Err(r) => r,
    }
}

/// Checks every site whose last check is a day old (or that was never checked), one by one.
pub async fn auto(st: &Shared) {
    let st2 = st.clone();
    let Ok(Ok(done)) = blocking(move || {
        st2.db.with(|c| {
            let mut q = c.prepare("SELECT server, site, finished FROM seo")?;
            q.query_map([], |r| Ok(((r.get::<_, i64>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()
        })
    })
    .await
    else {
        return;
    };
    let st2 = st.clone();
    let list = blocking(move || st2.db.with(|c| servers::all(c)).unwrap_or_default()).await.unwrap_or_default();
    let day_ago = crate::util::rfc3339(crate::util::now_secs() - 86_400);
    for s in list {
        let Ok(sites) = servers::sites_of(st, &s).await else { continue };
        for site in sites.as_array().into_iter().flatten() {
            let Some(id) = site["manifest"]["id"].as_str() else { continue };
            if done.get(&(s.id, id.to_owned())).is_some_and(|f| *f > day_ago) {
                continue;
            }
            // one walk at a time: wait for it (it ends by `WALK_FOR`, whatever happens in it)
            if let Ok(walk) = start(st, s.id, id).await
                && let Err(e) = walk.await
            {
                eprintln!("seo: the walk of {}/{id} failed: {e}", s.id);
            }
        }
    }
}

/// What each page said of itself at the last check, by path.
pub async fn page_meta(st: &Shared, server: i64, site: &str) -> HashMap<String, Meta> {
    let (st2, site) = (st.clone(), site.to_owned());
    let report = blocking(move || st2.db.with(|c| c.query_row("SELECT report FROM seo WHERE server = ?1 AND site = ?2", params![server, site], |r| r.get::<_, String>(0)).optional())).await;
    match report {
        Ok(Ok(Some(r))) => serde_json::from_str::<Value>(&r).map(|v| meta_of(&v)).unwrap_or_default(),
        _ => HashMap::new(),
    }
}

/// The changes the checks saw on a site's pages.
pub async fn changes(st: &Shared, server: i64, site: &str) -> Vec<Change> {
    let (st2, site) = (st.clone(), site.to_owned());
    let res = blocking(move || {
        st2.db.with(|c| {
            let mut q = c.prepare("SELECT path, day, field, before, after FROM seo_changes WHERE server = ?1 AND site = ?2 ORDER BY day DESC LIMIT 2000")?;
            q.query_map(params![server, site], |r| Ok(Change { path: r.get(0)?, day: r.get(1)?, field: r.get(2)?, before: r.get(3)?, after: r.get(4)? }))?.collect::<rusqlite::Result<Vec<_>>>()
        })
    })
    .await;
    match res {
        Ok(Ok(v)) => v,
        _ => Vec::new(),
    }
}

/// `GET /api/seo/{server}/{site}` — the last report and the check in progress, if any.
pub async fn get_report(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    let running = st.seo.get(&(server, site.clone()));
    let st2 = st.clone();
    let res = blocking(move || {
        st2.db.with(|c| c.query_row("SELECT report FROM seo WHERE server = ?1 AND site = ?2", params![server, site], |r| r.get::<_, String>(0)).optional())
    })
    .await;
    match res {
        Ok(Ok(r)) => {
            let report = r.and_then(|r| serde_json::from_str::<Value>(&r).ok()).map(|mut v| {
                if let Some(o) = v.as_object_mut() {
                    o.remove("meta");
                }
                v
            });
            json_ok(&json!({ "report": report, "running": running }))
        }
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `GET /api/seo` — the last check of every site, in short, and the checks in progress.
pub async fn summary(State(st): State<Shared>) -> Response {
    let st2 = st.clone();
    let res = blocking(move || {
        st2.db.with(|c| {
            // three numbers of each report, read by SQLite (a report with its pages' texts is large)
            let mut q = c.prepare("SELECT server, site, json_extract(report, '$.finished'), json_extract(report, '$.pages'), json_extract(report, '$.counts') FROM seo")?;
            q.query_map([], |r| {
                let counts: Value = r.get::<_, Option<String>>(4)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
                Ok(json!({ "server": r.get::<_, i64>(0)?, "site": r.get::<_, String>(1)?, "finished": r.get::<_, Option<String>>(2)?, "pages": r.get::<_, Option<i64>>(3)?, "counts": counts }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
    })
    .await;
    let running: Vec<Value> =
        st.seo.running.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|((s, site), p)| json!({ "server": s, "site": site, "progress": p })).collect();
    match res {
        Ok(Ok(list)) => json_ok(&json!({ "reports": list, "running": running })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_and_sitemaps() {
        let r = Robots::parse("User-agent: *\nDisallow: /admin\nDisallow:\n\nUser-agent: Bad\nDisallow: /\nSitemap: https://x.com/sitemap.xml # main\n");
        assert!(!r.allowed(CRAWLER, "/admin/x") && r.allowed(CRAWLER, "/a/") && !r.allowed("bad", "/a/"));
        assert_eq!(r.sitemaps, vec!["https://x.com/sitemap.xml".to_owned()]);
        assert_eq!(
            locs("<urlset><url><loc> https://x.com/a?b=1&amp;c=2 </loc></url><url><loc>https://x.com/b/</loc></url></urlset>"),
            vec!["https://x.com/a?b=1&c=2", "https://x.com/b/"]
        );
    }

    #[test]
    fn changes_between_checks() {
        let db = crate::db::Db::memory();
        let report = |title: &str, count: u64| json!({ "finished": "x", "counts": {}, "issues": [{ "code": "title_long", "count": count }], "meta": { "/a/": [title, "d", "h"], "/b/": ["B", "d", "h"] } });
        db.with(|c| save(c, 1, "demo", report("Old title", 5))).unwrap();
        db.with(|c| save(c, 1, "demo", report("New title", 3))).unwrap();
        let (path, field, before, after): (String, String, String, String) =
            db.with(|c| c.query_row("SELECT path, field, before, after FROM seo_changes", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))).unwrap();
        assert_eq!((path.as_str(), field.as_str(), before.as_str(), after.as_str()), ("/a/", "title", "Old title", "New title"));
        let saved: Value = db.with(|c| c.query_row("SELECT report FROM seo", [], |r| r.get::<_, String>(0))).map(|r| serde_json::from_str(&r).unwrap()).unwrap();
        assert_eq!(saved["before"]["issues"]["title_long"], 5);
    }

    #[test]
    fn private_addresses() {
        for u in ["http://127.0.0.1:8080/", "http://10.0.0.5/", "http://169.254.169.254/latest/", "http://[::1]/", "http://localhost/", "http://router/", "http://nas.local/", "http://100.64.1.1/", "http://[::ffff:127.0.0.1]/", "http://[::ffff:a9fe:a9fe]/"] {
            assert!(private_host(u), "{u}");
        }
        for u in ["https://github.com/x", "http://8.8.8.8/", "https://tools.example.com/", "http://[::ffff:8.8.8.8]/"] {
            assert!(!private_host(u), "{u}");
        }
    }

    #[tokio::test]
    async fn names_that_point_inside_are_not_reached() {
        use reqwest::dns::Resolve;
        // `localhost` is a name like any other to the resolver, and it points inside
        let err = PublicOnly.resolve("localhost".parse().unwrap()).await.err().expect("refused");
        assert!(err.to_string().contains("private"), "{err}");
    }

    #[test]
    fn widths() {
        assert_eq!(width("Сжать PDF"), 9);
        assert_eq!(width("PDFの圧縮"), 9);
        assert_eq!(length("PDFの圧縮"), "6 симв. (как 9)");
        assert_eq!(length("abc"), "3 симв.");
    }

    #[test]
    fn reading_a_page() {
        let html = r#"<!doctype html><html lang="ru"><head><title> Сжать  PDF </title>
            <meta name="description" content="Описание"><link rel="canonical" href="/ru/x/">
            <link rel="alternate" hreflang="en" href="https://x.com/x/"><link rel="alternate" hreflang="ru" href="/ru/x/">
            <meta property="og:title" content="t"><script type="application/ld+json">{bad</script></head>
            <body><h1>Один</h1><img src="a.png"><img src="b.png" alt=""><a href="/ru/y/#top">y</a><a href="/ru/y/">y</a>
            <a href="mailto:a@b.c">m</a><a href="https://other.example/p">o</a>
            <article><h2>Раздел</h2><img src="/c.webp" alt=" "><img src="/d.webp" alt="Схема" width="800" height="450"><h4>Глубже</h4></article></body></html>"#;
        let p = read_page(html, &Url::parse("https://x.com/ru/x/").unwrap());
        assert_eq!(p.title.as_deref(), Some("Сжать PDF"));
        assert_eq!(p.description.as_deref(), Some("Описание"));
        assert_eq!(p.canonical.as_deref(), Some("https://x.com/ru/x/"));
        assert_eq!(p.lang.as_deref(), Some("ru"));
        assert_eq!(p.alternates.len(), 2);
        assert_eq!(p.h1, vec!["Один".to_owned()]);
        assert_eq!(p.images_without_alt, 2);
        assert_eq!(p.images_without_size, 1);
        assert_eq!(p.heading_skip.as_deref(), Some("H2 → H4 «Глубже»"));
        assert_eq!(p.links, vec!["https://x.com/ru/y/".to_owned(), "https://other.example/p".to_owned()]);
        assert_eq!(p.jsonld_errors, 1);
        assert!(p.og_title && !p.og_image);
    }

    #[test]
    fn for_ai() {
        let html = r#"<html><head><script type="application/ld+json">{"@context":"https://schema.org","@graph":[
            {"@type":["WebApplication","SoftwareApplication"],"name":"x"},{"@type":"Article","dateModified":"2024-02-10T10:00:00Z","author":{"@type":"Organization"}}]}</script></head>
            <body><h2>Это безопасно?</h2><h2>Как сжать</h2><details><summary>Сколько стоит?</summary>0</details></body></html>"#;
        let p = read_page(html, &Url::parse("https://x.com/").unwrap());
        assert_eq!(p.schema, ["WebApplication", "SoftwareApplication", "Article", "Organization"]);
        assert_eq!(p.questions, 2);
        assert_eq!(p.modified.as_deref(), Some("2024-02-10T10:00:00Z"));
        assert_eq!(months_of("2026-12-06").unwrap() - months_of("2024-02-10T10").unwrap(), 34);
        assert_eq!(months_of("вчера"), None);

        // a group of its own wins over `*`; several names share a group's rules
        let closed = |txt: &str| ai_closed(&Robots::parse(txt));
        assert!(closed("User-agent: *\nDisallow: /admin\n").is_empty());
        assert_eq!(closed("User-agent: *\nDisallow: /\n").len(), AI_ROBOTS.len());
        assert_eq!(closed("User-agent: GPTBot\nUser-agent: OAI-SearchBot\nDisallow: /\n\nUser-agent: *\nAllow: /\n"), ["OAI-SearchBot"]);
        assert_eq!(closed("User-agent: *\nDisallow: /\n\nUser-agent: PerplexityBot\nDisallow: /private\n").contains(&"PerplexityBot"), false);
        // `/*` closes all of it, as `/` does; an `Allow: /` as long as the `Disallow` opens it
        assert_eq!(closed("User-agent: *\nDisallow: /*\n").len(), AI_ROBOTS.len());
        assert!(closed("User-agent: *\nDisallow: /\nAllow: /\n").is_empty());
        // `*` among other names in a run of `User-agent` lines keeps its rules
        assert_eq!(closed("User-agent: Bingbot\nUser-agent: *\nDisallow: /\n").len(), AI_ROBOTS.len());
    }

    #[test]
    fn robots_by_rfc_9309() {
        let r = Robots::parse(
            "User-agent: Googlebot\nUser-agent: *\nDisallow: /private\nAllow: /private/open\nDisallow: /*.pdf$\nDisallow: /search*q=\n\n\
             User-agent: Yandex\nClean-param: ref\nDisallow: /\n\nUser-agent: Googlebot-Image\nDisallow:\n",
        );
        // a run of `User-agent` lines shares its rules; the old reading lost them for Googlebot
        for agent in ["Googlebot", "googlebot", "SomeBot"] {
            assert!(!r.allowed(agent, "/private/x"), "{agent}");
            assert!(r.allowed(agent, "/"), "{agent}");
        }
        // the longest rule wins: `Allow` over a shorter `Disallow`
        assert!(r.allowed(CRAWLER, "/private/open/doc"));
        assert!(!r.allowed(CRAWLER, "/private/other"));
        // `*` and `$`
        assert!(!r.allowed(CRAWLER, "/files/a.pdf") && r.allowed(CRAWLER, "/files/a.pdf.html"));
        assert!(!r.allowed(CRAWLER, "/search?x=1&q=pdf") && r.allowed(CRAWLER, "/search?x=1"));
        // a group of its own, even without rules, instead of `*`; other lines do not end a run
        assert!(r.allowed("Googlebot-Image", "/private/x"));
        assert!(!r.allowed("Yandex", "/"));
        // as long, `Allow` wins
        let tie = Robots::parse("User-agent: *\nDisallow: /page\nAllow: /page\n");
        assert!(tie.allowed(CRAWLER, "/page"));
        // the groups that name a robot are read as one
        let split = Robots::parse("User-agent: a\nDisallow: /x\n\nUser-agent: b\nDisallow: /\n\nUser-agent: a\nAllow: /x/y\n");
        assert!(!split.allowed("a", "/x/z") && split.allowed("a", "/x/y") && split.allowed("a", "/"));
        // percent-encoding: escapes of letters are letters, the rest compared in upper case,
        // other characters escaped; a written `%2A` is a star, not any run of characters
        let enc = Robots::parse("User-agent: *\nDisallow: /%7Ejoe/\nDisallow: /ツ\nDisallow: /a%2fb\nDisallow: /lit%2Aeral\n");
        assert!(!enc.allowed(CRAWLER, "/~joe/x") && !enc.allowed(CRAWLER, "/%7ejoe/x"));
        assert!(!enc.allowed(CRAWLER, "/%E3%83%84/x") && !enc.allowed(CRAWLER, "/%e3%83%84"));
        assert!(!enc.allowed(CRAWLER, "/a%2Fb") && enc.allowed(CRAWLER, "/a/b"));
        assert!(!enc.allowed(CRAWLER, "/lit%2aeral") && enc.allowed(CRAWLER, "/litXeral"));
        // nothing at all: everything may be read
        assert!(Robots::parse("").allowed(CRAWLER, "/anything"));
        assert!(matches(b"/a*b*c$", b"/aXbYc") && !matches(b"/a*b*c$", b"/aXbYcZ") && matches(b"*", b"/"));
    }
}
