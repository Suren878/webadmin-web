//! The visit reports for the admin: one request gives everything a dashboard shows for a site and
//! a period (totals and the period before, a chart, pages with their languages, sources, places,
//! devices, events, the funnel, the paths between pages, how fast the pages are), narrowed by any
//! filters.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, params_from_iter, types::Value};
use serde_json::{Value as Json, json};

use super::{Stats, sources};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Hour,
    Day,
    Month,
}

#[derive(Default, Clone, Debug)]
pub struct Filters {
    pub page: Option<String>,
    pub lang: Option<String>,
    /// A source name (`Google`, `example.org`, `direct`).
    pub source: Option<String>,
    /// A channel (`search`, `social`, …).
    pub channel: Option<String>,
    pub country: Option<String>,
    pub device: Option<String>,
    pub browser: Option<String>,
    pub os: Option<String>,
    pub campaign: Option<String>,
    /// An event name, or `name:detail`.
    pub event: Option<String>,
    /// `new` (first visit of a numbered visitor) or `returning`.
    pub visitor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub site: String,
    pub from: i64,
    pub to: i64,
    /// The reader's time zone: days and hours are theirs.
    pub zone: super::zone::Zone,
    pub step: Step,
    pub filters: Filters,
    pub limit: i64,
    /// Which parts to make; empty: all.
    pub parts: BTreeSet<String>,
    /// The event that counts as a target action: the one asked for, else the site's own.
    pub goal: String,
    /// The funnel's steps after "came": the site's own.
    pub steps: Vec<String>,
    /// What the retention report's cohorts are: by day, week or month of the first visit.
    pub cohort: super::retention::Unit,
    /// Where the period to compare with starts (`prevFrom`); it is as long as this one and ends by
    /// `from`. None: just before `from`. "Today" until 10:00 is compared with yesterday until
    /// 10:00 so, not with yesterday's last ten hours.
    pub prev_from: Option<i64>,
}

impl Query {
    /// From the admin's query string: `site`, `from`, `to` (unix seconds), `zone` (an IANA name)
    /// or `tz` (minutes east of UTC, for the whole report; also when the zone is not one the
    /// server knows), `step` (`hour`, `day`, `month`; by default from the length), filters by
    /// their names, `limit`, `parts` (comma-separated).
    pub fn parse(q: &BTreeMap<String, String>, now: i64) -> Result<Self, String> {
        let site = q.get("site").cloned().ok_or("site is required")?;
        let num = |k: &str| q.get(k).map(|v| v.parse::<i64>().map_err(|_| format!("{k}: a number")));
        let to = num("to").transpose()?.unwrap_or(now + 1);
        let from = num("from").transpose()?.unwrap_or(to - 7 * 86_400);
        if from >= to || to - from > 5 * 366 * 86_400 {
            return Err("from must be before to, at most 5 years apart".into());
        }
        let prev_from = num("prevFrom").transpose()?;
        if prev_from.is_some_and(|p| p + (to - from) > from || from - p > 5 * 366 * 86_400) {
            return Err("prevFrom: the period before must end by from, at most 5 years back".into());
        }
        let tz = num("tz").transpose()?.unwrap_or(0).clamp(-14 * 60, 14 * 60) * 60;
        // the zone's changes over everything a report reads: the period before, and until now
        // (the retention report follows its cohorts that far)
        let zone = q
            .get("zone")
            .map(|z| z.trim())
            .filter(|z| !z.is_empty() && z.len() <= 64)
            .and_then(|z| super::zone::Zone::named(z, prev_from.unwrap_or(from - (to - from)).min(from), to.max(now)))
            .unwrap_or_else(|| super::zone::Zone::fixed(tz));
        let step = match q.get("step").map(String::as_str) {
            Some("hour") => Step::Hour,
            Some("day") => Step::Day,
            Some("month") => Step::Month,
            Some(other) => return Err(format!("step: hour, day or month, not {other}")),
            None if to - from <= 3 * 86_400 => Step::Hour,
            None if to - from <= 190 * 86_400 => Step::Day,
            None => Step::Month,
        };
        if step == Step::Hour && to - from > 31 * 86_400 {
            return Err("step=hour: at most 31 days".into());
        }
        let f = |k: &str| q.get(k).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        Ok(Self {
            site,
            from,
            to,
            zone,
            step,
            filters: Filters {
                page: f("page"),
                lang: f("lang"),
                source: f("source"),
                channel: f("channel"),
                country: f("country"),
                device: f("device"),
                browser: f("browser"),
                os: f("os"),
                campaign: f("campaign"),
                event: f("event"),
                visitor: f("visitor").filter(|v| v == "new" || v == "returning"),
            },
            goal: f("goal").filter(|g| crate::manifest::event_id(g)).unwrap_or_default(),
            steps: Vec::new(),
            cohort: match q.get("cohort") {
                Some(v) => super::retention::Unit::parse(v).ok_or_else(|| format!("cohort: day, week or month, not {v}"))?,
                None => super::retention::Unit::for_length(to - from),
            },
            limit: num("limit").transpose()?.unwrap_or(50).clamp(1, 1000),
            prev_from,
            parts: q.get("parts").map(|p| p.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
        })
    }

    /// With the site's own goal and funnel where the query names none (a site without a
    /// manifest has the common ones).
    pub fn for_site(mut self, m: Option<&crate::manifest::Manifest>) -> Self {
        self.steps = m.map_or_else(|| crate::manifest::STEPS.iter().map(|s| (*s).to_owned()).collect(), |m| m.steps());
        if self.goal.is_empty() {
            self.goal = m.map_or_else(|| "download".to_owned(), |m| m.goal());
        }
        self
    }

    fn wants(&self, part: &str) -> bool {
        self.parts.is_empty() || self.parts.contains(part)
    }
}

/// A hasher for ids that are already random (visitors, visits): one multiplication, where the
/// standard SipHash costs most of a report's time.
#[derive(Default, Clone, Copy)]
pub struct IdHash(u64);

impl std::hash::Hasher for IdHash {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        // FNV-1a, for the short strings (pages, names) the reports group by
        let mut h = if self.0 == 0 { 0xcbf2_9ce4_8422_2325 } else { self.0 };
        for b in bytes {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
        self.0 = h;
    }
    fn write_i64(&mut self, n: i64) {
        self.0 = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type Fast = std::hash::BuildHasherDefault<IdHash>;
pub(super) type Ids = HashSet<i64, Fast>;
pub(super) type Map<K, V> = HashMap<K, V, Fast>;

/// One period of a query, with the visits its filters leave.
pub(super) struct Scope<'a> {
    pub(super) q: &'a Query,
    pub(super) from: i64,
    pub(super) to: i64,
    /// The visits' origins (referrer, `utm_source`, `utm_medium`) a source or channel filter
    /// leaves, as a JSON list of triples (see [`origins_for`]).
    refs: Option<&'a str>,
    /// Visits that saw the filtered page or language and did the filtered event (for the visit
    /// report, whose own columns are filtered in SQL).
    pub(super) visits_in: Option<Ids>,
    /// Visits that pass the visit filters (place, device, source…) and the event filter (for the
    /// page views, whose page and language are filtered in SQL).
    hits_in: Option<Ids>,
}

impl<'a> Scope<'a> {
    pub(super) fn new(c: &Connection, q: &'a Query, from: i64, to: i64, refs: Option<&'a str>) -> rusqlite::Result<Self> {
        let mut s = Self { q, from, to, refs, visits_in: None, hits_in: None };
        let f = &q.filters;
        let page_set = if f.page.is_some() || f.lang.is_some() { Some(s.session_ids(c, "0", true)?) } else { None };
        let event_set = if f.event.is_some() { Some(s.session_ids(c, "1", false)?) } else { None };
        let attr_set = if s.has_visit_filters() {
            // visits that started a little before the period still have page views in it
            let (sql, p) = s.sessions_from(from - 86_400);
            let mut q = c.prepare_cached(&format!("SELECT s.id {sql}"))?;
            let ids: Ids = q.query_map(params_from_iter(p.iter()), |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Some(ids)
        } else {
            None
        };
        let both = |a: Option<Ids>, b: Option<&Ids>| -> Option<Ids> {
            match (a, b) {
                (Some(a), Some(b)) => Some(a.into_iter().filter(|x| b.contains(x)).collect()),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b.clone()),
                (None, None) => None,
            }
        };
        s.visits_in = both(page_set, event_set.as_ref());
        s.hits_in = both(attr_set, event_set.as_ref());
        Ok(s)
    }

    /// Visits with a page view (`kinds` 0, by the page and language filters) or an event (1, by
    /// the event filter) in the period.
    fn session_ids(&self, c: &Connection, kinds: &str, pages: bool) -> rusqlite::Result<Ids> {
        let f = &self.q.filters;
        let mut sql = format!("SELECT h.session FROM hits h WHERE h.site = ? AND h.ts >= ? AND h.ts < ? AND h.kind = {kinds}");
        let mut p = vec![Value::Text(self.q.site.clone()), Value::Integer(self.from), Value::Integer(self.to)];
        if pages {
            for (col, v) in [("page", &f.page), ("lang", &f.lang)] {
                if let Some(v) = v {
                    sql.push_str(&format!(" AND h.{col} = ?"));
                    p.push(Value::Text(v.clone()));
                }
            }
        } else if let Some(e) = &f.event {
            let (name, detail) = e.split_once(':').map_or((e.as_str(), None), |(n, d)| (n, Some(d)));
            sql.push_str(" AND h.name = ?");
            p.push(Value::Text(name.to_owned()));
            if let Some(d) = detail {
                sql.push_str(" AND h.detail = ?");
                p.push(Value::Text(d.to_owned()));
            }
        }
        let mut q = c.prepare_cached(&sql)?;
        q.query_map(params_from_iter(p.iter()), |r| r.get(0))?.collect()
    }

    fn has_visit_filters(&self) -> bool {
        let f = &self.q.filters;
        self.refs.is_some() || f.country.is_some() || f.device.is_some() || f.browser.is_some() || f.os.is_some() || f.campaign.is_some() || f.visitor.is_some()
    }

    fn sessions_from(&self, from: i64) -> (String, Vec<Value>) {
        let mut sql = "FROM sessions s WHERE s.site = ? AND s.started >= ? AND s.started < ?".to_owned();
        let mut p = vec![Value::Text(self.q.site.clone()), Value::Integer(from), Value::Integer(self.to)];
        let f = &self.q.filters;
        for (col, v) in [("country", &f.country), ("device", &f.device), ("browser", &f.browser), ("os", &f.os), ("utm_campaign", &f.campaign)] {
            if let Some(v) = v {
                sql.push_str(&format!(" AND s.{col} = ?"));
                p.push(Value::Text(if col == "country" && v == "-" { String::new() } else { v.clone() }));
            }
        }
        match f.visitor.as_deref() {
            Some("new") => sql.push_str(" AND s.visit_no = 1"),
            Some("returning") => sql.push_str(" AND s.visit_no > 1"),
            _ => {}
        }
        if let Some(refs) = self.refs {
            // one parameter however many there are
            sql.push_str(" AND (s.referrer, s.utm_source, s.utm_medium) IN (SELECT value ->> 0, value ->> 1, value ->> 2 FROM json_each(?))");
            p.push(Value::Text(refs.to_owned()));
        }
        (sql, p)
    }

    /// `FROM sessions s WHERE …`: visits that started in the period, by their own filters
    /// (`visits_in` is checked by the caller).
    pub(super) fn sessions(&self) -> (String, Vec<Value>) {
        self.sessions_from(self.from)
    }

    /// `FROM hits h WHERE …` for hits of `kinds` in the period, by page and language
    /// (`hits_in` is checked by the caller).
    fn hits(&self, kinds: &str) -> (String, Vec<Value>) {
        let mut sql = format!("FROM hits h WHERE h.site = ? AND h.ts >= ? AND h.ts < ? AND h.kind IN ({kinds})");
        let mut p = vec![Value::Text(self.q.site.clone()), Value::Integer(self.from), Value::Integer(self.to)];
        let f = &self.q.filters;
        for (col, v) in [("page", &f.page), ("lang", &f.lang)] {
            if let Some(v) = v {
                sql.push_str(&format!(" AND h.{col} = ?"));
                p.push(Value::Text(v.clone()));
            }
        }
        (sql, p)
    }
}

fn rows<T>(c: &Connection, sql: &str, p: &[Value], f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>) -> rusqlite::Result<Vec<T>> {
    let mut q = c.prepare_cached(sql)?;
    q.query_map(params_from_iter(p.iter()), f)?.collect()
}
fn rate(part: i64, of: i64) -> f64 {
    if of > 0 { part as f64 / of as f64 } else { 0.0 }
}

fn is_bounce(pageviews: i64, events: i64, engaged: i64) -> bool {
    pageviews <= 1 && events == 0 && engaged < 10
}

/// A visit did the target action.
pub(super) fn converted(actions: &str, goal: &str) -> bool {
    !goal.is_empty() && actions.split(',').any(|a| a == goal)
}

/// How many times each of `visits` did the target action, whenever in the visit: a visit's
/// actions count for the period it started in, as its conversion does, so that the target actions
/// of a period are never fewer than its visits that did one.
fn goal_events(c: &Connection, site: &str, goal: &str, visits: &[i64]) -> rusqlite::Result<Map<i64, i64>> {
    let mut out = Map::default();
    if goal.is_empty() || visits.is_empty() {
        return Ok(out);
    }
    let ids = serde_json::to_string(visits).unwrap_or_else(|_| "[]".into());
    // CROSS JOIN: the visits first, each looked up by its index (not all the site's hits)
    let mut q = c.prepare_cached("SELECT h.session FROM json_each(?1) j CROSS JOIN hits h ON h.session = j.value WHERE h.site = ?2 AND h.kind = 1 AND h.name = ?3")?;
    let mut rows = q.query(rusqlite::params![ids, site, goal])?;
    while let Some(r) = rows.next()? {
        *out.entry(r.get(0)?).or_default() += 1;
    }
    Ok(out)
}

/// The totals of a period.
#[derive(Default)]
struct Tot {
    visitors: i64,
    visits: i64,
    pageviews: i64,
    bounces: i64,
    engaged: i64,
    /// target actions done in the period's visits (whenever in the visit), and visits with at
    /// least one: both on the visits that started in the period
    goals: i64,
    converted: i64,
    /// the page views of the period's visits (pages per visit)
    visit_views: i64,
    new: i64,
    returning: i64,
}

/// Totals of a period without the breakdowns (the period before, for comparison); with the
/// funnel asked for, its `[came, step 1, …]` in all as well.
fn totals(c: &Connection, s: &Scope) -> rusqlite::Result<Json> {
    let funnel = s.q.wants("funnel");
    let steps = &s.q.steps[..s.q.steps.len().min(crate::manifest::MAX_STEPS)];
    let mut f_total = Steps::default();
    let (from, p) = s.sessions();
    let mut q = c.prepare_cached(&format!("SELECT s.visitor, s.pageviews, s.events, s.engaged, s.id, s.visit_no, s.actions {from}"))?;
    let mut rows = q.query(params_from_iter(p.iter()))?;
    let mut t = Tot::default();
    let (mut visitors, mut new, mut returning) = (Ids::default(), Ids::default(), Ids::default());
    let mut doers = Vec::new();
    while let Some(r) = rows.next()? {
        if s.visits_in.as_ref().is_some_and(|only| r.get::<_, i64>(4).is_ok_and(|id| !only.contains(&id))) {
            continue;
        }
        let visitor: i64 = r.get(0)?;
        let e: i64 = r.get(3)?;
        t.visits += 1;
        visitors.insert(visitor);
        t.bounces += i64::from(is_bounce(r.get(1)?, r.get(2)?, e));
        t.engaged += e;
        t.visit_views += r.get::<_, i64>(1)?;
        let actions = r.get_ref(6)?.as_str().unwrap_or("");
        if converted(actions, &s.q.goal) {
            t.converted += 1;
            doers.push(r.get::<_, i64>(4)?);
        }
        if funnel {
            f_total.add(funnel_depth(actions, steps), steps.len());
        }
        match r.get::<_, i64>(5)? {
            1 => {
                new.insert(visitor);
            }
            n if n > 1 => {
                returning.insert(visitor);
            }
            _ => {}
        }
    }
    (t.visitors, t.new, t.returning) = (visitors.len() as i64, new.len() as i64, returning.len() as i64);
    t.goals = goal_events(c, &s.q.site, &s.q.goal, &doers)?.values().sum();
    let (from, p) = s.hits("0, 2");
    let mut q = c.prepare_cached(&format!("SELECT h.session {from}"))?;
    let mut rows = q.query(params_from_iter(p.iter()))?;
    while let Some(r) = rows.next()? {
        if s.hits_in.as_ref().is_some_and(|only| r.get::<_, i64>(0).is_ok_and(|id| !only.contains(&id))) {
            continue;
        }
        t.pageviews += 1;
    }
    let mut out = totals_json(&t);
    if funnel {
        out["funnel"] = json!(f_total.full(steps.len()));
    }
    Ok(out)
}

fn totals_json(t: &Tot) -> Json {
    json!({
        "visitors": t.visitors, "visits": t.visits, "pageviews": t.pageviews,
        "bounce": rate(t.bounces, t.visits),
        "duration": if t.visits > 0 { (t.engaged as f64 / t.visits as f64).round() as i64 } else { 0 },
        "pagesPerVisit": rate(t.visit_views, t.visits),
        "goals": t.goals, "converted": t.converted, "conversion": rate(t.converted, t.visits),
        "newVisitors": t.new, "returningVisitors": t.returning,
    })
}

/// `days_from_civil`, for month buckets.
pub(super) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl Query {
    /// The bucket a time falls in, in the reader's time zone: hours or days since 1970, or `yyyymm`.
    fn bucket_of(&self, t: i64) -> i64 {
        let local = self.zone.local(t);
        match self.step {
            Step::Hour => local.div_euclid(3600),
            Step::Day => local.div_euclid(86_400),
            Step::Month => {
                let (y, m, _) = crate::dates::civil_from_days(local.div_euclid(86_400));
                y * 100 + i64::from(m)
            }
        }
    }

    /// When a bucket begins (unix seconds): the first moment the reader's clock shows its start.
    fn bucket_start(&self, b: i64) -> i64 {
        self.zone.moment(match self.step {
            Step::Hour => b * 3600,
            Step::Day => b * 86_400,
            Step::Month => days_from_civil(b / 100, b % 100, 1) * 86_400,
        })
    }

    fn next_bucket(&self, b: i64) -> i64 {
        match self.step {
            Step::Month if b % 100 == 12 => (b / 100 + 1) * 100 + 1,
            _ => b + 1,
        }
    }
}
/// Visits (or views) and the visitors behind them, for one row of a report.
#[derive(Default)]
struct Agg {
    n: i64,
    visitors: Ids,
    bounces: i64,
    engaged: i64,
    /// visits that did the target action
    converted: i64,
    /// views with a time, and how far they scrolled
    timed: i64,
    scroll: i64,
    scrolled: i64,
    last: i64,
}

impl Agg {
    fn visit(&mut self, visitor: i64, bounce: bool, engaged: i64, converted: bool) {
        self.n += 1;
        self.visitors.insert(visitor);
        self.bounces += i64::from(bounce);
        self.engaged += engaged;
        self.converted += i64::from(converted);
    }

    fn view(&mut self, visitor: i64, engaged: i64, scroll: i64) {
        self.n += 1;
        self.visitors.insert(visitor);
        if engaged > 0 {
            self.engaged += engaged;
            self.timed += 1;
        }
        if scroll > 0 {
            self.scroll += scroll;
            self.scrolled += 1;
        }
    }

    fn time(&self) -> Option<i64> {
        (self.timed > 0).then(|| (self.engaged as f64 / self.timed as f64).round() as i64)
    }

    fn visit_json(&self, key: &str, name: &str) -> Json {
        json!({ key: name, "visits": self.n, "visitors": self.visitors.len(), "bounce": rate(self.bounces, self.n),
                "duration": if self.n > 0 { self.engaged / self.n } else { 0 },
                "converted": self.converted, "conversion": rate(self.converted, self.n) })
    }
}

/// `map` sorted by visitors, then visits, then name; the first `limit`.
fn top<K: Ord + Clone>(map: &Map<K, Agg>, limit: i64) -> Vec<(K, &Agg)> {
    let mut v: Vec<(K, &Agg)> = map.iter().map(|(k, a)| (k.clone(), a)).collect();
    v.sort_by(|a, b| b.1.visitors.len().cmp(&a.1.visitors.len()).then_with(|| b.1.n.cmp(&a.1.n)).then_with(|| a.0.cmp(&b.0)));
    v.truncate(limit.max(0) as usize);
    v
}

/// The row for `key`, made on first use (the key is copied only then).
fn get<'m>(map: &'m mut Map<String, Agg>, key: &str) -> &'m mut Agg {
    if !map.contains_key(key) {
        map.insert(key.to_owned(), Agg::default());
    }
    map.get_mut(key).expect("just inserted")
}

/// How far a visit went down the funnel (the site's steps after "came"): 0 it only came, the
/// last number it reached the last step. A later step means the earlier ones were done (a tool
/// without a file to choose, a document made anew).
fn funnel_depth(actions: &str, steps: &[String]) -> usize {
    let has = |e: &str| actions.split(',').any(|a| a == e);
    (1..=steps.len()).rev().find(|&k| has(&steps[k - 1])).unwrap_or(0)
}

/// Visits by how far down the funnel they went: `[came, step 1, step 2, …]`.
#[derive(Default, Clone)]
struct Steps(Vec<i64>);

impl Steps {
    /// `len`: the number of steps after "came".
    fn add(&mut self, depth: usize, len: usize) {
        if self.0.len() != len + 1 {
            self.0.resize(len + 1, 0);
        }
        for n in self.0.iter_mut().take(depth + 1) {
            *n += 1;
        }
    }

    /// With a zero for every step when no visit was counted.
    fn full(mut self, len: usize) -> Vec<i64> {
        self.0.resize(len + 1, 0);
        self.0
    }
}

/// `{ key, n: [came, file, run, saved] }` sorted by visits, the first `limit`.
fn steps_json(map: &Map<String, Steps>, limit: usize) -> Vec<Json> {
    let mut v: Vec<_> = map.iter().collect();
    v.sort_by(|a, b| b.1.0[0].cmp(&a.1.0[0]).then_with(|| a.0.cmp(b.0)));
    v.into_iter().take(limit).map(|(k, s)| json!({ "key": k, "n": s.0 })).collect()
}

/// One pass over the visits that started in the period: totals, chart, entry and exit pages,
/// sources, campaigns, countries and devices, the funnel.
fn visits_report(c: &Connection, s: &Scope, out: &mut serde_json::Map<String, Json>, series: &mut Map<i64, Bucket>) -> rusqlite::Result<Tot> {
    let q = s.q;
    let (from, p) = s.sessions();
    let mut stmt = c.prepare_cached(&format!(
        "SELECT s.started, s.visitor, s.pageviews, s.events, s.engaged, s.entry, s.exit, s.referrer, \
         s.utm_source, s.utm_medium, s.utm_campaign, s.country, s.device, s.browser, s.os, s.id, s.visit_no, s.actions, s.entry_lang {from}"
    ))?;
    let mut rows = stmt.query(params_from_iter(p.iter()))?;
    let mut t = Tot::default();
    let mut visitors = Ids::default();
    // the visits that did the target action, with the bucket they started in
    let mut doers: Map<i64, i64> = Map::default();
    // new, returning, without a number
    let mut kinds: [Agg; 3] = Default::default();
    let (mut entries, mut exits, mut refs): (Map<String, Agg>, Map<String, Agg>, Map<String, Agg>) = Default::default();
    let mut campaigns: Map<(String, String, String), Agg> = Map::default();
    let mut dims: [Map<String, Agg>; 4] = Default::default();
    let breakdowns = q.wants("entries") || q.wants("sources") || q.wants("places") || q.wants("devices");
    // where the link was: a site, an app, a tagged link, nothing (`kind\tname`); a visit's place
    // by its referrer, `utm_source` and browser, made once for each
    let want_via = q.wants("via");
    let mut via: Map<String, Agg> = Map::default();
    let mut place_key: Map<String, String> = Map::default();
    let mut key = String::new();
    // the funnel: in all, by entry page, its language, both, the source, the device
    let funnel = q.wants("funnel");
    let mut f_total = Steps::default();
    let mut f_by: [Map<String, Steps>; 4] = Default::default();
    let mut f_page_lang: Map<(String, String), Steps> = Map::default();
    let steps = &q.steps[..q.steps.len().min(crate::manifest::MAX_STEPS)];
    // visits where each step's own event fired (`total` counts a later step as the earlier ones)
    let mut f_raw = vec![0i64; steps.len()];
    let mut source_of: Map<String, String> = Map::default();
    // the origin of a visit as one key (no tabs in any of its parts), made without a copy
    let mut origin = String::new();
    while let Some(r) = rows.next()? {
        if s.visits_in.as_ref().is_some_and(|only| r.get::<_, i64>(15).is_ok_and(|id| !only.contains(&id))) {
            continue;
        }
        let text = |i: usize| -> rusqlite::Result<&str> { Ok(r.get_ref(i)?.as_str().unwrap_or("")) };
        if funnel || breakdowns {
            origin.clear();
            for (k, i) in [7, 8, 9].into_iter().enumerate() {
                if k > 0 {
                    origin.push('\t');
                }
                origin.push_str(text(i)?);
            }
        }
        if funnel {
            let actions = r.get_ref(17)?.as_str().unwrap_or("");
            for (i, step) in steps.iter().enumerate() {
                f_raw[i] += i64::from(actions.split(',').any(|a| a == step));
            }
            let depth = funnel_depth(actions, steps);
            f_total.add(depth, steps.len());
            let (entry, lang, device) = (text(5)?, text(18)?, text(12)?);
            if !source_of.contains_key(&origin) {
                source_of.insert(origin.clone(), of_origin(&origin).name);
            }
            let source = source_of[&origin].as_str();
            for (map, key) in f_by.iter_mut().zip([entry, lang, source, device]) {
                if !map.contains_key(key) {
                    map.insert(key.to_owned(), Steps::default());
                }
                map.get_mut(key).expect("just inserted").add(depth, steps.len());
            }
            f_page_lang.entry((entry.to_owned(), lang.to_owned())).or_default().add(depth, steps.len());
        }
        let started: i64 = r.get(0)?;
        let visitor: i64 = r.get(1)?;
        let e: i64 = r.get(4)?;
        let bounce = is_bounce(r.get(2)?, r.get(3)?, e);
        let conv = converted(r.get_ref(17)?.as_str().unwrap_or(""), &q.goal);
        t.visits += 1;
        t.bounces += i64::from(bounce);
        t.engaged += e;
        t.converted += i64::from(conv);
        t.visit_views += r.get::<_, i64>(2)?;
        visitors.insert(visitor);
        let kind = match r.get::<_, i64>(16)? {
            1 => 0,
            n if n > 1 => 1,
            _ => 2,
        };
        kinds[kind].visit(visitor, bounce, e, conv);
        if want_via {
            key.clear();
            for (k, i) in [7, 8, 13].into_iter().enumerate() {
                if k > 0 {
                    key.push('\t');
                }
                key.push_str(text(i)?);
            }
            if !place_key.contains_key(&key) {
                let p = sources::place_of(text(7)?, text(8)?, text(13)?);
                place_key.insert(key.clone(), format!("{}\t{}", p.kind, p.name));
            }
            get(&mut via, &place_key[&key]).visit(visitor, bounce, e, conv);
        }
        let bucket = q.bucket_of(started);
        let b = series.entry(bucket).or_default();
        b.visits += 1;
        b.visitors.insert(visitor);
        if conv {
            doers.insert(r.get(15)?, bucket);
        }
        if !breakdowns {
            continue;
        }
        get(&mut entries, text(5)?).visit(visitor, bounce, e, conv);
        get(&mut exits, text(6)?).visit(visitor, bounce, e, conv);
        get(&mut refs, &origin).visit(visitor, bounce, e, conv);
        let (us, um, uc) = (text(8)?, text(9)?, text(10)?);
        if !us.is_empty() || !uc.is_empty() {
            campaigns.entry((us.to_owned(), um.to_owned(), uc.to_owned())).or_default().visit(visitor, bounce, e, conv);
        }
        for (i, d) in dims.iter_mut().enumerate() {
            get(d, text(11 + i)?).visit(visitor, bounce, e, conv);
        }
    }
    let limit = q.limit;
    if q.wants("entries") {
        for (key, map) in [("entries", &entries), ("exits", &exits)] {
            out.insert(key.into(), Json::Array(top(map, limit).into_iter().map(|(page, a)| a.visit_json("page", &page)).collect()));
        }
    }
    if q.wants("sources") {
        // named and merged: `Google` from google.com and google.de
        let mut by_source: Map<String, (&'static str, Agg, BTreeMap<String, i64>)> = Map::default();
        let mut by_channel: Map<&'static str, Agg> = Map::default();
        for (key, a) in &refs {
            let src = of_origin(key);
            let host = key.split('\t').next().unwrap_or("");
            let e = by_source.entry(src.name).or_insert_with(|| (src.channel, Agg::default(), BTreeMap::new()));
            let ch = by_channel.entry(src.channel).or_default();
            for acc in [&mut e.1, ch] {
                acc.n += a.n;
                acc.visitors.extend(a.visitors.iter().copied());
                acc.bounces += a.bounces;
                acc.engaged += a.engaged;
                acc.converted += a.converted;
            }
            if !host.is_empty() {
                *e.2.entry(host.to_owned()).or_default() += a.n;
            }
        }
        let mut list: Vec<_> = by_source.into_iter().collect();
        list.sort_by(|a, b| b.1.1.visitors.len().cmp(&a.1.1.visitors.len()).then_with(|| b.1.1.n.cmp(&a.1.1.n)).then_with(|| a.0.cmp(&b.0)));
        out.insert(
            "sources".into(),
            Json::Array(
                list.iter()
                    .take(limit as usize)
                    .map(|(name, (channel, a, hosts))| {
                        let mut j = a.visit_json("source", name);
                        let mut hosts: Vec<_> = hosts.iter().collect();
                        hosts.sort_by(|x, y| y.1.cmp(x.1).then_with(|| x.0.cmp(y.0)));
                        j["channel"] = json!(channel);
                        j["hosts"] = json!(hosts.iter().take(20).map(|(h, n)| json!({ "host": h, "visits": n })).collect::<Vec<_>>());
                        j
                    })
                    .collect(),
            ),
        );
        let ch: Map<String, Agg> = by_channel.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        out.insert("channels".into(), Json::Array(top(&ch, 20).into_iter().map(|(name, a)| a.visit_json("channel", &name)).collect()));
        let mut camp: Vec<_> = campaigns.iter().collect();
        camp.sort_by(|a, b| b.1.n.cmp(&a.1.n).then_with(|| a.0.cmp(b.0)));
        out.insert(
            "campaigns".into(),
            Json::Array(
                camp.iter()
                    .take(limit as usize)
                    .map(|((src, med, name), a)| {
                        let mut j = a.visit_json("campaign", name);
                        j["source"] = json!(src);
                        j["medium"] = json!(med);
                        j
                    })
                    .collect(),
            ),
        );
    }
    let names = [("countries", "country"), ("devices", "device"), ("browsers", "browser"), ("os", "os")];
    for (i, (part, key)) in names.iter().enumerate() {
        if (i == 0 && q.wants("places")) || (i > 0 && q.wants("devices")) {
            out.insert((*part).into(), Json::Array(top(&dims[i], limit).into_iter().map(|(v, a)| a.visit_json(key, &v)).collect()));
        }
    }
    if want_via {
        // by kind, each with its places (sites, apps, `utm_source`s), most visits first
        let mut by_kind: Map<String, (Agg, Map<String, Agg>)> = Map::default();
        for (k, a) in &via {
            let (kind, name) = k.split_once('\t').unwrap_or((k, ""));
            let e = by_kind.entry(kind.to_owned()).or_default();
            e.0.n += a.n;
            e.0.visitors.extend(a.visitors.iter().copied());
            e.0.bounces += a.bounces;
            e.0.engaged += a.engaged;
            e.0.converted += a.converted;
            if !name.is_empty() {
                let p = get(&mut e.1, name);
                p.n += a.n;
                p.visitors.extend(a.visitors.iter().copied());
                p.bounces += a.bounces;
                p.engaged += a.engaged;
                p.converted += a.converted;
            }
        }
        let mut list: Vec<_> = by_kind.into_iter().collect();
        list.sort_by(|a, b| b.1.0.n.cmp(&a.1.0.n).then_with(|| a.0.cmp(&b.0)));
        out.insert(
            "via".into(),
            Json::Array(
                list.iter()
                    .map(|(kind, (a, places))| {
                        let mut j = a.visit_json("via", kind);
                        j["places"] = Json::Array(top(places, limit.min(100)).into_iter().map(|(name, p)| p.visit_json("name", &name)).collect());
                        j
                    })
                    .collect(),
            ),
        );
    }
    if q.wants("visitors") {
        let names = ["new", "returning", "unknown"];
        out.insert(
            "visitorTypes".into(),
            Json::Array(kinds.iter().zip(names).filter(|(a, _)| a.n > 0).map(|(a, n)| a.visit_json("type", n)).collect()),
        );
    }
    if funnel {
        let limit = q.limit as usize;
        let mut pl: Vec<_> = f_page_lang.iter().collect();
        pl.sort_by(|a, b| b.1.0[0].cmp(&a.1.0[0]).then_with(|| a.0.cmp(b.0)));
        out.insert(
            "funnel".into(),
            json!({
                "steps": steps, "seen": f_raw.iter().map(|n| *n > 0).collect::<Vec<_>>(), "total": f_total.full(steps.len()), "raw": f_raw,
                "page": steps_json(&f_by[0], limit), "lang": steps_json(&f_by[1], 100),
                "source": steps_json(&f_by[2], limit), "device": steps_json(&f_by[3], 10),
                // by page and language, for the search data of each address
                "pageLang": pl.into_iter().take(limit * 4).map(|((p, l), s)| json!({ "key": p, "lang": l, "n": s.0 })).collect::<Vec<_>>(),
            }),
        );
    }
    t.visitors = visitors.len() as i64;
    t.new = kinds[0].visitors.len() as i64;
    t.returning = kinds[1].visitors.len() as i64;
    let ids: Vec<i64> = doers.keys().copied().collect();
    for (visit, n) in goal_events(c, &q.site, &q.goal, &ids)? {
        t.goals += n;
        if let Some(bucket) = doers.get(&visit) {
            series.entry(*bucket).or_default().goals += n;
        }
    }
    Ok(t)
}

/// A point of the chart: the visits that started in it and their visitors and target actions.
#[derive(Default)]
pub(super) struct Bucket {
    visits: i64,
    visitors: Ids,
    goals: i64,
}

/// One pass over the page views and events of the period: page views, pages with their
/// languages, languages, missing pages, events.
fn hits_report(c: &Connection, s: &Scope, out: &mut serde_json::Map<String, Json>, series: &mut Map<i64, i64>) -> rusqlite::Result<i64> {
    let q = s.q;
    let (from, p) = s.hits("0, 1, 2");
    let mut stmt = c.prepare_cached(&format!("SELECT h.ts, h.kind, h.page, h.lang, h.visitor, h.name, h.detail, h.engaged, h.scroll, h.session {from}"))?;
    let mut rows = stmt.query(params_from_iter(p.iter()))?;
    let mut pageviews = 0i64;
    let mut pages: Map<String, (Agg, Map<String, Agg>)> = Map::default();
    let (mut langs, mut missing): (Map<String, Agg>, Map<String, Agg>) = Default::default();
    let mut events: Map<(String, String), Agg> = Map::default();
    // target actions by the page and language they were done on, in the period
    let mut goals_at: Map<(String, String), i64> = Map::default();
    let breakdowns = q.wants("pages") || q.wants("langs") || q.wants("missing") || q.wants("events");
    while let Some(r) = rows.next()? {
        if s.hits_in.as_ref().is_some_and(|only| r.get::<_, i64>(9).is_ok_and(|id| !only.contains(&id))) {
            continue;
        }
        let ts: i64 = r.get(0)?;
        let kind: i64 = r.get(1)?;
        if !breakdowns {
            if kind != 1 {
                pageviews += 1;
                *series.entry(q.bucket_of(ts)).or_default() += 1;
            }
            continue;
        }
        let is_goal = kind == 1 && r.get_ref(5)?.as_str().unwrap_or("") == q.goal;
        let visitor: i64 = r.get(4)?;
        let text = |i: usize| -> rusqlite::Result<&str> { Ok(r.get_ref(i)?.as_str().unwrap_or("")) };
        match kind {
            0 => {
                pageviews += 1;
                *series.entry(q.bucket_of(ts)).or_default() += 1;
                let (e, y): (i64, i64) = (r.get(7)?, r.get(8)?);
                let (page, lang) = (text(2)?, text(3)?);
                if !pages.contains_key(page) {
                    pages.insert(page.to_owned(), Default::default());
                }
                let (all, by_lang) = pages.get_mut(page).expect("just inserted");
                all.view(visitor, e, y);
                get(by_lang, lang).view(visitor, e, y);
                get(&mut langs, lang).view(visitor, 0, 0);
            }
            2 => {
                pageviews += 1;
                *series.entry(q.bucket_of(ts)).or_default() += 1;
                let a = get(&mut missing, text(2)?);
                a.view(visitor, 0, 0);
                a.last = a.last.max(ts);
            }
            _ => {
                if is_goal {
                    *goals_at.entry((text(2)?.to_owned(), text(3)?.to_owned())).or_default() += 1;
                }
                let (name, detail) = (text(5)?, text(6)?);
                let key = (name.to_owned(), detail.to_owned());
                events.entry(key).or_default().view(visitor, 0, 0);
            }
        }
    }
    let limit = q.limit;
    if q.wants("pages") {
        let mut list: Vec<_> = pages.iter().collect();
        list.sort_by(|a, b| b.1.0.visitors.len().cmp(&a.1.0.visitors.len()).then_with(|| b.1.0.n.cmp(&a.1.0.n)).then_with(|| a.0.cmp(b.0)));
        out.insert(
            "pages".into(),
            Json::Array(
                list.iter()
                    .take(limit as usize)
                    .map(|(page, (a, by_lang))| {
                        let g = |lang: &str| goals_at.get(&((*page).clone(), lang.to_owned())).copied().unwrap_or(0);
                        let langs: Vec<Json> = top(by_lang, 1000)
                            .into_iter()
                            .map(|(lang, l)| json!({ "lang": lang, "pageviews": l.n, "visitors": l.visitors.len(), "time": l.time(), "goals": g(&lang) }))
                            .collect();
                        let total: i64 = goals_at.iter().filter(|((p, _), _)| p == *page).map(|(_, n)| n).sum();
                        json!({ "page": page, "pageviews": a.n, "visitors": a.visitors.len(), "time": a.time(), "goals": total,
                                "scroll": (a.scrolled > 0).then(|| (a.scroll as f64 / a.scrolled as f64).round() as i64), "langs": langs })
                    })
                    .collect(),
            ),
        );
    }
    if q.wants("langs") {
        let by_lang = |lang: &str| goals_at.iter().filter(|((_, l), _)| l == lang).map(|(_, n)| n).sum::<i64>();
        out.insert(
            "langs".into(),
            Json::Array(top(&langs, 1000).into_iter().map(|(l, a)| json!({ "lang": l, "pageviews": a.n, "visitors": a.visitors.len(), "goals": by_lang(&l) })).collect()),
        );
    }
    if q.wants("missing") {
        let mut list: Vec<_> = missing.iter().collect();
        list.sort_by(|a, b| b.1.n.cmp(&a.1.n).then_with(|| a.0.cmp(b.0)));
        out.insert(
            "missing".into(),
            Json::Array(list.iter().take(limit as usize).map(|(p, a)| json!({ "path": p, "pageviews": a.n, "visitors": a.visitors.len(), "last": a.last })).collect()),
        );
    }
    if q.wants("events") {
        let mut list: Vec<_> = events.iter().collect();
        list.sort_by(|a, b| b.1.n.cmp(&a.1.n).then_with(|| a.0.cmp(b.0)));
        out.insert(
            "events".into(),
            Json::Array(
                list.iter()
                    .take((limit * 4) as usize)
                    .map(|((name, detail), a)| json!({ "name": name, "detail": detail, "count": a.n, "visitors": a.visitors.len() }))
                    .collect(),
            ),
        );
    }
    Ok(pageviews)
}

/// Where visits went from page to page: after the page they came on (or that they left from it),
/// and which page most often follows which. Reloads of the same page are not steps.
fn paths_report(c: &Connection, s: &Scope, out: &mut serde_json::Map<String, Json>) -> rusqlite::Result<()> {
    let q = s.q;
    let mut stmt = c.prepare_cached("SELECT h.session, h.page FROM hits h WHERE h.site = ? AND h.ts >= ? AND h.ts < ? AND h.kind = 0 ORDER BY h.ts, h.id")?;
    let mut rows = stmt.query(params_from_iter([Value::Text(q.site.clone()), Value::Integer(s.from), Value::Integer(s.to)].iter()))?;
    struct Walk {
        entry: String,
        last: String,
        steps: u32,
    }
    #[derive(Default)]
    struct Entry {
        visits: i64,
        next: Map<String, i64>,
    }
    let mut walks: Map<i64, Walk> = Map::default();
    let mut entries: Map<String, Entry> = Map::default();
    let mut pairs: Map<(String, String), i64> = Map::default();
    while let Some(r) = rows.next()? {
        let session: i64 = r.get(0)?;
        if s.hits_in.as_ref().is_some_and(|only| !only.contains(&session)) || s.visits_in.as_ref().is_some_and(|only| !only.contains(&session)) {
            continue;
        }
        let page = r.get_ref(1)?.as_str().unwrap_or("");
        match walks.get_mut(&session) {
            None => {
                if !entries.contains_key(page) {
                    entries.insert(page.to_owned(), Entry::default());
                }
                entries.get_mut(page).expect("just inserted").visits += 1;
                walks.insert(session, Walk { entry: page.to_owned(), last: page.to_owned(), steps: 1 });
            }
            Some(w) if w.last != page => {
                *pairs.entry((w.last.clone(), page.to_owned())).or_default() += 1;
                if w.steps == 1
                    && let Some(e) = entries.get_mut(&w.entry)
                {
                    *e.next.entry(page.to_owned()).or_default() += 1;
                }
                w.last = page.to_owned();
                w.steps += 1;
            }
            Some(_) => {}
        }
    }
    let mut list: Vec<_> = entries.iter().collect();
    list.sort_by(|a, b| b.1.visits.cmp(&a.1.visits).then_with(|| a.0.cmp(b.0)));
    let entries: Vec<Json> = list
        .into_iter()
        .take(30)
        .map(|(page, e)| {
            let mut next: Vec<_> = e.next.iter().collect();
            next.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            let went: i64 = next.iter().map(|(_, n)| **n).sum();
            json!({ "page": page, "visits": e.visits, "left": e.visits - went,
                    "next": next.into_iter().take(8).map(|(p, n)| json!({ "page": p, "n": n })).collect::<Vec<_>>() })
        })
        .collect();
    let mut pairs: Vec<_> = pairs.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let pairs: Vec<Json> = pairs.into_iter().take(40).map(|((from, to), n)| json!({ "from": from, "to": to, "n": n })).collect();
    out.insert("paths".into(), json!({ "entries": entries, "pairs": pairs }));
    Ok(())
}

/// Thresholds of good and poor (Google's): LCP, INP, CLS ×1000, FCP, TTFB.
const VITALS: [(&str, i64, i64); 5] = [("lcp", 2500, 4000), ("inp", 200, 500), ("cls", 100, 250), ("fcp", 1800, 3000), ("ttfb", 800, 1800)];

/// The 75th percentile (what Google judges a page by) and the shares of good and poor loads.
fn p75(v: &mut [i64], good: i64, poor: i64) -> Json {
    if v.is_empty() {
        return Json::Null;
    }
    v.sort_unstable();
    let n = v.len();
    let at = ((n as f64) * 0.75).ceil() as usize - 1;
    json!({ "p75": v[at.min(n - 1)], "n": n,
            "good": rate(v.iter().filter(|x| **x <= good).count() as i64, n as i64),
            "poor": rate(v.iter().filter(|x| **x > poor).count() as i64, n as i64) })
}

/// How fast the pages were on the readers' devices, phones (with tablets) and computers apart: in
/// all and by page. Narrowed by the page, language and device filters (a measurement belongs to
/// no visit).
fn vitals_report(c: &Connection, s: &Scope, out: &mut serde_json::Map<String, Json>) -> rusqlite::Result<()> {
    let q = s.q;
    let f = &q.filters;
    let mut sql = "SELECT page, device, lcp, inp, cls, fcp, ttfb FROM vitals WHERE site = ? AND ts >= ? AND ts < ?".to_owned();
    let mut p = vec![Value::Text(q.site.clone()), Value::Integer(s.from), Value::Integer(s.to)];
    for (col, v) in [("page", &f.page), ("lang", &f.lang), ("device", &f.device)] {
        if let Some(v) = v {
            sql.push_str(&format!(" AND {col} = ?"));
            p.push(Value::Text(v.clone()));
        }
    }
    type Sets = [Vec<i64>; 5];
    // [phones, computers]
    let mut all: [Sets; 2] = Default::default();
    let mut pages: Map<String, (i64, [Sets; 2])> = Map::default();
    let mut stmt = c.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(p.iter()))?;
    while let Some(r) = rows.next()? {
        let page = r.get_ref(0)?.as_str().unwrap_or("");
        let d = usize::from(r.get_ref(1)?.as_str().unwrap_or("") == "desktop");
        if !pages.contains_key(page) {
            pages.insert(page.to_owned(), Default::default());
        }
        let at = pages.get_mut(page).expect("just inserted");
        at.0 += 1;
        for i in 0..5 {
            if let Some(v) = r.get::<_, Option<i64>>(2 + i)? {
                all[d][i].push(v);
                at.1[d][i].push(v);
            }
        }
    }
    let sets_json = |sets: &mut Sets| -> Json {
        let mut o = serde_json::Map::new();
        o.insert("n".into(), json!(sets.iter().map(Vec::len).max().unwrap_or(0)));
        for (i, (name, good, poor)) in VITALS.iter().enumerate() {
            o.insert((*name).into(), p75(&mut sets[i], *good, *poor));
        }
        Json::Object(o)
    };
    let mut list: Vec<_> = pages.into_iter().collect();
    list.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    let pages: Vec<Json> = list
        .into_iter()
        .take(40)
        .map(|(page, (n, mut sets))| json!({ "page": page, "n": n, "mobile": sets_json(&mut sets[0]), "desktop": sets_json(&mut sets[1]) }))
        .collect();
    let [mut mobile, mut desktop] = all;
    out.insert("vitals".into(), json!({ "mobile": sets_json(&mut mobile), "desktop": sets_json(&mut desktop), "pages": pages }));
    Ok(())
}

/// The source of a visit's origin key: `referrer\tutm_source\tutm_medium`.
fn of_origin(key: &str) -> sources::Source {
    let mut parts = key.splitn(3, '\t');
    let (r, us, um) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    sources::of_visit(r, us, um)
}

/// The visits' origins (referrer, `utm_source`, `utm_medium`) a source or channel filter stands
/// for over `from..to`, sorted as the reports sort them (`sources::of_visit`), as a JSON list of
/// triples for one parameter of the query.
fn origins_for(c: &Connection, q: &Query, from: i64, to: i64) -> rusqlite::Result<Option<String>> {
    let f = &q.filters;
    if f.source.is_none() && f.channel.is_none() {
        return Ok(None);
    }
    let all = rows(
        c,
        "SELECT DISTINCT referrer, utm_source, utm_medium FROM sessions WHERE site = ? AND started >= ? AND started < ?",
        &[Value::Text(q.site.clone()), Value::Integer(from), Value::Integer(to)],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
    )?;
    let keep: Vec<[String; 3]> = all
        .into_iter()
        .filter(|(r, us, um)| {
            let s = sources::of_visit(r, us, um);
            f.source.as_ref().is_none_or(|x| *x == s.name) && f.channel.as_ref().is_none_or(|x| x == s.channel)
        })
        .map(|(r, us, um)| [r, us, um])
        .collect();
    Ok(Some(serde_json::to_string(&keep).unwrap_or_else(|_| "[]".into())))
}

/// Everything the admin's visits page shows for `q`. The visits and the page views are read at
/// the same time, each on its own connection; the period before on a third.
pub fn report(stats: &Stats, q: &Query) -> rusqlite::Result<std::sync::Arc<Json>> {
    let key = format!("{q:?}");
    let live = q.to > super::now() - 120;
    if let Some(v) = stats.cached(&key, live) {
        return Ok(v);
    }
    let len = q.to - q.from;
    let (pfrom, pto) = q.prev_from.map_or((q.from - len, q.from), |p| (p, p + len));
    let lock = |i: usize| stats.read[i].lock().unwrap_or_else(|e| e.into_inner());
    let v = (|| -> rusqlite::Result<Json> {
        let c0 = &*lock(0);
        let refs = origins_for(c0, q, pfrom, q.to)?;
        let cur = Scope::new(c0, q, q.from, q.to, refs.as_deref())?;
        let (mut out_v, mut out_h) = (serde_json::Map::new(), serde_json::Map::new());
        let (mut series_v, mut series_h): (Map<i64, Bucket>, Map<i64, i64>) = Default::default();
        let (visits, hits, previous, (more, extra)) = std::thread::scope(|t| {
            let v = t.spawn(|| visits_report(&lock(1), &cur, &mut out_v, &mut series_v));
            let h = t.spawn(|| hits_report(&lock(2), &cur, &mut out_h, &mut series_h));
            let p = if q.wants("totals") { Some(Scope::new(c0, q, pfrom, pto, refs.as_deref()).and_then(|prev| totals(c0, &prev))) } else { None };
            // the paths and the speed, on this connection while the others read
            let mut more = serde_json::Map::new();
            let extra = (|| -> rusqlite::Result<()> {
                if q.wants("paths") {
                    paths_report(c0, &cur, &mut more)?;
                }
                if q.wants("vitals") {
                    vitals_report(c0, &cur, &mut more)?;
                }
                // the robots: only when asked for by name
                if q.parts.contains("bots") {
                    more.insert("bots".into(), super::bots::report(c0, &q.site, q.from, q.to, q.limit.max(1) as usize)?);
                }
                if q.parts.contains("retention") {
                    more.insert("retention".into(), super::retention::report(c0, &cur, q.cohort, super::now())?);
                }
                Ok(())
            })();
            (v.join().expect("visits report"), h.join().expect("page view report"), p, (more, extra))
        });
        let mut tot = visits?;
        tot.pageviews = hits?;
        extra?;
        let mut out = serde_json::Map::new();
        out.insert("site".into(), json!(q.site));
        out.insert("from".into(), json!(q.from));
        out.insert("to".into(), json!(q.to));
        out.insert("step".into(), json!(match q.step { Step::Hour => "hour", Step::Day => "day", Step::Month => "month" }));
        out.insert("geo".into(), json!(stats.geo_kind()));
        out.insert("goal".into(), json!(q.goal));
        // the target actions of the totals and the chart are those of the period's visits
        // (an older server counted those done in the period, on the filter's pages)
        out.insert("goalsBy".into(), json!("visit"));
        out.extend(out_v);
        out.extend(out_h);
        out.extend(more);
        if let Some(previous) = previous {
            out.insert("totals".into(), totals_json(&tot));
            out.insert("previous".into(), previous?);
        }
        if q.wants("series") {
            // (t, visitors, visits, page views, target actions)
            let mut list: Vec<(i64, usize, i64, i64, i64)> = Vec::new();
            let (mut k, last) = (q.bucket_of(q.from), q.bucket_of(q.to - 1));
            while k <= last && list.len() < 5000 {
                let t = q.bucket_start(k);
                let b = series_v.get(&k);
                let (visitors, visits, goals) = b.map_or((0, 0, 0), |b| (b.visitors.len(), b.visits, b.goals));
                let pageviews = series_h.get(&k).copied().unwrap_or(0);
                match list.last_mut() {
                    // the hour summer time skips begins when the next one does: one point
                    Some(p) if p.0 == t => (p.1, p.2, p.3, p.4) = (p.1 + visitors, p.2 + visits, p.3 + pageviews, p.4 + goals),
                    _ => list.push((t, visitors, visits, pageviews, goals)),
                }
                k = q.next_bucket(k);
            }
            let list = list.into_iter().map(|(t, visitors, visits, pageviews, goals)| json!({ "t": t, "visitors": visitors, "visits": visits, "pageviews": pageviews, "goals": goals }));
            out.insert("series".into(), Json::Array(list.collect()));
        }
        Ok(Json::Object(out))
    })()?;
    let v = std::sync::Arc::new(v);
    stats.remember(key, v.clone());
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets() {
        let q = |step, tz| Query { site: "x".into(), from: 0, to: 1, zone: crate::stats::zone::Zone::fixed(tz), step, filters: Filters::default(), limit: 10, parts: BTreeSet::new(), goal: "download".into(), steps: Vec::new(), cohort: super::super::retention::Unit::Day, prev_from: None };
        // 2026-12-04 21:30 UTC is 2026-12-05 00:30 in Moscow (+3)
        let t = 1_796_419_800;
        let msk = q(Step::Day, 3 * 3600);
        assert_eq!(msk.bucket_start(msk.bucket_of(t)), 1_796_418_000, "midnight in Moscow");
        let utc = q(Step::Day, 0);
        assert_eq!(utc.bucket_start(utc.bucket_of(t)), 1_796_342_400);
        let m = q(Step::Month, 0);
        assert_eq!(m.bucket_of(t), 202_612);
        assert_eq!(m.bucket_start(202_612), 1_796_083_200);
        assert_eq!(m.next_bucket(202_612), 202_701);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 1), 20_788);
    }
}
