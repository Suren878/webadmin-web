//! Loading Search Console data: each site's days since the last load (Google's last three days
//! change for a while, so they are loaded again), back to the 16 months Google keeps; the
//! site's sitemaps as Google read them; and Google's word on each page's indexing.
//!
//! Database work runs off the async threads (`store`); a load or an inspection marks itself
//! running for as long as it lives (`Job`), whatever way it ends.

use std::{
    collections::{BTreeSet, HashMap},
    sync::atomic::{AtomicUsize, Ordering},
};

use futures_util::{StreamExt, stream};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{
    Job, SiteRow, all_keys, all_sites, countries, date_of, day_of,
    google::{Google, inspection_url},
    read_site, refresh_inventory, set_property_row, store, today,
};
use crate::{Shared, servers, util::now_secs};

/// Google keeps 16 months.
const KEEP_DAYS: i64 = 486;
/// Days loaded again each time: Google's newest data is not final.
const REFRESH_DAYS: i64 = 4;
/// Rows per request (Google's most).
const PAGE_ROWS: usize = 25_000;
/// Pages asked about again after a week.
pub(super) const INSPECT_AGAIN: i64 = 7 * 86_400;
/// Google allows 2,000 URL inspections a day per property.
const INSPECTIONS_A_DAY: i64 = 2_000;
/// The rounds stop here: the rest is kept for the pages a release is checked with by hand
/// (`webadmin refresh-inventory SITE PATH…`).
const ROUND_INSPECTIONS: i64 = 1_500;

/// One pass for every site: connects new sites to their properties (`look_for_sites`: it asks
/// every site server and Google, so not every time), loads new days, asks about indexing. Run
/// every quarter of an hour; does work only where it is due.
pub async fn round(st: &Shared, look_for_sites: bool) {
    let Some(g) = st.gsc.google(st).await else { return };
    if look_for_sites {
        automap(st, &g).await;
    }
    let rows = store(st, |c| all_sites(c)).await.unwrap_or_default();
    for r in &rows {
        // a load that failed is tried again after an hour (it keeps the days it loaded)
        let every = if r.error.is_some() { 3600 } else { 6 * 3600 };
        if r.synced.is_none_or(|t| now_secs() - t > every) {
            load(st, &r.site).await;
        }
    }
    for r in &rows {
        inspect(st, &r.site, 300).await;
    }
}

/// Sites without a property get the one of their domain, if the account has it. A site turned
/// off by hand keeps its empty row and is left alone.
async fn automap(st: &Shared, g: &Google) {
    let Ok(properties) = st.gsc.properties(g, false).await else { return };
    let known: BTreeSet<String> = store(st, |c| all_keys(c)).await.unwrap_or_default().into_iter().collect();
    let list = {
        let st2 = st.clone();
        tokio::task::spawn_blocking(move || st2.db.with(|c| servers::all(c)).unwrap_or_default()).await.unwrap_or_default()
    };
    for s in list {
        let Ok(sites) = servers::sites_of(st, &s).await else { continue };
        for site in sites.as_array().into_iter().flatten() {
            let (Some(id), Some(origin)) = (site["manifest"]["id"].as_str(), site["manifest"]["origin"].as_str()) else { continue };
            let key = format!("{}/{id}", s.id);
            if known.contains(&key) {
                continue;
            }
            if let Some(p) = super::google::property_for(origin, &properties) {
                let origin = origin.trim_end_matches('/').to_owned();
                let _ = store(st, move |c| set_property_row(c, &key, &p, &origin)).await;
            }
        }
    }
}

fn host_of(origin: &str) -> String {
    origin.split_once("://").map_or(origin, |x| x.1).trim_end_matches('/').to_ascii_lowercase()
}

/// A page's address without the site's origin (`/de/x/`); an address on another host stays whole.
pub fn path_of(url: &str, host: &str) -> String {
    let url = url.split('#').next().unwrap_or(url);
    if let Some((_, rest)) = url.split_once("://") {
        let (h, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
        let h = h.to_ascii_lowercase();
        let bare = host.strip_prefix("www.").unwrap_or(host);
        if h == host || h == bare || h.strip_prefix("www.") == Some(bare) {
            return format!("/{path}");
        }
    }
    url.to_owned()
}

type Rows = HashMap<(String, String, String), (i64, i64, f64)>;

/// One kind of rows of one day, page after page.
async fn day_rows(g: &Google, property: &str, day: i64, dims: [&str; 3], host: &str) -> Result<Rows, super::google::GErr> {
    let date = date_of(day);
    let mut out: Rows = HashMap::new();
    let mut start = 0usize;
    loop {
        let body = json!({ "startDate": date, "endDate": date, "dimensions": dims, "type": "web", "dataState": "all", "rowLimit": PAGE_ROWS, "startRow": start });
        let rows = g.query(property, &body).await?;
        let n = rows.len();
        for r in rows {
            let k = |i: usize| r["keys"][i].as_str().unwrap_or("").to_owned();
            let mut key = [k(0), k(1), k(2)];
            for (i, d) in dims.iter().enumerate() {
                match *d {
                    "page" => key[i] = path_of(&key[i], host),
                    "country" => key[i] = countries::alpha2(&key[i]),
                    "device" => key[i] = key[i].to_ascii_lowercase(),
                    _ => {}
                }
            }
            let (clicks, impressions, position) = (r["clicks"].as_f64().unwrap_or(0.0), r["impressions"].as_f64().unwrap_or(0.0), r["position"].as_f64().unwrap_or(0.0));
            let e = out.entry((key[0].clone(), key[1].clone(), key[2].clone())).or_insert((0, 0, 0.0));
            e.0 += clicks as i64;
            e.1 += impressions as i64;
            e.2 += position * impressions;
        }
        // Google gives at most 50 000 rows of a day
        if n < PAGE_ROWS || start + n >= 50_000 {
            return Ok(out);
        }
        start += n;
    }
}

fn write_day(c: &mut rusqlite::Connection, site: &str, property: &str, day: i64, pages: &Rows, queries: &Rows) -> rusqlite::Result<bool> {
    let tx = c.transaction()?;
    // the site was turned off or moved to another property meanwhile: this load is over
    let now: Option<String> = tx.query_row("SELECT property FROM sites WHERE site = ?1", [site], |r| r.get(0)).ok();
    if now.as_deref() != Some(property) {
        return Ok(false);
    }
    tx.execute("DELETE FROM pages WHERE site = ?1 AND day = ?2", params![site, day])?;
    tx.execute("DELETE FROM queries WHERE site = ?1 AND day = ?2", params![site, day])?;
    {
        let mut ins = tx.prepare("INSERT INTO pages (site, day, page, country, device, clicks, impressions, pos) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
        for ((page, country, device), (cl, im, pos)) in pages {
            ins.execute(params![site, day, page, country, device, cl, im, pos])?;
        }
        let mut ins = tx.prepare("INSERT INTO queries (site, day, query, page, country, clicks, impressions, pos) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
        for ((query, page, country), (cl, im, pos)) in queries {
            ins.execute(params![site, day, query, page, country, cl, im, pos])?;
        }
    }
    tx.commit()?;
    Ok(true)
}

/// Loads a site's new days (and, the first times, its past), its sitemaps and what it has.
pub async fn load(st: &Shared, site: &str) {
    let Some(_job) = Job::start(st, site, "Загружаю данные Google") else { return };
    let error = load_inner(st, site).await.err();
    let s = site.to_owned();
    let e2 = error.clone();
    let _ = store(st, move |c| c.execute("UPDATE sites SET synced = ?2, error = ?3 WHERE site = ?1", params![s, now_secs(), e2])).await;
    if let Some(e) = &error {
        eprintln!("search console: {site}: {e}");
    }
}

async fn load_inner(st: &Shared, site: &str) -> Result<(), String> {
    let g = st.gsc.google(st).await.ok_or("Google Search Console не подключён")?;
    // A site server outage must not interrupt Search Analytics. The index report
    // shows the failed refresh separately, together with the last complete inventory.
    if let Err(e) = refresh_inventory(st, site).await {
        eprintln!("search console: {site}: inventory: {e}");
    }
    let s = site.to_owned();
    let row = store(st, move |c| read_site(c, &s)).await?.ok_or("сайт не подключён к Search Console")?;
    let host = host_of(&row.origin);
    let end = today() - 1;
    let oldest = end - KEEP_DAYS + 1;
    // the days that have any data at all, in one request; and where Google's final data ends
    let by_date = g
        .query_full(&row.property, &json!({ "startDate": date_of(oldest), "endDate": date_of(end), "dimensions": ["date"], "type": "web", "dataState": "all", "rowLimit": PAGE_ROWS }))
        .await
        .map_err(|e| e.message)?;
    let with_data: BTreeSet<i64> = by_date["rows"].as_array().into_iter().flatten().filter_map(|r| r["keys"][0].as_str().and_then(day_of)).collect();
    let final_day = by_date["metadata"]["firstIncompleteDate"].as_str().and_then(day_of).map(|d| d - 1);
    // The loaded days are one unbroken range [first, last]. The first time it grows down from
    // yesterday; later the recent days are loaded again oldest first (the range reaches each
    // one as it is in), then the past grows down as before.
    let fresh = row.last.is_none();
    let recent_from = row.last.map_or(oldest, |l| (l - REFRESH_DAYS + 1).max(oldest).min(end));
    let mut days: Vec<(i64, bool)> = Vec::new();
    if fresh {
        days.extend((oldest..=end).rev().map(|d| (d, true)));
    } else {
        days.extend((recent_from..=end).map(|d| (d, false)));
        if let Some(first) = row.first {
            days.extend((oldest..first.min(recent_from)).rev().map(|d| (d, true)));
        }
    }
    let total = days.len();
    st.gsc.step(site, |p| p.total = total);
    let property = row.property.clone();
    let mut results = stream::iter(days.into_iter().map(|(day, down)| {
        let (g, property, host, has) = (g.clone(), property.clone(), host.clone(), with_data.contains(&day));
        async move {
            if !has {
                return (day, down, Ok((Rows::new(), Rows::new())));
            }
            let pages = day_rows(&g, &property, day, ["page", "country", "device"], &host).await;
            let queries = match &pages {
                Ok(_) => day_rows(&g, &property, day, ["query", "page", "country"], &host).await,
                Err(e) => Err(e.clone()),
            };
            (day, down, pages.and_then(|p| queries.map(|q| (p, q))))
        }
    }))
    .buffered(4);
    let (mut first, mut last) = (row.first, row.last);
    let (mut done, mut since_bump) = (0usize, 0usize);
    while let Some((day, down, res)) = results.next().await {
        let (pages, queries) = res.map_err(|e| e.message)?;
        let (s, p) = (site.to_owned(), property.clone());
        if !store(st, move |c| write_day(c, &s, &p, day, &pages, &queries)).await? {
            return Ok(());
        }
        if down {
            first = Some(day);
            last = last.or(Some(end));
        } else {
            last = Some(last.map_or(day, |l| l.max(day)));
            first = Some(first.map_or(day, |f| f.min(day)));
        }
        let s = site.to_owned();
        let fd = final_day.map(|f| f.min(last.unwrap_or(f)));
        let _ = store(st, move |c| c.execute("UPDATE sites SET first = ?2, last = ?3, final = ?4 WHERE site = ?1", params![s, first, last, fd])).await;
        done += 1;
        since_bump += 1;
        st.gsc.step(site, |p| p.done = done);
        if since_bump >= 15 {
            since_bump = 0;
            st.gsc.changed();
        }
    }
    let (s, fd) = (site.to_owned(), final_day.map(|f| f.min(last.unwrap_or(f))));
    let _ = store(st, move |c| c.execute("UPDATE sites SET final = ?2 WHERE site = ?1", params![s, fd])).await;
    // sitemaps as Google read them
    if let Ok(maps) = g.sitemaps(&row.property).await {
        let list: Vec<Value> = maps
            .iter()
            .map(|m| {
                json!({
                    "path": m["path"], "lastSubmitted": m["lastSubmitted"], "lastDownloaded": m["lastDownloaded"],
                    "isPending": m["isPending"], "isSitemapsIndex": m["isSitemapsIndex"],
                    "warnings": m["warnings"], "errors": m["errors"],
                    "submitted": m["contents"].as_array().into_iter().flatten().filter_map(|c| c["submitted"].as_str().and_then(|s| s.parse::<i64>().ok())).sum::<i64>(),
                })
            })
            .collect();
        let (s, text) = (site.to_owned(), json!(list).to_string());
        let _ = store(st, move |c| c.execute("UPDATE sites SET sitemaps = ?2 WHERE site = ?1", params![s, text])).await;
    }
    Ok(())
}

/// Asks Google about up to `limit` pages of a site not asked about for a week, within the
/// rounds' share of the property's day (`ROUND_INSPECTIONS`).
pub async fn inspect(st: &Shared, site: &str, limit: usize) {
    if let Err(e) = run_inspection(st, site, None, limit).await {
        eprintln!("search console: {site}: inspection: {e}");
    }
}

/// Manual, explicit list. Check the entire list before using any quota: it is asked about whole,
/// within all that is left of Google's day, or not at all.
pub async fn inspect_paths(st: &Shared, site: &str, paths: &[String]) -> Result<usize, String> {
    run_inspection(st, site, Some(paths), paths.len()).await
}

pub const INSPECTION_ERROR: &str = "inspection_error";

async fn run_inspection(st: &Shared, site: &str, paths: Option<&[String]>, limit: usize) -> Result<usize, String> {
    let key = format!("{site}#index");
    let _job = Job::start(st, &key, "Спрашиваю Google об индексации").ok_or("проверка уже идёт")?;
    let s = site.to_owned();
    let row = store(st, move |c| read_site(c, &s)).await?.ok_or("сайт не подключён к Search Console")?;
    let by_hand = paths.is_some();
    let mut due: Vec<String> = if let Some(paths) = paths {
        let unique: BTreeSet<_> = paths.iter().cloned().collect();
        if let Some(p) = unique.iter().find(|p| !row.pages.contains(p)) {
            return Err(format!("адрес отсутствует в списке публичных страниц: {p}"));
        }
        unique.into_iter().collect()
    } else {
        due_paths(st, &row, limit).await?
    };
    if due.is_empty() {
        return Ok(0);
    }
    let (property, day, want) = (row.property.clone(), quota_day(now_secs()), due.len());
    let (granted, left) = store(st, move |c| reserve(c, &property, day, want, by_hand)).await?;
    if by_hand && granted < want {
        return Err(format!("в дневной квоте Google для {} осталось {left} проверок, а адресов {want}: она обновится в полночь по тихоокеанскому времени", row.property));
    }
    if granted == 0 {
        return Ok(0);
    }
    due.truncate(granted);
    let sent = AtomicUsize::new(0);
    let result = inspect_inner(st, &row, &key, due, &sent).await;
    // what a batch that stopped early did not ask goes back to the day's count
    let unused = granted.saturating_sub(sent.load(Ordering::Relaxed));
    if unused > 0 {
        let property = row.property.clone();
        let _ = store(st, move |c| give_back(c, &property, day, unused)).await;
    }
    let s = site.to_owned();
    let error = result.as_ref().err().cloned();
    store(st, move |c| c.execute(
        "INSERT INTO index_status (site, inspection_error) VALUES (?1, ?2) ON CONFLICT(site) DO UPDATE SET inspection_error = ?2",
        params![s, error],
    )).await?;
    result
}

async fn due_paths(st: &Shared, row: &SiteRow, limit: usize) -> Result<Vec<String>, String> {
    let site = &row.site;
    let s = site.to_owned();
    let checked: HashMap<String, i64> = store(st, move |c| {
        let mut q = c.prepare("SELECT page, checked FROM inspected WHERE site = ?1")?;
        q.query_map([s], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    })
    .await?;
    let now = now_secs();
    let mut due: Vec<(i64, String)> = row.pages.iter().map(|p| (checked.get(p).copied().unwrap_or(0), p.clone())).filter(|(t, _)| now - t > INSPECT_AGAIN).collect();
    due.sort();
    due.truncate(limit);
    Ok(due.into_iter().map(|(_, p)| p).collect())
}

async fn inspect_inner(st: &Shared, row: &SiteRow, key: &str, due: Vec<String>, sent: &AtomicUsize) -> Result<usize, String> {
    let g = st.gsc.google(st).await.ok_or("Google Search Console не подключён")?;
    let site = &row.site;
    let total = due.len();
    st.gsc.step(key, |p| p.total = total);
    let mut results = stream::iter(due.into_iter().map(|path| {
        let (g, property, url) = (g.clone(), row.property.clone(), inspection_url(&row.property, &row.origin, &path));
        async move {
            // counted as it leaves: what never left is given back to the day's quota
            sent.fetch_add(1, Ordering::Relaxed);
            (path, g.inspect(&property, &url).await)
        }
    }))
    .buffered(4);
    let mut done = 0;
    let mut successful = 0;
    // whether the account still has the property, asked at the first 403
    let mut has_property = None;
    while let Some((path, res)) = results.next().await {
        let r = match res {
            Ok(r) if r["verdict"].as_str().is_some_and(|s| !s.is_empty()) => {
                successful += 1;
                r
            }
            Ok(_) => return Err("Google не вернул статус индексации. Повторим запрос позже".into()),
            Err(e) => {
                if e.status == 429 {
                    // the property's day is used up: the rounds leave it until the next one
                    let (p, day) = (row.property.clone(), quota_day(now_secs()));
                    let _ = store(st, move |c| used_up(c, &p, day)).await;
                }
                // Google refuses an address outside the property with 403, as it does a
                // property the account lost: the account's list of properties tells which.
                if e.status == 403 && has_property.is_none() {
                    has_property = Some(st.gsc.properties(&g, true).await.is_ok_and(|list| list.iter().any(|(p, _)| *p == row.property)));
                }
                // A quota, service or authentication error applies to the batch. Keep previous results.
                if !(e.status == 400 || (e.status == 403 && has_property == Some(true))) {
                    return Err(e.message);
                }
                // this page only (an address Google refuses): noted, and asked again in a week
                json!({ "coverageState": INSPECTION_ERROR, "pageFetchState": e.message })
            }
        };
        let v = |k: &str| r[k].as_str().unwrap_or("").to_owned();
        let verdict = if v("coverageState") == INSPECTION_ERROR { "ERROR".to_owned() } else { v("verdict") };
        let vals = (site.to_owned(), path, verdict, v("coverageState"), v("lastCrawlTime"), v("googleCanonical"), v("userCanonical"), v("robotsTxtState"), v("pageFetchState"));
        store(st, move |c| {
            let (site, path, verdict, coverage, crawled, gc, uc, robots, fetch) = vals;
            c.execute(
                "INSERT OR REPLACE INTO inspected (site, page, checked, verdict, coverage, crawled, google_canonical, user_canonical, robots, fetch) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![site, path, now_secs(), verdict, coverage, crawled, gc, uc, robots, fetch],
            )
        })
        .await?;
        done += 1;
        st.gsc.step(key, |p| p.done = done);
    }
    Ok(successful)
}

/// Google's day for its quotas: they start again at midnight Pacific time (UTC−8; UTC−7 from
/// 2:00 on the second Sunday of March to 2:00 on the first Sunday of November).
fn quota_day(now: i64) -> i64 {
    let date = date_of(now.div_euclid(86_400));
    let year = &date[..4];
    // the n-th Sunday from a date on (day 0, 1970-01-01, was a Thursday)
    let sunday = |date: String, n: i64| day_of(&date).map_or(0, |d| d + (3 - d).rem_euclid(7) + 7 * (n - 1));
    let summer = sunday(format!("{year}-03-01"), 2) * 86_400 + 10 * 3600..sunday(format!("{year}-11-01"), 1) * 86_400 + 9 * 3600;
    let offset = if summer.contains(&now) { 7 } else { 8 };
    (now - offset * 3600).div_euclid(86_400)
}

/// Takes up to `want` of the property's inspections of Google's day `day`. The rounds get what
/// is left of their share, and nothing after a 429 that day; a list by hand gets all of it
/// (within Google's whole limit) or nothing. One write transaction: `refresh-inventory`, another
/// process, takes from the same count. Gives what was taken and what had been left.
fn reserve(c: &mut Connection, property: &str, day: i64, want: usize, by_hand: bool) -> rusqlite::Result<(usize, usize)> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM inspection_quota WHERE day < ?1", [day - 7])?;
    let (used, exhausted): (i64, bool) = tx
        .query_row("SELECT used, exhausted FROM inspection_quota WHERE property = ?1 AND day = ?2", params![property, day], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .unwrap_or((0, false));
    let left = usize::try_from(if by_hand { INSPECTIONS_A_DAY } else { ROUND_INSPECTIONS } - used).unwrap_or(0);
    let take = match by_hand {
        true if want <= left => want,
        false if !exhausted => want.min(left),
        _ => 0,
    };
    if take > 0 {
        tx.execute(
            "INSERT INTO inspection_quota (property, day, used) VALUES (?1, ?2, ?3) ON CONFLICT (property, day) DO UPDATE SET used = used + ?3",
            params![property, day, take as i64],
        )?;
    }
    tx.commit()?;
    Ok((take, left))
}

/// Gives back what was taken and never asked.
fn give_back(c: &Connection, property: &str, day: i64, n: usize) -> rusqlite::Result<usize> {
    c.execute("UPDATE inspection_quota SET used = MAX(used - ?3, 0) WHERE property = ?1 AND day = ?2", params![property, day, n as i64])
}

/// Google answered 429: the rounds leave the property alone until its next day.
fn used_up(c: &Connection, property: &str, day: i64) -> rusqlite::Result<usize> {
    c.execute(
        "INSERT INTO inspection_quota (property, day, exhausted) VALUES (?1, ?2, 1) ON CONFLICT (property, day) DO UPDATE SET exhausted = 1",
        params![property, day],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_days() {
        let at = |date: &str, h: i64, m: i64| day_of(date).unwrap() * 86_400 + h * 3600 + m * 60;
        let day = |date: &str| day_of(date).unwrap();
        // winter: midnight in California is 8:00 UTC
        assert_eq!(quota_day(at("2026-12-18", 7, 59)), day("2026-12-17"));
        assert_eq!(quota_day(at("2026-12-18", 8, 0)), day("2026-12-18"));
        // summer: 7:00 UTC
        assert_eq!(quota_day(at("2026-07-01", 6, 59)), day("2026-06-30"));
        assert_eq!(quota_day(at("2026-07-01", 7, 0)), day("2026-07-01"));
        // the clocks change on 8 March and 1 November 2026, 14 March and 7 November 2027
        assert_eq!(quota_day(at("2026-03-08", 7, 30)), day("2026-03-07"));
        assert_eq!(quota_day(at("2026-03-09", 7, 30)), day("2026-03-09"));
        assert_eq!(quota_day(at("2026-11-01", 7, 30)), day("2026-11-01"));
        assert_eq!(quota_day(at("2026-11-02", 7, 30)), day("2026-11-01"));
        assert_eq!(quota_day(at("2027-03-14", 7, 30)), day("2027-03-13"));
        assert_eq!(quota_day(at("2027-03-15", 7, 30)), day("2027-03-15"));
        assert_eq!(quota_day(at("2027-11-07", 7, 30)), day("2027-11-07"));
        assert_eq!(quota_day(at("2027-11-08", 7, 30)), day("2027-11-07"));
    }

    #[test]
    fn inspection_budget() {
        let store = crate::gsc::Store::memory();
        let p = "sc-domain:demo.test";
        store
            .with(|c| {
                // the rounds take their share, a little at a time, and then nothing
                assert_eq!(reserve(c, p, 100, 1_000, false)?, (1_000, 1_500));
                assert_eq!(reserve(c, p, 100, 600, false)?, (500, 500));
                assert_eq!(reserve(c, p, 100, 1, false)?, (0, 0));
                // a list by hand still has the rest of Google's limit: all of it or nothing
                assert_eq!(reserve(c, p, 100, 501, true)?, (0, 500));
                assert_eq!(reserve(c, p, 100, 300, true)?, (300, 500));
                // what a batch never asked is given back
                give_back(c, p, 100, 200)?;
                assert_eq!(reserve(c, p, 100, 400, true)?, (400, 400));
                assert_eq!(reserve(c, p, 100, 1, true)?, (0, 0));
                // another property and the next day are counted apart
                assert_eq!(reserve(c, "https://other.test/", 100, 10, false)?.0, 10);
                assert_eq!(reserve(c, p, 101, 10, false)?.0, 10);
                // after a 429 the rounds wait for the next day; a list by hand may still try
                used_up(c, p, 101)?;
                assert_eq!(reserve(c, p, 101, 10, false)?.0, 0);
                assert_eq!(reserve(c, p, 101, 10, true)?.0, 10);
                assert_eq!(reserve(c, p, 102, 10, false)?.0, 10);
                // a week back is forgotten
                reserve(c, p, 110, 1, false)?;
                let days: i64 = c.query_row("SELECT COUNT(*) FROM inspection_quota", [], |r| r.get(0))?;
                assert_eq!(days, 1);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn addresses() {
        assert_eq!(path_of("https://pdfmx.com/de/x/", "pdfmx.com"), "/de/x/");
        assert_eq!(path_of("https://www.pdfmx.com/", "pdfmx.com"), "/");
        assert_eq!(path_of("http://pdfmx.com/a/#faq", "pdfmx.com"), "/a/");
        assert_eq!(path_of("https://pdfmx.com", "pdfmx.com"), "/");
        assert_eq!(path_of("https://other.com/a/", "pdfmx.com"), "https://other.com/a/");
    }
}
