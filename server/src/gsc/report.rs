//! Reports from the loaded Search Console data, and what to do about it: searches the site is
//! close to the top for, pages clicked less than their position promises, pages that lost
//! clicks and why, countries shown pages in another language, searches two pages compete for,
//! and searches without a page of their own. All from the site's own numbers.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::{Params, SiteRow, countries, date_of};
use crate::seo::{Change, Meta};

#[derive(Default, Clone, Copy, Debug)]
pub struct Agg {
    pub clicks: i64,
    pub impressions: i64,
    pub pos: f64,
}

impl Agg {
    fn add(&mut self, clicks: i64, impressions: i64, pos: f64) {
        self.clicks += clicks;
        self.impressions += impressions;
        self.pos += pos;
    }
    fn plus(&mut self, o: &Agg) {
        self.add(o.clicks, o.impressions, o.pos);
    }
    pub fn ctr(&self) -> f64 {
        if self.impressions > 0 { self.clicks as f64 / self.impressions as f64 } else { 0.0 }
    }
    pub fn position(&self) -> f64 {
        if self.impressions > 0 { self.pos / self.impressions as f64 } else { 0.0 }
    }
    fn json(&self) -> Value {
        json!({ "clicks": self.clicks, "impressions": self.impressions, "ctr": r4(self.ctr()), "position": r1(self.position()) })
    }
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
fn r4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// The entry of a key, made when missing (without allocating a key that is there).
fn slot<'m, V: Default>(m: &'m mut HashMap<String, V>, k: &str) -> &'m mut V {
    if !m.contains_key(k) {
        m.insert(k.to_owned(), V::default());
    }
    m.get_mut(k).expect("just inserted")
}

// ---------------------------------------------------------------- ranges and filters

#[derive(Clone, Copy)]
pub struct Range {
    pub from: i64,
    pub to: i64,
    pub pfrom: i64,
    pub pto: i64,
    pub days: i64,
}

impl Range {
    fn new(last: i64, days: i64) -> Self {
        let days = days.clamp(1, 486);
        Range { from: last - days + 1, to: last, pfrom: last - 2 * days + 1, pto: last - days, days }
    }
    fn json(&self) -> Value {
        json!({ "from": date_of(self.from), "to": date_of(self.to), "days": self.days, "prevFrom": date_of(self.pfrom), "prevTo": date_of(self.pto) })
    }
    fn cur(&self, day: i64) -> bool {
        day >= self.from
    }
}

/// The last day of a report: Google's last final day (the newest days are not final and would
/// make the period look lower than the one before), at most the last day that has data.
fn last_day(c: &Connection, row: &SiteRow) -> rusqlite::Result<Option<i64>> {
    let cap = row.final_day.or(row.last).unwrap_or(i64::MAX);
    c.query_row("SELECT MAX(day) FROM pages WHERE site = ?1 AND day <= ?2", params![&row.site, cap], |r| r.get(0))
}

struct Filter<'a> {
    row: &'a SiteRow,
    lang: Option<&'a str>,
    route: Option<&'a str>,
    path: Option<&'a str>,
}

impl<'a> Filter<'a> {
    fn new(row: &'a SiteRow, p: &'a Params) -> Self {
        let f = |s: &'a Option<String>| s.as_deref().filter(|s| !s.is_empty());
        Filter { row, lang: f(&p.lang), route: f(&p.route), path: f(&p.path) }
    }
    fn any(&self) -> bool {
        self.lang.is_some() || self.route.is_some() || self.path.is_some()
    }
    fn keep(&self, page: &str) -> bool {
        if let Some(p) = self.path {
            return page == p;
        }
        if !self.any() {
            return true;
        }
        let (lang, route) = self.row.split(page);
        self.lang.is_none_or(|l| l == lang) && self.route.is_none_or(|r| r == route)
    }
}

fn opt(s: &Option<String>) -> &str {
    s.as_deref().unwrap_or("")
}

/// Every row of `pages` of a site between two days (and of one country and device, when given).
fn scan_pages(c: &Connection, site: &str, from: i64, to: i64, country: &str, device: &str, mut f: impl FnMut(i64, &str, &str, &str, i64, i64, f64)) -> rusqlite::Result<()> {
    let mut q = c.prepare_cached(
        "SELECT day, page, country, device, clicks, impressions, pos FROM pages
         WHERE site = ?1 AND day BETWEEN ?2 AND ?3 AND (?4 = '' OR country = ?4) AND (?5 = '' OR device = ?5)",
    )?;
    let mut rows = q.query(params![site, from, to, country, device])?;
    while let Some(r) = rows.next()? {
        let page = r.get_ref(1)?.as_str()?;
        let country = r.get_ref(2)?.as_str()?;
        let device = r.get_ref(3)?.as_str()?;
        f(r.get(0)?, page, country, device, r.get(4)?, r.get(5)?, r.get(6)?);
    }
    Ok(())
}

/// The rows of `pages` of one page of a site between two days (of one country and device, when
/// given): through `pages_by_page`, not the whole site.
fn scan_page(c: &Connection, site: &str, page: &str, from: i64, to: i64, country: &str, device: &str, mut f: impl FnMut(i64, &str, &str, &str, i64, i64, f64)) -> rusqlite::Result<()> {
    let mut q = c.prepare_cached(
        "SELECT day, page, country, device, clicks, impressions, pos FROM pages INDEXED BY pages_by_page
         WHERE site = ?1 AND page = ?2 AND day BETWEEN ?3 AND ?4 AND (?5 = '' OR country = ?5) AND (?6 = '' OR device = ?6)",
    )?;
    let mut rows = q.query(params![site, page, from, to, country, device])?;
    while let Some(r) = rows.next()? {
        let page = r.get_ref(1)?.as_str()?;
        let country = r.get_ref(2)?.as_str()?;
        let device = r.get_ref(3)?.as_str()?;
        f(r.get(0)?, page, country, device, r.get(4)?, r.get(5)?, r.get(6)?);
    }
    Ok(())
}

/// Every row of `queries` of a site between two days (of one page, or one country, when given).
fn scan_queries(c: &Connection, site: &str, from: i64, to: i64, country: &str, page: &str, mut f: impl FnMut(i64, &str, &str, &str, i64, i64, f64)) -> rusqlite::Result<()> {
    let sql = if page.is_empty() {
        "SELECT day, query, page, country, clicks, impressions, pos FROM queries
         WHERE site = ?1 AND day BETWEEN ?2 AND ?3 AND (?4 = '' OR country = ?4) AND ?5 = ''"
    } else {
        "SELECT day, query, page, country, clicks, impressions, pos FROM queries INDEXED BY queries_by_page
         WHERE site = ?1 AND page = ?5 AND day BETWEEN ?2 AND ?3 AND (?4 = '' OR country = ?4)"
    };
    let mut q = c.prepare_cached(sql)?;
    let mut rows = q.query(params![site, from, to, country, page])?;
    while let Some(r) = rows.next()? {
        let query = r.get_ref(1)?.as_str()?;
        let page = r.get_ref(2)?.as_str()?;
        let country = r.get_ref(3)?.as_str()?;
        f(r.get(0)?, query, page, country, r.get(4)?, r.get(5)?, r.get(6)?);
    }
    Ok(())
}

fn series(range: &Range, by_day: &HashMap<i64, Agg>) -> Vec<Value> {
    (range.from..=range.to)
        .map(|d| {
            let a = by_day.get(&d).copied().unwrap_or_default();
            json!({ "t": d * 86_400, "clicks": a.clicks, "impressions": a.impressions, "ctr": r4(a.ctr()), "position": if a.impressions > 0 { Value::from(r1(a.position())) } else { Value::Null } })
        })
        .collect()
}

/// Metrics now with the same of the period before.
fn pair(cur: &Agg, prev: &Agg) -> Value {
    let mut v = cur.json();
    v["prev"] = prev.json();
    v
}

fn empty(row: &SiteRow) -> Value {
    json!({ "connected": true, "empty": true, "property": row.property })
}

// ---------------------------------------------------------------- the main report

pub fn report(c: &Connection, row: &SiteRow, p: &Params) -> rusqlite::Result<Value> {
    let Some(last) = last_day(c, row)? else { return Ok(empty(row)) };
    let range = Range::new(last, p.days.unwrap_or(28));
    let filter = Filter::new(row, p);
    let parts = p.parts.clone().unwrap_or_else(|| "summary,pages,queries,countries,devices,langs".into());
    let want = |x: &str| parts.split(',').any(|s| s == x);

    let (mut tot, mut ptot) = (Agg::default(), Agg::default());
    let mut by_day: HashMap<i64, Agg> = HashMap::new();
    let mut by_page: HashMap<String, (Agg, Agg)> = HashMap::new();
    let mut by_country: HashMap<String, (Agg, Agg)> = HashMap::new();
    let mut by_device: HashMap<String, (Agg, Agg)> = HashMap::new();
    let mut by_lang: HashMap<String, (Agg, Agg)> = HashMap::new();
    let mut lang_of: HashMap<String, String> = HashMap::new();
    scan_pages(c, &row.site, range.pfrom, range.to, opt(&p.country), opt(&p.device), |day, page, country, device, cl, im, pos| {
        if !filter.keep(page) {
            return;
        }
        let cur = range.cur(day);
        let side = |e: &mut (Agg, Agg)| if cur { e.0.add(cl, im, pos) } else { e.1.add(cl, im, pos) };
        if cur {
            tot.add(cl, im, pos);
            by_day.entry(day).or_default().add(cl, im, pos);
        } else {
            ptot.add(cl, im, pos);
        }
        side(slot(&mut by_page, page));
        side(slot(&mut by_country, country));
        side(slot(&mut by_device, device));
        let lang = match lang_of.get(page) {
            Some(l) => l.clone(),
            None => {
                let l = row.split(page).0;
                lang_of.insert(page.to_owned(), l.clone());
                l
            }
        };
        side(by_lang.entry(lang).or_default());
    })?;

    let mut out = json!({ "connected": true, "range": range.json(), "property": row.property });
    if want("summary") {
        out["totals"] = tot.json();
        out["previous"] = ptot.json();
        out["series"] = json!(series(&range, &by_day));
    }
    if want("pages") {
        // pages by route, each with its languages
        let mut routes: HashMap<String, (Agg, Agg, Vec<(String, String, Agg, Agg)>)> = HashMap::new();
        for (path, (a, b)) in &by_page {
            let (lang, route) = row.split(path);
            let e = routes.entry(route).or_default();
            e.0.plus(a);
            e.1.plus(b);
            e.2.push((lang, path.clone(), *a, *b));
        }
        let mut list: Vec<(String, (Agg, Agg, Vec<(String, String, Agg, Agg)>))> = routes.into_iter().filter(|(_, (a, _, _))| a.impressions > 0).collect();
        list.sort_by(|x, y| y.1.0.clicks.cmp(&x.1.0.clicks).then(y.1.0.impressions.cmp(&x.1.0.impressions)));
        list.truncate(400);
        out["pages"] = list
            .into_iter()
            .map(|(route, (a, b, mut langs))| {
                langs.sort_by(|x, y| y.2.clicks.cmp(&x.2.clicks).then(y.2.impressions.cmp(&x.2.impressions)));
                let mut v = pair(&a, &b);
                v["route"] = json!(route);
                v["title"] = json!(row.titles.get(&route));
                v["article"] = json!(row.articles.get(&route));
                v["langs"] = langs
                    .iter()
                    .filter(|l| l.2.impressions > 0)
                    .map(|(lang, path, a, b)| {
                        let mut v = pair(a, b);
                        v["lang"] = json!(lang);
                        v["path"] = json!(path);
                        v
                    })
                    .collect();
                v
            })
            .collect();
    }
    let top = |m: HashMap<String, (Agg, Agg)>, key: &str, n: usize| -> Value {
        let mut list: Vec<(String, (Agg, Agg))> = m.into_iter().filter(|(_, (a, _))| a.impressions > 0).collect();
        list.sort_by(|x, y| y.1.0.clicks.cmp(&x.1.0.clicks).then(y.1.0.impressions.cmp(&x.1.0.impressions)));
        list.truncate(n);
        json!(list
            .into_iter()
            .map(|(k, (a, b))| {
                let mut v = pair(&a, &b);
                v[key] = json!(k);
                v
            })
            .collect::<Vec<_>>())
    };
    if want("countries") {
        out["countries"] = top(by_country, "country", 60);
    }
    if want("devices") {
        out["devices"] = top(by_device, "device", 5);
    }
    if want("langs") {
        out["langs"] = top(by_lang, "lang", 60);
    }
    if want("queries") {
        let needle = p.q.as_deref().map(str::to_lowercase).filter(|q| !q.trim().is_empty());
        let mut by_query: HashMap<String, (Agg, Agg, HashMap<String, i64>)> = HashMap::new();
        scan_queries(c, &row.site, range.pfrom, range.to, opt(&p.country), filter.path.unwrap_or(""), |day, query, page, _, cl, im, pos| {
            if !filter.keep(page) || needle.as_deref().is_some_and(|n| !query.contains(n)) {
                return;
            }
            let e = slot(&mut by_query, query);
            if range.cur(day) {
                e.0.add(cl, im, pos);
                *slot(&mut e.2, page) += im;
            } else {
                e.1.add(cl, im, pos);
            }
        })?;
        let total = by_query.values().filter(|e| e.0.impressions > 0).count();
        let mut list: Vec<(String, (Agg, Agg, HashMap<String, i64>))> = by_query.into_iter().filter(|(_, e)| e.0.impressions > 0).collect();
        list.sort_by(|x, y| y.1.0.clicks.cmp(&x.1.0.clicks).then(y.1.0.impressions.cmp(&x.1.0.impressions)));
        list.truncate(1000);
        out["queriesTotal"] = json!(total);
        out["queries"] = list
            .into_iter()
            .map(|(q, (a, b, pages))| {
                let mut v = pair(&a, &b);
                v["query"] = json!(q);
                v["pages"] = json!(pages.len());
                let mut ps: Vec<(String, i64)> = pages.into_iter().collect();
                ps.sort_by(|x, y| y.1.cmp(&x.1));
                v["page"] = json!(ps.first().map(|x| &x.0));
                v["alsoPages"] = json!(ps.iter().skip(1).take(4).map(|x| &x.0).collect::<Vec<_>>());
                v
            })
            .collect();
    }
    out["langNames"] = json!(row.langs);
    out["defaultLang"] = json!(row.default_lang);
    Ok(out)
}

// ---------------------------------------------------------------- what to do

/// How often a result at a position is clicked: the site's own numbers where it has enough of
/// them, leaning on common figures where it has few; never rising with the position.
struct Curve([f64; 21]);

const COMMON_CTR: [f64; 21] = [0.0, 0.28, 0.16, 0.11, 0.08, 0.06, 0.045, 0.035, 0.028, 0.023, 0.02, 0.014, 0.012, 0.011, 0.01, 0.009, 0.008, 0.007, 0.0065, 0.006, 0.0055];

impl Curve {
    fn of<'a>(rows: impl Iterator<Item = &'a Agg>) -> Self {
        let mut sums = [(0i64, 0i64); 21];
        for a in rows {
            if a.impressions < 10 {
                continue;
            }
            let b = a.position().round().clamp(1.0, 20.0) as usize;
            sums[b].0 += a.clicks;
            sums[b].1 += a.impressions;
        }
        let mut c = COMMON_CTR;
        for b in 1..=20 {
            let (cl, im) = sums[b];
            // the site's own share, weighed against 300 impressions of the common figure, and
            // kept within reach of it: one odd page must not move what is expected of all
            c[b] = ((cl as f64 + COMMON_CTR[b] * 300.0) / (im as f64 + 300.0)).clamp(COMMON_CTR[b] * 0.5, COMMON_CTR[b] * 1.5);
        }
        for b in 2..=20 {
            c[b] = c[b].min(c[b - 1]);
        }
        Curve(c)
    }

    fn at(&self, pos: f64) -> f64 {
        if pos <= 1.0 {
            return self.0[1];
        }
        if pos >= 20.0 {
            return self.0[20] * 20.0 / pos;
        }
        let lo = pos.floor() as usize;
        let f = pos - lo as f64;
        self.0[lo] * (1.0 - f) + self.0[lo + 1] * f
    }
}

/// Words of a search, as a page's title is checked for them.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3 || w.chars().any(|c| c as u32 >= 0x2E80)).map(str::to_owned).collect()
}

/// Whether a title has the words of a search (most of them); none for scripts without spaces.
fn in_title(query: &str, title: &str) -> bool {
    let t = title.to_lowercase();
    if query.chars().any(|c| c as u32 >= 0x2E80) && !query.contains(' ') {
        return t.contains(&query.to_lowercase());
    }
    let w = words(query);
    if w.is_empty() {
        return true;
    }
    // a word counts when its first letters are there (сжать / сжатие, compress / compressor)
    let stem = |x: &str| x.chars().take(x.chars().count().clamp(3, 5)).collect::<String>();
    let have = w.iter().filter(|x| t.contains(&stem(x))).count();
    have * 3 >= w.len() * 2
}

const QUESTION: &[&str] = &[
    "how", "what", "why", "can", "is", "does", "which", "where", "when", "как", "что", "почему", "чем", "можно", "где", "какой", "зачем", "як", "що", "чому", "wie", "was", "warum",
    "kann", "comment", "pourquoi", "quoi", "quel", "cómo", "como", "qué", "que", "porque", "come", "perché", "cosa", "hoe", "wat", "waarom", "jak", "co", "dlaczego", "czy", "nasıl", "neden",
    "bagaimana", "cara", "apa",
];
const QUESTION_CJK: &[&str] = &["如何", "怎么", "怎樣", "怎么样", "方法", "どうやって", "方法", "やり方", "방법", "어떻게"];

fn is_question(q: &str) -> bool {
    let first = q.split_whitespace().next().unwrap_or("");
    QUESTION.contains(&first) || q.ends_with('?') || QUESTION_CJK.iter().any(|w| q.contains(w))
}

/// The writing of a search other than Latin letters, and the languages written in it.
fn script(q: &str) -> Option<(&'static str, &'static [&'static str])> {
    let (mut kana, mut han, mut other): (usize, usize, Option<(&'static str, &'static [&'static str])>) = (0, 0, None);
    for c in q.chars() {
        let u = c as u32;
        let s: Option<(&'static str, &'static [&'static str])> = match u {
            0x0400..=0x04FF => Some(("кириллицей", &["ru", "uk", "bg", "sr", "kk", "be", "mk"])),
            0x0600..=0x06FF => Some(("арабским письмом", &["ar", "fa", "ur"])),
            0x0590..=0x05FF => Some(("на иврите", &["he"])),
            0x0370..=0x03FF => Some(("греческими буквами", &["el"])),
            0x0E00..=0x0E7F => Some(("тайским письмом", &["th"])),
            0x0900..=0x097F => Some(("на деванагари", &["hi", "mr", "ne"])),
            0xAC00..=0xD7AF | 0x1100..=0x11FF => Some(("по-корейски", &["ko"])),
            0x3040..=0x30FF => {
                kana += 1;
                None
            }
            0x4E00..=0x9FFF => {
                han += 1;
                None
            }
            _ => None,
        };
        if s.is_some() && other.is_none() {
            other = s;
        }
    }
    if kana > 0 {
        return Some(("по-японски", &["ja"]));
    }
    if han > 0 {
        return Some(("иероглифами", &["zh", "zh-tw", "ja"]));
    }
    other
}

fn brand_of(origin: &str) -> String {
    let host = origin.split_once("://").map_or(origin, |x| x.1);
    let host = host.strip_prefix("www.").unwrap_or(host);
    host.split('.').next().unwrap_or("").to_lowercase()
}

type ByQuery = HashMap<String, HashMap<String, Agg>>;

/// The site's own funnel by page and language, from its server's visit counter (the last 28
/// days): visits, a file chosen, the tool run, the result saved. With it, what search sends to a
/// page meets what then happens on it.
#[derive(Default)]
pub struct Funnel {
    /// `(route, lang)` → `[visits, file, run, saved]`
    pub by: HashMap<(String, String), [i64; 4]>,
    pub total: [i64; 4],
    /// which steps the site reports at all (a site without files to choose has no `file`)
    pub seen: [bool; 3],
    /// the steps' names as the site's report gives them (its own, when it has its own)
    pub steps: Vec<String>,
}

impl Funnel {
    /// From the site server's report (`parts=funnel`).
    pub fn of(v: &Value) -> Self {
        let n = |x: &Value| -> [i64; 4] {
            let mut out = [0; 4];
            for (i, o) in out.iter_mut().enumerate() {
                *o = x[i].as_i64().unwrap_or(0);
            }
            out
        };
        let f = &v["funnel"];
        let mut by = HashMap::new();
        for r in f["pageLang"].as_array().into_iter().flatten() {
            by.insert((r["key"].as_str().unwrap_or("").to_owned(), r["lang"].as_str().unwrap_or("").to_owned()), n(&r["n"]));
        }
        let seen = [0, 1, 2].map(|i| f["seen"][i].as_bool().unwrap_or(false));
        let steps = f["steps"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        Self { by, total: n(&f["total"]), seen, steps }
    }
}

/// The funnel's steps after a visit began, for a site whose report does not name its own.
const STEP: [&str; 3] = ["file", "tool_run", "download"];

impl Funnel {
    /// The name of step `k` (1-based).
    fn step(&self, k: usize) -> &str {
        self.steps.get(k - 1).map_or(STEP[k - 1], String::as_str)
    }
}

pub fn opportunities(c: &Connection, row: &SiteRow, p: &Params, meta: &HashMap<String, Meta>, funnel: &Funnel) -> rusqlite::Result<Value> {
    let Some(last) = last_day(c, row)? else { return Ok(empty(row)) };
    let range = Range::new(last, p.days.unwrap_or(28));
    let scale = 30.0 / range.days as f64;

    let (mut qp, mut qp_prev): (ByQuery, ByQuery) = (HashMap::new(), HashMap::new());
    // the same search in one country: where two pages take turns (in different countries
    // different language versions are right)
    let mut qcp: ByQuery = HashMap::new();
    let mut key = String::new();
    scan_queries(c, &row.site, range.pfrom, range.to, "", "", |day, query, page, country, cl, im, pos| {
        let cur = range.cur(day);
        let m = if cur { &mut qp } else { &mut qp_prev };
        slot(slot(m, query), page).add(cl, im, pos);
        if cur {
            key.clear();
            key.push_str(query);
            key.push('\t');
            key.push_str(country);
            slot(slot(&mut qcp, &key), page).add(cl, im, pos);
        }
    })?;
    let (mut pg, mut pg_prev): (HashMap<String, Agg>, HashMap<String, Agg>) = (HashMap::new(), HashMap::new());
    let mut pg_country: HashMap<String, HashMap<String, Agg>> = HashMap::new();
    scan_pages(c, &row.site, range.pfrom, range.to, "", "", |day, page, country, _, cl, im, pos| {
        if range.cur(day) {
            slot(&mut pg, page).add(cl, im, pos);
            slot(slot(&mut pg_country, country), page).add(cl, im, pos);
        } else {
            slot(&mut pg_prev, page).add(cl, im, pos);
        }
    })?;
    let total_impr: i64 = pg.values().map(|a| a.impressions).sum();
    let min = ((total_impr as f64) / 2000.0).clamp(8.0, 150.0);
    let curve = Curve::of(qp.values().flat_map(|m| m.values()));
    let brand = brand_of(&row.origin);
    let branded = |q: &str| brand.len() >= 3 && q.replace(' ', "").contains(&brand);
    let place = |path: &str| -> Value {
        let (lang, route) = row.split(path);
        json!({ "path": path, "lang": lang, "route": route, "title": row.titles.get(&route), "article": row.articles.get(&route) })
    };
    let with = |mut base: Value, extra: Value| -> Value {
        if let (Some(b), Some(e)) = (base.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                b.insert(k.clone(), v.clone());
            }
        }
        base
    };

    // close to the top: positions 4–20 with enough impressions; the best page of each search
    let mut striking: Vec<(f64, Value)> = Vec::new();
    for (q, pages) in &qp {
        let Some((path, a)) = pages.iter().max_by_key(|(_, a)| a.impressions) else { continue };
        let pos = a.position();
        if !(3.5..=20.5).contains(&pos) || (a.impressions as f64) < min {
            continue;
        }
        let gain = (a.impressions as f64 * (curve.at(3.0) - a.ctr())).max(0.0) * scale;
        if gain < 1.0 {
            continue;
        }
        let title = meta.get(path).map(|m| m.title.as_str()).filter(|t| !t.is_empty());
        striking.push((
            gain,
            with(
                place(path),
                json!({ "query": q, "position": r1(pos), "impressions": a.impressions, "clicks": a.clicks, "ctr": r4(a.ctr()),
                        "gain": gain.round(), "inTitle": title.map(|t| in_title(q, t)), "pageTitle": title }),
            ),
        ));
    }
    striking.sort_by(|a, b| b.0.total_cmp(&a.0));
    striking.truncate(40);

    // clicked less than the position promises
    let mut low: Vec<(f64, String, Agg, f64)> = Vec::new();
    for (path, a) in &pg {
        let pos = a.position();
        if (a.impressions as f64) < min * 3.0 || pos > 10.5 || pos <= 0.0 {
            continue;
        }
        let expected = curve.at(pos);
        if a.ctr() >= expected * 0.6 {
            continue;
        }
        let gain = a.impressions as f64 * (expected - a.ctr()) * scale;
        if gain >= 2.0 {
            low.push((gain, path.clone(), *a, expected));
        }
    }
    low.sort_by(|a, b| b.0.total_cmp(&a.0));
    low.truncate(30);
    // their searches
    let wanted: HashSet<&str> = low.iter().map(|x| x.1.as_str()).collect();
    let mut queries_of: HashMap<&str, Vec<(&str, Agg)>> = HashMap::new();
    for (q, pages) in &qp {
        for (path, a) in pages {
            if wanted.contains(path.as_str()) {
                queries_of.entry(path.as_str()).or_default().push((q.as_str(), *a));
            }
        }
    }
    let low_json: Vec<Value> = low
        .iter()
        .map(|(gain, path, a, expected)| {
            let mut qs = queries_of.remove(path.as_str()).unwrap_or_default();
            qs.sort_by(|x, y| y.1.impressions.cmp(&x.1.impressions));
            let m = meta.get(path);
            with(
                place(path),
                json!({ "position": r1(a.position()), "impressions": a.impressions, "clicks": a.clicks, "ctr": r4(a.ctr()), "expected": r4(*expected), "gain": gain.round(),
                        "pageTitle": m.map(|m| &m.title), "description": m.map(|m| &m.description),
                        "queries": qs.iter().take(6).map(|(q, a)| json!({ "query": q, "impressions": a.impressions, "clicks": a.clicks, "position": r1(a.position()) })).collect::<Vec<_>>() }),
            )
        })
        .collect();

    // what search sends and what then happens on the page (the site's own funnel)
    let conv = |n: &[i64; 4]| if n[0] > 0 { n[3] as f64 / n[0] as f64 } else { 0.0 };
    let site_conv = conv(&funnel.total);
    // the first step the site reports: a file chosen, else the tool run
    let first = (1..=2).find(|&k| funnel.seen[k - 1]).unwrap_or(0);
    let site_first = if first > 0 && funnel.total[0] > 0 { funnel.total[first] as f64 / funnel.total[0] as f64 } else { 0.0 };
    let (mut snippet, mut content): (Vec<(f64, Value)>, Vec<(f64, Value)>) = (Vec::new(), Vec::new());
    for (path, a) in &pg {
        let (lang, route) = row.split(path);
        let Some(n) = funnel.by.get(&(route, lang)) else { continue };
        // the page does its job, but search skips it: the snippet is what to change
        let pos = a.position();
        if site_conv > 0.0 && n[0] >= 10 && conv(n) >= site_conv && (a.impressions as f64) >= min * 3.0 && pos > 0.0 && pos <= 10.5 {
            let expected = curve.at(pos);
            let clicks = a.impressions as f64 * (expected - a.ctr()) * scale;
            if a.ctr() < expected * 0.8 && clicks >= 2.0 {
                let m = meta.get(path);
                snippet.push((
                    clicks * conv(n),
                    with(
                        place(path),
                        json!({ "position": r1(pos), "impressions": a.impressions, "clicks": a.clicks, "ctr": r4(a.ctr()), "expected": r4(expected),
                                "visits": n[0], "conversion": r4(conv(n)), "siteConversion": r4(site_conv), "gain": clicks.round(), "saves": (clicks * conv(n)).round(),
                                "pageTitle": m.map(|m| &m.title), "description": m.map(|m| &m.description) }),
                    ),
                ));
            }
        }
        // search sends people, but few of them get to the tool: the text and the tool block
        if first > 0 && site_first > 0.0 && a.clicks >= 10 && n[0] >= 15 {
            let rate = n[first] as f64 / n[0] as f64;
            if rate < site_first * 0.6 {
                let lost = n[0] as f64 * (site_first - rate);
                content.push((
                    lost,
                    with(
                        place(path),
                        json!({ "clicks": a.clicks, "visits": n[0], "step": funnel.step(first), "reached": n[first], "rate": r4(rate), "siteRate": r4(site_first),
                                "conversion": r4(conv(n)), "lost": lost.round() }),
                    ),
                ));
            }
        }
    }
    for l in [&mut snippet, &mut content] {
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        l.truncate(20);
    }

    // lost clicks, and why
    let mut drops: Vec<(i64, Value)> = Vec::new();
    for (path, b) in &pg_prev {
        let a = pg.get(path).copied().unwrap_or_default();
        let lost = b.clicks - a.clicks;
        if b.clicks < 8 || lost < 4.max(b.clicks / 4) {
            continue;
        }
        let reason = if a.impressions > 0 && a.position() - b.position() >= 1.0 {
            "position"
        } else if (a.impressions as f64) < b.impressions as f64 * 0.75 {
            "demand"
        } else {
            "ctr"
        };
        // the searches that lost the most
        let mut qs: Vec<(&str, i64, i64, f64, f64)> = Vec::new();
        for (q, pages) in &qp_prev {
            if let Some(pb) = pages.get(path) {
                let pa = qp.get(q).and_then(|m| m.get(path)).copied().unwrap_or_default();
                if pb.clicks > pa.clicks {
                    qs.push((q.as_str(), pa.clicks, pb.clicks, pa.position(), pb.position()));
                }
            }
        }
        qs.sort_by(|x, y| (y.2 - y.1).cmp(&(x.2 - x.1)));
        drops.push((
            lost,
            with(
                place(path),
                json!({ "clicks": a.clicks, "prevClicks": b.clicks, "impressions": a.impressions, "prevImpressions": b.impressions,
                        "position": r1(a.position()), "prevPosition": r1(b.position()), "ctr": r4(a.ctr()), "prevCtr": r4(b.ctr()), "reason": reason,
                        "queries": qs.iter().take(5).map(|(q, c, pc, p, pp)| json!({ "query": q, "clicks": c, "prevClicks": pc, "position": if *p > 0.0 { Value::from(r1(*p)) } else { Value::Null }, "prevPosition": r1(*pp) })).collect::<Vec<_>>() }),
            ),
        ));
    }
    drops.sort_by(|a, b| b.0.cmp(&a.0));
    drops.truncate(25);

    // languages: countries shown pages in another language, and languages the site lacks
    let mut wrong: Vec<(i64, Value)> = Vec::new();
    let mut missing: HashMap<&'static str, (i64, Vec<(String, i64)>)> = HashMap::new();
    for (country, pages) in &pg_country {
        let Some(lang) = countries::language(country) else { continue };
        let mut by_lang: HashMap<String, i64> = HashMap::new();
        let mut total = 0;
        for (path, a) in pages {
            *by_lang.entry(row.split(path).0).or_default() += a.impressions;
            total += a.impressions;
        }
        if (total as f64) < min * 2.0 {
            continue;
        }
        match countries::site_code(lang, &row.langs) {
            Some(code) => {
                let own = by_lang.get(code).copied().unwrap_or(0);
                if (own as f64) < total as f64 * 0.35 && ((total - own) as f64) >= min * 2.0 {
                    let mut other: Vec<(String, i64)> = by_lang.into_iter().filter(|(l, _)| l != code).collect();
                    other.sort_by(|a, b| b.1.cmp(&a.1));
                    wrong.push((
                        total - own,
                        json!({ "country": country, "lang": code, "impressions": total, "own": own,
                                "other": other.iter().take(3).map(|(l, n)| json!({ "lang": l, "impressions": n })).collect::<Vec<_>>() }),
                    ));
                }
            }
            None => {
                let e = missing.entry(lang).or_default();
                e.0 += total;
                e.1.push((country.clone(), total));
            }
        }
    }
    wrong.sort_by(|a, b| b.0.cmp(&a.0));
    wrong.truncate(15);
    let mut missing: Vec<(&str, (i64, Vec<(String, i64)>))> = missing.into_iter().filter(|(_, (n, _))| (*n as f64) >= min * 2.0).collect();
    missing.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    missing.truncate(12);
    // searches in another writing that land on pages in a language not written in it
    let mut scripts: HashMap<&'static str, (i64, &'static [&'static str], Vec<(&str, i64)>, HashMap<String, i64>)> = HashMap::new();
    for (q, pages) in &qp {
        let Some((name, langs)) = script(q) else { continue };
        for (path, a) in pages {
            let lang = row.split(path).0;
            if langs.iter().any(|l| *l == lang) {
                continue;
            }
            let e = scripts.entry(name).or_insert_with(|| (0, langs, Vec::new(), HashMap::new()));
            e.0 += a.impressions;
            e.2.push((q.as_str(), a.impressions));
            *e.3.entry(lang).or_default() += a.impressions;
        }
    }
    let mut scripts: Vec<(&str, (i64, &[&str], Vec<(&str, i64)>, HashMap<String, i64>))> = scripts.into_iter().filter(|(_, e)| (e.0 as f64) >= min).collect();
    scripts.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    let scripts_json: Vec<Value> = scripts
        .into_iter()
        .map(|(name, (n, langs, mut qs, landed))| {
            qs.sort_by(|a, b| b.1.cmp(&a.1));
            let has: Vec<&str> = langs.iter().filter_map(|l| countries::site_code(l, &row.langs)).collect();
            let mut landed: Vec<(String, i64)> = landed.into_iter().collect();
            landed.sort_by(|a, b| b.1.cmp(&a.1));
            json!({ "script": name, "impressions": n, "siteHas": has, "expected": langs,
                    "queries": qs.iter().take(5).map(|(q, n)| json!({ "query": q, "impressions": n })).collect::<Vec<_>>(),
                    "landed": landed.iter().take(3).map(|(l, n)| json!({ "lang": l, "impressions": n })).collect::<Vec<_>>() })
        })
        .collect();

    // searches two of the site's pages take turns for
    let mut conflicts: Vec<(i64, Value)> = Vec::new();
    for (qc, pages) in &qcp {
        let (q, country) = qc.split_once('\t').unwrap_or((qc.as_str(), ""));
        let total: i64 = pages.values().map(|a| a.impressions).sum();
        if (total as f64) < min || branded(q) {
            continue;
        }
        let mut list: Vec<(&String, &Agg)> = pages.iter().filter(|(_, a)| a.impressions >= 3 && a.impressions as f64 >= total as f64 * 0.15).collect();
        if list.len() < 2 {
            continue;
        }
        list.sort_by(|a, b| b.1.impressions.cmp(&a.1.impressions));
        let routes: HashSet<String> = list.iter().map(|(p, _)| row.split(p).1).collect();
        conflicts.push((
            total,
            json!({ "query": q, "country": country, "impressions": total, "sameRoute": routes.len() == 1,
                    "pages": list.iter().take(4).map(|(p, a)| with(place(p), json!({ "impressions": a.impressions, "clicks": a.clicks, "position": r1(a.position()) }))).collect::<Vec<_>>() }),
        ));
    }
    conflicts.sort_by(|a, b| b.0.cmp(&a.0));
    conflicts.truncate(25);

    // searches without a page of their own: questions, far from the top, landing on the home
    // page, or new
    let mut ideas: Vec<(i64, Value)> = Vec::new();
    for (q, pages) in &qp {
        let mut a = Agg::default();
        for x in pages.values() {
            a.plus(x);
        }
        if (a.impressions as f64) < min * 0.5 || branded(q) {
            continue;
        }
        let prev: i64 = qp_prev.get(q).map_or(0, |m| m.values().map(|x| x.impressions).sum());
        let best = pages.iter().max_by_key(|(_, x)| x.impressions).map(|(p, _)| p.clone()).unwrap_or_default();
        // an article already answers it, and not badly
        if row.articles.contains_key(&row.split(&best).1) && a.position() <= 15.0 {
            continue;
        }
        let question = is_question(q);
        let deep = a.position() > 15.0 && (a.impressions as f64) >= min;
        let home = row.split(&best).1 == "/" && q.split_whitespace().count() >= 3 && (a.impressions as f64) >= min;
        let new = prev == 0 && (a.impressions as f64) >= min;
        if !(question || deep || home || new) {
            continue;
        }
        ideas.push((
            a.impressions,
            with(
                place(&best),
                json!({ "query": q, "impressions": a.impressions, "clicks": a.clicks, "position": r1(a.position()), "question": question, "deep": deep, "home": home, "new": new }),
            ),
        ));
    }
    ideas.sort_by(|a, b| b.0.cmp(&a.0));
    ideas.truncate(50);

    let gain: f64 = striking.iter().map(|x| x.0).sum::<f64>() + low.iter().map(|x| x.0).sum::<f64>();
    let clicks_now: i64 = pg.values().map(|a| a.clicks).sum();
    Ok(json!({
        "connected": true, "range": range.json(), "min": min.round(), "gain": gain.round(), "clicksMonth": (clicks_now as f64 * scale).round(),
        "curve": (1..=10).map(|p| r4(curve.at(p as f64))).collect::<Vec<_>>(),
        "striking": striking.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "lowCtr": low_json,
        "snippet": snippet.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "content": content.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "funnel": (funnel.total[0] > 0).then(|| json!({ "visits": funnel.total[0], "conversion": r4(site_conv), "step": (first > 0).then(|| funnel.step(first)), "rate": r4(site_first) })),
        "drops": drops.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "wrongLang": wrong.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "missingLang": missing.into_iter().map(|(lang, (n, mut cs))| {
            cs.sort_by(|a, b| b.1.cmp(&a.1));
            json!({ "lang": lang, "impressions": n, "countries": cs.iter().take(5).map(|(c, n)| json!({ "country": c, "impressions": n })).collect::<Vec<_>>() })
        }).collect::<Vec<_>>(),
        "scripts": scripts_json,
        "conflicts": conflicts.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "ideas": ideas.into_iter().map(|x| x.1).collect::<Vec<_>>(),
    }))
}

// ---------------------------------------------------------------- one page

pub fn page(c: &Connection, row: &SiteRow, p: &Params, meta: &HashMap<String, Meta>, changes_all: &[Change]) -> rusqlite::Result<Value> {
    let path = p.path.clone().unwrap_or_default();
    let Some(last) = last_day(c, row)? else { return Ok(empty(row)) };
    let range = Range::new(last, p.days.unwrap_or(90));
    let (mut tot, mut ptot) = (Agg::default(), Agg::default());
    let mut by_day: HashMap<i64, Agg> = HashMap::new();
    let mut by_country: HashMap<String, (Agg, Agg)> = HashMap::new();
    let mut by_device: HashMap<String, (Agg, Agg)> = HashMap::new();
    scan_page(c, &row.site, &path, range.pfrom, range.to, opt(&p.country), opt(&p.device), |day, _, country, device, cl, im, pos| {
        let cur = range.cur(day);
        if cur {
            tot.add(cl, im, pos);
            by_day.entry(day).or_default().add(cl, im, pos);
        } else {
            ptot.add(cl, im, pos);
        }
        let side = |e: &mut (Agg, Agg)| if cur { e.0.add(cl, im, pos) } else { e.1.add(cl, im, pos) };
        side(slot(&mut by_country, country));
        side(slot(&mut by_device, device));
    })?;
    let mut by_query: HashMap<String, (Agg, Agg)> = HashMap::new();
    scan_queries(c, &row.site, range.pfrom, range.to, opt(&p.country), &path, |day, query, _, _, cl, im, pos| {
        let e = slot(&mut by_query, query);
        if range.cur(day) { e.0.add(cl, im, pos) } else { e.1.add(cl, im, pos) }
    })?;
    let list = |m: HashMap<String, (Agg, Agg)>, key: &str, n: usize| -> Vec<Value> {
        let mut l: Vec<(String, (Agg, Agg))> = m.into_iter().filter(|(_, (a, _))| a.impressions > 0).collect();
        l.sort_by(|x, y| y.1.0.clicks.cmp(&x.1.0.clicks).then(y.1.0.impressions.cmp(&x.1.0.impressions)));
        l.truncate(n);
        l.into_iter()
            .map(|(k, (a, b))| {
                let mut v = pair(&a, &b);
                v[key] = json!(k);
                v
            })
            .collect()
    };
    let inspected = c
        .query_row(
            "SELECT checked, verdict, coverage, crawled, google_canonical, user_canonical, robots, fetch FROM inspected WHERE site = ?1 AND page = ?2",
            params![row.site, path],
            |r| {
                Ok(json!({ "checked": crate::util::rfc3339(r.get(0)?), "verdict": r.get::<_, String>(1)?, "coverage": r.get::<_, String>(2)?, "crawled": r.get::<_, String>(3)?,
                       "googleCanonical": r.get::<_, String>(4)?, "userCanonical": r.get::<_, String>(5)?, "robots": r.get::<_, String>(6)?, "fetch": r.get::<_, String>(7)? }))
            },
        )
        .ok();
    let (lang, route) = row.split(&path);
    let mine: Vec<Change> = changes_all.iter().filter(|ch| ch.path == path).cloned().collect();
    let changes = change_metrics(c, row, &mine)?;
    let m = meta.get(&path);
    Ok(json!({
        "connected": true, "range": range.json(), "path": path, "url": row.url(&path), "lang": lang, "route": route,
        "title": row.titles.get(&route), "article": row.articles.get(&route),
        "totals": tot.json(), "previous": ptot.json(), "series": series(&range, &by_day),
        "queries": list(by_query, "query", 300), "countries": list(by_country, "country", 40), "devices": list(by_device, "device", 5),
        "inspection": inspected,
        "meta": m.map(|m| json!({ "title": m.title, "description": m.description, "h1": m.h1 })),
        "changes": changes,
    }))
}

// ---------------------------------------------------------------- indexing

pub fn index(c: &Connection, row: &SiteRow, p: &Params) -> rusqlite::Result<Value> {
    use crate::util::{now_secs, rfc3339};
    use rusqlite::OptionalExtension;
    let (inventory_at, inventory_error, inspection_error, stale_json): (Option<i64>, Option<String>, Option<String>, String) = c.query_row(
        "SELECT inventory_at, inventory_error, inspection_error, stale_translations FROM index_status WHERE site = ?1",
        [&row.site], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional()?.unwrap_or_default();
    let translations: HashSet<String> = serde_json::from_str(&stale_json).unwrap_or_default();
    let cutoff = now_secs() - super::sync::INSPECT_AGAIN;
    let last = last_day(c, row)?;
    const LIMIT: usize = 50;
    let offset = p.offset.unwrap_or_default();
    let mut matched = 0;
    let mut items = Vec::new();
    let mut inspected: HashMap<String, (i64, String, String, String, String, String, String)> = HashMap::new();
    {
        let mut q = c.prepare("SELECT page, checked, verdict, coverage, crawled, google_canonical, user_canonical, fetch FROM inspected WHERE site = ?1")?;
        let mut rows = q.query([&row.site])?;
        while let Some(r) = rows.next()? {
            inspected.insert(r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?));
        }
    }
    let mut shown: HashSet<String> = HashSet::new();
    if let Some(last) = last {
        scan_pages(c, &row.site, last - 27, last, "", "", |_, page, _, _, _, im, _| {
            if im > 0 && !shown.contains(page) {
                shown.insert(page.to_owned());
            }
        })?;
    }
    #[derive(Default, serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Counts {
        pages: usize,
        indexed: usize,
        not_indexed: usize,
        unchecked: usize,
        errors: usize,
        unknown: usize,
        stale: usize,
        stale_translations: usize,
        shown: usize,
    }
    let mut langs: HashMap<String, Counts> = HashMap::new();
    let mut reasons: HashMap<String, (usize, Vec<Value>)> = HashMap::new();
    let mut canonicals: Vec<Value> = Vec::new();
    let mut canonical_count = 0;
    let mut last_checked = 0;
    let mut total = Counts::default();
    for path in &row.pages {
        let (lang, _) = row.split(path);
        let inspection = inspected.get(path);
        let stale = inspection.is_some_and(|i| i.0 < cutoff);
        let translation = translations.contains(path);
        let status = match inspection.map(|i| i.1.as_str()) {
            None => "unchecked",
            Some("PASS") => "indexed",
            Some("FAIL" | "NEUTRAL") => "notIndexed",
            Some("ERROR") => "error",
            _ => "unknown",
        };
        let has_shows = shown.contains(path);
        for l in [&mut total, langs.entry(lang.clone()).or_default()] {
            l.pages += 1;
            l.shown += has_shows as usize;
            l.stale += stale as usize;
            l.stale_translations += translation as usize;
            match status {
                "unchecked" => l.unchecked += 1,
                "indexed" => l.indexed += 1,
                "notIndexed" => l.not_indexed += 1,
                "error" => l.errors += 1,
                _ => l.unknown += 1,
            }
        }
        let mut canonical = false;
        if let Some((checked, verdict, coverage, crawled, gc, uc, _)) = inspection {
            last_checked = last_checked.max(*checked);
            if status == "notIndexed" {
                let reason = if coverage.is_empty() { verdict } else { coverage };
                let (count, sample) = reasons.entry(reason.clone()).or_default();
                *count += 1;
                if sample.len() < 60 {
                    sample.push(json!({ "path": path, "crawled": crawled, "checked": rfc3339(*checked), "stale": stale, "shown": has_shows }));
                }
            }
            if !gc.is_empty() && !uc.is_empty() && gc != uc {
                canonical = true;
                canonical_count += 1;
                if canonicals.len() < 30 {
                    canonicals.push(json!({ "path": path, "google": gc, "user": uc }));
                }
            }
        }
        let filter = p.status.as_deref().unwrap_or("");
        if p.lang.as_deref().is_some_and(|l| !l.is_empty() && l != lang)
            || p.q.as_deref().is_some_and(|q| !path.contains(q.trim()))
            || !match filter {
                "" => true,
                "stale" => stale,
                "translation" => translation,
                "canonical" => canonical,
                "shown" => has_shows,
                _ => status == filter,
            }
        {
            continue;
        }
        matched += 1;
        if matched > offset && items.len() < LIMIT {
            let mut item = json!({ "path":path, "lang":lang, "status":status, "stale":stale, "translation":translation, "shown":has_shows });
            if let Some((checked, verdict, coverage, crawled, gc, uc, fetch)) = inspection {
                item["checked"] = json!(rfc3339(*checked));
                item["crawled"] = json!(crawled);
                item["coverage"] = json!(coverage);
                item["verdict"] = json!(verdict);
                item["googleCanonical"] = json!(gc);
                item["userCanonical"] = json!(uc);
                if status == "error" {
                    item["error"] = json!(fetch);
                }
            }
            items.push(item);
        }
    }
    let mut langs: Vec<_> = langs.into_iter().collect();
    langs.sort_by(|a, b| b.1.indexed.cmp(&a.1.indexed).then(a.0.cmp(&b.0)));
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by(|(a, (x, _)), (b, (y, _))| y.cmp(x).then(a.cmp(b)));
    Ok(json!({
        "connected": true, "totals": total, "items": items, "matched": matched, "limit": LIMIT,
        "langs": langs.iter().map(|(code, l)| { let mut v = json!(l); v["lang"] = json!(code); v }).collect::<Vec<_>>(),
        "reasons": reasons.into_iter().map(|(r, (count, items))| json!({ "coverage": r, "count": count, "items": items })).collect::<Vec<_>>(),
        "canonicals": canonicals, "canonicalCount": canonical_count,
        "sitemaps": row.sitemaps, "inventoryAt": inventory_at.map(rfc3339),
        "inventoryError": inventory_error, "inspectionError": inspection_error,
        "shownThrough": last.map(date_of),
        "lastChecked": (last_checked > 0).then(|| rfc3339(last_checked)),
    }))
}

// ---------------------------------------------------------------- changes and what followed

/// Two weeks before a change against two weeks after it (the day itself left out).
fn change_metrics(c: &Connection, row: &SiteRow, changes: &[Change]) -> rusqlite::Result<Vec<Value>> {
    let last = last_day(c, row)?;
    let mut daily: HashMap<(String, i64), Agg> = HashMap::new();
    if let Some(last) = last {
        // each page around its own changes, through `pages_by_page`
        let mut spans: HashMap<&str, (i64, i64)> = HashMap::new();
        for x in changes {
            let e = spans.entry(x.path.as_str()).or_insert((x.day, x.day));
            *e = (e.0.min(x.day), e.1.max(x.day));
        }
        for (path, (lo, hi)) in spans {
            scan_page(c, &row.site, path, lo - 14, (hi + 14).min(last), "", "", |day, page, _, _, cl, im, pos| {
                daily.entry((page.to_owned(), day)).or_default().add(cl, im, pos);
            })?;
        }
    }
    let window = |path: &str, from: i64, to: i64| -> (Agg, i64) {
        let mut a = Agg::default();
        for d in from..=to {
            if let Some(x) = daily.get(&(path.to_owned(), d)) {
                a.plus(x);
            }
        }
        (a, (to - from + 1).max(0))
    };
    let per_day = |(a, n): (Agg, i64)| {
        let n = n.max(1) as f64;
        json!({ "clicks": r1(a.clicks as f64 / n), "impressions": r1(a.impressions as f64 / n), "ctr": r4(a.ctr()), "position": if a.impressions > 0 { Value::from(r1(a.position())) } else { Value::Null }, "days": n })
    };
    Ok(changes
        .iter()
        .map(|ch| {
            let (lang, route) = row.split(&ch.path);
            let mut v = json!({ "path": ch.path, "lang": lang, "route": route, "title": row.titles.get(&route), "article": row.articles.get(&route),
                                "date": date_of(ch.day), "field": ch.field, "before": ch.before, "after": ch.after });
            let Some(last) = last else { return v };
            let after_to = (ch.day + 14).min(last);
            let before = window(&ch.path, ch.day - 14, ch.day - 1);
            let after = window(&ch.path, ch.day + 1, after_to);
            let verdict = if after.1 < 7 {
                "early"
            } else {
                let (b, a) = (before.0.clicks as f64 / before.1.max(1) as f64, after.0.clicks as f64 / after.1.max(1) as f64);
                let (bc, ac) = (before.0.ctr(), after.0.ctr());
                if (a >= b * 1.15 && a - b >= 0.3) || (before.0.impressions >= 100 && after.0.impressions >= 100 && ac >= bc * 1.2 && a >= b) {
                    "better"
                } else if (a <= b * 0.85 && b - a >= 0.3) || (before.0.impressions >= 100 && after.0.impressions >= 100 && ac <= bc * 0.8 && a <= b) {
                    "worse"
                } else {
                    "same"
                }
            };
            v["metrics"] = json!({ "before": per_day(before), "after": per_day(after) });
            v["verdict"] = json!(verdict);
            v
        })
        .collect())
}

pub fn changes(c: &Connection, row: &SiteRow, changes: &[Change]) -> rusqlite::Result<Value> {
    let mut list: Vec<Change> = changes.to_vec();
    list.sort_by(|a, b| b.day.cmp(&a.day).then(a.path.cmp(&b.path)));
    list.truncate(300);
    Ok(json!({ "connected": true, "items": change_metrics(c, row, &list)? }))
}

// ---------------------------------------------------------------- for the AI helper

/// An article the AI helper may try to improve: search shows it enough to measure a change, and
/// it is clicked less than its place in the results should bring. A page whose share of clicks is
/// what its place gives is never here, wherever it stands: what could lift it is an idea for a
/// person (the «Что улучшить» list has them), not for an edit made unattended.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Candidate {
    pub path: String,
    pub route: String,
    pub article: i64,
    /// `snippet`: shown but not clicked.
    pub why: &'static str,
    pub clicks: i64,
    pub impressions: i64,
    pub position: f64,
    pub ctr: f64,
    pub expected: f64,
    /// clicks a month the page misses
    pub gain: f64,
    /// (search, clicks, impressions, position), the most shown first
    pub queries: Vec<(String, i64, i64, f64)>,
}

/// The least a page must be shown in 28 days for a change to it to be measurable.
pub const AI_MIN_IMPRESSIONS: i64 = 200;
/// The fewest clicks a period must be expected to hold for clicks to say anything about it.
pub const AI_MIN_CLICKS: f64 = 10.0;

/// The articles worth a try, the most to gain first (the main language's pages only: the text
/// the helper edits).
pub fn ai_candidates(c: &Connection, row: &SiteRow) -> rusqlite::Result<Vec<Candidate>> {
    let Some(last) = last_day(c, row)? else { return Ok(Vec::new()) };
    let mut pages: HashMap<String, Agg> = HashMap::new();
    scan_pages(c, &row.site, last - 27, last, "", "", |_, page, _, _, cl, im, pos| pages.entry(page.to_owned()).or_default().add(cl, im, pos))?;
    let curve = Curve::of(pages.values());
    let mut list: Vec<Candidate> = Vec::new();
    for (path, a) in &pages {
        let (lang, route) = row.split(path);
        let Some(&article) = row.articles.get(&route) else { continue };
        if lang != row.default_lang || a.impressions < AI_MIN_IMPRESSIONS {
            continue;
        }
        let (pos, ctr) = (a.position(), a.ctr());
        let expected = curve.at(pos);
        // clicked as its place gives, or shown too little for clicks to tell: not for the helper
        if ctr >= expected * 0.7 || (a.impressions as f64) * expected < AI_MIN_CLICKS {
            continue;
        }
        let why = "snippet";
        // what the expected share of clicks would bring
        let gain = a.impressions as f64 * (expected - ctr);
        list.push(Candidate { path: path.clone(), route, article, why, clicks: a.clicks, impressions: a.impressions, position: r1(pos), ctr: r4(ctr), expected: r4(expected), gain: r1(gain * 30.0 / 28.0), queries: Vec::new() });
    }
    list.sort_by(|a, b| b.gain.total_cmp(&a.gain).then_with(|| a.path.cmp(&b.path)));
    list.truncate(40);
    for cand in &mut list {
        let mut by: HashMap<String, Agg> = HashMap::new();
        scan_queries(c, &row.site, last - 27, last, "", &cand.path, |_, query, _, _, cl, im, pos| by.entry(query.to_owned()).or_default().add(cl, im, pos))?;
        let mut qs: Vec<_> = by.into_iter().collect();
        qs.sort_by(|a, b| b.1.impressions.cmp(&a.1.impressions).then_with(|| a.0.cmp(&b.0)));
        cand.queries = qs.into_iter().take(12).map(|(q, a)| (q, a.clicks, a.impressions, r1(a.position()))).collect();
    }
    Ok(list)
}

/// What followed a change of a page made on `day`: the four weeks before it against the days
/// after it (the first three left out: Google has to read the page again), next to how the rest
/// of the site did over the same days — a site that grew or fell as a whole is not the change's
/// doing. `skip`: the other pages being tried at the moment, which are not "the rest of the
/// site". `verdict`: `early` (too soon to tell), `better`, `same`, `worse`, and `unclear` when
/// the page has too few clicks, before and expected after, for them to say anything.
pub fn ai_effect(c: &Connection, row: &SiteRow, path: &str, day: i64, skip: &[String]) -> rusqlite::Result<Value> {
    let Some(last) = last_day(c, row)? else { return Ok(json!({ "verdict": "early", "days": 0 })) };
    let (b0, b1, a0, a1) = (day - 28, day - 1, day + 3, (day + 30).min(last));
    let (mut pb, mut pa, mut cb, mut ca) = (Agg::default(), Agg::default(), Agg::default(), Agg::default());
    scan_pages(c, &row.site, b0, a1.max(b1), "", "", |d, page, _, _, cl, im, pos| {
        let before = (b0..=b1).contains(&d);
        if !before && !(a0..=a1).contains(&d) {
            return;
        }
        if page != path && skip.iter().any(|s| s == page) {
            return;
        }
        match (page == path, before) {
            (true, true) => pb.add(cl, im, pos),
            (true, false) => pa.add(cl, im, pos),
            (false, true) => cb.add(cl, im, pos),
            (false, false) => ca.add(cl, im, pos),
        }
    })?;
    let days = (a1 - a0 + 1).max(0);
    let (nb, na) = (28.0, days.max(1) as f64);
    let (b, a) = (pb.clicks as f64 / nb, pa.clicks as f64 / na);
    // how the rest of the site moved, when it has clicks enough to say
    let trend = if cb.clicks >= 28 { ((ca.clicks as f64 / na) / (cb.clicks as f64 / nb)).clamp(0.5, 2.0) } else { 1.0 };
    let expected = b * trend;
    let enough = pb.impressions >= 100 && pa.impressions as f64 >= 100.0 * na / 28.0;
    let (bc, ac) = (pb.ctr(), pa.ctr());
    // clicks can speak only where there are some: what the page was expected to get in the days
    // after, or what it did get
    let told = expected * na >= AI_MIN_CLICKS || pa.clicks as f64 >= AI_MIN_CLICKS;
    // a few clicks a day wander by chance: a change counts only where chance hardly explains it
    let (z, zc) = (rate_z(pb.clicks, nb, pa.clicks, na, trend), ctr_z(&pb, &pa));
    let verdict = if days < 7 {
        "early"
    } else if !told {
        if days >= 14 { "unclear" } else { "early" }
    } else if enough && a <= expected * 0.5 && expected - a >= 0.5 && z <= -SURE {
        // a page that lost half of its clicks is not waited on
        "worse"
    } else if days < 14 {
        "early"
    } else if (a >= expected * 1.15 && a - expected >= 0.3 && z >= SURE) || (enough && ac >= bc * 1.2 && a >= expected && zc >= SURE) {
        "better"
    } else if (a <= expected * 0.85 && expected - a >= 0.3 && z <= -SURE) || (enough && ac <= bc * 0.8 && a <= expected && zc <= -SURE) {
        "worse"
    } else {
        "same"
    };
    let side = |x: &Agg, n: f64| json!({ "clicks": r1(x.clicks as f64 / n), "impressions": r1(x.impressions as f64 / n), "ctr": r4(x.ctr()), "position": if x.impressions > 0 { Value::from(r1(x.position())) } else { Value::Null } });
    Ok(json!({ "verdict": verdict, "days": days, "final": days >= 28, "before": side(&pb, nb), "after": side(&pa, na), "trend": r4(trend), "expected": r1(expected), "z": r1(z) }))
}

/// How far from chance a verdict has to be: a z of 1.96 leaves a one-in-twenty chance that a
/// change that did nothing is called better or worse.
const SURE: f64 = 1.96;

/// Clicks before (over `nb` days) and after (over `na` days): how many standard deviations the
/// after-days' share of all of them is from the share the days and the site's trend give, were
/// the change to have done nothing (the clicks of a page as a Poisson count).
fn rate_z(before: i64, nb: f64, after: i64, na: f64, trend: f64) -> f64 {
    let n = (before + after) as f64;
    let p = na * trend / (na * trend + nb);
    let sd = (n * p * (1.0 - p)).sqrt();
    if n <= 0.0 || sd <= 0.0 { 0.0 } else { (after as f64 - n * p) / sd }
}

/// The CTR after against the CTR before, in standard deviations (two proportions).
fn ctr_z(before: &Agg, after: &Agg) -> f64 {
    let (n1, n2) = (before.impressions as f64, after.impressions as f64);
    if n1 <= 0.0 || n2 <= 0.0 {
        return 0.0;
    }
    let p = (before.clicks + after.clicks) as f64 / (n1 + n2);
    let sd = (p * (1.0 - p) * (1.0 / n1 + 1.0 / n2)).sqrt();
    if sd <= 0.0 { 0.0 } else { (after.ctr() - before.ctr()) / sd }
}

/// Whether the words of a search are in a title (as the reports judge it).
pub fn search_in_title(query: &str, title: &str) -> bool {
    in_title(query, title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_is_not_a_verdict() {
        // one click a day, 28 before and 14 after with nothing changed: well within chance
        assert!(rate_z(28, 28.0, 14, 14.0, 1.0).abs() < 0.01);
        // the noise one in nine no-op edits shows (9 after instead of 14) is not significant
        assert!(rate_z(28, 28.0, 9, 14.0, 1.0) > -SURE);
        assert!(rate_z(28, 28.0, 19, 14.0, 1.0) < SURE);
        // two clicks a day that became none for 17 days is
        assert!(rate_z(56, 28.0, 0, 17.0, 1.0) < -SURE);
        // a page that doubled its clicks on many of them is
        assert!(rate_z(280, 28.0, 280, 14.0, 1.0) > SURE);
        // the site's own growth explains a page's
        assert!(rate_z(280, 28.0, 280, 14.0, 2.0).abs() < 0.01);
        let agg = |clicks, impressions| Agg { clicks, impressions, ..Agg::default() };
        assert!(ctr_z(&agg(20, 1000), &agg(12, 500)).abs() < SURE);
        assert!(ctr_z(&agg(200, 10000), &agg(200, 5000)) > SURE);
        assert_eq!(ctr_z(&agg(0, 0), &agg(3, 10)), 0.0);
    }

    #[test]
    fn titles_and_searches() {
        assert!(in_title("compress pdf", "Compress PDF online — free"));
        assert!(in_title("сжать pdf онлайн", "Сжатие PDF онлайн бесплатно"));
        assert!(!in_title("reduce pdf size to 100kb", "Compress PDF online"));
        assert!(in_title("pdf圧縮", "PDF圧縮 — 無料"));
        assert!(is_question("how to compress a pdf"));
        assert!(is_question("как уменьшить размер pdf"));
        assert!(!is_question("compress pdf"));
        assert_eq!(script("сжать pdf").map(|s| s.0), Some("кириллицей"));
        assert_eq!(script("pdf 圧縮する").map(|s| s.0), Some("по-японски"));
        assert_eq!(script("pdf 压缩").map(|s| s.0), Some("иероглифами"));
        assert_eq!(script("compress pdf"), None);
        assert_eq!(brand_of("https://www.pdfmx.com"), "pdfmx");
    }

    #[test]
    fn a_curve_never_rises() {
        let rows = [Agg { clicks: 10, impressions: 1000, pos: 1000.0 }, Agg { clicks: 300, impressions: 1000, pos: 3000.0 }];
        let c = Curve::of(rows.iter());
        for b in 2..=20 {
            assert!(c.0[b] <= c.0[b - 1]);
        }
        assert!(c.at(1.0) < COMMON_CTR[1] && c.at(1.0) >= COMMON_CTR[1] * 0.5);
        assert!((c.at(2.5) - (c.0[2] + c.0[3]) / 2.0).abs() < 1e-9);
    }
}
