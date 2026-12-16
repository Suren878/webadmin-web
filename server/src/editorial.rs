//! Site-scoped, precomputed editorial plans. Rendering a page never starts an
//! agent or reads the sites' content databases.
use std::{io::{self, Read}, path::Path as FilePath};

use axum::{extract::{Path, State}, http::StatusCode, response::Response};
use serde_json::{Value, json};

use crate::{Shared, util::{blocking, error, json_ok}};

fn read_plan(dir: &FilePath, server: i64, site: &str) -> io::Result<Value> {
    let path = dir.join(format!("{server}-{site}.json"));
    let file = std::fs::File::open(path)?;
    let limit = 1024 * 1024;
    let mut bytes = vec![];
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit as usize {
        return Err(io::Error::other("plan too large"));
    }
    let plan: Value = serde_json::from_slice(&bytes)?;
    if plan["server"] != server || plan["site"] != site || plan["available"] != true
        || !plan["metrics"].is_object() || !plan["tasks"].is_array() || !plan["agents"].is_array()
    {
        return Err(io::Error::other("invalid plan or wrong site"));
    }
    Ok(plan)
}

pub async fn show(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    if server < 1 || site.is_empty() || site.len() > 128 || !site.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return error(StatusCode::BAD_REQUEST, "Неверный адрес проекта");
    }
    let result = blocking(move || {
        let path = st.db.with(|conn| Ok(conn.path().map(|p| FilePath::new(p).with_file_name("editorial"))))
            .map_err(io::Error::other)?.ok_or(io::ErrorKind::NotFound)?;
        read_plan(&path, server, &site)
    }).await;
    match result {
        Err(r) => r,
        Ok(Ok(plan)) => json_ok(&plan),
        Ok(Err(e)) if e.kind() == io::ErrorKind::NotFound => json_ok(&json!({"available": false})),
        Ok(Err(e)) => {
            eprintln!("editorial plan: {e}");
            error(StatusCode::INTERNAL_SERVER_ERROR, "Не удалось прочитать план работ")
        }
    }
}
