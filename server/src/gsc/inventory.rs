//! Inventory of canonical addresses from the site's manifest and published articles.
//! Stage the entire snapshot before changing the store. A partial response, including
//! a change in article count or a repeated id during pagination, invalidates the run.

use std::collections::{BTreeSet, HashMap, HashSet};

use axum::http::Method;
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;

use super::{SiteRow, save_info, store};
use crate::{Shared, servers, util::now_secs};

const PER: usize = 200;

#[derive(Deserialize)]
struct Manifest {
    origin: String,
    #[serde(rename = "defaultLang")]
    default_lang: String,
    languages: Vec<Language>,
    pages: Vec<Page>,
    #[serde(default)]
    articles: HashMap<String, Catalogue>,
}

#[derive(Deserialize)]
struct Language {
    code: String,
}

#[derive(Deserialize)]
struct Page {
    route: String,
    title: String,
    paths: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Catalogue {
    index: String,
    #[serde(default)]
    title: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Batch {
    total: usize,
    page: usize,
    per: usize,
    items: Vec<Article>,
}

#[derive(Deserialize)]
struct Article {
    id: i64,
    status: String,
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    langs: HashMap<String, Translation>,
}

#[derive(Deserialize)]
struct Translation {
    state: String,
    url: Option<String>,
}

#[derive(Default)]
struct Inventory {
    row: SiteRow,
    catalogues: HashMap<String, Catalogue>,
    pages: BTreeSet<String>,
    stale: BTreeSet<String>,
    seen: HashSet<i64>,
    expected: Option<usize>,
}

fn valid_path(path: &str) -> bool {
    path.starts_with('/') && !path.starts_with("//") && !path.contains('#')
}

impl Inventory {
    fn new(site: &str, m: Manifest) -> Result<Self, String> {
        let row = SiteRow {
            site: site.to_owned(),
            origin: m.origin.trim_end_matches('/').to_owned(),
            default_lang: m.default_lang,
            langs: m.languages.into_iter().map(|l| l.code).collect(),
            ..Default::default()
        };
        if row.origin.is_empty() || !row.langs.contains(&row.default_lang) {
            return Err("нет адреса сайта или основного языка".into());
        }
        let mut out = Self { row, catalogues: m.articles, ..Default::default() };
        for page in m.pages {
            out.row.titles.insert(page.route, page.title);
            for (lang, path) in page.paths {
                if !valid_path(&path) {
                    return Err("неверный путь страницы в манифесте".into());
                }
                if out.row.langs.contains(&lang) {
                    out.pages.insert(path);
                }
            }
        }
        Ok(out)
    }

    fn append(&mut self, n: usize, batch: Batch) -> Result<bool, String> {
        if batch.page != n
            || batch.per != PER
            || *self.expected.get_or_insert(batch.total) != batch.total
            || batch.items.len() != PER.min(batch.total.saturating_sub(self.seen.len()))
        {
            return Err(format!("неполный или изменившийся список статей, страница {n}"));
        }
        for a in batch.items {
            if !self.seen.insert(a.id) {
                return Err(format!("статья {} повторилась при загрузке", a.id));
            }
            // The state of a *text* is independent of the status of the article.
            match a.status.as_str() {
                // not out yet: a scheduled article goes out by itself later
                "draft" | "scheduled" => continue,
                "published" => {}
                _ => return Err("неизвестное состояние статьи".into()),
            }
            let Some(catalogue) = self.catalogues.get(&a.kind) else {
                if a.langs.values().any(|t| t.url.is_some()) {
                    return Err("тип опубликованной статьи отсутствует в манифесте".into());
                }
                continue;
            };
            if !valid_path(&catalogue.index) {
                return Err("неверный адрес каталога в манифесте".into());
            }
            for lang in &self.row.langs {
                let t = a.langs.get(lang).ok_or("неполные сведения о языках статьи")?;
                match t.state.as_str() {
                    "missing" | "draft" => continue,
                    "published" | "stale" => {}
                    _ => return Err("неизвестное состояние перевода".into()),
                }
                let path = t
                    .url
                    .as_deref()
                    .and_then(|u| u.strip_prefix(&self.row.origin))
                    .filter(|p| valid_path(p))
                    .ok_or_else(|| format!("нет публичного адреса статьи {} ({lang})", a.id))?;
                let (actual, route) = self.row.split(path);
                if actual != *lang {
                    return Err(format!("язык адреса статьи {} не совпадает с {lang}", a.id));
                }
                self.row.articles.insert(route.clone(), a.id);
                if let Some(title) = &a.title {
                    self.row.titles.entry(route).or_insert_with(|| title.clone());
                }
                self.pages.insert(path.to_owned());
                if t.state == "stale" {
                    self.stale.insert(path.to_owned());
                }
                // Match sitemap_lists: only the first page, only languages with their
                // own articles. A catalogue that falls back to another language is noindex.
                let index = &catalogue.index;
                let list = if *lang == self.row.default_lang { index.clone() } else { format!("/{lang}{index}") };
                if self.pages.insert(list)
                    && let Some(title) = catalogue.title.get(&self.row.default_lang)
                {
                    self.row.titles.entry(index.clone()).or_insert_with(|| title.clone());
                }
            }
        }
        Ok(self.seen.len() == batch.total)
    }
}

async fn collect(st: &Shared, key: &str) -> Result<Inventory, String> {
    let (server, id) = key.split_once('/').ok_or("неверный ключ сайта")?;
    let server =
        servers::find(st, server.parse().map_err(|_| "неверный ключ сайта")?).await.map_err(|_| "сервер сайта больше не подключён к админке".to_owned())?;
    let mut sites = servers::sites_of(st, &server).await?;
    let site = sites.as_array_mut().into_iter().flatten().find(|s| s["manifest"]["id"] == id).ok_or("у сервера больше нет этого сайта")?;
    let manifest = serde_json::from_value(site["manifest"].take()).map_err(|_| "неполный манифест сайта")?;
    let mut out = Inventory::new(key, manifest)?;
    if let Some(counts) = site["articles"].as_object() {
        out.expected = Some(counts.values().filter_map(|v| v["published"].as_u64()).sum::<u64>() as usize);
    }
    let id = percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC).to_string();
    let mut n = 1;
    loop {
        let path = format!("articles?site={id}&status=published&per={PER}&page={n}");
        let (status, _, body) = servers::call(st, &server, Method::GET, &path, "admin", None).await?;
        if !status.is_success() {
            return Err(format!("сервер вернул {status} при загрузке статей, страница {n}"));
        }
        let batch = serde_json::from_slice(&body).map_err(|_| format!("неверный ответ при загрузке статей, страница {n}"))?;
        if out.append(n, batch)? {
            out.row.pages = std::mem::take(&mut out.pages).into_iter().collect();
            return Ok(out);
        }
        n += 1;
    }
}

pub async fn refresh_inventory(st: &Shared, site: &str) -> Result<(), String> {
    let key = site.to_owned();
    let result = collect(st, site).await;
    let err = result.as_ref().err().cloned();
    store(st, move |c| {
        let tx = c.transaction()?;
        match result {
            Ok(inv) => {
                if save_info(&tx, &inv.row)? != 1 {
                    return Err(rusqlite::Error::QueryReturnedNoRows);
                }
                tx.execute(
                    "INSERT INTO index_status (site, inventory_at, stale_translations) VALUES (?1, ?2, ?3)
                     ON CONFLICT(site) DO UPDATE SET inventory_at = ?2, stale_translations = ?3, inventory_error = NULL",
                    params![key, now_secs(), json!(inv.stale).to_string()],
                )?;
            }
            Err(e) => {
                tx.execute(
                    "INSERT INTO index_status (site, inventory_error) VALUES (?1, ?2) ON CONFLICT(site) DO UPDATE SET inventory_error = ?2",
                    params![key, e],
                )?;
            }
        }
        tx.commit()
    })
    .await?;
    st.gsc.changed();
    err.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inventory() -> Inventory {
        let manifest = serde_json::from_value(json!({
            "origin": "https://demo.test", "defaultLang": "en",
            "languages": [{"code":"en"}, {"code":"de"}, {"code":"fr"}],
            "articles": {"guide":{"index":"/guides/"}},
            "pages": [{"title":"Home","route":"/","paths":{"en":"/"}}]
        }))
        .unwrap();
        Inventory::new("1/demo", manifest).unwrap()
    }

    fn article(id: i64) -> Article {
        serde_json::from_value(json!({
            "id": id, "type":"guide", "status":"published", "langs":{
                "en":{"state":"published","url":format!("https://demo.test/guides/{id}/")},
                "de":{"state":"stale","url":format!("https://demo.test/de/guides/{id}/")},
                "fr":{"state":"missing"}
            }
        }))
        .unwrap()
    }

    #[test]
    fn public_addresses_past_four_thousand() {
        let mut inv = inventory();
        for n in 1..=21 {
            let from = (n - 1) * PER;
            let items = (from..(from + PER).min(4001)).map(|id| article(id as i64)).collect();
            assert_eq!(inv.append(n, Batch { total: 4001, page: n, per: PER, items }).unwrap(), n == 21);
        }
        assert_eq!(inv.pages.len(), 4001 * 2 + 3);
        assert!(inv.pages.contains("/guides/") && inv.pages.contains("/de/guides/"));
        assert!(!inv.pages.contains("/fr/guides/"));
        assert!(inv.pages.contains("/de/guides/4000/") && inv.stale.contains("/de/guides/4000/"));
    }

    #[test]
    fn draft_with_a_fresh_text_and_an_old_url_is_private() {
        let mut inv = inventory();
        let mut draft = article(1);
        draft.status = "draft".into();
        assert!(inv.append(1, Batch { total: 1, page: 1, per: PER, items: vec![draft] }).unwrap());
        assert_eq!(inv.pages.len(), 1);
        assert!(inv.row.articles.is_empty() && inv.stale.is_empty());
    }

    #[test]
    fn truncated_duplicate_and_malformed_batches_fail() {
        let batch = |items| Batch { total: 2, page: 1, per: PER, items };
        assert!(inventory().append(1, batch(vec![article(1)])).is_err());
        assert!(inventory().append(1, batch(vec![article(1), article(1)])).is_err());
        let mut invalid = article(2);
        invalid.langs.get_mut("de").unwrap().url = None;
        assert!(inventory().append(1, batch(vec![article(1), invalid])).is_err());
    }
}
