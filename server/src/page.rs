//! The built page (`web/dist`), served under the path the admin is under (`BASE_PATH`).
//!
//! `npm run build` (what the image has) does not fix the page's own address: where it goes, its
//! files carry `PLACEHOLDER`. Those files are read at start and served with the path put in, so
//! one build works under any `BASE_PATH`, chosen when the admin starts. A page built for one path
//! (`BASE_PATH=/webadmin npm run build`) has no placeholder and is served as it is.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

/// What `vite.config.js` gives as the page's address when it is built without `BASE_PATH`.
pub const PLACEHOLDER: &str = "/__webadmin_base__/";

/// The files of the page with the placeholder, the path put in: `/index.html` → its bytes and type.
#[derive(Default)]
pub struct Page {
    dir: PathBuf,
    files: HashMap<String, (Bytes, &'static str)>,
}

impl Page {
    /// Reads the page's text files that carry the placeholder and puts `base` (`/webadmin`, or
    /// empty for the root) in its place. A page that is not built yet is no error: nothing is.
    pub fn load(dir: &Path, base: &str) -> Arc<Self> {
        let mut files = HashMap::new();
        let to = format!("{base}/");
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    todo.push(path);
                    continue;
                }
                let Some(kind) = path.extension().and_then(|x| x.to_str()).and_then(text_type) else { continue };
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                if !text.contains(PLACEHOLDER) {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(dir) else { continue };
                let key = format!("/{}", rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
                files.insert(key, (Bytes::from(text.replace(PLACEHOLDER, &to)), kind));
            }
        }
        Arc::new(Self { dir: dir.to_path_buf(), files })
    }

    /// Built without a fixed path: its address comes from `BASE_PATH` at start.
    pub fn placeholder(&self) -> bool {
        self.files.contains_key("/index.html")
    }

    fn file(&self, path: &str) -> Option<Response> {
        let (body, kind) = self.files.get(path)?;
        let mut res = Response::new(Body::from(body.clone()));
        res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
        Some(res)
    }

    /// A request for the page: a built file (with the path put in, when it had the placeholder),
    /// and `index.html` for any other address, which the page's own router shows.
    pub async fn serve(self: Arc<Self>, req: Request) -> Response {
        let path = req.uri().path().to_owned();
        let read = matches!(*req.method(), Method::GET | Method::HEAD);
        let wanted = if path.ends_with('/') { format!("{path}index.html") } else { path };
        if read && let Some(res) = self.file(&wanted) {
            return res;
        }
        let files = ServeDir::new(&self.dir).append_index_html_on_directories(true).precompressed_br().precompressed_gzip();
        let res = match files.oneshot(req).await {
            Ok(res) => res.map(Body::new),
            Err(e) => match e {},
        };
        if res.status() != StatusCode::NOT_FOUND || !read {
            return res;
        }
        if let Some(index) = self.file("/index.html") {
            return index;
        }
        match ServeFile::new(self.dir.join("index.html")).oneshot(Request::new(Body::empty())).await {
            Ok(res) => res.map(Body::new),
            Err(e) => match e {},
        }
        .into_response()
    }
}

fn text_type(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    async fn get(page: &Arc<Page>, path: &str) -> (StatusCode, String, String) {
        let res = page.clone().serve(Request::get(path).body(Body::empty()).unwrap()).await;
        let kind = res.headers().get(header::CONTENT_TYPE).map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
        let status = res.status();
        (status, kind, String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap())
    }

    #[tokio::test]
    async fn one_build_under_any_path() {
        let dir = std::env::temp_dir().join(format!("admin-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), r#"<script src="/__webadmin_base__/assets/a.js"></script><link href="/__webadmin_base__/favicon.svg">"#).unwrap();
        std::fs::write(dir.join("assets/a.js"), r#"const B="/__webadmin_base__/";import("/__webadmin_base__/assets/b.js")"#).unwrap();
        std::fs::write(dir.join("assets/b.js"), "export const plain = 1").unwrap();
        std::fs::write(dir.join("favicon.svg"), "<svg/>").unwrap();

        let page = Page::load(&dir, "/webadmin");
        assert!(page.placeholder());
        let (status, kind, html) = get(&page, "/").await;
        assert_eq!((status, kind.as_str()), (StatusCode::OK, "text/html; charset=utf-8"));
        assert_eq!(html, r#"<script src="/webadmin/assets/a.js"></script><link href="/webadmin/favicon.svg">"#);
        assert_eq!(get(&page, "/assets/a.js").await.2, r#"const B="/webadmin/";import("/webadmin/assets/b.js")"#);
        // files without the placeholder from the disk; the page's own addresses get index.html
        assert_eq!(get(&page, "/assets/b.js").await.2, "export const plain = 1");
        assert_eq!(get(&page, "/favicon.svg").await.2, "<svg/>");
        assert_eq!(get(&page, "/traffic/1/tools").await.2, html);
        // at the root of a domain
        let root = Page::load(&dir, "");
        assert_eq!(get(&root, "/index.html").await.2, r#"<script src="/assets/a.js"></script><link href="/favicon.svg">"#);
        // a page built for one path is served as it is
        std::fs::write(dir.join("index.html"), r#"<script src="/x/assets/a.js"></script>"#).unwrap();
        let fixed = Page::load(&dir, "/webadmin");
        assert!(!fixed.placeholder());
        assert_eq!(get(&fixed, "/somewhere").await.2, r#"<script src="/x/assets/a.js"></script>"#);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
