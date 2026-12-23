//! The sites this server serves, and picking one for a request.

use std::path::{Path, PathBuf};

use axum::http::{HeaderMap, header};
use tower_http::services::ServeDir;

use crate::{
    AppState,
    manifest::{FileCache, Manifest, Shells},
    search::SearchFile,
};

pub struct Site {
    /// Lowercase host without port, e.g. `tools.example.com`. Empty for the `STATIC_DIR` fallback.
    pub host: String,
    pub dir: PathBuf,
    pub serve_dir: ServeDir,
    /// `<dir>/_site.json`, written by the site's build.
    pub manifest: FileCache<Manifest>,
    /// `<dir>/_search.json`: the texts of the build's pages, for `/_api/search`.
    pub search: FileCache<SearchFile>,
    /// `<dir>{prefix}/_shell/{article,list}/index.html`
    pub shells: Shells,
}

impl Site {
    pub fn new(host: &str, dir: &Path) -> Self {
        Self {
            host: host.to_owned(),
            dir: dir.to_owned(),
            serve_dir: ServeDir::new(dir)
                .append_index_html_on_directories(true)
                .precompressed_br()
                .precompressed_gzip(),
            manifest: FileCache::new(dir.join("_site.json"), Manifest::parse),
            search: FileCache::new(dir.join("_search.json"), SearchFile::parse),
            shells: Shells::default(),
        }
    }

    /// Changes whenever `_site.json`, `_search.json` or one of the shells changes (checked by the
    /// cache watcher).
    pub fn fingerprint(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        crate::manifest::stamp(&self.manifest.path).hash(h);
        crate::manifest::stamp(&self.search.path).hash(h);
        if let Ok(m) = self.manifest.get() {
            for l in &m.languages {
                for kind in ["article", "list"] {
                    crate::manifest::stamp(&crate::manifest::shell_path(&self.dir, &m, &l.code, kind)).hash(h);
                }
            }
        }
    }

    pub fn dir_display(&self) -> String {
        std::fs::canonicalize(&self.dir).unwrap_or_else(|_| self.dir.clone()).display().to_string()
    }
}

/// `SITES=tools.example.com=/app/sites/tools,photos.example.org=/app/sites/photos` → `[(host, dir)]`, in order.
pub fn parse_sites(raw: &str) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let Some((host, dir)) = item.split_once('=') else {
            return Err(format!("invalid SITES entry {item:?}: expected host=dir"));
        };
        let (host, dir) = (normalize_host(host), dir.trim());
        if host.is_empty() || dir.is_empty() {
            return Err(format!("invalid SITES entry {item:?}: expected host=dir"));
        }
        if out.iter().any(|(h, _)| *h == host) {
            return Err(format!("SITES lists {host} twice"));
        }
        out.push((host, dir.into()));
    }
    if out.is_empty() {
        return Err("SITES is set but lists no sites".into());
    }
    Ok(out)
}

/// Lowercase, without port and trailing dot: `TOOLS.example.com.:443` → `tools.example.com`, `[::1]:8080` → `[::1]`.
pub fn normalize_host(raw: &str) -> String {
    let h = raw.trim();
    let h = if h.starts_with('[') {
        h.find(']').map_or(h, |i| &h[..=i])
    } else {
        h.split(':').next().unwrap_or(h)
    };
    h.trim_end_matches('.').to_ascii_lowercase()
}

/// A host of this computer, as in local development: `localhost`, `*.localhost`, `127.0.0.1`,
/// `[::1]` (normalised, see [`normalize_host`]).
pub fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
}

/// The same site's host: equal once `www.` is taken off both.
pub fn same_host(a: &str, b: &str) -> bool {
    fn bare(h: &str) -> &str {
        h.strip_prefix("www.").unwrap_or(h)
    }
    !a.is_empty() && bare(a) == bare(b)
}

impl AppState {
    /// The site for this request: by `Host`; if that names no site (a proxy that rewrites
    /// `Host`), by `X-Forwarded-Host`; otherwise the first site. `www.` is ignored.
    /// `X-Forwarded-Host` never overrides a `Host` that names a site.
    pub fn site_for(&self, headers: &HeaderMap) -> &Site {
        &self.sites[self.site_index(headers)]
    }

    pub fn site_index(&self, headers: &HeaderMap) -> usize {
        self.named_site(headers).unwrap_or(0)
    }

    /// The site that `Host` (or else `X-Forwarded-Host`) names, without falling back to the first.
    pub fn named_site(&self, headers: &HeaderMap) -> Option<usize> {
        let named = |name: &str| {
            let value = headers.get(name)?.to_str().ok()?;
            self.find(&normalize_host(value.split(',').next().unwrap_or("")))
        };
        named(header::HOST.as_str()).or_else(|| named("x-forwarded-host"))
    }

    /// The configured site whose `_site.json` has this `id`, with its manifest.
    pub fn site_by_manifest_id(&self, id: &str) -> Option<(&Site, std::sync::Arc<Manifest>)> {
        self.sites.iter().find_map(|s| s.manifest.get().ok().filter(|m| m.id == id).map(|m| (s, m)))
    }

    fn find(&self, host: &str) -> Option<usize> {
        if host.is_empty() {
            return None;
        }
        let bare = host.strip_prefix("www.").unwrap_or(host);
        self.sites.iter().position(|s| !s.host.is_empty() && (s.host == host || s.host == bare))
    }
}
