//! The daily copies of the admin's own databases (`dbkeep.rs`): how many are kept, and those
//! there are. A site server answers the same at its `/admin/api/backups` (through `proxy.rs`).

use axum::{
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Shared, db, dbkeep, gsc,
    util::{blocking, error, json_ok},
};

const COPIED: [&str; 2] = [db::TABLES.name, gsc::TABLES.name];

/// How many daily copies are kept (`BACKUP_KEEP`, unless chosen in the settings).
pub fn keep(st: &Shared) -> usize {
    st.db.path().map_or(0, |p| dbkeep::keep(p, "BACKUP_KEEP"))
}

fn state(st: &Shared) -> Value {
    let copies = st.db.path().map(|p| dbkeep::copies(p, &COPIED)).unwrap_or_default();
    json!({ "keep": keep(st), "max": dbkeep::KEEP_MAX, "copies": copies })
}

/// `GET /api/backups`.
pub async fn show(State(st): State<Shared>) -> Response {
    match blocking(move || state(&st)).await {
        Ok(v) => json_ok(&v),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct SetIn {
    keep: usize,
}

/// `POST /api/backups` `{ keep }`: from 0 (none are made) to `max`; older ones are removed.
pub async fn set(State(st): State<Shared>, body: Bytes) -> Response {
    let Some(input) = serde_json::from_slice::<SetIn>(&body).ok().filter(|i| i.keep <= dbkeep::KEEP_MAX) else {
        return error(StatusCode::BAD_REQUEST, &format!("число копий: от 0 до {}", dbkeep::KEEP_MAX));
    };
    let done = blocking(move || {
        dbkeep::set_keep(st.db.path().ok_or("the database is not a file")?, input.keep, &COPIED)?;
        Ok::<_, String>(state(&st))
    });
    match done.await {
        Ok(Ok(v)) => json_ok(&v),
        Ok(Err(e)) => {
            eprintln!("backups: {e}");
            error(StatusCode::INTERNAL_SERVER_ERROR, "не удалось сохранить, подробности в журнале админки")
        }
        Err(r) => r,
    }
}
