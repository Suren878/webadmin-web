//! The site servers the admin manages. Each is an address and the `ADMIN_API_KEY` it was started
//! with; the admin calls its `/admin/api/*` with that key. Keys are kept here and never sent to
//! the browser.

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{Method, StatusCode},
    response::Response,
};
use futures_util::future::join_all;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Shared,
    util::{blocking, db_error, error, json_ok, now_rfc3339, parse},
};

#[derive(Clone, Debug)]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub key: String,
}

pub fn all(c: &rusqlite::Connection) -> rusqlite::Result<Vec<Server>> {
    let mut q = c.prepare("SELECT id, name, url, key FROM servers ORDER BY id")?;
    q.query_map([], |r| Ok(Server { id: r.get(0)?, name: r.get(1)?, url: r.get(2)?, key: r.get(3)? }))?.collect()
}

pub async fn find(st: &Shared, id: i64) -> Result<Server, Response> {
    let st2 = st.clone();
    match blocking(move || {
        st2.db.with(|c| c.query_row("SELECT id, name, url, key FROM servers WHERE id = ?1", [id], |r| Ok(Server { id: r.get(0)?, name: r.get(1)?, url: r.get(2)?, key: r.get(3)? })).optional())
    })
    .await?
    {
        Ok(Some(s)) => Ok(s),
        Ok(None) => Err(error(StatusCode::NOT_FOUND, "такого сервера нет (возможно, его уже убрали)")),
        Err(e) => Err(db_error(e)),
    }
}

/// `https://Example.com/` → `https://example.com`; only an origin (scheme, host, port).
pub fn clean_url(raw: &str) -> Result<String, &'static str> {
    let raw = raw.trim().trim_end_matches('/');
    let (scheme, rest) = raw.split_once("://").ok_or("адрес начинается с https:// (или http:// на своём компьютере)")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err("адрес начинается с https:// (или http:// на своём компьютере)");
    }
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ']) {
        return Err("нужен только адрес сервера, без пути: https://tools.example.com");
    }
    Ok(format!("{scheme}://{}", rest.to_ascii_lowercase()))
}

fn host_port(url: &str) -> (String, String, Option<String>) {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || rest.starts_with('[') => (h.to_owned(), Some(p.to_owned())),
        _ => (rest.to_owned(), None),
    };
    (scheme.to_owned(), host, port)
}

pub fn is_local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.starts_with("127.") || host == "[::1]" || host == "0.0.0.0"
}

/// Where a site of a server is seen in the browser: on its own domain, or, for a server on this
/// computer, `http://<site>.localhost:<port>`.
pub fn site_base(server_url: &str, site_host: &str) -> String {
    if site_host.is_empty() {
        return server_url.to_owned();
    }
    let (scheme, host, port) = host_port(server_url);
    if host == site_host || host.strip_prefix("www.") == Some(site_host) {
        return server_url.to_owned();
    }
    if is_local(&host) && (site_host == "localhost" || site_host.ends_with(".localhost")) {
        return match port {
            Some(p) => format!("{scheme}://{site_host}:{p}"),
            None => format!("{scheme}://{site_host}"),
        };
    }
    format!("https://{site_host}")
}

/// A call to a server's admin API: `path` after `/admin/api/`, with the query. The answer's
/// status and body, or why there is none.
pub async fn call(st: &Shared, s: &Server, method: Method, path: &str, person: &str, body: Option<Bytes>) -> Result<(StatusCode, Option<String>, Bytes), String> {
    let url = format!("{}/admin/api/{path}", s.url);
    // the key goes to the server's admin API and nowhere else
    match reqwest::Url::parse(&url) {
        Ok(u) if u.path().starts_with("/admin/api/") => {}
        _ => return Err("неверный адрес".to_owned()),
    }
    let user = percent_encoding::utf8_percent_encode(person, percent_encoding::NON_ALPHANUMERIC).to_string();
    let mut req = st.http.request(method, &url).bearer_auth(&s.key).header("x-admin-user", user).header("accept", "application/json");
    if let Some(b) = body.filter(|b| !b.is_empty()) {
        req = req.header("content-type", "application/json").body(b);
    }
    let res = req.send().await.map_err(|e| {
        if e.is_timeout() {
            format!("сервер «{}» не ответил вовремя", s.name)
        } else if e.is_connect() {
            format!("сервер «{}» не отвечает ({})", s.name, s.url)
        } else {
            format!("сервер «{}»: {e}", s.name)
        }
    })?;
    let status = StatusCode::from_u16(res.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let ctype = res.headers().get("content-type").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let bytes = res.bytes().await.map_err(|e| format!("сервер «{}» оборвал ответ: {e}", s.name))?;
    Ok((status, ctype, bytes))
}

/// What a failed check means, in words.
fn why(status: StatusCode, s: &Server) -> String {
    match status.as_u16() {
        401 => "сервер не принял ключ: проверьте ADMIN_API_KEY".to_owned(),
        404 => format!("по адресу {} нет API админки: на сервере не задан ADMIN_API_KEY, или это не сервер сайтов", s.url),
        301 | 302 | 307 | 308 => "сервер отвечает перенаправлением: укажите точный адрес (https://…)".to_owned(),
        c => format!("сервер ответил {c}"),
    }
}

/// The server's sites, or why they could not be read.
pub async fn sites_of(st: &Shared, s: &Server) -> Result<Value, String> {
    let (status, _, body) = call(st, s, Method::GET, "sites", "admin", None).await?;
    if !status.is_success() {
        return Err(why(status, s));
    }
    let mut v: Value = serde_json::from_slice(&body).map_err(|_| "сервер прислал не то, что ждали (это сервер сайтов?)".to_owned())?;
    for site in v["sites"].as_array_mut().into_iter().flatten() {
        // anything but an object is not a site
        let Some(o) = site.as_object_mut() else { continue };
        let host = o.get("host").and_then(Value::as_str).unwrap_or("").to_owned();
        o.insert("base".into(), json!(site_base(&s.url, &host)));
    }
    if let Some(list) = v["sites"].as_array_mut() {
        list.retain(Value::is_object);
    }
    Ok(v["sites"].take())
}

/// `GET /api/servers`
pub async fn list(State(st): State<Shared>) -> Response {
    let st2 = st.clone();
    match blocking(move || st2.db.with(|c| all(c))).await {
        Ok(Ok(list)) => json_ok(&json!({ "servers": list.iter().map(|s| json!({ "id": s.id, "name": s.name, "url": s.url })).collect::<Vec<_>>() })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `GET /api/sites` — every server with its sites (asked at the same time).
pub async fn sites(State(st): State<Shared>) -> Response {
    let st2 = st.clone();
    let list = match blocking(move || st2.db.with(|c| all(c))).await {
        Ok(Ok(l)) => l,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    let answers = join_all(list.iter().map(|s| sites_of(&st, s))).await;
    let out: Vec<Value> = list
        .iter()
        .zip(answers)
        .map(|(s, a)| match a {
            Ok(sites) => json!({ "id": s.id, "name": s.name, "url": s.url, "sites": sites }),
            Err(e) => json!({ "id": s.id, "name": s.name, "url": s.url, "sites": [], "error": e }),
        })
        .collect();
    json_ok(&json!({ "servers": out }))
}

#[derive(Deserialize)]
struct ServerIn {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

fn clean_name(n: &str) -> String {
    n.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_owned()
}

/// Checks a server before it is saved: the address answers and takes the key. The sites found.
async fn check(st: &Shared, s: &Server) -> Result<Value, Response> {
    sites_of(st, s).await.map_err(|e| error(StatusCode::BAD_REQUEST, &e))
}

/// `POST /api/servers` `{ name, url, key }` — connects a server (after checking it).
pub async fn add(State(st): State<Shared>, body: Bytes) -> Response {
    let input: ServerIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let url = match clean_url(input.url.as_deref().unwrap_or("")) {
        Ok(u) => u,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let key = input.key.unwrap_or_default().trim().to_owned();
    if key.is_empty() {
        return error(StatusCode::BAD_REQUEST, "нужен ключ API сервера (его ADMIN_API_KEY)");
    }
    let name = clean_name(input.name.as_deref().unwrap_or(""));
    let name = if name.is_empty() { host_port(&url).1 } else { name };
    let mut s = Server { id: 0, name, url, key };
    let sites = match check(&st, &s).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let (st2, s2) = (st.clone(), s.clone());
    match blocking(move || {
        st2.db.with(|c| {
            c.execute("INSERT INTO servers (name, url, key, created) VALUES (?1, ?2, ?3, ?4)", params![s2.name, s2.url, s2.key, now_rfc3339()])?;
            Ok(c.last_insert_rowid())
        })
    })
    .await
    {
        Ok(Ok(id)) => {
            s.id = id;
            json_ok(&json!({ "id": id, "name": s.name, "url": s.url, "sites": sites }))
        }
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `POST /api/servers/{id}` `{ name?, url?, key? }` — a new address or key is checked first.
pub async fn update(State(st): State<Shared>, Path(id): Path<i64>, body: Bytes) -> Response {
    let input: ServerIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let mut s = match find(&st, id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let mut recheck = false;
    if let Some(n) = input.name.as_deref().map(clean_name).filter(|n| !n.is_empty()) {
        s.name = n;
    }
    if let Some(u) = input.url.as_deref().filter(|u| !u.trim().is_empty()) {
        match clean_url(u) {
            Ok(u) => {
                recheck |= u != s.url;
                s.url = u;
            }
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    }
    if let Some(k) = input.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        recheck |= k != s.key;
        s.key = k.to_owned();
    }
    if recheck && let Err(r) = check(&st, &s).await {
        return r;
    }
    let st2 = st.clone();
    let s2 = s.clone();
    match blocking(move || st2.db.with(|c| c.execute("UPDATE servers SET name = ?2, url = ?3, key = ?4 WHERE id = ?1", params![s2.id, s2.name, s2.url, s2.key]))).await {
        Ok(Ok(_)) => json_ok(&json!({ "id": s.id, "name": s.name, "url": s.url })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `DELETE /api/servers/{id}` — the admin forgets the server (the server itself is untouched).
pub async fn remove(State(st): State<Shared>, Path(id): Path<i64>) -> Response {
    let st2 = st.clone();
    match blocking(move || {
        st2.db.with(|c| {
            c.execute("DELETE FROM seo WHERE server = ?1", [id])?;
            c.execute("DELETE FROM seo_changes WHERE server = ?1", [id])?;
            c.execute("DELETE FROM notes WHERE server = ?1", [id])?;
            c.execute("DELETE FROM servers WHERE id = ?1", [id])
        })
    })
    .await
    {
        Ok(Ok(0)) => error(StatusCode::NOT_FOUND, "такого сервера нет"),
        Ok(Ok(_)) => {
            // its sites' search data too
            let st2 = st.clone();
            let _ = blocking(move || st2.gsc.store.with(|c| crate::gsc::forget_server(c, id))).await;
            st.gsc.changed();
            json_ok(&json!({ "ok": true }))
        }
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(clean_url(" https://Tools.example.com/ "), Ok("https://tools.example.com".into()));
        assert_eq!(clean_url("http://localhost:8080"), Ok("http://localhost:8080".into()));
        assert!(clean_url("tools.example.com").is_err());
        assert!(clean_url("ftp://tools.example.com").is_err());
        assert!(clean_url("https://tools.example.com/admin").is_err());
        assert!(clean_url("https://user@tools.example.com").is_err());

        assert_eq!(site_base("https://tools.example.com", "tools.example.com"), "https://tools.example.com");
        assert_eq!(site_base("https://tools.example.com", "photos.example.org"), "https://photos.example.org");
        assert_eq!(site_base("http://localhost:8080", "demo.localhost"), "http://demo.localhost:8080");
        assert_eq!(site_base("http://127.0.0.1:8080", "tools.example.com"), "https://tools.example.com");
        assert_eq!(site_base("http://localhost:8080", ""), "http://localhost:8080");
    }
}
