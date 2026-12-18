//! Requests that no route claimed: article and list pages (from SQLite), then the site's
//! static build (`ServeDir`), then removed paths (`gone`: 301 or 410), then the site's 404.

use std::path::{Component, Path};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use percent_encoding::percent_decode_str;
use tower::ServiceExt;

use crate::{
    Shared,
    articles::{self, Answer, Page},
    manifest::{Manifest, Route},
    sites::Site,
};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const NO_CACHE: &str = "no-cache";
const SHORT: &str = "public, max-age=3600";

pub async fn handler(State(st): State<Shared>, req: Request) -> Response {
    let idx = st.site_index(req.headers());
    let site = &st.sites[idx];
    let path = req.uri().path().to_owned();
    // `//host/…` and `/\host/…` are not this site's addresses, and a redirect built from them
    // (`/x/index.html` → `/x/`) would send the browser to another site
    if is_private(&path) || path.starts_with("//") || path.starts_with("/\\") {
        return not_found_page(site, &path).await;
    }
    let readable = matches!(*req.method(), Method::GET | Method::HEAD);
    // `/x/index.html` → `/x/` (one address per page)
    if readable && let Some(dir) = path.strip_suffix("index.html").filter(|d| d.ends_with('/')) {
        let to = match req.uri().query() {
            Some(q) => format!("{dir}?{q}"),
            None => dir.to_owned(),
        };
        return page_response(&Page::redirect(to));
    }
    let headers = readable.then(|| req.headers().clone());
    let res = serve(&st, idx, req, &path, readable).await;
    // a page a known robot read
    if let Some(h) = headers
        && res.status() == StatusCode::OK
        && res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/html"))
    {
        crate::stats::robot(&st, &h, &path);
    }
    res
}

async fn serve(st: &Shared, idx: usize, req: Request, path: &str, readable: bool) -> Response {
    let site = &st.sites[idx];
    let mut manifest = None;
    if readable {
        let query = req.uri().query().unwrap_or("").to_owned();
        let (st2, p2) = (st.clone(), path.to_owned());
        // the manifest (a file) and the articles (SQLite) are read off the async threads
        let found = tokio::task::spawn_blocking(move || {
            let m = st2.sites[idx].manifest.get().ok()?;
            let answer = articles::answer(&st2, idx, &m, &p2, &query);
            Some((m, answer))
        })
        .await
        .ok()
        .flatten();
        match found {
            Some((_, Answer::Page(page))) => return page_response(&page),
            Some((m, Answer::Pass)) => manifest = Some(m),
            None => {}
        }
    }
    let res = match site.serve_dir.clone().oneshot(req).await {
        Ok(res) => res.map(Body::new),
        Err(never) => match never {},
    };
    if readable && res.status() == StatusCode::NOT_FOUND {
        return gone_or_404(st, idx, path).await;
    }
    finish(site, manifest.as_deref(), path, res).await
}

pub fn page_response(page: &Page) -> Response {
    let mut res = Response::new(Body::from(page.body.clone()));
    *res.status_mut() = StatusCode::from_u16(page.status).unwrap_or(StatusCode::OK);
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(page.content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(page.cache_control));
    if let Some(loc) = page.location.as_deref().and_then(|l| HeaderValue::from_str(l).ok()) {
        h.insert(header::LOCATION, loc);
    }
    res
}

/// A removed article path answers 301 to its redirect, or 410 with the 404 page; anything else 404.
async fn gone_or_404(st: &Shared, idx: usize, path: &str) -> Response {
    let site = &st.sites[idx];
    let (st2, p2) = (st.clone(), path.to_owned());
    let found = tokio::task::spawn_blocking(move || {
        let m = st2.sites[idx].manifest.get().ok()?;
        // `/guides/old` of a removed `/guides/old/`: the address was kept with its slash
        let slashed = matches!(m.route(&p2), Some(Route::Article { canonical: false, .. })).then(|| format!("{p2}/"));
        st2.db
            .with(|c| match (crate::db::gone(c, &m.id, &p2)?, slashed) {
                (None, Some(s)) => crate::db::gone(c, &m.id, &s),
                (found, _) => Ok(found),
            })
            .ok()
            .flatten()
    })
    .await
    .ok()
    .flatten();
    match found {
        Some(Some(to)) => match HeaderValue::from_str(&to) {
            Ok(loc) => {
                (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, loc), (header::CACHE_CONTROL, HeaderValue::from_static(NO_CACHE))])
                    .into_response()
            }
            Err(_) => error_page(site, path, StatusCode::GONE).await,
        },
        Some(None) => error_page(site, path, StatusCode::GONE).await,
        None => not_found_page(site, path).await,
    }
}

/// Paths only the server reads, never served, however they are spelled: `_site.json` and
/// `_search.json` (and their `.br`/`.gz` copies), and anything under a `_shell` folder at any depth (shells live under each
/// language prefix). The check reads the path the way `ServeDir` does (percent-decoded, empty and
/// `.` segments skipped) and ignores case, so `/%5Fshell/`, `//_shell/`, `/./_site.json` and
/// `/_SHELL/` (case-insensitive disks) are caught too.
pub fn is_private(path: &str) -> bool {
    let Ok(decoded) = percent_decode_str(path.trim_start_matches('/')).decode_utf8() else {
        return false; // ServeDir answers 404 to such a path anyway
    };
    Path::new(&*decoded).components().any(|c| match c {
        Component::Normal(name) => {
            let name = name.to_string_lossy().to_ascii_lowercase();
            name == "_shell" || name.starts_with("_site.json") || name.starts_with("_search.json")
        }
        _ => false,
    })
}

async fn finish(site: &Site, m: Option<&Manifest>, path: &str, mut res: Response) -> Response {
    let status = res.status();
    if status == StatusCode::NOT_FOUND {
        return not_found_page(site, path).await;
    }
    if status == StatusCode::TEMPORARY_REDIRECT {
        // ServeDir redirects `/dir` → `/dir/` with 307; the canonical form is permanent.
        *res.status_mut() = StatusCode::MOVED_PERMANENTLY;
        return res;
    }
    if !(status.is_success() || status == StatusCode::NOT_MODIFIED) {
        return res;
    }

    let headers = res.headers_mut();
    if status.is_success() {
        if path.ends_with(".wasm") {
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/wasm"));
        } else if path.ends_with(".mjs") {
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/javascript"));
        } else if let Some(ct) = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok())
            && let Some(with_charset) = utf8_type(ct)
        {
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(with_charset));
        }
    }
    let page = path.ends_with('/')
        || path.ends_with(".html")
        || headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("text/html"));
    // the build's hashed files, and the folders the site says never change under one address
    // (`immutable` in its `_site.json`); a page never, whatever the site lists
    let cache = if path.starts_with("/_app/immutable/") || (!page && m.is_some_and(|m| m.is_immutable(path))) {
        IMMUTABLE
    } else if page {
        NO_CACHE
    } else {
        SHORT
    };
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

/// Text types the build emits as UTF-8 get an explicit charset (Cyrillic etc. must never be mis-decoded).
fn utf8_type(ct: &str) -> Option<&'static str> {
    Some(match ct {
        "text/html" => "text/html; charset=utf-8",
        "text/css" => "text/css; charset=utf-8",
        "text/plain" => "text/plain; charset=utf-8",
        "text/xml" => "text/xml; charset=utf-8",
        "application/xml" => "application/xml; charset=utf-8",
        "application/json" => "application/json; charset=utf-8",
        "application/manifest+json" => "application/manifest+json; charset=utf-8",
        "image/svg+xml" => "image/svg+xml; charset=utf-8",
        _ => return None,
    })
}

/// The site's 404 page with status 404, or a plain-text fallback (see `error_page`).
pub async fn not_found_page(site: &Site, path: &str) -> Response {
    error_page(site, path, StatusCode::NOT_FOUND).await
}

/// The site's 404 page with the given status (404, or 410 for removed articles): its
/// `_shell/404` page in the language of the address (the first segment, when it is one of the
/// site's language prefixes), else in the default language, else the build's `404.html`.
pub async fn error_page(site: &Site, path: &str, status: StatusCode) -> Response {
    match error_html(site, path).await {
        Some(html) => (
            status,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)],
            html,
        )
            .into_response(),
        None => (
            status,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)],
            if status == StatusCode::GONE { "410 Gone" } else { "404 Not Found" },
        )
            .into_response(),
    }
}

async fn error_html(site: &Site, path: &str) -> Option<Vec<u8>> {
    if let Ok(m) = site.manifest.get() {
        let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
        let lang = m.languages.iter().find(|l| l.code != m.default_lang && l.code == first).map_or(m.default_lang.as_str(), |l| l.code.as_str());
        for lang in [lang, m.default_lang.as_str()] {
            if let Ok(html) = tokio::fs::read(crate::manifest::shell_path(&site.dir, &m, lang, "404")).await {
                return Some(html);
            }
        }
    }
    tokio::fs::read(site.dir.join("404.html")).await.ok()
}
