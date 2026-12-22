//! The admin API for every site on this server: static pages (from each `_site.json`) and the
//! articles in SQLite, which it can create, edit, publish and delete. The admin itself is a
//! separate app that calls this with the API key (see `access.rs`); visits are in `stats.rs`.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json,
    body::Bytes,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use rusqlite::OptionalExtension;
use serde_json::json;

use crate::{
    AppState, Shared, access,
    articles::{self, Faq},
    db::{self, Article, TextInput},
    dbkeep,
    manifest::Manifest,
    statics,
};

// ---------------------------------------------------------------- access

pub(crate) fn private(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    res
}

// ---------------------------------------------------------------- helpers

pub(crate) fn json_ok<T: Serialize>(v: &T) -> Response {
    private(Json(v).into_response())
}

pub(crate) fn error(status: StatusCode, message: &str) -> Response {
    private((status, Json(json!({ "error": message }))).into_response())
}

pub(crate) fn db_error(e: impl std::fmt::Display) -> Response {
    eprintln!("admin db error: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "ошибка базы данных, подробности в журнале сервера")
}

/// Runs blocking work (DB, files) off the async threads.
pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, Response> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        eprintln!("admin task error: {e}");
        error(StatusCode::INTERNAL_SERVER_ERROR, "внутренняя ошибка")
    })
}

/// The request carries the API key; returns who edits (`X-Admin-User`). Without `ADMIN_API_KEY`
/// the API does not exist (the site's 404 page).
pub(crate) async fn check(st: &Shared, headers: &HeaderMap) -> Result<String, Response> {
    match &st.api {
        None => Err(statics::not_found_page(st.site_for(headers), "").await),
        Some(key) if key.allows(headers) => Ok(access::author(headers)),
        Some(_) => {
            let mut res = error(StatusCode::UNAUTHORIZED, "нужен ключ API: Authorization: Bearer <ADMIN_API_KEY>");
            res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            Err(res)
        }
    }
}

fn query_map(raw: Option<String>) -> BTreeMap<String, String> {
    raw.unwrap_or_default()
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| {
            let v = percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned();
            (k.to_owned(), v)
        })
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

fn valid_slug(s: &str) -> bool {
    (1..=120).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A path on the same site: `/compress-pdf/`.
fn valid_redirect(s: &str) -> bool {
    s.starts_with('/') && !s.starts_with("//") && s.len() <= 500 && !s.chars().any(|c| c.is_whitespace() || c == '\\')
}

// ---------------------------------------------------------------- copies of the databases

const COPIED: [&str; 2] = [db::TABLES.name, crate::stats::TABLES.name];

fn backups_json(st: &AppState) -> Result<serde_json::Value, String> {
    let path = st.db.path().ok_or("the database is not a file")?;
    Ok(json!({ "keep": dbkeep::keep(&path, "BACKUP_KEEP"), "max": dbkeep::KEEP_MAX, "copies": dbkeep::copies(&path, &COPIED) }))
}

/// `GET /admin/api/backups`: how many daily copies of the databases are kept, and those there are.
pub async fn backups(State(st): State<Shared>, headers: HeaderMap) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    match blocking(move || backups_json(&st)).await {
        Ok(Ok(v)) => json_ok(&v),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct BackupsIn {
    keep: usize,
}

/// `POST /admin/api/backups` `{ keep }`: from 0 (none are made) to `max`; older ones are removed.
pub async fn set_backups(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let Some(input) = serde_json::from_slice::<BackupsIn>(&body).ok().filter(|i| i.keep <= dbkeep::KEEP_MAX) else {
        return error(StatusCode::BAD_REQUEST, &format!("число копий: от 0 до {}", dbkeep::KEEP_MAX));
    };
    let set = move || {
        dbkeep::set_keep(&st.db.path().ok_or("the database is not a file")?, input.keep, &COPIED)?;
        backups_json(&st)
    };
    match blocking(set).await {
        Ok(Ok(v)) => json_ok(&v),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

// ---------------------------------------------------------------- preview

/// Any other `/admin/*` path.
pub async fn not_found(State(st): State<Shared>, headers: HeaderMap) -> Response {
    statics::not_found_page(st.site_for(&headers), "").await
}

/// `GET /admin/preview/{id}/{lang}?until=…&sig=…`: the article as it will look, drafts
/// included, through a signed link from the API (`previews` of an article).
pub async fn preview(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path((id, lang)): Path<(i64, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    let Some(key) = &st.api else { return statics::not_found_page(st.site_for(&headers), "").await };
    if !key.preview_ok(id, &lang, query.as_deref().unwrap_or("")) {
        let page = "<!doctype html><meta charset=utf-8><title>Ссылка устарела</title>\
                    <p style=\"font:16px system-ui;margin:40px\">Ссылка на предпросмотр устарела: откройте его из админки ещё раз.";
        return private((StatusCode::FORBIDDEN, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], page).into_response());
    }
    let st2 = st.clone();
    match blocking(move || articles::preview(&st2, id, &lang)).await {
        Ok(Ok(Some(html))) => private(([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()),
        Ok(Ok(None)) => error(StatusCode::NOT_FOUND, "нет такой статьи, текста на этом языке или шаблона статьи"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

// ---------------------------------------------------------------- sites

#[derive(Serialize)]
pub struct SiteOut {
    /// Configured host; empty for the one-site `STATIC_DIR` setup.
    pub host: String,
    pub dir: String,
    /// `null` when `_site.json` is missing or unreadable; `error` then says why.
    pub manifest: Option<Arc<Manifest>>,
    pub error: Option<String>,
    /// Articles per type and status: `{"guides": {"published": 12, "draft": 1}}`.
    pub articles: BTreeMap<String, BTreeMap<String, i64>>,
    /// Per language: `{"total", "present", "fresh"}` over all articles of the site.
    pub langs: BTreeMap<String, LangCount>,
}

#[derive(Serialize, Default)]
pub struct LangCount {
    pub present: i64,
    pub fresh: i64,
}

pub fn sites_summary(st: &AppState) -> rusqlite::Result<Vec<SiteOut>> {
    st.sites
        .iter()
        .map(|site| {
            let (manifest, error) = match site.manifest.get() {
                Ok(m) => (Some(m), None),
                Err(e) => (None, Some(e)),
            };
            let mut out = SiteOut {
                host: site.host.clone(),
                dir: site.dir_display(),
                manifest: manifest.clone(),
                error,
                articles: BTreeMap::new(),
                langs: BTreeMap::new(),
            };
            if let Some(m) = manifest {
                st.db.with(|c| {
                    let mut q = c.prepare("SELECT type, status, COUNT(*) FROM articles WHERE site = ?1 GROUP BY type, status")?;
                    for r in q.query_map([&m.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
                        let (kind, status, n) = r?;
                        out.articles.entry(kind).or_default().insert(status, n);
                    }
                    let mut q = c.prepare(
                        "SELECT t.lang, COUNT(*), SUM(CASE WHEN t.lang = s.lang OR t.source_version >= s.version THEN 1 ELSE 0 END) \
                         FROM articles a JOIN texts s ON s.article_id = a.id AND s.lang = ?2 \
                         JOIN texts t ON t.article_id = a.id WHERE a.site = ?1 GROUP BY t.lang",
                    )?;
                    for r in q.query_map([&m.id, &m.default_lang], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))? {
                        let (lang, present, fresh) = r?;
                        out.langs.insert(lang, LangCount { present, fresh });
                    }
                    Ok(())
                })?;
            }
            Ok(out)
        })
        .collect()
}

/// `GET /admin/api/sites` — every site: its manifest (languages, types, tools, static pages)
/// and article counts.
pub async fn sites(State(st): State<Shared>, headers: HeaderMap) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let st2 = st.clone();
    match blocking(move || {
        crate::schedule::catch_up(&st2);
        sites_summary(&st2)
    })
    .await
    {
        Ok(Ok(sites)) => json_ok(&json!({ "sites": sites })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

// ---------------------------------------------------------------- article list

#[derive(Serialize)]
struct LangOut {
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated: Option<String>,
    /// Live address, when the article is published and the text exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(Serialize)]
struct ListRow {
    #[serde(flatten)]
    row: db::AdminRow,
    langs: BTreeMap<String, LangOut>,
    /// Languages up to date with the source, of all live languages.
    fresh: usize,
    of: usize,
}

fn lang_states(m: &Manifest, a: &Article, metas: &[&db::TextMeta]) -> (BTreeMap<String, LangOut>, usize) {
    let source = metas.iter().find(|t| t.lang == m.default_lang).copied();
    let mut fresh = 0;
    let langs = m
        .languages
        .iter()
        .map(|l| {
            let meta = metas.iter().find(|t| t.lang == l.code).copied();
            let state = db::lang_state(meta, source);
            if state == "published" {
                fresh += 1;
            }
            let url = (meta.is_some() && a.is_published())
                .then(|| m.article_path(&a.kind, &a.slug, &l.code).map(|p| m.url(&p)))
                .flatten();
            (l.code.clone(), LangOut { state, updated: meta.map(|t| t.updated.clone()), url })
        })
        .collect();
    (langs, fresh)
}

/// `GET /admin/api/articles?site=&type=&status=<draft|scheduled|published>&lacking=<lang|*>&q=&page=&per=`
pub async fn list(State(st): State<Shared>, headers: HeaderMap, RawQuery(raw): RawQuery) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let q = query_map(raw);
    let st2 = st.clone();
    let res = blocking(move || -> rusqlite::Result<serde_json::Value> {
        crate::schedule::catch_up(&st2);
        let manifests: Vec<Arc<Manifest>> = st2
            .sites
            .iter()
            .filter_map(|s| s.manifest.get().ok())
            .filter(|m| q.get("site").is_none_or(|id| *id == m.id))
            .collect();
        let sites: Vec<(String, String, Vec<String>)> = manifests
            .iter()
            .map(|m| (m.id.clone(), m.default_lang.clone(), m.languages.iter().map(|l| l.code.clone()).collect()))
            .collect();
        let per = q.get("per").and_then(|p| p.parse::<i64>().ok()).unwrap_or(50).clamp(1, 200);
        let page = q.get("page").and_then(|p| p.parse::<i64>().ok()).unwrap_or(1).max(1);
        let status = q.get("status").map(String::as_str).filter(|s| matches!(*s, "draft" | "scheduled" | "published"));
        let filter = db::AdminFilter {
            sites: &sites,
            kind: q.get("type").map(String::as_str),
            status,
            q: q.get("q").map(String::as_str),
            lacking: q.get("lacking").map(String::as_str),
            limit: per,
            offset: (page - 1) * per,
        };
        st2.db.with(|c| {
            let (total, rows) = db::admin_list(c, &filter)?;
            let ids: Vec<i64> = rows.iter().map(|r| r.article.id).collect();
            let metas = db::text_meta(c, &ids)?;
            let items: Vec<ListRow> = rows
                .into_iter()
                .map(|row| {
                    let m = manifests.iter().find(|m| m.id == row.article.site).expect("filtered by site");
                    let mine: Vec<&db::TextMeta> = metas.iter().filter(|(id, _)| *id == row.article.id).map(|(_, t)| t).collect();
                    let (langs, fresh) = lang_states(m, &row.article, &mine);
                    ListRow { langs, fresh, of: m.languages.len(), row }
                })
                .collect();
            Ok(json!({ "total": total, "page": page, "per": per, "items": items }))
        })
    })
    .await;
    match res {
        Ok(Ok(v)) => json_ok(&v),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

// ---------------------------------------------------------------- one article

#[derive(Serialize)]
struct TextOut {
    #[serde(flatten)]
    text: db::Text,
    state: &'static str,
    faq_items: Vec<Faq>,
}

fn article_json(st: &AppState, c: &rusqlite::Connection, m: &Manifest, a: &Article) -> rusqlite::Result<serde_json::Value> {
    let texts = db::texts(c, a.id)?;
    let metas: Vec<db::TextMeta> = texts
        .iter()
        .map(|t| db::TextMeta { lang: t.lang.clone(), version: t.version, source_version: t.source_version, updated: t.updated.clone() })
        .collect();
    let refs: Vec<&db::TextMeta> = metas.iter().collect();
    let (langs, fresh) = lang_states(m, a, &refs);
    let source = metas.iter().find(|t| t.lang == m.default_lang);
    let texts: BTreeMap<String, TextOut> = texts
        .into_iter()
        .map(|t| {
            let meta = metas.iter().find(|x| x.lang == t.lang);
            let state = db::lang_state(meta, source);
            let faq_items = articles::parse_faq(&t.faq);
            (t.lang.clone(), TextOut { text: t, state, faq_items })
        })
        .collect();
    let revisions: i64 = c.query_row("SELECT COUNT(*) FROM revisions WHERE article_id = ?1", [a.id], |r| r.get(0))?;
    // signed links that show the article on its site whatever its status
    let previews: BTreeMap<&str, String> = st
        .api
        .as_ref()
        .map(|key| texts.keys().map(|l| (l.as_str(), key.preview_path(a.id, l))).collect())
        .unwrap_or_default();
    Ok(json!({
        "article": a, "texts": texts, "langs": langs, "fresh": fresh, "of": m.languages.len(),
        "sourceLang": m.default_lang, "revisions": revisions, "previews": previews,
    }))
}

/// The article with its manifest, or the error response.
fn load(st: &AppState, c: &rusqlite::Connection, id: i64) -> Result<(Article, Arc<Manifest>), Response> {
    let a = match db::article_by_id(c, id) {
        Ok(Some(a)) => a,
        Ok(None) => return Err(error(StatusCode::NOT_FOUND, "статья не найдена (возможно, её уже удалили)")),
        Err(e) => return Err(db_error(e)),
    };
    match st.site_by_manifest_id(&a.site) {
        Some((_, m)) => Ok((a, m)),
        None => Err(error(StatusCode::CONFLICT, "сайт статьи не настроен на сервере или его _site.json не читается")),
    }
}

/// `GET /admin/api/articles/{id}`
pub async fn get_article(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let st2 = st.clone();
    blocking(move || {
        crate::schedule::catch_up(&st2);
        st2.db
            .with(|c| {
                Ok(match load(&st2, c, id) {
                    Ok((a, m)) => json_ok(&article_json(&st2, c, &m, &a)?),
                    Err(r) => r,
                })
            })
            .unwrap_or_else(db_error)
    })
    .await
    .unwrap_or_else(|r| r)
}

#[derive(Deserialize)]
struct TextIn {
    title: String,
    description: String,
    h1: String,
    #[serde(default)]
    lead: String,
    body: String,
    #[serde(default)]
    faq: Vec<Faq>,
    /// Search phrases, comma-separated; absent keeps the text's own.
    #[serde(default)]
    keywords: Option<String>,
}

/// Search phrases: one per comma or line, trimmed, each once, the first one first.
pub fn clean_keywords(s: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    for k in s.split([',', '\n', ';', '，', '、']) {
        let k = k.split_whitespace().collect::<Vec<_>>().join(" ");
        if !k.is_empty() && !seen.iter().any(|x| x.to_lowercase() == k.to_lowercase()) {
            seen.push(k);
        }
    }
    seen.join(", ")
}

impl TextIn {
    fn validate(self) -> Result<TextInput, Response> {
        let t = |s: String| s.trim().to_owned();
        let (title, description, h1) = (t(self.title), t(self.description), t(self.h1));
        if title.is_empty() || description.is_empty() || h1.is_empty() || self.body.trim().is_empty() {
            return Err(error(StatusCode::BAD_REQUEST, "заполните заголовок, описание, H1 и текст"));
        }
        let faq: Vec<Faq> = self
            .faq
            .into_iter()
            .map(|f| Faq { q: f.q.trim().to_owned(), a: f.a.trim().to_owned() })
            .filter(|f| !(f.q.is_empty() && f.a.is_empty()))
            .collect();
        if faq.iter().any(|f| f.q.is_empty() || f.a.is_empty()) {
            return Err(error(StatusCode::BAD_REQUEST, "в FAQ у каждого вопроса должен быть ответ"));
        }
        Ok(TextInput {
            title,
            description,
            h1,
            lead: self.lead.trim().to_owned(),
            body: self.body,
            faq: serde_json::to_string(&faq).unwrap_or_else(|_| "[]".into()),
            keywords: self.keywords.as_deref().map(clean_keywords),
        })
    }
}

fn parse_body<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|e| error(StatusCode::BAD_REQUEST, &format!("неверный запрос: {e}")))
}

#[derive(Deserialize)]
struct CreateIn {
    site: String,
    #[serde(rename = "type")]
    kind: String,
    slug: String,
    #[serde(default)]
    tool: Option<String>,
    text: TextIn,
}

fn check_tool(m: &Manifest, tool: Option<String>) -> Result<Option<String>, Response> {
    match tool.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
        Some(t) if !m.tools.contains_key(&t) => Err(error(StatusCode::BAD_REQUEST, &format!("нет инструмента «{t}» в _site.json"))),
        t => Ok(t),
    }
}

/// `POST /admin/api/articles` — a new draft with its source-language text.
pub async fn create(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let who = match check(&st, &headers).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let st2 = st.clone();
    let res = blocking(move || -> Result<Response, Response> {
        let input: CreateIn = parse_body(&body)?;
        let Some((_, m)) = st2.site_by_manifest_id(&input.site) else {
            return Err(error(StatusCode::BAD_REQUEST, "нет такого сайта"));
        };
        if !m.articles.contains_key(&input.kind) {
            return Err(error(StatusCode::BAD_REQUEST, "у сайта нет такого типа статей"));
        }
        let slug = input.slug.trim().to_owned();
        if !valid_slug(&slug) {
            return Err(error(StatusCode::BAD_REQUEST, "адрес (slug): только латинские строчные буквы, цифры и дефисы"));
        }
        let tool = check_tool(&m, input.tool)?;
        let text = input.text.validate()?;
        let id = st2
            .db
            .with(|c| {
                if db::slug_taken(c, &m.id, &input.kind, &slug, None)? {
                    return Ok(None);
                }
                let new = db::NewArticle {
                    site: &m.id,
                    kind: &input.kind,
                    slug: &slug,
                    tool: tool.as_deref(),
                    lang: &m.default_lang,
                    text: &text,
                };
                db::create(c, &new, &who).map(Some)
            })
            .map_err(db_error)?;
        st2.pages.clear();
        match id {
            Some(id) => Ok(json_ok(&json!({ "id": id }))),
            None => Err(error(StatusCode::CONFLICT, "статья с таким адресом уже есть")),
        }
    })
    .await;
    flatten(res)
}

fn flatten(res: Result<Result<Response, Response>, Response>) -> Response {
    match res {
        Ok(Ok(r) | Err(r)) | Err(r) => r,
    }
}

/// Paths of the article in every language it has a text in.
fn paths(c: &rusqlite::Connection, m: &Manifest, a: &Article, slug: &str) -> rusqlite::Result<Vec<String>> {
    Ok(lang_paths(c, m, a, slug)?.into_iter().map(|(_, p)| p).collect())
}

/// `(language, path)` of the article in every live language it has a text in.
pub(crate) fn lang_paths(c: &rusqlite::Connection, m: &Manifest, a: &Article, slug: &str) -> rusqlite::Result<Vec<(String, String)>> {
    Ok(db::text_meta(c, &[a.id])?
        .into_iter()
        .filter(|(_, t)| m.lang(&t.lang).is_some())
        .filter_map(|(_, t)| Some((t.lang.clone(), m.article_path(&a.kind, slug, &t.lang)?)))
        .collect())
}

/// What the search engines hear of when an article comes or goes: its addresses (`paths`, as
/// [`lang_paths`] gives them) and the first page of its type's list in those languages.
pub(crate) fn announced(m: &Manifest, a: &Article, paths: &[(String, String)]) -> Vec<String> {
    let mut urls: Vec<String> = paths.iter().map(|(_, p)| m.url(p)).collect();
    urls.extend(paths.iter().filter_map(|(lang, _)| m.list_path(&a.kind, lang, 1)).map(|p| m.url(&p)));
    urls
}

/// Where a removed article sends visitors by default, per language: its tool's page in that
/// language (or the default language's), else the list of its type in that language.
pub fn default_redirect(m: &Manifest, a: &Article, lang: &str) -> Option<String> {
    a.tool.as_deref().and_then(|t| m.tool_path(t, lang)).or_else(|| m.list_path(&a.kind, lang, 1))
}

/// A site path in `lang`: `/compress-pdf/` → `/ru/compress-pdf/` (unless it already has the prefix).
fn in_lang(m: &Manifest, lang: &str, path: &str) -> String {
    let prefix = m.prefix(lang);
    if prefix.is_empty() || path == format!("{prefix}/") || path.starts_with(&format!("{prefix}/")) {
        path.to_owned()
    } else {
        format!("{prefix}{path}")
    }
}

#[derive(Deserialize)]
struct MetaIn {
    slug: String,
    #[serde(default)]
    tool: Option<String>,
}

/// `POST /admin/api/articles/{id}` — slug and tool. A new slug leaves 301s at the old addresses.
pub async fn update(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<i64>, body: Bytes) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let st2 = st.clone();
    flatten(
        blocking(move || -> Result<Response, Response> {
            let input: MetaIn = parse_body(&body)?;
            let slug = input.slug.trim().to_owned();
            if !valid_slug(&slug) {
                return Err(error(StatusCode::BAD_REQUEST, "адрес (slug): только латинские строчные буквы, цифры и дефисы"));
            }
            let r = st2
                .db
                .with(|c| {
                    let (a, m) = match load(&st2, c, id) {
                        Ok(x) => x,
                        Err(r) => return Ok(Err(r)),
                    };
                    let tool = match check_tool(&m, input.tool) {
                        Ok(t) => t,
                        Err(r) => return Ok(Err(r)),
                    };
                    if slug != a.slug && db::slug_taken(c, &a.site, &a.kind, &slug, Some(a.id))? {
                        return Ok(Err(error(StatusCode::CONFLICT, "статья с таким адресом уже есть")));
                    }
                    // every old address answers 301 with the new one, in every language
                    let moved: Vec<(String, String)> = if slug != a.slug {
                        paths(c, &m, &a, &a.slug)?.into_iter().zip(paths(c, &m, &a, &slug)?).collect()
                    } else {
                        Vec::new()
                    };
                    // a live article's pages changed: the old addresses and the new ones
                    let changed: Vec<String> = if a.is_published() && (slug != a.slug || tool != a.tool) {
                        paths(c, &m, &a, &a.slug)?.into_iter().chain(paths(c, &m, &a, &slug)?).map(|p| m.url(&p)).collect()
                    } else {
                        Vec::new()
                    };
                    db::update_meta(c, &a, &slug, tool.as_deref(), &moved)?;
                    st2.indexnow.submit(&m, changed);
                    let a = db::article_by_id(c, id)?.expect("just updated");
                    Ok(Ok(json_ok(&json!({ "moved": moved.len(), "article": article_json(&st2, c, &m, &a)? }))))
                })
                .map_err(db_error)?;
            st2.pages.clear();
            r
        })
        .await,
    )
}

#[derive(Deserialize)]
struct StatusIn {
    status: String,
    /// For `scheduled`: when (RFC 3339, or Unix seconds).
    #[serde(default)]
    publish_at: Option<serde_json::Value>,
    /// Only if the article has had exactly this many texts saved (the version that was checked).
    #[serde(default)]
    revisions: Option<i64>,
    /// Only if the article has this status now (`scheduled`: cancel a schedule, never take down
    /// what is already out).
    #[serde(default)]
    from: Option<String>,
}

/// How far in the past a publication time may be (a clock that is a little off); it goes out at once.
const PAST_SLACK: i64 = 300;
/// The last second a publication can be scheduled for: 9999-12-31T23:59:59Z.
const LAST_SECOND: i64 = 253_402_300_799;

fn publish_time(v: Option<&serde_json::Value>, now: i64) -> Result<i64, Response> {
    let at = match v {
        Some(serde_json::Value::Number(n)) => n.as_i64(),
        Some(serde_json::Value::String(s)) => crate::dates::parse_rfc3339(s),
        _ => return Err(error(StatusCode::BAD_REQUEST, "для статуса scheduled нужно время publish_at (RFC 3339 или секунды Unix)")),
    };
    match at {
        None => Err(error(StatusCode::BAD_REQUEST, "publish_at: время в формате RFC 3339 (2026-12-20T10:00:00Z) или секунды Unix")),
        Some(at) if at < now - PAST_SLACK => Err(error(StatusCode::BAD_REQUEST, "время публикации уже прошло")),
        Some(at) if at > LAST_SECOND => Err(error(StatusCode::BAD_REQUEST, "время публикации слишком далеко")),
        Some(at) => Ok(at),
    }
}

/// `POST /admin/api/articles/{id}/status` — `{"status": "published" | "draft" | "scheduled",
/// "publish_at"?, "revisions"?, "from"?}`. A scheduled article goes out by itself at `publish_at`
/// with the texts it has now (`schedule.rs`); a text or address saved before then takes it back
/// to the drafts. `revisions` and `from` make the change conditional: 409 otherwise.
pub async fn set_status(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<i64>, body: Bytes) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let st2 = st.clone();
    flatten(
        blocking(move || -> Result<Response, Response> {
            let input: StatusIn = parse_body(&body)?;
            let status = input.status.as_str();
            if !matches!(status, "published" | "draft" | "scheduled") {
                return Err(error(StatusCode::BAD_REQUEST, "статус: published, draft или scheduled"));
            }
            let at = if status == "scheduled" { Some(publish_time(input.publish_at.as_ref(), crate::schedule::now())?) } else { None };
            let r = st2
                .db
                .with(|c| {
                    let (a, m) = match load(&st2, c, id) {
                        Ok(x) => x,
                        Err(r) => return Ok(Err(r)),
                    };
                    if input.from.as_deref().is_some_and(|f| f != a.status) {
                        return Ok(Err(error(StatusCode::CONFLICT, &format!("статус статьи уже другой: {}", a.status))));
                    }
                    if input.revisions.is_some_and(|n| Ok(n) != db::revision_count(c, a.id)) {
                        return Ok(Err(error(StatusCode::CONFLICT, "текст статьи изменился после проверки")));
                    }
                    if status == "scheduled" && a.is_published() {
                        return Ok(Err(error(StatusCode::CONFLICT, "статья уже опубликована")));
                    }
                    let live = lang_paths(c, &m, &a, &a.slug)?;
                    let at_text = at.map(crate::dates::rfc3339);
                    db::set_status(c, &a, status, at_text.as_deref(), &live.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>())?;
                    // the search engines hear of an article that came out or was taken down
                    if a.is_published() != (status == "published") {
                        st2.indexnow.submit(&m, announced(&m, &a, &live));
                    }
                    let a = db::article_by_id(c, id)?.expect("just updated");
                    Ok(Ok(json_ok(&article_json(&st2, c, &m, &a)?)))
                })
                .map_err(db_error)?;
            if let Some(at) = at.filter(|_| r.is_ok()) {
                st2.schedule.scheduled(at);
            }
            st2.pages.clear();
            r
        })
        .await,
    )
}

#[derive(Deserialize)]
struct SaveIn {
    text: TextIn,
    /// A translation: mark it as made from the current source version.
    #[serde(default)]
    current: bool,
    /// The source: the translations that were current stay so (an edit that may be taken back).
    #[serde(default, rename = "keepTranslations")]
    keep_translations: bool,
    /// Only if the article has had exactly this many texts saved (what was read before the edit):
    /// a program's edit never overwrites a person's save that came in between.
    #[serde(default)]
    revisions: Option<i64>,
}

/// `POST /admin/api/articles/{id}/texts/{lang}` — saves one language (the source gets version + 1);
/// with `revisions`, only if no text was saved since (409 otherwise).
pub async fn save_text(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path((id, lang)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    let who = match check(&st, &headers).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let st2 = st.clone();
    flatten(
        blocking(move || -> Result<Response, Response> {
            let input: SaveIn = parse_body(&body)?;
            let text = input.text.validate()?;
            let r = st2
                .db
                .with(|c| {
                    let (a, m) = match load(&st2, c, id) {
                        Ok(x) => x,
                        Err(r) => return Ok(Err(r)),
                    };
                    if m.lang(&lang).is_none() {
                        return Ok(Err(error(StatusCode::BAD_REQUEST, "этого языка нет среди языков сайта")));
                    }
                    if lang != m.default_lang && db::text(c, a.id, &m.default_lang)?.is_none() {
                        return Ok(Err(error(StatusCode::CONFLICT, "сначала сохраните текст на основном языке")));
                    }
                    if input.revisions.is_some_and(|n| Ok(n) != db::revision_count(c, a.id)) {
                        return Ok(Err(error(StatusCode::CONFLICT, "текст статьи сохранили, пока шла правка: прочтите его заново")));
                    }
                    let new = db::text(c, a.id, &lang)?.is_none();
                    db::save_text(c, a.id, &lang, &m.default_lang, &text, input.current, input.keep_translations, &who)?;
                    if a.is_published()
                        && let Some(p) = m.article_path(&a.kind, &a.slug, &lang)
                    {
                        let tx = c.transaction()?;
                        db::clear_gone(&tx, &a.site, &p)?;
                        tx.commit()?;
                        // the page changed; a new language is also in the list
                        let urls = if new { announced(&m, &a, &[(lang.clone(), p)]) } else { vec![m.url(&p)] };
                        st2.indexnow.submit(&m, urls);
                    }
                    // a scheduled article is back among the drafts now
                    let a = db::article_by_id(c, id)?.expect("just saved");
                    Ok(Ok(json_ok(&article_json(&st2, c, &m, &a)?)))
                })
                .map_err(db_error)?;
            st2.pages.clear();
            r
        })
        .await,
    )
}

#[derive(Deserialize, Default)]
struct DeleteIn {
    /// A site path without language prefix; each language gets its own prefix.
    #[serde(default)]
    redirect: Option<String>,
    /// 410 instead of redirects.
    #[serde(default)]
    gone: bool,
}

/// `DELETE /admin/api/articles/{id}` — the article, its texts and revisions are removed.
/// Its addresses keep working: by default each language's address answers 301 to the tool page
/// (else the type's list) in that language; `{"redirect": "/x/"}` sends every language to its
/// own `/x/`; `{"gone": true}` answers 410 instead.
pub async fn delete(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<i64>, body: Bytes) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let st2 = st.clone();
    flatten(
        blocking(move || -> Result<Response, Response> {
            let input: DeleteIn = if body.is_empty() { DeleteIn::default() } else { parse_body(&body)? };
            let redirect = input.redirect.map(|r| r.trim().to_owned()).filter(|r| !r.is_empty());
            if redirect.as_deref().is_some_and(|r| !valid_redirect(r)) {
                return Err(error(StatusCode::BAD_REQUEST, "перенаправление — адрес на этом сайте, начинается с «/»"));
            }
            let r = st2
                .db
                .with(|c| {
                    let (a, m) = match load(&st2, c, id) {
                        Ok(x) => x,
                        Err(r) => return Ok(Err(r)),
                    };
                    // addresses that were ever public; a never-published draft leaves nothing behind
                    let gone: Vec<(String, Option<String>)> = if a.published.is_some() {
                        lang_paths(c, &m, &a, &a.slug)?
                            .into_iter()
                            .map(|(lang, path)| {
                                let target = match (&redirect, input.gone) {
                                    (_, true) => None,
                                    (Some(r), _) => Some(in_lang(&m, &lang, r)),
                                    (None, _) => default_redirect(&m, &a, &lang),
                                };
                                (path, target)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let live = if a.is_published() { lang_paths(c, &m, &a, &a.slug)? } else { Vec::new() };
                    db::delete(c, &a, &gone)?;
                    st2.indexnow.submit(&m, announced(&m, &a, &live));
                    let targets: BTreeMap<&str, Option<&str>> =
                        gone.iter().map(|(p, t)| (p.as_str(), t.as_deref())).collect();
                    Ok(Ok(json_ok(&json!({ "gone": gone.len(), "targets": targets }))))
                })
                .map_err(db_error)?;
            st2.pages.clear();
            r
        })
        .await,
    )
}

// ---------------------------------------------------------------- visits

/// The title of a site page (`/compress-pdf/`, `/guides/x/`) in the site's main language.
fn page_title(c: &rusqlite::Connection, m: &Manifest, page: &str) -> rusqlite::Result<Option<String>> {
    if let Some(p) = m.pages.iter().find(|p| p.route == page) {
        return Ok(Some(p.title.clone()));
    }
    Ok(match m.route(page) {
        Some(crate::manifest::Route::Article { kind, slug, .. }) => c
            .query_row(
                "SELECT t.title FROM articles a JOIN texts t ON t.article_id = a.id \
                 WHERE a.site = ?1 AND a.type = ?2 AND a.slug = ?3 ORDER BY t.lang = ?4 DESC LIMIT 1",
                rusqlite::params![m.id, kind, slug, m.default_lang],
                |r| r.get(0),
            )
            .optional()?,
        Some(crate::manifest::Route::List { kind, .. }) => m.articles.get(&kind).and_then(|t| t.title.get(&m.default_lang).cloned()),
        _ => None,
    })
}

/// `GET /admin/api/marks?site=&from=&to=` (unix seconds) — what happened to the site's articles
/// in a period, for marks on the admin's charts: published, a new translation, a text edited
/// (once a day per article and language), a new tool block or address. `page` is the article's
/// path without the language prefix, as in the visit reports.
pub async fn marks(State(st): State<Shared>, headers: HeaderMap, RawQuery(raw): RawQuery) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    let q = query_map(raw);
    let Some((_, m)) = q.get("site").and_then(|s| st.site_by_manifest_id(s)) else {
        return error(StatusCode::NOT_FOUND, "такого сайта нет");
    };
    let num = |k: &str| q.get(k).and_then(|v| v.parse::<i64>().ok());
    let to = num("to").unwrap_or_else(crate::stats::now);
    let from = num("from").unwrap_or(to - 90 * 86_400);
    let st2 = st.clone();
    let res = blocking(move || {
        st2.db.with(|c| {
            // The first saved date determines translation, while the first id is excluded
            // from edits. Keep both tests over the entire history, even for short periods.
            // Resolve titles in the same statement, preferring the event language.
            let mut stmt = c.prepare(
                "WITH events(kind, article_id, lang, t) AS (
                    SELECT 'publish', a.id, ?4, CAST(strftime('%s', a.published) AS INTEGER) AS ts
                      FROM articles a
                     WHERE a.site = ?1 AND a.published IS NOT NULL AND ts >= ?2 AND ts < ?3
                    UNION ALL
                    SELECT 'translation', r.article_id, r.lang, MIN(CAST(strftime('%s', r.saved) AS INTEGER)) AS ts
                      FROM revisions r JOIN articles a ON a.id = r.article_id
                     WHERE a.site = ?1 AND a.published IS NOT NULL AND r.lang != ?4
                     GROUP BY r.article_id, r.lang HAVING ts >= ?2 AND ts < ?3
                    UNION ALL
                    SELECT 'edit', r.article_id, r.lang, MIN(CAST(strftime('%s', r.saved) AS INTEGER))
                      FROM revisions r JOIN articles a ON a.id = r.article_id
                     WHERE a.site = ?1 AND a.published IS NOT NULL
                       AND CAST(strftime('%s', r.saved) AS INTEGER) >= ?2
                       AND CAST(strftime('%s', r.saved) AS INTEGER) < ?3
                       AND EXISTS (SELECT 1 FROM revisions prev
                                    WHERE prev.article_id = r.article_id AND prev.lang = r.lang AND prev.id < r.id)
                     GROUP BY r.article_id, r.lang, CAST(strftime('%s', r.saved) AS INTEGER) / 86400
                    UNION ALL
                    SELECT l.what, a.id, ?4, CAST(strftime('%s', l.at) AS INTEGER) AS ts
                      FROM article_log l JOIN articles a ON a.id = l.article_id
                     WHERE a.site = ?1 AND ts >= ?2 AND ts < ?3
                 )
                 SELECT e.kind, a.type, a.slug, e.lang, e.t,
                        COALESCE(local.title, base.title,
                            (SELECT title FROM texts WHERE article_id = e.article_id ORDER BY lang LIMIT 1))
                   FROM events e JOIN articles a ON a.id = e.article_id
                   LEFT JOIN texts local ON local.article_id = e.article_id AND local.lang = e.lang
                   LEFT JOIN texts base ON base.article_id = e.article_id AND base.lang = ?4
                  ORDER BY e.t",
            )?;
            let rows = stmt.query_map(rusqlite::params![m.id, from, to, m.default_lang], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, Option<String>>(5)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (kind, typ, slug, lang, t, title) = row?;
                let Some(page) = m.article_path(&typ, &slug, &m.default_lang) else { continue };
                out.push(json!({ "t": t, "kind": kind, "page": page, "lang": lang, "title": title }));
            }
            Ok(out)
        })
    })
    .await;
    match res {
        Ok(Ok(marks)) => json_ok(&json!({ "marks": marks })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `GET /admin/api/stats?site=&from=&to=&tz=&step=&<filters>&limit=&parts=` — the visit report
/// of a site (see `stats/query.rs`), with page titles, the site's languages and address for
/// links, and who is on the site right now.
pub async fn stats(State(st): State<Shared>, headers: HeaderMap, RawQuery(raw): RawQuery) -> Response {
    if let Err(r) = check(&st, &headers).await {
        return r;
    }
    if st.stats.is_none() {
        return error(StatusCode::NOT_FOUND, "счётчик посещений на этом сервере выключен (STATS=off)");
    }
    let q = match crate::stats::Query::parse(&query_map(raw), crate::stats::now()) {
        // the goal and the funnel are the site's own, unless the query names a goal
        Ok(q) => {
            let m = st.site_by_manifest_id(&q.site).map(|(_, m)| m);
            q.for_site(m.as_deref())
        }
        Err(e) => return error(StatusCode::BAD_REQUEST, &e),
    };
    let st2 = st.clone();
    let res = blocking(move || -> rusqlite::Result<serde_json::Value> {
        let stats = st2.stats.as_ref().expect("checked above");
        let mut v = (*crate::stats::report(stats, &q)?).clone();
        if let Some((_, m)) = st2.site_by_manifest_id(&q.site) {
            let mut pages = std::collections::BTreeSet::new();
            let mut add = |rows: &serde_json::Value, key: &str| {
                for row in rows.as_array().into_iter().flatten() {
                    if let Some(p) = row[key].as_str() {
                        pages.insert(p.to_owned());
                    }
                }
            };
            for part in ["pages", "entries", "exits"] {
                add(&v[part], "page");
            }
            add(&v["funnel"]["page"], "key");
            add(&v["vitals"]["pages"], "page");
            add(&v["bots"]["pages"], "page");
            add(&v["paths"]["entries"], "page");
            add(&v["paths"]["pairs"], "from");
            add(&v["paths"]["pairs"], "to");
            for e in v["paths"]["entries"].as_array().into_iter().flatten() {
                add(&e["next"], "page");
            }
            let titles: BTreeMap<String, String> = st2.db.with(|c| {
                let mut out = BTreeMap::new();
                for p in pages {
                    if let Some(t) = page_title(c, &m, &p)? {
                        out.insert(p, t);
                    }
                }
                Ok(out)
            })?;
            v["titles"] = json!(titles);
            // the names the site gives its actions
            if let Some(s) = m.stats.as_ref().filter(|s| !s.events.is_empty()) {
                v["labels"] = json!(s.events);
            }
            v["origin"] = json!(m.origin);
            v["defaultLang"] = json!(m.default_lang);
            v["languages"] = json!(m.languages.iter().map(|l| json!({ "code": l.code, "name": l.name, "prefix": m.prefix(&l.code) })).collect::<Vec<_>>());
        }
        let (now, on, countries) = stats.live(&q.site);
        v["live"] = json!({
            "visitors": now,
            "pages": on.iter().take(20).map(|(p, l, n)| json!({ "page": p, "lang": l, "visitors": n })).collect::<Vec<_>>(),
            "countries": countries.iter().take(20).map(|(c, n)| json!({ "country": c, "visitors": n })).collect::<Vec<_>>(),
        });
        Ok(v)
    })
    .await;
    match res {
        Ok(Ok(v)) => json_ok(&v),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}
