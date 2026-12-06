//! Small helpers shared by the handlers.

use axum::{
    Json,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn private(mut res: Response) -> Response {
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

pub fn json_ok<T: Serialize>(v: &T) -> Response {
    private(Json(v).into_response())
}

pub fn error(status: StatusCode, message: &str) -> Response {
    private((status, Json(json!({ "error": message }))).into_response())
}

pub fn db_error(e: impl std::fmt::Display) -> Response {
    eprintln!("db error: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "ошибка базы данных админки, подробности в её журнале")
}

/// Runs blocking work (the database) off the async threads.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, Response> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        eprintln!("task error: {e}");
        error(StatusCode::INTERNAL_SERVER_ERROR, "внутренняя ошибка")
    })
}

pub fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|e| error(StatusCode::BAD_REQUEST, &format!("непонятный запрос: {e}")))
}

/// `Origin` (or, without it, `Referer`) names this request's own host: the request comes from
/// the admin's page, not from another site in a signed-in browser.
pub fn same_origin(headers: &HeaderMap) -> bool {
    let authority = |v: &str| -> Option<String> {
        let rest = v.split_once("://")?.1;
        Some(rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase())
    };
    let source = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .filter(|v| *v != "null")
        .or_else(|| headers.get(header::REFERER).and_then(|v| v.to_str().ok()))
        .and_then(authority);
    let Some(source) = source else { return false };
    [header::HOST.as_str(), "x-forwarded-host"].iter().any(|h| {
        headers
            .get(*h)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(',').next().unwrap_or("").trim().to_ascii_lowercase())
            .is_some_and(|host| !host.is_empty() && host == source)
    })
}

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// RFC 3339 for now, e.g. `2026-12-04T12:34:56Z`.
pub fn now_rfc3339() -> String {
    rfc3339(now_secs())
}

pub fn rfc3339(s: i64) -> String {
    let z = s.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let t = s.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t / 60 % 60, t % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        assert_eq!(super::rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::rfc3339(1_796_419_800), "2026-12-04T21:30:00Z");
    }
}
