//! SQLite with the articles of every site (`schema.sql`). One connection behind a mutex:
//! reads are rare (rendered pages are cached), writes come from the admin.
//! The Node content tools write to the same file; `data_version` tells when they did.

use std::{path::Path, sync::Mutex, time::Duration};

use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter, types::Value};
use serde::Serialize;

use crate::dates::now_rfc3339;

pub const SCHEMA: &str = include_str!("../schema.sql");

/// The tables of `sites.sqlite` (`dbkeep`): raise `version` with a change of them.
pub const TABLES: crate::dbkeep::Schema = crate::dbkeep::Schema { name: "sites", version: 1, read_by: 1 };

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        // a copy before its tables change; never the tables of a newer server (`dbkeep`); a copy
        // that cannot be made does not keep the sites down
        let conn = crate::dbkeep::open(path, &TABLES, false)?;
        Self::init(conn).map_err(|e| e.to_string())
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        crate::dbkeep::stamp(&conn, &TABLES)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// Blocking: call from `spawn_blocking`.
    pub fn with<R>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<R>) -> rusqlite::Result<R> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }

    /// The file.
    pub fn path(&self) -> Option<std::path::PathBuf> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).path().filter(|p| !p.is_empty()).map(Into::into)
    }

    /// Changes whenever another connection (the Node tools) commits.
    pub fn data_version(&self) -> i64 {
        self.with(|c| c.query_row("PRAGMA data_version", [], |r| r.get(0))).unwrap_or(0)
    }

    pub fn checkpoint(&self) {
        let _ = self.with(|c| c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);"));
    }
}

// ---------------------------------------------------------------- rows

#[derive(Clone, Debug, Serialize)]
pub struct Article {
    pub id: i64,
    pub site: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub slug: String,
    pub tool: Option<String>,
    pub status: String,
    pub created: String,
    pub published: Option<String>,
    /// When a `scheduled` article goes out (RFC 3339, UTC); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publish_at: Option<String>,
}

impl Article {
    pub fn is_published(&self) -> bool {
        self.status == "published"
    }

    /// The date shown and used in structured data: first publication, else creation.
    pub fn date(&self) -> &str {
        self.published.as_deref().unwrap_or(&self.created)
    }
}

const ARTICLE_COLS: &str = "a.id, a.site, a.type, a.slug, a.tool, a.status, a.created, a.published, a.publish_at";

fn article_row(r: &rusqlite::Row) -> rusqlite::Result<Article> {
    Ok(Article {
        id: r.get(0)?,
        site: r.get(1)?,
        kind: r.get(2)?,
        slug: r.get(3)?,
        tool: r.get(4)?,
        status: r.get(5)?,
        created: r.get(6)?,
        published: r.get(7)?,
        publish_at: r.get(8)?,
    })
}

/// Columns added after a database was made (schema.sql makes them in new ones).
fn migrate(c: &Connection) -> rusqlite::Result<()> {
    let has = |table: &str, col: &str| -> rusqlite::Result<bool> {
        let mut st = c.prepare(&format!("PRAGMA table_info({table})"))?;
        let names: Vec<String> = st.query_map([], |r| r.get(1))?.collect::<rusqlite::Result<_>>()?;
        Ok(names.iter().any(|n| n == col))
    };
    if !has("texts", "keywords")? {
        c.execute_batch("ALTER TABLE texts ADD COLUMN keywords TEXT NOT NULL DEFAULT ''")?;
    }
    // an `articles` table from before scheduled publication: its status check is part of the table,
    // so the table is made again as schema.sql has it (SQLite's own way of changing a table)
    let sql: String = c.query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'articles'", [], |r| r.get(0))?;
    if !sql.contains("'scheduled'") || !has("articles", "publish_rev")? {
        rebuild_articles(c)?;
    }
    Ok(())
}

/// `articles` as schema.sql makes it, with every row kept. Texts, revisions and the log refer to
/// it by name, so they follow it; foreign keys are off meanwhile so nothing is deleted with it.
fn rebuild_articles(c: &Connection) -> rusqlite::Result<()> {
    const HEAD: &str = "CREATE TABLE IF NOT EXISTS articles (";
    let start = SCHEMA.find(HEAD).expect("schema.sql makes articles");
    let end = start + SCHEMA[start..].find(");").expect("the statement ends") + 2;
    let create = SCHEMA[start..end].replacen(HEAD, "CREATE TABLE articles_new (", 1);
    c.pragma_update(None, "foreign_keys", "OFF")?;
    let done = c.execute_batch(&format!(
        "BEGIN IMMEDIATE;
         {create}
         INSERT INTO articles_new (id, site, type, slug, tool, status, created, published)
             SELECT id, site, type, slug, tool, status, created, published FROM articles;
         DROP TABLE articles;
         ALTER TABLE articles_new RENAME TO articles;
         CREATE INDEX IF NOT EXISTS articles_list ON articles (site, type, status, published);"
    ));
    let checked = done.and_then(|()| {
        let broken: i64 = c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
        if broken == 0 {
            Ok(())
        } else {
            let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY);
            Err(rusqlite::Error::SqliteFailure(code, Some(format!("{broken} rows lost their article"))))
        }
    });
    let finished = match checked {
        Ok(()) => c.execute_batch("COMMIT"),
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK");
            Err(e)
        }
    };
    c.pragma_update(None, "foreign_keys", "ON")?;
    finished
}

#[derive(Clone, Debug, Serialize)]
pub struct Text {
    pub lang: String,
    pub title: String,
    pub description: String,
    pub h1: String,
    pub lead: String,
    pub body: String,
    /// JSON `[{"q": "…", "a": "…markdown…"}]`
    pub faq: String,
    /// Search phrases, comma-separated; the first is the main one.
    pub keywords: String,
    pub version: i64,
    pub source_version: Option<i64>,
    pub updated: String,
}

const TEXT_COLS: &str = "lang, title, description, h1, lead, body, faq, keywords, version, source_version, updated";

fn text_row(r: &rusqlite::Row) -> rusqlite::Result<Text> {
    Ok(Text {
        lang: r.get(0)?,
        title: r.get(1)?,
        description: r.get(2)?,
        h1: r.get(3)?,
        lead: r.get(4)?,
        body: r.get(5)?,
        faq: r.get(6)?,
        keywords: r.get(7)?,
        version: r.get(8)?,
        source_version: r.get(9)?,
        updated: r.get(10)?,
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct TextMeta {
    pub lang: String,
    pub version: i64,
    pub source_version: Option<i64>,
    pub updated: String,
}

/// State of one language of an article: `published` (up to date with the source), `stale`, `missing`.
pub fn lang_state(meta: Option<&TextMeta>, source: Option<&TextMeta>) -> &'static str {
    match (meta, source) {
        (None, _) => "missing",
        (Some(m), Some(s)) if m.lang != s.lang && m.source_version.is_none_or(|v| v < s.version) => "stale",
        _ => "published",
    }
}

fn placeholders(n: usize) -> String {
    vec!["?"; n.max(1)].join(",")
}

// ---------------------------------------------------------------- public pages

pub fn article(c: &Connection, site: &str, kind: &str, slug: &str) -> rusqlite::Result<Option<Article>> {
    c.query_row(
        &format!("SELECT {ARTICLE_COLS} FROM articles a WHERE a.site = ?1 AND a.type = ?2 AND a.slug = ?3"),
        params![site, kind, slug],
        article_row,
    )
    .optional()
}

pub fn article_by_id(c: &Connection, id: i64) -> rusqlite::Result<Option<Article>> {
    c.query_row(&format!("SELECT {ARTICLE_COLS} FROM articles a WHERE a.id = ?1"), [id], article_row).optional()
}

pub fn text(c: &Connection, id: i64, lang: &str) -> rusqlite::Result<Option<Text>> {
    c.query_row(
        &format!("SELECT {TEXT_COLS} FROM texts WHERE article_id = ?1 AND lang = ?2"),
        params![id, lang],
        text_row,
    )
    .optional()
}

pub fn texts(c: &Connection, id: i64) -> rusqlite::Result<Vec<Text>> {
    let mut st = c.prepare(&format!("SELECT {TEXT_COLS} FROM texts WHERE article_id = ?1 ORDER BY lang"))?;
    st.query_map([id], text_row)?.collect()
}

pub fn text_meta(c: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<(i64, TextMeta)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut st = c.prepare(&format!(
        "SELECT article_id, lang, version, source_version, updated FROM texts WHERE article_id IN ({})",
        placeholders(ids.len())
    ))?;
    st.query_map(params_from_iter(ids), |r| {
        Ok((r.get(0)?, TextMeta { lang: r.get(1)?, version: r.get(2)?, source_version: r.get(3)?, updated: r.get(4)? }))
    })?
    .collect()
}

#[derive(Clone, Debug)]
pub struct ListItem {
    pub kind: String,
    pub slug: String,
    pub tool: Option<String>,
    pub date: String,
    pub title: String,
    pub description: String,
    pub body: String,
}

const LIST_FROM: &str = "FROM articles a JOIN texts t ON t.article_id = a.id AND t.lang = ?1 \
     WHERE a.site = ?2 AND a.status = 'published'";

fn list_item(r: &rusqlite::Row) -> rusqlite::Result<ListItem> {
    Ok(ListItem {
        kind: r.get(0)?,
        slug: r.get(1)?,
        date: r.get(2)?,
        title: r.get(3)?,
        description: r.get(4)?,
        body: r.get(5)?,
        tool: r.get(6)?,
    })
}

/// Published articles of one type with a text in `lang`.
pub fn list_count(c: &Connection, site: &str, kind: &str, lang: &str) -> rusqlite::Result<i64> {
    c.query_row(&format!("SELECT COUNT(*) {LIST_FROM} AND a.type = ?3"), params![lang, site, kind], |r| r.get(0))
}

/// Which published articles a list wants: `None` fields mean "any".
#[derive(Default)]
pub struct ListQuery<'a> {
    pub kind: Option<&'a str>,
    pub tool: Option<&'a str>,
    /// Skip one article (related links).
    pub exclude: Option<i64>,
}

/// Published articles with a text in `lang`, newest first.
pub fn list_page(c: &Connection, site: &str, lang: &str, q: &ListQuery, limit: i64, offset: i64) -> rusqlite::Result<Vec<ListItem>> {
    let mut st = c.prepare(&format!(
        // the page's articles are chosen first: the texts of all the others are not read
        "SELECT a.type, a.slug, COALESCE(a.published, a.created), t.title, t.description, t.body, a.tool \
         FROM (SELECT a.id {LIST_FROM} AND (?3 IS NULL OR a.type = ?3) AND (?4 IS NULL OR a.tool = ?4) AND (?5 IS NULL OR a.id <> ?5) \
               ORDER BY a.published DESC, a.id DESC LIMIT ?6 OFFSET ?7) p \
         JOIN articles a ON a.id = p.id JOIN texts t ON t.article_id = a.id AND t.lang = ?1 \
         ORDER BY a.published DESC, a.id DESC"
    ))?;
    st.query_map(params![lang, site, q.kind, q.tool, q.exclude, limit, offset], list_item)?.collect()
}

/// A published article's text in one language, for the search.
pub struct SearchText {
    pub kind: String,
    pub slug: String,
    pub tool: Option<String>,
    pub title: String,
    pub description: String,
    pub h1: String,
    pub lead: String,
    pub body: String,
    pub faq: String,
    pub keywords: String,
}

/// How many published articles of a site have a text in `lang`.
pub fn published_count(c: &Connection, site: &str, lang: &str) -> rusqlite::Result<i64> {
    c.query_row(&format!("SELECT COUNT(*) {LIST_FROM}"), params![lang, site], |r| r.get(0))
}

/// Every published article of a site with a text in `lang`; not `full`: without the lead, the
/// body and the FAQ (empty).
pub fn search_texts(c: &Connection, site: &str, lang: &str, full: bool) -> rusqlite::Result<Vec<SearchText>> {
    let long = if full { "t.lead, t.body, t.faq" } else { "'', '', ''" };
    let mut st = c.prepare(&format!("SELECT a.type, a.slug, a.tool, t.title, t.description, t.h1, {long}, t.keywords {LIST_FROM}"))?;
    st.query_map(params![lang, site], |r| {
        Ok(SearchText {
            kind: r.get(0)?,
            slug: r.get(1)?,
            tool: r.get(2)?,
            title: r.get(3)?,
            description: r.get(4)?,
            h1: r.get(5)?,
            lead: r.get(6)?,
            body: r.get(7)?,
            faq: r.get(8)?,
            keywords: r.get(9)?,
        })
    })?
    .collect()
}

/// `(type, slug, keywords)` of every published article of a site with search phrases in `lang`.
pub fn link_phrases(c: &Connection, site: &str, lang: &str) -> rusqlite::Result<Vec<(String, String, String)>> {
    let mut st = c.prepare(&format!("SELECT a.type, a.slug, t.keywords {LIST_FROM} AND t.keywords != ''"))?;
    st.query_map(params![lang, site], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
}

/// `(type, lang, newest text update)` for every type and live language with published articles.
pub fn list_lastmod(c: &Connection, site: &str, langs: &[&str]) -> rusqlite::Result<Vec<(String, String, String)>> {
    let mut st = c.prepare(&format!(
        "SELECT a.type, t.lang, MAX(t.updated) FROM articles a JOIN texts t ON t.article_id = a.id \
         WHERE a.site = ? AND a.status = 'published' AND t.lang IN ({}) GROUP BY a.type, t.lang ORDER BY a.type",
        placeholders(langs.len())
    ))?;
    let mut args: Vec<Value> = vec![site.to_owned().into()];
    args.extend(langs.iter().map(|l| Value::from(l.to_string())));
    st.query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()
}

/// Languages (of `langs`) that have at least one published article of this type.
pub fn langs_with_articles(c: &Connection, site: &str, kind: &str, langs: &[&str]) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare(&format!(
        "SELECT DISTINCT t.lang FROM articles a JOIN texts t ON t.article_id = a.id \
         WHERE a.site = ? AND a.type = ? AND a.status = 'published' AND t.lang IN ({})",
        placeholders(langs.len())
    ))?;
    let mut args: Vec<Value> = vec![site.to_owned().into(), kind.to_owned().into()];
    args.extend(langs.iter().map(|l| Value::from(l.to_string())));
    st.query_map(params_from_iter(args), |r| r.get(0))?.collect()
}

fn gone_row(c: &Connection, site: &str, path: &str) -> rusqlite::Result<Option<Option<String>>> {
    c.query_row("SELECT redirect FROM gone WHERE site = ?1 AND path = ?2", params![site, path], |r| r.get(0))
        .optional()
}

/// `Some(redirect)` when the path was removed: `Some(Some(target))` → 301, `Some(None)` → 410.
/// A chain (old → a path that is itself gone → …) resolves to its final target, so a client
/// gets there in one hop; a chain that ends at a removed page is gone (410).
pub fn gone(c: &Connection, site: &str, path: &str) -> rusqlite::Result<Option<Option<String>>> {
    let Some(mut target) = gone_row(c, site, path)? else { return Ok(None) };
    for _ in 0..10 {
        let Some(t) = target.as_deref() else { break };
        if t == path {
            break;
        }
        match gone_row(c, site, t)? {
            Some(next) => target = next,
            None => break,
        }
    }
    Ok(Some(target))
}

/// Records a removed path. Its target is resolved through earlier removals, and earlier
/// redirects to this path now point straight at the new target.
pub fn add_gone(tx: &Transaction, site: &str, path: &str, redirect: Option<&str>) -> rusqlite::Result<()> {
    let resolved = match redirect {
        Some(r) if r != path => match gone(tx, site, r)? {
            // a chain back to this path itself would loop: keep the target as given
            Some(Some(next)) if next == path => Some(r.to_owned()),
            Some(next) => next,
            None => Some(r.to_owned()),
        },
        _ => None,
    };
    let redirect = resolved.as_deref().filter(|r| *r != path);
    tx.execute(
        "INSERT OR REPLACE INTO gone (site, path, redirect, removed) VALUES (?1, ?2, ?3, ?4)",
        params![site, path, redirect, now_rfc3339()],
    )?;
    tx.execute("UPDATE gone SET redirect = ?3 WHERE site = ?1 AND redirect = ?2", params![site, path, redirect])?;
    Ok(())
}

/// A path that is live again (an article was published or renamed there) is no longer gone.
pub fn clear_gone(tx: &Transaction, site: &str, path: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM gone WHERE site = ?1 AND path = ?2", params![site, path])?;
    Ok(())
}

// ---------------------------------------------------------------- sitemaps

/// `(article id, number of live languages with a text)` of every published article, by id.
pub fn sitemap_counts(c: &Connection, site: &str, langs: &[&str]) -> rusqlite::Result<Vec<(i64, i64)>> {
    let mut st = c.prepare(&format!(
        "SELECT a.id, COUNT(*) FROM articles a JOIN texts t ON t.article_id = a.id \
         WHERE a.site = ? AND a.status = 'published' AND t.lang IN ({}) GROUP BY a.id ORDER BY a.id",
        placeholders(langs.len())
    ))?;
    let mut args: Vec<Value> = vec![site.to_owned().into()];
    args.extend(langs.iter().map(|l| Value::from(l.to_string())));
    st.query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
}

pub struct SitemapRow {
    pub lang: String,
    pub updated: String,
    /// The text's Markdown (for its images); empty when it has none.
    pub body: String,
}

/// Published articles with `from <= id <= to`, by id: `each` gets an article's type, slug and
/// its texts in the live languages. One article is in memory at a time: all the texts of a big
/// site are hundreds of megabytes.
pub fn sitemap_articles(
    c: &Connection,
    site: &str,
    langs: &[&str],
    (from, to): (i64, i64),
    mut each: impl FnMut(&str, &str, Vec<SitemapRow>),
) -> rusqlite::Result<()> {
    let articles: Vec<(i64, String, String)> = c
        .prepare("SELECT id, type, slug FROM articles WHERE site = ?1 AND status = 'published' AND id BETWEEN ?2 AND ?3 ORDER BY id")?
        .query_map(params![site, from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = c.prepare("SELECT lang, updated, CASE WHEN instr(body, '![') > 0 THEN body ELSE '' END FROM texts WHERE article_id = ?1")?;
    for (id, kind, slug) in articles {
        let mut rows = st
            .query_map([id], |r| Ok(SitemapRow { lang: r.get(0)?, updated: r.get(1)?, body: r.get(2)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.retain(|r| langs.contains(&r.lang.as_str()));
        if !rows.is_empty() {
            each(&kind, &slug, rows);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- admin

pub struct AdminFilter<'a> {
    /// Sites to search: id, source (default) language, live languages.
    pub sites: &'a [(String, String, Vec<String>)],
    pub kind: Option<&'a str>,
    pub status: Option<&'a str>,
    /// Matches slug or source title.
    pub q: Option<&'a str>,
    /// Only articles whose text in this language is missing or stale; `*` = in any live language.
    pub lacking: Option<&'a str>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Serialize)]
pub struct AdminRow {
    #[serde(flatten)]
    pub article: Article,
    pub title: Option<String>,
    /// The search phrases of the default language's text (the admin's AI helper finds related
    /// articles by them).
    pub keywords: Option<String>,
    pub version: Option<i64>,
    pub updated: Option<String>,
}

pub fn admin_list(c: &Connection, f: &AdminFilter) -> rusqlite::Result<(i64, Vec<AdminRow>)> {
    if f.sites.is_empty() {
        return Ok((0, Vec::new()));
    }
    let mut args: Vec<Value> = Vec::new();
    let mut case = String::from("CASE a.site");
    for (site, lang, _) in f.sites {
        case.push_str(" WHEN ? THEN ?");
        args.push(site.clone().into());
        args.push(lang.clone().into());
    }
    case.push_str(" END");
    let mut sql = format!(
        "FROM articles a LEFT JOIN texts s ON s.article_id = a.id AND s.lang = ({case}) WHERE a.site IN ({})",
        placeholders(f.sites.len())
    );
    args.extend(f.sites.iter().map(|(s, _, _)| Value::from(s.clone())));
    if let Some(kind) = f.kind {
        sql.push_str(" AND a.type = ?");
        args.push(kind.to_owned().into());
    }
    if let Some(status) = f.status {
        sql.push_str(" AND a.status = ?");
        args.push(status.to_owned().into());
    }
    if let Some(q) = f.q.map(str::trim).filter(|q| !q.is_empty()) {
        let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        sql.push_str(" AND (a.slug LIKE ? ESCAPE '\\' OR s.title LIKE ? ESCAPE '\\')");
        args.push(like.clone().into());
        args.push(like.into());
    }
    const FRESH: &str = "(s.version IS NULL OR t.lang = s.lang OR t.source_version >= s.version)";
    if f.lacking == Some("*") {
        // fewer up-to-date texts than the site has live languages
        let per_site: Vec<String> = f
            .sites
            .iter()
            .map(|(_, _, langs)| {
                format!(
                    "(a.site = ? AND (SELECT COUNT(*) FROM texts t WHERE t.article_id = a.id AND t.lang IN ({}) AND {FRESH}) < ?)",
                    placeholders(langs.len())
                )
            })
            .collect();
        sql.push_str(&format!(" AND ({})", per_site.join(" OR ")));
        for (site, _, langs) in f.sites {
            args.push(site.clone().into());
            args.extend(langs.iter().map(|l| Value::from(l.clone())));
            args.push((langs.len() as i64).into());
        }
    } else if let Some(lang) = f.lacking {
        sql.push_str(
            " AND NOT EXISTS (SELECT 1 FROM texts t WHERE t.article_id = a.id AND t.lang = ? \
             AND (s.version IS NULL OR t.lang = s.lang OR t.source_version >= s.version))",
        );
        args.push(lang.to_owned().into());
    }
    let total: i64 = c.query_row(&format!("SELECT COUNT(*) {sql}"), params_from_iter(args.iter()), |r| r.get(0))?;
    let mut st = c.prepare(&format!(
        "SELECT {ARTICLE_COLS}, s.title, s.version, s.updated, s.keywords {sql} \
         ORDER BY COALESCE(a.published, a.created) DESC, a.id DESC LIMIT ? OFFSET ?"
    ))?;
    args.push(f.limit.into());
    args.push(f.offset.into());
    let rows = st
        .query_map(params_from_iter(args.iter()), |r| {
            Ok(AdminRow { article: article_row(r)?, title: r.get(9)?, keywords: r.get(12)?, version: r.get(10)?, updated: r.get(11)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((total, rows))
}

/// The editable fields of one language.
#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct TextInput {
    pub title: String,
    pub description: String,
    pub h1: String,
    #[serde(default)]
    pub lead: String,
    pub body: String,
    /// JSON array `[{"q","a"}]`, already validated by the caller.
    #[serde(default = "empty_faq")]
    pub faq: String,
    /// Search phrases, comma-separated; `None` keeps the ones the text has.
    #[serde(default)]
    pub keywords: Option<String>,
}

fn empty_faq() -> String {
    "[]".into()
}

fn revision(tx: &Transaction, id: i64, lang: &str, author: &str, data: &serde_json::Value) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO revisions (article_id, lang, saved, author, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, lang, now_rfc3339(), author, data.to_string()],
    )?;
    Ok(())
}

pub struct NewArticle<'a> {
    pub site: &'a str,
    pub kind: &'a str,
    pub slug: &'a str,
    pub tool: Option<&'a str>,
    pub lang: &'a str,
    pub text: &'a TextInput,
}

/// A draft with its source-language text (version 1).
pub fn create(c: &mut Connection, a: &NewArticle, author: &str) -> rusqlite::Result<i64> {
    let tx = c.transaction()?;
    let now = now_rfc3339();
    tx.execute(
        "INSERT INTO articles (site, type, slug, tool, status, created) VALUES (?1, ?2, ?3, ?4, 'draft', ?5)",
        params![a.site, a.kind, a.slug, a.tool, now],
    )?;
    let id = tx.last_insert_rowid();
    let t = a.text;
    tx.execute(
        "INSERT INTO texts (article_id, lang, title, description, h1, lead, body, faq, keywords, version, source_version, updated) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, NULL, ?10)",
        params![id, a.lang, t.title, t.description, t.h1, t.lead, t.body, t.faq, t.keywords.as_deref().unwrap_or(""), now],
    )?;
    revision(&tx, id, a.lang, author, &serde_json::json!({ "text": t, "version": 1 }))?;
    tx.commit()?;
    Ok(id)
}

/// Saves one language. The source (`is_source`) gets `version + 1`; a translation keeps its
/// `source_version` unless `current` marks it as made from the source as it is now.
/// `keep_translations` (the source only): the translations that were current stay current, for
/// an edit that may still be taken back (the admin's AI experiments); they are not made again.
#[allow(clippy::too_many_arguments)]
pub fn save_text(
    c: &mut Connection,
    id: i64,
    lang: &str,
    source_lang: &str,
    t: &TextInput,
    current: bool,
    keep_translations: bool,
    author: &str,
) -> rusqlite::Result<Text> {
    let tx = c.transaction()?;
    let old = text(&tx, id, lang)?;
    let source = if lang == source_lang { None } else { text(&tx, id, source_lang)? };
    let version = old.as_ref().map_or(1, |o| o.version + 1);
    let source_version = match (&source, &old) {
        (None, _) => None,
        (Some(s), None) => Some(s.version),
        (Some(s), Some(_)) if current => Some(s.version),
        (Some(_), Some(o)) => o.source_version,
    };
    // no keywords given (an older client): the text keeps its own
    let keywords = t.keywords.clone().or_else(|| old.as_ref().map(|o| o.keywords.clone())).unwrap_or_default();
    tx.execute(
        "INSERT INTO texts (article_id, lang, title, description, h1, lead, body, faq, keywords, version, source_version, updated) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT (article_id, lang) DO UPDATE SET title = excluded.title, description = excluded.description, \
         h1 = excluded.h1, lead = excluded.lead, body = excluded.body, faq = excluded.faq, keywords = excluded.keywords, \
         version = excluded.version, source_version = excluded.source_version, updated = excluded.updated",
        params![id, lang, t.title, t.description, t.h1, t.lead, t.body, t.faq, keywords, version, source_version, now_rfc3339()],
    )?;
    if keep_translations
        && lang == source_lang
        && let Some(o) = &old
    {
        tx.execute(
            "UPDATE texts SET source_version = ?3 WHERE article_id = ?1 AND lang <> ?2 AND source_version >= ?4",
            params![id, lang, version, o.version],
        )?;
    }
    revision(
        &tx,
        id,
        lang,
        author,
        &serde_json::json!({ "text": t, "version": version, "sourceVersion": source_version }),
    )?;
    // a scheduled article goes out only as it was when scheduled
    unschedule(&tx, id)?;
    let saved = text(&tx, id, lang)?.expect("row just written");
    tx.commit()?;
    Ok(saved)
}

/// `published` sets the first publication date once; `live_paths` (the article's paths in every
/// language it has) stop being gone. `publish_at` is for `scheduled` (RFC 3339, UTC): the article
/// is pinned to its newest revision then (see [`due`]); any other status clears it.
pub fn set_status(c: &mut Connection, a: &Article, status: &str, publish_at: Option<&str>, live_paths: &[String]) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    let publish_at = publish_at.filter(|_| status == "scheduled");
    tx.execute(
        "UPDATE articles SET status = ?2, published = CASE WHEN ?2 = 'published' AND published IS NULL THEN ?3 ELSE published END, \
         publish_at = ?4, publish_rev = CASE WHEN ?4 IS NULL THEN NULL ELSE (SELECT MAX(id) FROM revisions WHERE article_id = ?1) END \
         WHERE id = ?1",
        params![a.id, status, now_rfc3339(), publish_at],
    )?;
    if status == "published" {
        for p in live_paths {
            clear_gone(&tx, &a.site, p)?;
        }
    }
    tx.commit()
}

/// A scheduled article back to the drafts (its texts or address changed). True when it was scheduled.
pub fn unschedule(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(c.execute(
        "UPDATE articles SET status = 'draft', publish_at = NULL, publish_rev = NULL WHERE id = ?1 AND status = 'scheduled'",
        [id],
    )? > 0)
}

/// A scheduled article whose time has come.
pub struct Due {
    pub article: Article,
    /// Its texts are still the ones it was scheduled with.
    pub unchanged: bool,
}

/// Scheduled articles with `publish_at` at or before `now` (Unix seconds), oldest first.
pub fn due(c: &Connection, now: i64) -> rusqlite::Result<Vec<Due>> {
    let mut st = c.prepare(&format!(
        "SELECT {ARTICLE_COLS}, a.publish_rev IS (SELECT MAX(id) FROM revisions WHERE article_id = a.id) \
         FROM articles a WHERE a.status = 'scheduled' AND CAST(strftime('%s', a.publish_at) AS INTEGER) <= ?1 \
         ORDER BY a.publish_at, a.id"
    ))?;
    st.query_map([now], |r| Ok(Due { article: article_row(r)?, unchanged: r.get(9)? }))?.collect()
}

/// The earliest `publish_at` after `now` of a scheduled article (Unix seconds).
pub fn next_due(c: &Connection, now: i64) -> rusqlite::Result<Option<i64>> {
    c.query_row(
        "SELECT MIN(t) FROM (SELECT CAST(strftime('%s', publish_at) AS INTEGER) AS t FROM articles WHERE status = 'scheduled') WHERE t > ?1",
        [now],
        |r| r.get(0),
    )
}

/// Publishes a scheduled article at its time: the first publication date is the scheduled one.
/// False when it is no longer scheduled (someone changed it meanwhile).
pub fn publish_scheduled(c: &mut Connection, a: &Article, live_paths: &[String]) -> rusqlite::Result<bool> {
    let tx = c.transaction()?;
    let n = tx.execute(
        "UPDATE articles SET status = 'published', published = COALESCE(published, publish_at), publish_at = NULL, publish_rev = NULL \
         WHERE id = ?1 AND status = 'scheduled' AND publish_at IS ?2",
        params![a.id, a.publish_at],
    )?;
    if n > 0 {
        for p in live_paths {
            clear_gone(&tx, &a.site, p)?;
        }
    }
    tx.commit()?;
    Ok(n > 0)
}

/// Revisions saved of an article (every text save adds one).
pub fn revision_count(c: &Connection, id: i64) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM revisions WHERE article_id = ?1", [id], |r| r.get(0))
}

/// New slug/tool. `moved` = `(old path, new path)` per language: old paths answer 301 to the new ones.
pub fn update_meta(
    c: &mut Connection,
    a: &Article,
    slug: &str,
    tool: Option<&str>,
    moved: &[(String, String)],
) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    tx.execute("UPDATE articles SET slug = ?2, tool = ?3 WHERE id = ?1", params![a.id, slug, tool])?;
    // a scheduled article goes out only as it was when scheduled
    if a.slug != slug || a.tool.as_deref() != tool {
        unschedule(&tx, a.id)?;
    }
    // the marks on the admin's charts: a new tool block or address
    for (what, before, after) in [("tool", a.tool.as_deref().unwrap_or(""), tool.unwrap_or("")), ("slug", a.slug.as_str(), slug)] {
        if before != after {
            tx.execute("INSERT INTO article_log (article_id, at, what, detail) VALUES (?1, ?2, ?3, ?4)", params![a.id, now_rfc3339(), what, after])?;
        }
    }
    // the new addresses are live first, so the old ones resolve to them
    for (_, new) in moved {
        clear_gone(&tx, &a.site, new)?;
    }
    for (old, new) in moved {
        add_gone(&tx, &a.site, old, Some(new))?;
    }
    tx.commit()
}

/// Deletes the article (texts and revisions go with it) and marks its paths as gone, each
/// with its own redirect target (`None` → 410).
pub fn delete(c: &mut Connection, a: &Article, gone: &[(String, Option<String>)]) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM articles WHERE id = ?1", [a.id])?;
    for (path, target) in gone {
        add_gone(&tx, &a.site, path, target.as_deref())?;
    }
    tx.commit()
}

pub fn slug_taken(c: &Connection, site: &str, kind: &str, slug: &str, except: Option<i64>) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS (SELECT 1 FROM articles WHERE site = ?1 AND type = ?2 AND slug = ?3 AND (?4 IS NULL OR id <> ?4))",
        params![site, kind, slug, except],
        |r| r.get(0),
    )
}
