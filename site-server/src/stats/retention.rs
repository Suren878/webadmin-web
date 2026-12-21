//! Whether people come back and do the target action again (`parts=retention`, asked for by
//! name). Only numbered visitors count: those whose browser keeps their random number, so their
//! later visits are known to be theirs. Safari erases it after 7 days without a visit: a Safari
//! or iOS reader who comes back later is a new visitor, so the cohorts undercount them.
//!
//! - **Cohorts**: the visitors whose first visit was in the period (and passes the filters),
//!   grouped by the day, week or month of that visit, and followed until now: of each group, how
//!   many came back in each later day, week or month (`active`), how many did the target action
//!   then (`goal`), and how many of those who did it in their first one did it again (`again`).
//! - **People**: the numbered visitors of the period by how many visits they made and how many
//!   target actions they did in it. The filters choose the people (a visit of theirs passes
//!   them); all their visits of the period count.

use rusqlite::{Connection, params_from_iter, types::Value};
use serde_json::{Value as Json, json};

use super::query::{Ids, Map, Scope, converted, days_from_civil};
use super::zone::Zone;

/// What a cohort and each step after it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Day,
    Week,
    Month,
}

impl Unit {
    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            _ => None,
        }
    }

    /// By the period's length: days for up to a month, weeks for up to half a year, else months.
    pub fn for_length(secs: i64) -> Self {
        match secs {
            s if s <= 31 * 86_400 => Self::Day,
            s if s <= 190 * 86_400 => Self::Week,
            _ => Self::Month,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// The number of the day, week (from Monday) or month a time falls in, in the reader's time
    /// zone; numbers of the same unit follow one another.
    fn of(self, t: i64, zone: &Zone) -> i64 {
        let day = zone.local(t).div_euclid(86_400);
        match self {
            Self::Day => day,
            // 1970-01-01 was a Thursday: day -3 is the Monday its week began on
            Self::Week => (day + 3).div_euclid(7),
            Self::Month => {
                let (y, m, _) = crate::dates::civil_from_days(day);
                y * 12 + i64::from(m) - 1
            }
        }
    }

    /// When a numbered day, week or month begins (unix seconds).
    fn start(self, n: i64, zone: &Zone) -> i64 {
        let day = match self {
            Self::Day => n,
            Self::Week => n * 7 - 3,
            Self::Month => days_from_civil(n.div_euclid(12), n.rem_euclid(12) + 1, 1),
        };
        zone.moment(day * 86_400)
    }
}

/// How far cohorts are followed: steps after the first (masks of 64 bits).
const MAX_STEPS: i64 = 36;
/// The most recent cohorts given.
const MAX_COHORTS: usize = 120;

/// A cohort's visitor: the steps they came in and did the target action in (bit `k`: `k` days,
/// weeks or months after their first).
#[derive(Default, Clone, Copy)]
struct Seen {
    cohort: i64,
    came: u64,
    goal: u64,
}

/// `[1, 2, 3–5, 6–10, 11+]`: the place of `n` (at least 1) in a histogram.
fn bin(n: i64) -> usize {
    match n {
        ..=1 => 0,
        2 => 1,
        3..=5 => 2,
        6..=10 => 3,
        _ => 4,
    }
}

pub fn report(c: &Connection, s: &Scope, unit: Unit, now: i64) -> rusqlite::Result<Json> {
    let q = s.q;
    let tz = &q.zone;
    // the visits of the period that pass the filters
    let (from, p) = s.sessions();
    let mut stmt = c.prepare_cached(&format!("SELECT s.id, s.visitor, s.started, s.visit_no {from}"))?;
    let mut rows = stmt.query(params_from_iter(p.iter()))?;
    let mut cohort: Map<i64, Seen> = Map::default();
    // the period's numbered visitors with their visits, and whose each of those visits is
    let mut visits: Map<i64, i64> = Map::default();
    let mut owner: Map<i64, i64> = Map::default();
    let mut unnumbered = 0i64;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        if s.visits_in.as_ref().is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let (visitor, started, visit_no): (i64, i64, i64) = (r.get(1)?, r.get(2)?, r.get(3)?);
        if visit_no <= 0 {
            unnumbered += 1;
            continue;
        }
        visits.insert(visitor, 0);
        if visit_no == 1 {
            cohort.insert(visitor, Seen { cohort: unit.of(started, tz), ..Seen::default() });
        }
    }

    // their visits from the period until now, whatever they came from
    let mut stmt = c.prepare_cached("SELECT visitor, started, actions, id FROM sessions WHERE site = ? AND started >= ? AND started <= ?")?;
    let mut rows = stmt.query(params_from_iter([Value::Text(q.site.clone()), Value::Integer(s.from), Value::Integer(now)].iter()))?;
    while let Some(r) = rows.next()? {
        let (visitor, started): (i64, i64) = (r.get(0)?, r.get(1)?);
        if started < s.to
            && let Some(n) = visits.get_mut(&visitor)
        {
            *n += 1;
            owner.insert(r.get(3)?, visitor);
        }
        let Some(seen) = cohort.get_mut(&visitor) else { continue };
        let step = unit.of(started, tz) - seen.cohort;
        if !(0..=MAX_STEPS).contains(&step) {
            continue;
        }
        seen.came |= 1 << step;
        if converted(r.get_ref(2)?.as_str().unwrap_or(""), &q.goal) {
            seen.goal |= 1 << step;
        }
    }
    #[derive(Default)]
    struct Row {
        size: i64,
        active: Vec<i64>,
        goal: Vec<i64>,
        again: Vec<i64>,
    }
    let last = unit.of(now, tz);
    let mut rows_by: std::collections::BTreeMap<i64, Row> = std::collections::BTreeMap::new();
    for seen in cohort.values() {
        let steps = ((last - seen.cohort).clamp(0, MAX_STEPS) + 1) as usize;
        let row = rows_by.entry(seen.cohort).or_insert_with(|| Row { active: vec![0; steps], goal: vec![0; steps], again: vec![0; steps], ..Row::default() });
        row.size += 1;
        for k in 0..steps {
            let bit = 1u64 << k;
            row.active[k] += i64::from(seen.came & bit != 0);
            row.goal[k] += i64::from(seen.goal & bit != 0);
            row.again[k] += i64::from(seen.goal & bit != 0 && seen.goal & 1 != 0);
        }
    }
    let skip = rows_by.len().saturating_sub(MAX_COHORTS);
    let cohorts: Vec<Json> = rows_by
        .into_iter()
        .skip(skip)
        .map(|(n, r)| json!({ "t": unit.start(n, tz), "size": r.size, "active": r.active, "goal": r.goal, "again": r.again }))
        .collect();

    // target actions of the period's numbered visitors
    let mut goals: Map<i64, (i64, Ids)> = Map::default();
    if !q.goal.is_empty() {
        let mut stmt = c.prepare_cached("SELECT session FROM hits WHERE site = ? AND ts >= ? AND ts < ? AND kind = 1 AND name = ?")?;
        let mut rows = stmt.query(params_from_iter([Value::Text(q.site.clone()), Value::Integer(s.from), Value::Integer(s.to), Value::Text(q.goal.clone())].iter()))?;
        while let Some(r) = rows.next()? {
            let session: i64 = r.get(0)?;
            if let Some(visitor) = owner.get(&session) {
                let g = goals.entry(*visitor).or_default();
                g.0 += 1;
                g.1.insert(session);
            }
        }
    }
    let mut by_visits = [0i64; 5];
    for n in visits.values() {
        by_visits[bin(*n)] += 1;
    }
    let mut by_goals = [0i64; 5];
    for (n, _) in goals.values() {
        by_goals[bin(*n)] += 1;
    }
    Ok(json!({
        "unit": unit.name(),
        "goal": q.goal,
        "cohorts": cohorts,
        // the step now going on is not over: the last number of each cohort grows until it is
        "current": unit.start(last, tz),
        "people": {
            "visitors": visits.len(),
            "returned": visits.values().filter(|n| **n > 1).count(),
            "doers": goals.len(),
            "goals": goals.values().map(|g| g.0).sum::<i64>(),
            // did the target action in more than one visit
            "repeat": goals.values().filter(|g| g.1.len() > 1).count(),
            "byVisits": by_visits,
            "byGoals": by_goals,
            // visits whose browser keeps no number: not in any of this
            "unnumbered": unnumbered,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::query::{Filters, Query, Step};

    #[test]
    fn units() {
        // 2026-12-07 10:00 UTC, a Monday
        let t = 1_796_637_600;
        let utc = Zone::fixed(0);
        let w = Unit::Week.of(t, &utc);
        assert_eq!(Unit::Week.start(w, &utc), 1_796_601_600, "Monday 00:00");
        assert_eq!(Unit::Week.of(t - 11 * 3600, &utc), w - 1, "Sunday 23:00 is the week before");
        assert_eq!(Unit::Week.of(t - 11 * 3600, &Zone::fixed(3 * 3600)), w, "but in Moscow it is Monday 02:00");
        let m = Unit::Month.of(t, &utc);
        assert_eq!(Unit::Month.start(m, &utc), 1_796_083_200, "2026-12-01");
        assert_eq!(Unit::Month.start(m + 1, &utc), 1_798_761_600, "2027-01-01");
        assert_eq!(Unit::Month.of(1_798_761_600, &utc) - m, 1);
        assert_eq!(Unit::Day.start(Unit::Day.of(t, &utc), &utc), 1_796_601_600);
        // a week of a zone with summer time begins at its own midnight: Monday 2026-03-30 in Berlin
        // is 2026-03-29 22:00 UTC (summer time since the day before)
        let berlin = Zone::named("Europe/Berlin", 1_774_000_000, 1_775_000_000).unwrap();
        let monday = 1_774_821_600;
        assert_eq!(Unit::Week.start(Unit::Week.of(monday + 3600, &berlin), &berlin), monday);
        assert_eq!(Unit::Week.of(monday - 60, &berlin), Unit::Week.of(monday, &berlin) - 1, "Sunday 23:59 there");
        assert_eq!(Unit::for_length(7 * 86_400), Unit::Day);
        assert_eq!(Unit::for_length(90 * 86_400), Unit::Week);
        assert_eq!(Unit::for_length(365 * 86_400), Unit::Month);
    }

    #[test]
    fn cohorts_and_people() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(super::super::SCHEMA).unwrap();
        let day = 86_400;
        // Monday 2026-11-02 00:00 UTC
        let w0 = 1_793_577_600;
        let mut id = 0;
        let mut visit = |site: &str, visitor: i64, t: i64, visit_no: i64, actions: &str, source: &str| {
            id += 1;
            c.execute(
                "INSERT INTO sessions (site, started, id, visitor, ended, pageviews, events, engaged, entry, entry_lang, exit, exit_lang, \
                 referrer, utm_source, utm_medium, utm_campaign, country, device, browser, os, visit_no, actions) \
                 VALUES (?1, ?2, ?3, ?4, ?2, 1, 0, 30, '/', 'en', '/', 'en', ?7, '', '', '', 'DE', 'desktop', 'Chrome', 'Windows', ?5, ?6)",
                rusqlite::params![site, t, id, visitor, visit_no, actions, source],
            )
            .unwrap();
            for a in actions.split(',').filter(|a| !a.is_empty()) {
                c.execute(
                    "INSERT INTO hits (site, ts, id, session, visitor, kind, page, lang, name) VALUES (?1, ?2, ?3, ?3, ?4, 1, '/', 'en', ?5)",
                    rusqlite::params![site, t + 1, id, visitor, a],
                )
                .unwrap();
            }
        };
        // week 0: A comes, downloads; comes back in week 1 and downloads; in week 3 only looks
        visit("x", 1, w0 + day, 1, "download", "google.com");
        visit("x", 1, w0 + 8 * day, 2, "download", "");
        visit("x", 1, w0 + 22 * day, 3, "", "");
        // week 0: B comes once and never again
        visit("x", 2, w0 + 2 * day, 1, "", "");
        // week 1: C comes, comes back in week 2 and downloads then
        visit("x", 3, w0 + 9 * day, 1, "", "google.com");
        visit("x", 3, w0 + 15 * day, 2, "download", "");
        // D came before the period: a returning visitor, in no cohort
        visit("x", 4, w0 - 30 * day, 1, "", "");
        visit("x", 4, w0 + 3 * day, 2, "download", "");
        // a visit without a number, and another site
        visit("x", 5, w0 + 3 * day, 0, "download", "");
        visit("y", 1, w0 + 3 * day, 1, "download", "");

        let q = Query {
            site: "x".into(),
            from: w0,
            to: w0 + 14 * day,
            zone: Zone::fixed(0),
            step: Step::Day,
            filters: Filters::default(),
            limit: 10,
            parts: Default::default(),
            goal: "download".into(),
            steps: Vec::new(),
            cohort: Unit::Week,
            prev_from: None,
        };
        let now = w0 + 24 * day;
        let s = Scope::new(&c, &q, q.from, q.to, None).unwrap();
        let v = report(&c, &s, Unit::Week, now).unwrap();
        assert_eq!(v["unit"], "week");
        assert_eq!(v["current"], w0 + 21 * day);
        let cohorts = v["cohorts"].as_array().unwrap();
        assert_eq!(cohorts.len(), 2);
        assert_eq!(cohorts[0]["t"], w0);
        assert_eq!(cohorts[0]["size"], 2);
        assert_eq!(cohorts[0]["active"], json!([2, 1, 0, 1]));
        assert_eq!(cohorts[0]["goal"], json!([1, 1, 0, 0]));
        assert_eq!(cohorts[0]["again"], json!([1, 1, 0, 0]));
        assert_eq!(cohorts[1]["t"], w0 + 7 * day);
        assert_eq!(cohorts[1]["active"], json!([1, 1, 0]));
        assert_eq!(cohorts[1]["goal"], json!([0, 1, 0]));
        assert_eq!(cohorts[1]["again"], json!([0, 0, 0]));

        // in the period: A (2 visits, 2 downloads in 2 visits), B, C (1 visit), D (1 download)
        let p = &v["people"];
        assert_eq!(p["visitors"], 4);
        assert_eq!(p["returned"], 1);
        assert_eq!(p["doers"], 2);
        assert_eq!(p["goals"], 3);
        assert_eq!(p["repeat"], 1);
        assert_eq!(p["byVisits"], json!([3, 1, 0, 0, 0]));
        assert_eq!(p["byGoals"], json!([1, 1, 0, 0, 0]));
        assert_eq!(p["unnumbered"], 1);

        // a filter narrows the cohorts by their first visit: only those who came from Google
        let refs = r#"[["google.com", "", ""]]"#;
        let s = Scope::new(&c, &q, q.from, q.to, Some(refs)).unwrap();
        let v = report(&c, &s, Unit::Week, now).unwrap();
        let sizes: Vec<i64> = v["cohorts"].as_array().unwrap().iter().map(|c| c["size"].as_i64().unwrap()).collect();
        assert_eq!(sizes, [1, 1]);
        assert_eq!(v["cohorts"][0]["active"], json!([1, 1, 0, 1]), "A's later visits count, whatever they came from");
        // and so they do for the people: A and C, with all their visits of the period
        let p = &v["people"];
        assert_eq!((p["visitors"].as_i64(), p["returned"].as_i64(), p["doers"].as_i64(), p["goals"].as_i64()), (Some(2), Some(1), Some(1), Some(2)));
    }
}
