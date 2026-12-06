//! Loading Search Console data: each site's days since the last load (Google's last three days
//! change for a while, so they are loaded again), back to the 16 months Google keeps; the
//! site's sitemaps as Google read them; and Google's word on each page's indexing.
//!
//! Database work runs off the async threads (`store`); a load or an inspection marks itself
//! running for as long as it lives (`Job`), whatever way it ends.

use std::collections::{BTreeSet, HashMap};

use axum::http::Method;
use futures_util::{StreamExt, stream};
use rusqlite::params;
use serde_json::{Value, json};

use super::{Job, SiteRow, all_keys, all_sites, countries, date_of, day_of, google::Google, read_site, save_info, set_property_row, store, today};
use crate::{Shared, servers, util::now_secs};

/// Google keeps 16 months.
const KEEP_DAYS: i64 = 486;
/// Days loaded again each time: Google's newest data is not final.
const REFRESH_DAYS: i64 = 4;
/// Rows per request (Google's most).
const PAGE_ROWS: usize = 25_000;
/// Pages asked about again after a week.
const INSPECT_AGAIN: i64 = 7 * 86_400;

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
        if r.synced.is_none_or(|t| now_secs() - t > 6 * 3600) {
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

/// What the site has, from its server: languages, every page address, titles, articles.
async fn refresh(st: &Shared, row: &mut SiteRow) -> Result<(), String> {
    let (server, id) = row.site.split_once('/').ok_or("неверный ключ сайта")?;
    let server = servers::find(st, server.parse().map_err(|_| "неверный ключ сайта")?).await.map_err(|_| "сервер сайта больше не подключён к админке".to_owned())?;
    let sites = servers::sites_of(st, &server).await?;
    let site = sites.as_array().into_iter().flatten().find(|s| s["manifest"]["id"] == id).ok_or("у сервера больше нет этого сайта")?;
    let m = &site["manifest"];
    if let Some(o) = m["origin"].as_str().filter(|o| !o.is_empty()) {
        row.origin = o.trim_end_matches('/').to_owned();
    }
    row.langs = m["languages"].as_array().into_iter().flatten().filter_map(|l| l["code"].as_str().map(str::to_owned)).collect();
    row.default_lang = m["defaultLang"].as_str().unwrap_or("").to_owned();
    let mut pages = BTreeSet::new();
    row.titles.clear();
    for p in m["pages"].as_array().into_iter().flatten() {
        if let (Some(route), Some(title)) = (p["route"].as_str(), p["title"].as_str()) {
            row.titles.insert(route.to_owned(), title.to_owned());
        }
        for path in p["paths"].as_object().into_iter().flatten().filter_map(|(_, v)| v.as_str()) {
            pages.insert(path.to_owned());
        }
    }
    // articles, published in some language
    row.articles.clear();
    let host = host_of(&row.origin);
    for n in 1..=20 {
        let (status, _, body) = servers::call(st, &server, Method::GET, &format!("articles?site={id}&per=200&page={n}"), "admin", None).await?;
        if !status.is_success() {
            break;
        }
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let items = v["items"].as_array().cloned().unwrap_or_default();
        for a in &items {
            let Some(aid) = a["id"].as_i64() else { continue };
            for (_, l) in a["langs"].as_object().into_iter().flatten() {
                if l["state"] != "published" {
                    continue;
                }
                let Some(url) = l["url"].as_str() else { continue };
                let path = path_of(url, &host);
                let route = row.split(&path).1;
                row.articles.insert(route.clone(), aid);
                if let Some(t) = a["title"].as_str() {
                    row.titles.entry(route).or_insert_with(|| t.to_owned());
                }
                pages.insert(path);
            }
        }
        if items.len() < 200 || (n as u64) * 200 >= v["total"].as_u64().unwrap_or(0) {
            break;
        }
    }
    row.pages = pages.into_iter().collect();
    Ok(())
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
    let s = site.to_owned();
    let mut row = store(st, move |c| read_site(c, &s)).await?.ok_or("сайт не подключён к Search Console")?;
    // what the site has (when its server answers; else what was known)
    if refresh(st, &mut row).await.is_ok() {
        let r = row.clone();
        let _ = store(st, move |c| save_info(c, &r)).await;
    }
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

/// Asks Google about up to `limit` pages of a site not asked about for a week (Google allows
/// 2000 a day per property).
pub async fn inspect(st: &Shared, site: &str, limit: usize) {
    let key = format!("{site}#index");
    let Some(_job) = Job::start(st, &key, "Спрашиваю Google об индексации") else { return };
    if let Err(e) = inspect_inner(st, site, &key, limit).await {
        eprintln!("search console: {site}: inspection: {e}");
    }
}

/// The coverage a page gets when Google could not answer about it (shown with its reason).
pub const INSPECTION_ERROR: &str = "inspection_error";

async fn inspect_inner(st: &Shared, site: &str, key: &str, limit: usize) -> Result<(), String> {
    let g = st.gsc.google(st).await.ok_or("not connected")?;
    let s = site.to_owned();
    let row = store(st, move |c| read_site(c, &s)).await?.ok_or("no site")?;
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
    if due.is_empty() {
        return Ok(());
    }
    let total = due.len();
    st.gsc.step(key, |p| p.total = total);
    let mut results = stream::iter(due.into_iter().map(|(_, path)| {
        let (g, property, url) = (g.clone(), row.property.clone(), row.url(&path));
        async move { (path, g.inspect(&property, &url).await) }
    }))
    .buffered(4);
    let mut done = 0;
    while let Some((path, res)) = results.next().await {
        let r = match res {
            Ok(r) => r,
            // over the day's quota, or no access to the property: the rest waits for the next round
            Err(e) if matches!(e.status, 0 | 401 | 403 | 429) => return if e.status == 429 { Ok(()) } else { Err(e.message) },
            // this page only (an address Google refuses): noted, and asked again in a week
            Err(e) => json!({ "coverageState": INSPECTION_ERROR, "pageFetchState": e.message }),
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(path_of("https://pdfmx.com/de/x/", "pdfmx.com"), "/de/x/");
        assert_eq!(path_of("https://www.pdfmx.com/", "pdfmx.com"), "/");
        assert_eq!(path_of("http://pdfmx.com/a/#faq", "pdfmx.com"), "/a/");
        assert_eq!(path_of("https://pdfmx.com", "pdfmx.com"), "/");
        assert_eq!(path_of("https://other.com/a/", "pdfmx.com"), "https://other.com/a/");
    }
}
