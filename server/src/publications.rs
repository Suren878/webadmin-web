//! Release dates for individually reviewed drafts. A date sets the article
//! `scheduled` on its site server, which publishes it by itself at that time,
//! and only with the texts that were reviewed: the site refuses the date if a
//! text was saved since the check (`revisions`) and takes the article back to
//! the drafts if one is saved before the date. Cancelling sets it back to
//! `draft` there, and never touches an article that is already out. This module
//! persists decisions, never texts or signed preview links.

use std::{fs, io, path::Path as FilePath, sync::Mutex};

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{Method, StatusCode},
    response::Response,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{StreamExt, stream};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Shared, editorial, servers,
    util::{blocking, error, json_ok, now_secs, parse},
};

static WRITER: Mutex<()> = Mutex::new(());
const LIMIT: usize = 1024 * 1024;
const PAGE: usize = 6;
const LAST_SECOND: i64 = 253_402_300_799; // 9999-12-31T23:59:59Z

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Queue {
    server: i64,
    site: String,
    revision: u64,
    items: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    article: i64,
    at: i64, // Unix seconds
    version: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Change {
    Schedule {
        article: i64,
        revision: u64,
        at: i64,
        version: String,
        reviewed: bool,
    },
    Cancel {
        article: i64,
        revision: u64,
    },
}

fn conflict() -> Response {
    error(StatusCode::CONFLICT, "Очередь уже изменилась. Обновите список.")
}

fn changed() -> Response {
    error(StatusCode::CONFLICT, "Черновик изменился. Проверьте новую версию.")
}

impl Queue {
    fn lookup(&self, id: i64) -> Option<&Entry> {
        self.items.iter().find(|e| e.article == id)
    }

    /// Whether the change fits the queue as it is; checked before the site is asked, and again
    /// under the write lock.
    fn admits(&self, change: &Change) -> Result<(), Response> {
        let revision = match change {
            Change::Schedule { revision, .. } | Change::Cancel { revision, .. } => *revision,
        };
        if self.revision != revision {
            return Err(conflict());
        }
        revision.checked_add(1).ok_or_else(conflict)?;
        match change {
            Change::Schedule { article, at, reviewed, .. } => {
                if !reviewed || *at <= now_secs() || *at > LAST_SECOND {
                    return Err(error(StatusCode::BAD_REQUEST, "Проверьте текст и выберите время в будущем."));
                }
                if self.lookup(*article).is_some() {
                    return Err(error(StatusCode::CONFLICT, "Статья уже в очереди. Сначала отмените прежнюю дату."));
                }
            }
            Change::Cancel { article, .. } => {
                self.lookup(*article).ok_or_else(conflict)?;
            }
        }
        Ok(())
    }

    fn apply(&mut self, change: Change) -> Result<(), Response> {
        self.admits(&change)?;
        match change {
            Change::Schedule { article, at, version, .. } => {
                self.items.push(Entry { article, at, version });
                self.items.sort_by_key(|e| e.at);
            }
            Change::Cancel { article, .. } => {
                self.items.retain(|e| e.article != article);
            }
        }
        self.revision += 1;
        Ok(())
    }
}

fn storage_error(e: impl std::fmt::Display) -> Response {
    eprintln!("publication queue: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "Не удалось обработать очередь публикаций.")
}

// Check the plan on each read and again under the write lock after fetching
// the draft. No lock is held across an HTTP call.
// `dating`: a new date is about to be asked for (checked before the draft is fetched).
async fn queue(st: &Shared, server: i64, site: &str, change: Option<Change>, dating: bool) -> Result<Queue, Response> {
    if server < 1 || site.is_empty() || site.len() > 128 || !site.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return Err(error(StatusCode::BAD_REQUEST, "Неверный адрес проекта"));
    }
    let st = st.clone();
    let site = site.to_owned();
    blocking(move || {
        let _guard = change.as_ref().map(|_| WRITER.lock().unwrap_or_else(|e| e.into_inner()));
        let root = st
            .db
            .with(|conn| Ok(conn.path().map(|p| FilePath::new(p).with_file_name("editorial"))))
            .map_err(storage_error)?
            .ok_or_else(|| storage_error("missing database path"))?;
        let file = format!("{server}-{site}.json");
        let inactive = || error(StatusCode::NOT_FOUND, "Для проекта не подключён план публикаций.");
        let plan = match editorial::read(&root.join(&file), LIMIT) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
            v => v.map_err(storage_error)?,
        };
        if plan["server"] != server || plan["site"] != site {
            return Err(inactive());
        }
        // a switched-off plan takes no new dates, but what is queued can still be seen and cancelled
        let active = plan["available"] == true && plan["strategyEnabled"] == true && plan["automation"].as_object().is_some_and(|p| !p.is_empty());
        if !active && (dating || matches!(change, Some(Change::Schedule { .. }))) {
            return Err(inactive());
        }
        let dir = root.join("publications");
        let path = dir.join(file);
        if dir.is_symlink() || path.is_symlink() {
            return Err(storage_error("unexpected symlink"));
        }
        let mut q: Queue = match editorial::read(&path, LIMIT) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !active => return Err(inactive()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Queue {
                server,
                site: site.clone(),
                revision: 0,
                items: vec![],
            },
            v => serde_json::from_value(v.map_err(storage_error)?).map_err(storage_error)?,
        };
        if q.server != server || q.site != site {
            return Err(storage_error("wrong project"));
        }
        let mut ids = std::collections::HashSet::new();
        if q.items
            .iter()
            .any(|e| e.article < 1 || !ids.insert(e.article) || !(1..=LAST_SECOND).contains(&e.at) || e.version.len() != 43)
        {
            return Err(storage_error("invalid entry"));
        }
        if let Some(c) = change {
            q.apply(c)?;
            fs::create_dir_all(&dir).map_err(storage_error)?;
            editorial::replace(&path, &json!(q)).map_err(storage_error)?;
        }
        Ok(q)
    })
    .await?
}

fn missing() -> Response {
    error(StatusCode::NOT_FOUND, "Статья не найдена в этом проекте.")
}

fn unavailable() -> Response {
    error(StatusCode::BAD_GATEWAY, "Не удалось проверить статью на сервере сайта.")
}

fn not_cancelled() -> Response {
    error(StatusCode::BAD_GATEWAY, "Сайт не ответил, публикация на нём не отменена. Попробуйте ещё раз.")
}

/// `POST articles/{id}/status` on the site; its answer's status, `None` without an answer.
async fn set_status(st: &Shared, s: &servers::Server, id: i64, body: Value) -> Option<StatusCode> {
    let body = Bytes::from(body.to_string());
    match servers::call(st, s, Method::POST, &format!("articles/{id}/status"), "editorial", Some(body)).await {
        Ok((code, ..)) => Some(code),
        Err(e) => {
            eprintln!("publication queue: article {id}: {e}");
            None
        }
    }
}

/// Back to the drafts on the site, if it is still scheduled there (`from`: never an article
/// that is already out).
async fn unschedule(st: &Shared, s: &servers::Server, id: i64) -> Option<StatusCode> {
    set_status(st, s, id, json!({"status": "draft", "from": "scheduled"})).await
}

async fn article(st: &Shared, s: &servers::Server, site: &str, id: i64) -> Result<Value, Response> {
    if id < 1 {
        return Err(missing());
    }
    let data = match servers::call(st, s, Method::GET, &format!("articles/{id}"), "editorial", None).await {
        Ok((code, _, bytes)) if code.is_success() => bytes,
        Ok((StatusCode::NOT_FOUND, _, _)) => return Err(missing()),
        _ => return Err(unavailable()),
    };
    let mut v: Value = serde_json::from_slice(&data).map_err(|_| unavailable())?;
    let a = &v["article"];
    if a["site"] != site || a["id"] != id {
        return Err(missing());
    }
    let source = v["sourceLang"].as_str().ok_or_else(unavailable)?;
    let texts = v["texts"].as_object().ok_or_else(unavailable)?;
    if !matches!(a["status"].as_str(), Some("draft" | "scheduled" | "published"))
        || !["type", "slug", "created"].iter().all(|k| a[k].as_str().is_some_and(|s| !s.is_empty()))
        || !texts.contains_key(source)
        || !v["revisions"].is_u64()
        || !texts.iter().all(|(lang, t)| {
            t["lang"] == *lang
                && t["version"].is_u64()
                && t["faq_items"]
                    .as_array()
                    .is_some_and(|items| items.iter().all(|i| i["q"].is_string() && i["a"].is_string()))
                && ["title", "body", "description", "lead", "h1"].iter().all(|k| t[k].is_string())
        })
    {
        return Err(unavailable());
    }
    // Status, release time and first publication time change on release. Compare the
    // content separately so a different version published by hand is never marked done.
    let mut meta = a.clone();
    if let Some(fields) = meta.as_object_mut() {
        fields.remove("status");
        fields.remove("published");
        fields.remove("publish_at");
    }
    let bytes = serde_json::to_vec(&(s.id, &s.url, meta, source, texts, &v["revisions"])).map_err(|_| unavailable())?;
    let version = URL_SAFE_NO_PAD.encode(digest(&SHA256, &bytes));
    let mut out = json!({"article": id, "title": texts[source]["title"], "source": source, "version": version,
        "slug": a["slug"], "type": a["type"], "tool": a["tool"], "status": a["status"], "publishAt": a["publish_at"],
        "revisions": v["revisions"]});
    // Return only editor fields. In particular, omit expiring signed previews.
    for text in v["texts"].as_object_mut().unwrap().values_mut() {
        text.as_object_mut().unwrap().retain(|k, _| {
            matches!(
                k.as_str(),
                "version" | "title" | "description" | "h1" | "lead" | "keywords" | "body" | "faq_items"
            )
        });
    }
    out["texts"] = v["texts"].take();
    Ok(out)
}

/// A draft not yet released; with `expected` (it is queued with that version) it may already be
/// scheduled on the site.
fn check_draft(data: &Value, expected: Option<&str>) -> Result<(), Response> {
    match data["status"].as_str() {
        Some("draft") => {}
        Some("scheduled") if expected.is_some() => {}
        Some("scheduled") => return Err(error(StatusCode::CONFLICT, "Статья уже запланирована на сайте.")),
        _ => return Err(error(StatusCode::CONFLICT, "Статья уже опубликована.")),
    }
    if expected.is_some_and(|version| data["version"] != version) {
        return Err(changed());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    page: Option<usize>,
    article: Option<i64>,
}

async fn get(st: Shared, server: i64, site: String, view: View) -> Result<Response, Response> {
    let q = queue(&st, server, &site, None, false).await?;
    let s = servers::find(&st, server).await?;
    if let Some(id) = view.article {
        let mut data = article(&st, &s, &site, id).await?;
        // An editor may have cancelled while the site was answering.
        if queue(&st, server, &site, None, false).await?.revision != q.revision {
            return Err(conflict());
        }
        let queued = q.lookup(id);
        check_draft(&data, queued.map(|e| e.version.as_str()))?;
        data["at"] = json!(queued.map(|e| e.at));
        data["revision"] = json!(q.revision);
        return Ok(json_ok(&data));
    }
    // Current status, even for articles published manually outside this view.
    // Only fetch the visible page and bound concurrent requests to the site.
    let pages = q.items.len().div_ceil(PAGE).max(1);
    let page = view.page.unwrap_or(1).clamp(1, pages);
    let total = q.items.len();
    let (state, server, project) = (&st, &s, site.as_str());
    let items = stream::iter(q.items.into_iter().skip((page - 1) * PAGE).take(PAGE))
        .map(|e| async move {
            let mut item = json!({"article": e.article, "at": e.at});
            let status = match article(state, server, project, e.article).await {
                Err(r) if r.status() == StatusCode::NOT_FOUND => "missing",
                Err(_) => "unavailable",
                Ok(data) => {
                    item["title"] = data["title"].clone();
                    match (data["status"].as_str(), data["version"] == e.version) {
                        (Some("published"), true) => "published",
                        (Some("published"), false) => "different",
                        (_, false) => "changed",
                        // the site publishes it by itself; past the date it has not yet
                        (Some("scheduled"), true) if e.at <= now_secs() => "due",
                        (Some("scheduled"), true) => "scheduled",
                        // a draft on the site: its date was taken back there, or it was queued
                        // before the sites published by themselves
                        _ => "unscheduled",
                    }
                }
            };
            item["status"] = json!(status);
            item
        })
        .buffered(3)
        .collect::<Vec<_>>()
        .await;
    Ok(json_ok(
        &json!({"revision": q.revision, "page": page, "pages": pages, "total": total, "items": items}),
    ))
}

pub async fn show(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, Query(view): Query<View>) -> Response {
    get(st, server, site, view).await.unwrap_or_else(|r| r)
}

async fn update(st: Shared, server: i64, site: String, body: Bytes) -> Result<Response, Response> {
    let change: Change = parse(&body)?;
    match &change {
        Change::Schedule { article: id, version, at, .. } => {
            let (id, at) = (*id, *at);
            queue(&st, server, &site, None, true).await?.admits(&change)?;
            let s = servers::find(&st, server).await?;
            let data = article(&st, &s, &site, id).await?;
            check_draft(&data, None)?;
            if data["version"] != version.as_str() {
                return Err(changed());
            }
            // the site publishes it by itself at `at`, with the texts that were checked only
            let body = json!({"status": "scheduled", "publish_at": at, "revisions": data["revisions"], "from": "draft"});
            match set_status(&st, &s, id, body).await {
                Some(code) if code.is_success() => {}
                Some(StatusCode::CONFLICT) => return Err(changed()),
                Some(StatusCode::NOT_FOUND) => return Err(missing()),
                Some(StatusCode::BAD_REQUEST) => {
                    return Err(error(StatusCode::BAD_GATEWAY, "Сервер сайта не умеет откладывать публикацию: обновите его."));
                }
                _ => return Err(error(StatusCode::BAD_GATEWAY, "Не удалось запланировать статью на сервере сайта.")),
            }
            match queue(&st, server, &site, Some(change), false).await {
                Ok(q) => Ok(json_ok(&json!({"revision": q.revision}))),
                Err(r) => {
                    // the queue changed meanwhile: the site must not publish what it does not list.
                    // Taken back, or not scheduled any more (409, 404): the queue's answer. Else
                    // the person must know the article will still go out, and when.
                    match unschedule(&st, &s, id).await {
                        Some(code) if code.is_success() || code == StatusCode::CONFLICT || code == StatusCode::NOT_FOUND => Err(r),
                        _ => Err(error(
                            StatusCode::BAD_GATEWAY,
                            &format!(
                                "Очередь изменилась, пока статья {id} ставилась в расписание, а снять её с расписания на сервере сайта не удалось: \
                                 она выйдет {} (UTC). Снимите её с публикации в статье или повторите позже.",
                                crate::util::rfc3339(at).replace('T', " ").trim_end_matches('Z')
                            ),
                        )),
                    }
                }
            }
        }
        Change::Cancel { article: id, .. } => {
            let id = *id;
            queue(&st, server, &site, None, false).await?.admits(&change)?;
            // A date only taken off the list would still go out: the site goes first. A server
            // removed from the admin has nothing left to cancel.
            let s = match servers::find(&st, server).await {
                Ok(s) => Some(s),
                Err(r) if r.status() == StatusCode::NOT_FOUND => None,
                Err(r) => return Err(r),
            };
            if let Some(s) = s {
                match article(&st, &s, &site, id).await {
                    // only what is scheduled there: an older site server ignores `from`
                    Ok(data) if data["status"] == "scheduled" => match unschedule(&st, &s, id).await {
                        // 409: no longer scheduled there (out already, or a draft)
                        Some(code) if code.is_success() || code == StatusCode::CONFLICT || code == StatusCode::NOT_FOUND => {}
                        _ => return Err(not_cancelled()),
                    },
                    Ok(_) => {}
                    Err(r) if r.status() == StatusCode::NOT_FOUND => {}
                    Err(_) => return Err(not_cancelled()),
                }
            }
            let q = queue(&st, server, &site, Some(change), false).await?;
            Ok(json_ok(&json!({"revision": q.revision})))
        }
    }
}

pub async fn edit(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>, body: Bytes) -> Response {
    update(st, server, site, body).await.unwrap_or_else(|r| r)
}

#[cfg(test)]
#[path = "publications_tests.rs"]
mod tests;
