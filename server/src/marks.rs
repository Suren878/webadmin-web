//! Marks on a site's charts: what happened that could move its numbers. From the site's server,
//! what happened to its articles (published, a new translation, a text edited, a new tool block
//! or address); from the SEO checks, a title, description or H1 that changed on a page; and notes
//! people add themselves (an ad started, a page redesigned).

use axum::{
    Extension,
    body::Bytes,
    extract::{Path, Query, State},
    http::{Method, StatusCode},
    response::Response,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::{self, Who},
    servers,
    util::{blocking, db_error, error, json_ok, now_rfc3339, now_secs},
};

#[derive(Deserialize)]
pub struct Range {
    from: Option<i64>,
    to: Option<i64>,
}

/// `GET /api/marks/{server}/{site}?from=&to=` (unix seconds): every mark of the period, oldest first.
pub async fn list(State(st): State<Shared>, Extension(who): Extension<Who>, Path((server, site)): Path<(i64, String)>, Query(r): Query<Range>) -> Response {
    let to = r.to.unwrap_or_else(now_secs);
    let from = r.from.unwrap_or(to - 90 * 86_400);
    let mut marks: Vec<Value> = Vec::new();

    // the site's articles (a server too old to know marks answers 404: none then)
    if let Ok(s) = servers::find(&st, server).await {
        let path = format!("marks?site={}&from={from}&to={to}", percent_encoding::utf8_percent_encode(&site, percent_encoding::NON_ALPHANUMERIC));
        if let Ok((StatusCode::OK, _, body)) = servers::call(&st, &s, Method::GET, &path, "", None).await
            && let Ok(v) = serde_json::from_slice::<Value>(&body)
        {
            marks.extend(v["marks"].as_array().cloned().unwrap_or_default());
        }
    }
    // what the SEO checks saw change, a day at a time
    for c in crate::seo::changes(&st, server, &site).await {
        let t = c.day * 86_400;
        if t >= from - 86_400 && t < to {
            marks.push(json!({ "t": t, "kind": "seo", "field": c.field, "page": c.path, "before": c.before, "after": c.after }));
        }
    }
    // people's notes
    let st2 = st.clone();
    let notes = blocking(move || {
        st2.db.with(|c| {
            let mut q = c.prepare("SELECT id, at, text, author, person FROM notes WHERE server = ?1 AND site = ?2 AND at >= ?3 AND at < ?4 ORDER BY at")?;
            q.query_map(params![server, site, from, to], |r| {
                let person: i64 = r.get(4)?;
                Ok(json!({ "t": r.get::<_, i64>(1)?, "kind": "note", "id": r.get::<_, i64>(0)?, "text": r.get::<_, String>(2)?,
                           "author": r.get::<_, String>(3)?, "mine": person == who.person || who.admin }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
    })
    .await;
    match notes {
        Ok(Ok(n)) => marks.extend(n),
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    }
    marks.sort_by_key(|m| m["t"].as_i64().unwrap_or(0));
    json_ok(&json!({ "marks": marks }))
}

#[derive(Deserialize)]
struct NoteIn {
    at: i64,
    text: String,
}

/// `POST /api/marks/{server}/{site}` `{ at, text }`: a note of one's own on the site's charts.
pub async fn add(State(st): State<Shared>, Extension(who): Extension<Who>, headers: axum::http::HeaderMap, Path((server, site)): Path<(i64, String)>, body: Bytes) -> Response {
    let Ok(input) = serde_json::from_slice::<NoteIn>(&body) else { return error(StatusCode::BAD_REQUEST, "непонятный запрос") };
    let text: String = input.text.chars().filter(|c| !c.is_control()).take(200).collect::<String>().trim().to_owned();
    if text.is_empty() {
        return error(StatusCode::BAD_REQUEST, "что отметить?");
    }
    if input.at < 946_684_800 || input.at > now_secs() + 366 * 86_400 {
        return error(StatusCode::BAD_REQUEST, "неверная дата");
    }
    let author = {
        let (st2, h2) = (st.clone(), headers.clone());
        tokio::task::spawn_blocking(move || auth::person(&st2, &h2)).await.unwrap_or_default()
    };
    let st2 = st.clone();
    let done = blocking(move || {
        st2.db.with(|c| {
            c.execute(
                "INSERT INTO notes (server, site, at, text, author, person, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![server, site, input.at, text, author, who.person, now_rfc3339()],
            )?;
            Ok(c.last_insert_rowid())
        })
    })
    .await;
    match done {
        Ok(Ok(id)) => json_ok(&json!({ "id": id })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `DELETE /api/marks/note/{id}`: one's own note (an admin: anyone's).
pub async fn remove(State(st): State<Shared>, Extension(who): Extension<Who>, Path(id): Path<i64>) -> Response {
    let st2 = st.clone();
    let done = blocking(move || {
        st2.db.with(|c| {
            let Some(person): Option<i64> = c.query_row("SELECT person FROM notes WHERE id = ?1", [id], |r| r.get(0)).optional()? else {
                return Ok(Err(StatusCode::NOT_FOUND));
            };
            if person != who.person && !who.admin {
                return Ok(Err(StatusCode::FORBIDDEN));
            }
            c.execute("DELETE FROM notes WHERE id = ?1", [id])?;
            Ok(Ok(()))
        })
    })
    .await;
    match done {
        Ok(Ok(Ok(()))) => json_ok(&json!({ "ok": true })),
        Ok(Ok(Err(StatusCode::FORBIDDEN))) => error(StatusCode::FORBIDDEN, "чужую отметку может убрать только админ"),
        Ok(Ok(Err(_))) => error(StatusCode::NOT_FOUND, "такой отметки нет"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}
