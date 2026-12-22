//! `/api/s/{server}/{path}` → the server's `/admin/api/{path}`, with its key and the name of who
//! is signed in. The browser never sees the key; the server never sees the browser's cookies.

use axum::{
    body::Bytes,
    extract::{Extension, Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};

use crate::{
    Shared, auth, servers,
    util::{error, private},
};

/// A path under the server's `/admin/api/`: no empty segment and none that means "here" or "up",
/// also when written with `%2e` (which URL parsing turns back into dots).
fn safe_path(p: &str) -> bool {
    let dots = |s: &str| {
        let d = s.to_ascii_lowercase().replace("%2e", ".");
        d == "." || d == ".."
    };
    !p.is_empty() && p.len() <= 300 && !p.split('/').any(|s| s.is_empty() || dots(s)) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./%".contains(&b))
}

/// The copies of a server's databases (`backups`), in any spelling: for admins, and changing
/// how many are kept (it removes copies) with the passkey used lately, as for the admin's own.
fn is_backups(p: &str) -> bool {
    let mut p = p.to_owned();
    while p.contains('%') {
        let d = percent_encoding::percent_decode_str(&p).decode_utf8_lossy().into_owned();
        if d == p {
            break;
        }
        p = d;
    }
    p.split('/').next().is_some_and(|s| s.eq_ignore_ascii_case("backups"))
}

/// `GET|POST|DELETE /api/s/{server}/{*rest}`
pub async fn forward(
    State(st): State<Shared>,
    Path((server, rest)): Path<(i64, String)>,
    Extension(who): Extension<auth::Who>,
    method: Method,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    body: Bytes,
) -> Response {
    if !matches!(method, Method::GET | Method::POST | Method::DELETE) {
        return error(StatusCode::METHOD_NOT_ALLOWED, "только GET, POST и DELETE");
    }
    if !safe_path(&rest) {
        return error(StatusCode::BAD_REQUEST, "неверный адрес");
    }
    if is_backups(&rest) {
        if !who.admin {
            return error(StatusCode::FORBIDDEN, "это может только админ");
        }
        if method != Method::GET && !who.fresh {
            return auth::confirm_needed();
        }
    }
    let s = match servers::find(&st, server).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let path = match query.filter(|q| !q.is_empty()) {
        Some(q) => format!("{rest}?{q}"),
        None => rest,
    };
    let person = {
        let (st2, h2) = (st.clone(), headers.clone());
        tokio::task::spawn_blocking(move || auth::person(&st2, &h2)).await.unwrap_or_else(|_| "admin".into())
    };
    match servers::call(&st, &s, method, &path, &person, Some(body)).await {
        Ok((status, ctype, bytes)) => {
            let mut res = (status, bytes).into_response();
            let ct = ctype.and_then(|c| HeaderValue::from_str(&c).ok()).unwrap_or(HeaderValue::from_static("application/json"));
            res.headers_mut().insert(header::CONTENT_TYPE, ct);
            private(res)
        }
        Err(e) => error(StatusCode::BAD_GATEWAY, &e),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn backups_in_any_spelling() {
        use super::is_backups;
        assert!(is_backups("backups") && is_backups("%62ackups") && is_backups("%2562ackups") && is_backups("Backups/x"));
        assert!(!is_backups("articles/backups") && !is_backups("stats") && !is_backups("50%"));
    }

    #[test]
    fn paths() {
        use super::safe_path;
        assert!(safe_path("articles/12/texts/ru"));
        assert!(safe_path("stats"));
        assert!(!safe_path("../x") && !safe_path("a//b") && !safe_path("") && !safe_path("a b") && !safe_path("a?b"));
        assert!(!safe_path("%2e%2e/%2E%2e/x") && !safe_path("a/%2e/b") && !safe_path(".%2e/x"));
        assert!(safe_path("articles/%2e%2ex"), "dots inside a name are fine");
    }
}
