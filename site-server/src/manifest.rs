//! `<site dir>/_site.json`, written by each site's build: languages, article types and their
//! routes, tools, static pages. Plus small caches for it and for the shell templates.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use crate::template::Template;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub origin: String,
    pub default_lang: String,
    /// Live languages, in display order.
    pub languages: Vec<Language>,
    #[serde(default)]
    pub articles: BTreeMap<String, ArticleType>,
    #[serde(default)]
    pub tools: BTreeMap<String, Tool>,
    #[serde(default)]
    pub pages: Vec<Page>,
    /// What the site counts as its actions (`stats` in its `site.config.js`); a site that says
    /// nothing has the common ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<SiteStats>,
    /// The picture shared links show (1200×630), `{lang}` for one per language: `/og/{lang}.png`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub og_image: Option<String>,
    /// The site's square logo, for the publisher in structured data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// Path prefixes of the build whose files never change under the same address (a new
    /// version gets a new path: `/ocr/`), served to be cached for a year.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub immutable: Vec<String>,
    /// The person who writes the articles (`author` in the site's `site.config.js`): the articles'
    /// structured data names them instead of the site. None: the site is the author.
    #[serde(default, deserialize_with = "person", skip_serializing_if = "Option::is_none")]
    pub author: Option<Person>,
    /// The person who checks the articles before they go out: `reviewedBy` of the article's page.
    #[serde(default, deserialize_with = "person", skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<Person>,
    /// The site's IndexNow key (its build serves `/<key>.txt`): with it the server tells the search
    /// engines about the articles it publishes, edits and takes down (`indexnow.rs`). Public by design.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index_now_key: Option<String>,
    /// The most links an article gets from the other articles' search phrases in its text
    /// (`autoLinks` in the site's `site.config.js`: a number, or `true` for 3; `autolink.rs`).
    /// 0: none.
    #[serde(default, deserialize_with = "auto_links", skip_serializing_if = "is_zero")]
    pub auto_links: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// `autoLinks`: `true` is the default number, a number is kept up to the most there may be;
/// anything else is none (a site must not stop loading over it).
fn auto_links<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Bool(true) => crate::autolink::DEFAULT,
        serde_json::Value::Number(n) => n.as_u64().map_or(0, |n| n.min(crate::autolink::MAX as u64) as usize),
        _ => 0,
    })
}

/// The actions of a site: the events its pages send, which of them make the funnel, and which
/// one is the goal.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SiteStats {
    /// The event that counts as the target action; by default the funnel's last step.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal: String,
    /// The steps after "came", in order.
    #[serde(default)]
    pub funnel: Vec<String>,
    /// Every event the pages may send besides the funnel's, with its name for people: a string,
    /// or one per language (`{ "en": "Files selected", "ru": "Выбрали файлы" }`).
    #[serde(default)]
    pub events: BTreeMap<String, serde_json::Value>,
}

/// The funnel of a site that names none: a file chosen, the tool run, the result saved.
pub const STEPS: [&str; 3] = ["file", "tool_run", "download"];
/// Events every site may send: the language chosen, a link that leads away.
const COMMON: [&str; 2] = ["language", "outbound"];
pub const MAX_STEPS: usize = 8;
const MAX_EVENTS: usize = 40;

/// An event's id: lower-case letters, digits and `_`, at most 40.
pub fn event_id(s: &str) -> bool {
    (1..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl SiteStats {
    /// Without what cannot be counted: ids of another shape, steps named twice, too many.
    fn clean(mut self) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        self.funnel.retain(|s| event_id(s) && seen.insert(s.clone()));
        self.funnel.truncate(MAX_STEPS);
        self.events.retain(|k, _| event_id(k));
        while self.events.len() > MAX_EVENTS {
            self.events.pop_last();
        }
        if !event_id(&self.goal) {
            self.goal.clear();
        }
        self
    }
}

/// A real person behind the articles: a name, their page, a line about them, their profiles.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub name: String,
    /// Their page: on the site (`/about/`) or elsewhere (`https://…`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Who they are: one text, or one per language (`{ "en": "…", "ru": "…" }`).
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub description: serde_json::Value,
    /// Their photo.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// Their profiles elsewhere (`https://…`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same_as: Vec<String>,
}

impl Person {
    /// What they are said to be in `lang`, else in `fallback`; a plain text is the same in all.
    pub fn description(&self, lang: &str, fallback: &str) -> Option<&str> {
        let s = match &self.description {
            serde_json::Value::String(s) => Some(s.as_str()),
            serde_json::Value::Object(map) => [lang, fallback]
                .iter()
                .find_map(|l| map.get(*l).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty())),
            _ => None,
        };
        s.map(str::trim).filter(|s| !s.is_empty())
    }
}

/// An address a page may name: the site's own path or a web address.
fn address(s: &str) -> bool {
    (s.starts_with('/') && !s.starts_with("//")) || s.starts_with("https://") || s.starts_with("http://")
}

/// A person as the site describes them: a name alone (`"Jane Doe"`) or an object. Anything else,
/// or no name, is no person, so a mistake there never takes the site's articles down.
fn person<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Person>, D::Error> {
    let p = match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(name) => Person { name, ..Person::default() },
        v @ serde_json::Value::Object(_) => match serde_json::from_value::<Person>(v) {
            Ok(p) => p,
            Err(_) => return Ok(None),
        },
        _ => return Ok(None),
    };
    let name = p.name.trim().to_owned();
    if name.is_empty() {
        return Ok(None);
    }
    let keep = |s: String| if address(s.trim()) { s.trim().to_owned() } else { String::new() };
    let description = match p.description {
        d @ (serde_json::Value::String(_) | serde_json::Value::Object(_)) => d,
        _ => serde_json::Value::Null,
    };
    Ok(Some(Person {
        name,
        url: keep(p.url),
        description,
        image: keep(p.image),
        same_as: p.same_as.into_iter().map(|s| s.trim().to_owned()).filter(|s| address(s) && !s.starts_with('/')).collect(),
    }))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Language {
    pub code: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub hreflang: String,
    #[serde(default)]
    pub dir: String,
}

impl Language {
    pub fn hreflang(&self) -> &str {
        if self.hreflang.is_empty() { &self.code } else { &self.hreflang }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleType {
    /// `/guides/{slug}/`
    pub route: String,
    /// `/guides/`
    pub index: String,
    #[serde(default = "per_page")]
    pub per_page: i64,
    /// Optional list page title/description per language (else the list shell's
    /// `title-<type>` / `description-<type>` cut snippets, else the type name).
    #[serde(default)]
    pub title: BTreeMap<String, String>,
    #[serde(default)]
    pub description: BTreeMap<String, String>,
}

fn per_page() -> i64 {
    20
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Tool {
    pub route: String,
    #[serde(default)]
    pub langs: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Page {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub paths: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq)]
pub enum Route {
    /// `canonical` is false when the request lacked the trailing slash.
    Article { lang: String, kind: String, slug: String, canonical: bool },
    List { lang: String, kind: String, page: i64 },
    Redirect(String),
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let mut m: Manifest = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        m.origin = m.origin.trim_end_matches('/').to_owned();
        if m.languages.is_empty() {
            return Err("languages is empty".into());
        }
        if !m.languages.iter().any(|l| l.code == m.default_lang) {
            return Err(format!("defaultLang {:?} is not among languages", m.default_lang));
        }
        if m.id.is_empty() {
            return Err("id is empty".into());
        }
        m.stats = m.stats.map(SiteStats::clean);
        m.immutable.retain(|p| {
            let ok = immutable_prefix(p);
            if !ok {
                eprintln!("warning: {}: immutable {p:?} is not a path prefix like /ocr/: ignored", m.id);
            }
            ok
        });
        // a key of another shape would only be refused by the engines
        if let Some(k) = m.index_now_key.take() {
            if crate::indexnow::valid_key(&k) {
                m.index_now_key = Some(k);
            } else {
                eprintln!("warning: {}: indexNowKey is not 8–128 letters, digits and dashes, IndexNow is off", m.id);
            }
        }
        Ok(m)
    }

    /// Whether the file at `path` is one the site says never changes (`immutable`).
    pub fn is_immutable(&self, path: &str) -> bool {
        self.immutable.iter().any(|p| path.starts_with(p.as_str()))
    }

    /// The funnel's steps after "came".
    pub fn steps(&self) -> Vec<String> {
        match &self.stats {
            Some(s) if !s.funnel.is_empty() => s.funnel.clone(),
            _ => STEPS.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    /// The event that counts as the target action.
    pub fn goal(&self) -> String {
        match &self.stats {
            Some(s) if !s.goal.is_empty() => s.goal.clone(),
            _ => self.steps().pop().unwrap_or_else(|| "download".to_owned()),
        }
    }

    /// Whether the site's pages may send this event: its funnel, its goal, the events it names,
    /// and the common ones.
    pub fn accepts(&self, event: &str) -> bool {
        accepts(Some(self), event)
    }

    pub fn lang(&self, code: &str) -> Option<&Language> {
        self.languages.iter().find(|l| l.code == code)
    }

    pub fn default(&self) -> &Language {
        self.lang(&self.default_lang).expect("checked in parse")
    }

    pub fn codes(&self) -> Vec<&str> {
        self.languages.iter().map(|l| l.code.as_str()).collect()
    }

    /// `""` for the default language, `/ru` for the others.
    pub fn prefix(&self, lang: &str) -> String {
        if lang == self.default_lang { String::new() } else { format!("/{lang}") }
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    /// An address on the site as an absolute URL: `/a.png` → `https://site/a.png`; absolute ones as they are.
    pub fn absolute(&self, src: &str) -> String {
        if src.starts_with('/') && !src.starts_with("//") { self.url(src) } else { src.to_owned() }
    }

    /// The site's picture for shared links in a language, as a path.
    pub fn og_image(&self, lang: &str) -> Option<String> {
        self.og_image.as_ref().map(|p| p.replace("{lang}", lang))
    }

    pub fn home_path(&self, lang: &str) -> String {
        format!("{}/", self.prefix(lang))
    }

    pub fn article_path(&self, kind: &str, slug: &str, lang: &str) -> Option<String> {
        let t = self.articles.get(kind)?;
        Some(format!("{}{}", self.prefix(lang), t.route.replace("{slug}", slug)))
    }

    pub fn list_path(&self, kind: &str, lang: &str, page: i64) -> Option<String> {
        let t = self.articles.get(kind)?;
        Some(if page > 1 {
            format!("{}{}page/{page}/", self.prefix(lang), t.index)
        } else {
            format!("{}{}", self.prefix(lang), t.index)
        })
    }

    /// The tool's page in `lang` if it exists there, else in the default language.
    pub fn tool_path(&self, id: &str, lang: &str) -> Option<String> {
        let t = self.tools.get(id)?;
        let in_lang = t.langs.is_empty() || t.langs.iter().any(|l| l == lang);
        let lang = if in_lang && self.lang(lang).is_some() { lang } else { &self.default_lang };
        Some(format!("{}{}", self.prefix(lang), t.route))
    }

    /// The language a path belongs to and the rest of the path (`/ru/guides/x/` → ru, `/guides/x/`).
    pub fn split_lang<'a>(&self, path: &'a str) -> (&Language, &'a str) {
        for l in &self.languages {
            if l.code != self.default_lang
                && let Some(rest) = path.strip_prefix('/').and_then(|p| p.strip_prefix(l.code.as_str()))
                && rest.starts_with('/')
            {
                return (l, rest);
            }
        }
        (self.default(), path)
    }

    /// Article and list routes; `None` for everything else (static files, tools, pages).
    pub fn route(&self, path: &str) -> Option<Route> {
        let (lang, rest) = self.split_lang(path);
        let code = || lang.code.clone();
        for (kind, t) in &self.articles {
            if rest == t.index {
                return Some(Route::List { lang: code(), kind: kind.clone(), page: 1 });
            }
            if let Some(n) = rest.strip_prefix(t.index.as_str()).and_then(|r| r.strip_prefix("page/"))
                && let Some(n) = n.strip_suffix('/')
                && !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
            {
                let page: i64 = n.parse().ok()?;
                if page <= 1 || n.starts_with('0') {
                    return Some(Route::Redirect(self.list_path(kind, &lang.code, page.max(1))?));
                }
                return Some(Route::List { lang: code(), kind: kind.clone(), page });
            }
            if !t.index.is_empty() && t.index.ends_with('/') && format!("{rest}/") == t.index {
                return Some(Route::Redirect(format!("{path}/")));
            }
        }
        for (kind, t) in &self.articles {
            let Some((pre, post)) = t.route.split_once("{slug}") else { continue };
            let slug_of = |r: &str| {
                r.strip_prefix(pre)
                    .and_then(|r| r.strip_suffix(post))
                    .filter(|s| !s.is_empty() && !s.contains('/'))
                    .map(str::to_owned)
            };
            if let Some(slug) = slug_of(rest) {
                return Some(Route::Article { lang: code(), kind: kind.clone(), slug, canonical: true });
            }
            // `/guides/x` for `/guides/{slug}/`: only worth a redirect if the article exists
            if post.ends_with('/')
                && !rest.ends_with('/')
                && let Some(slug) = slug_of(&format!("{rest}/")).filter(|s| !s.contains('.'))
            {
                return Some(Route::Article { lang: code(), kind: kind.clone(), slug, canonical: false });
            }
        }
        None
    }
}

/// A prefix of the site's own paths: `/` alone would freeze every file, `//` names another host,
/// and `..` or `\` would not match the paths the server serves.
fn immutable_prefix(p: &str) -> bool {
    p.len() > 1 && p.starts_with('/') && !p.starts_with("//") && !p.contains("..") && !p.contains('\\')
}

// ---------------------------------------------------------------- file caches

pub type Stamp = (SystemTime, u64);

pub fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
}

type Loaded<T> = Result<Arc<T>, String>;

/// A file parsed once and re-read when its mtime/size changes.
pub struct FileCache<T> {
    pub path: PathBuf,
    parse: fn(&[u8]) -> Result<T, String>,
    cached: Mutex<Option<(Stamp, Loaded<T>)>>,
}

impl<T> FileCache<T> {
    pub fn new(path: PathBuf, parse: fn(&[u8]) -> Result<T, String>) -> Self {
        Self { path, parse, cached: Mutex::new(None) }
    }

    /// Blocking (reads the file).
    pub fn get(&self) -> Loaded<T> {
        let Some(st) = stamp(&self.path) else {
            *self.cached.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(format!("нет файла {}", self.path.display()));
        };
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, loaded)) = cached.as_ref()
            && *s == st
        {
            return loaded.clone();
        }
        let loaded = std::fs::read(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|b| (self.parse)(&b))
            .map(Arc::new)
            .map_err(|e| {
                eprintln!("warning: cannot read {}: {e}", self.path.display());
                format!("не удалось прочитать {}: {e}", self.path.display())
            });
        *cached = Some((st, loaded.clone()));
        loaded
    }
}

/// Parsed shell templates by path.
#[derive(Default)]
pub struct Shells {
    cached: Mutex<HashMap<PathBuf, (Stamp, Option<Arc<Template>>)>>,
}

impl Shells {
    /// `None` when the file is missing or broken (logged once per version of the file).
    pub fn get(&self, path: &Path) -> Option<Arc<Template>> {
        let st = stamp(path)?;
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, t)) = cached.get(path)
            && *s == st
        {
            return t.clone();
        }
        let t = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|src| Template::parse(&src))
            .map(Arc::new)
            .map_err(|e| eprintln!("warning: shell {}: {e}", path.display()))
            .ok();
        cached.insert(path.to_owned(), (st, t.clone()));
        t
    }
}

/// `<dir>{prefix}/_shell/<kind>/index.html`
pub fn shell_path(dir: &Path, m: &Manifest, lang: &str, kind: &str) -> PathBuf {
    let prefix = m.prefix(lang);
    let mut p = dir.to_owned();
    if !prefix.is_empty() {
        p.push(prefix.trim_start_matches('/'));
    }
    p.join("_shell").join(kind).join("index.html")
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Manifest {
        Manifest::parse(
            r#"{ "id": "tools", "name": "Example Tools", "origin": "https://tools.example.com/", "defaultLang": "en",
              "languages": [{"code":"en","name":"English","hreflang":"en","dir":"ltr"},
                            {"code":"ru","name":"Русский","hreflang":"ru","dir":"ltr"},
                            {"code":"pt-br","name":"Português","hreflang":"pt-BR","dir":"ltr"}],
              "articles": { "guides": {"route":"/guides/{slug}/","index":"/guides/","perPage":2},
                            "blog": {"route":"/blog/{slug}/","index":"/blog/"} },
              "tools": { "compress": {"route":"/compress-pdf/","langs":["en","ru"]} },
              "pages": [] }"#
                .as_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn people_are_read_kindly() {
        let with = |people: &str| {
            Manifest::parse(format!(r#"{{ "id": "x", "name": "X", "origin": "https://x.com", "defaultLang": "en", "languages": [{{"code":"en"}},{{"code":"ru"}}], {people} }}"#).as_bytes())
                .unwrap()
        };
        // a name alone; an object with what may be shown kept and the rest dropped
        let m = with(r#""author": "Jane Doe", "reviewer": { "name": "John", "url": "javascript:x", "image": "//cdn.x/a.png", "sameAs": ["http://a.b", "ftp://c"], "description": 3 }"#);
        assert_eq!(m.author, Some(Person { name: "Jane Doe".into(), ..Person::default() }));
        assert_eq!(m.reviewer, Some(Person { name: "John".into(), same_as: vec!["http://a.b".into()], ..Person::default() }));
        // no one: none named, no name, another shape; the site is read all the same
        for people in [r#""author": null"#, r#""author": { "name": "" }"#, r#""author": 1, "reviewer": [1]"#, r#""author": { "name": "J", "sameAs": "x" }"#] {
            let m = with(people);
            assert!(m.author.is_none() && m.reviewer.is_none(), "{people}");
        }
        // who they are: in the page's language, else the site's, else not said; one text is for every language
        let m = with(r#""author": { "name": "J", "description": { "en": "Writes.", "ru": " " } }"#);
        let p = m.author.unwrap();
        assert_eq!((p.description("ru", "en"), p.description("de", "en"), p.description("de", "fr")), (Some("Writes."), Some("Writes."), None));
        let p = with(r#""author": { "name": "J", "description": " Пишет. " }"#).author.unwrap();
        assert_eq!(p.description("en", "en"), Some("Пишет."));
    }

    #[test]
    fn routes() {
        let m = sample();
        let art = |lang: &str, kind: &str, slug: &str, canonical| {
            Some(Route::Article { lang: lang.into(), kind: kind.into(), slug: slug.into(), canonical })
        };
        let list = |lang: &str, kind: &str, page| Some(Route::List { lang: lang.into(), kind: kind.into(), page });
        assert_eq!(m.route("/guides/compress-pdf-for-email/"), art("en", "guides", "compress-pdf-for-email", true));
        assert_eq!(m.route("/ru/guides/x/"), art("ru", "guides", "x", true));
        assert_eq!(m.route("/pt-br/blog/y/"), art("pt-br", "blog", "y", true));
        assert_eq!(m.route("/ru/guides/x"), art("ru", "guides", "x", false));
        assert_eq!(m.route("/guides/"), list("en", "guides", 1));
        assert_eq!(m.route("/ru/guides/page/3/"), list("ru", "guides", 3));
        assert_eq!(m.route("/guides/page/1/"), Some(Route::Redirect("/guides/".into())));
        assert_eq!(m.route("/guides/page/03/"), Some(Route::Redirect("/guides/page/3/".into())));
        assert_eq!(m.route("/ru/guides"), Some(Route::Redirect("/ru/guides/".into())));
        assert_eq!(m.route("/guides/a/b/"), None);
        assert_eq!(m.route("/guides/logo.png"), None);
        assert_eq!(m.route("/compress-pdf/"), None);
        assert_eq!(m.route("/de/guides/x/"), None); // not a live language: no `/de` prefix
        assert_eq!(m.route("/"), None);
    }

    #[test]
    fn paths() {
        let m = sample();
        assert_eq!(m.origin, "https://tools.example.com");
        assert_eq!(m.article_path("guides", "a", "ru").as_deref(), Some("/ru/guides/a/"));
        assert_eq!(m.article_path("guides", "a", "en").as_deref(), Some("/guides/a/"));
        assert_eq!(m.list_path("guides", "ru", 2).as_deref(), Some("/ru/guides/page/2/"));
        assert_eq!(m.tool_path("compress", "ru").as_deref(), Some("/ru/compress-pdf/"));
        assert_eq!(m.tool_path("compress", "pt-br").as_deref(), Some("/compress-pdf/"));
        assert_eq!(m.tool_path("nope", "ru"), None);
        assert_eq!(m.default().hreflang(), "en");
        assert_eq!(shell_path(Path::new("/b"), &m, "ru", "list"), PathBuf::from("/b/ru/_shell/list/index.html"));
        assert_eq!(shell_path(Path::new("/b"), &m, "en", "article"), PathBuf::from("/b/_shell/article/index.html"));
    }

    #[test]
    fn immutable_paths() {
        let m = Manifest::parse(
            br#"{"id":"x","name":"X","origin":"o","defaultLang":"en","languages":[{"code":"en"}],
                 "immutable":["/ocr/","/","//cdn/","/a/../b/","/a\\b/","fonts/","/wasm-1.2/"]}"#,
        )
        .unwrap();
        assert_eq!(m.immutable, ["/ocr/", "/wasm-1.2/"]);
        assert!(m.is_immutable("/ocr/5.1/eng.traineddata"));
        assert!(!m.is_immutable("/ocrx.js") && !m.is_immutable("/fonts/a.woff2"));
        // a site that names none has none
        assert!(sample().immutable.is_empty() && !sample().is_immutable("/ocr/5.1/eng.traineddata"));
    }

    #[test]
    fn invalid_manifests() {
        assert!(Manifest::parse(br#"{"id":"x","name":"X","origin":"o","defaultLang":"en","languages":[]}"#).is_err());
        assert!(
            Manifest::parse(br#"{"id":"x","name":"X","origin":"o","defaultLang":"de","languages":[{"code":"en"}]}"#)
                .is_err()
        );
    }
}

/// Whether a site (one without a manifest counts the common actions) may send this event.
pub fn accepts(m: Option<&Manifest>, event: &str) -> bool {
    if COMMON.contains(&event) {
        return true;
    }
    match m.and_then(|m| m.stats.as_ref()) {
        Some(s) => s.goal == event || s.funnel.iter().any(|e| e == event) || s.events.contains_key(event) || (s.funnel.is_empty() && STEPS.contains(&event)),
        None => STEPS.contains(&event),
    }
}
