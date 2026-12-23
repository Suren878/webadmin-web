//! Tells the IndexNow search engines (Bing, Yandex, Naver, Seznam…) about the article addresses
//! that changed: published (by hand or at its time), edited, renamed, taken down, deleted.
//! Only for a site whose `_site.json` has `indexNowKey` (its build serves `/<key>.txt`).
//!
//! In the background and never in the way of a save: addresses wait in a set (each once), a
//! request goes out a moment after the first one (`DEBOUNCE`, so the languages of one save go
//! together) and at most one per `GAP`, with up to 10,000 addresses. A refusal of the request
//! (400, 403, 422) drops its addresses; no answer, 429 or 5xx keeps them for later, waiting longer
//! each time.

use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::Duration,
};

use tokio::sync::Notify;

use crate::{Shared, manifest::Manifest};

/// The shared endpoint: it passes every submission on to all the IndexNow engines.
pub const ENDPOINT: &str = "https://api.indexnow.org/indexnow";
/// The most addresses one request may carry.
pub const BATCH: usize = 10_000;
/// The most addresses waiting per site; more are dropped (the sitemap still has them).
const MAX_PENDING: usize = 100_000;
const DEBOUNCE: Duration = Duration::from_secs(5);
const GAP: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_secs(3600);

pub struct IndexNow {
    /// `None`: off (`INDEXNOW=off`).
    endpoint: Option<String>,
    debounce: Duration,
    gap: Duration,
    /// Per origin (`https://tools.example.com`): what to send.
    pending: Mutex<BTreeMap<String, Pending>>,
    wake: Notify,
}

struct Pending {
    host: String,
    key: String,
    urls: std::collections::BTreeSet<String>,
}

/// What became of one request.
#[derive(Debug, PartialEq)]
enum Sent {
    Done,
    /// Refused for good: the addresses are dropped.
    Refused,
    /// Try again later.
    Later,
}

impl IndexNow {
    /// The endpoint (`INDEXNOW_URL`, by default [`ENDPOINT`]); `INDEXNOW=off` turns it off.
    pub fn new(endpoint: Option<String>) -> Self {
        Self::with_timing(endpoint, DEBOUNCE, GAP)
    }

    pub fn with_timing(endpoint: Option<String>, debounce: Duration, gap: Duration) -> Self {
        Self { endpoint, debounce, gap, pending: Mutex::default(), wake: Notify::new() }
    }

    pub fn off() -> Self {
        Self::new(None)
    }

    pub fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    /// Queues addresses of a site (absolute URLs on its origin). Nothing happens for a site
    /// without `indexNowKey`, or when IndexNow is off.
    pub fn submit(&self, m: &Manifest, urls: impl IntoIterator<Item = String>) {
        let (Some(_), Some(key)) = (&self.endpoint, &m.index_now_key) else { return };
        let Some(host) = host_of(&m.origin) else { return };
        let prefix = format!("{}/", m.origin);
        let urls: Vec<String> = urls.into_iter().filter(|u| u.starts_with(&prefix)).collect();
        if urls.is_empty() {
            return;
        }
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let p = pending.entry(m.origin.clone()).or_insert_with(|| Pending { host: host.clone(), key: key.clone(), urls: Default::default() });
        // the key or the host may have changed with a new build
        p.key.clone_from(key);
        p.host = host;
        let before = p.urls.len();
        for u in urls {
            if p.urls.len() >= MAX_PENDING {
                eprintln!("indexnow: more than {MAX_PENDING} addresses wait for {}, the rest are left to the sitemap", m.origin);
                break;
            }
            p.urls.insert(u);
        }
        if p.urls.len() > before {
            self.wake.notify_one();
        }
    }

    /// The next request: one site's key and up to [`BATCH`] of its addresses, taken out of the queue.
    fn take(&self) -> Option<(String, String, String, Vec<String>)> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let origin = pending.iter().find(|(_, p)| !p.urls.is_empty())?.0.clone();
        let p = pending.get_mut(&origin)?;
        let mut urls = Vec::with_capacity(p.urls.len().min(BATCH));
        while urls.len() < BATCH {
            let Some(u) = p.urls.pop_first() else { break };
            urls.push(u);
        }
        let out = (origin.clone(), p.host.clone(), p.key.clone(), urls);
        if p.urls.is_empty() {
            pending.remove(&origin);
        }
        Some(out)
    }

    fn put_back(&self, origin: String, host: String, key: String, urls: Vec<String>) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let p = pending.entry(origin).or_insert_with(|| Pending { host, key, urls: Default::default() });
        for u in urls {
            if p.urls.len() >= MAX_PENDING {
                break;
            }
            p.urls.insert(u);
        }
    }

    fn waiting(&self) -> bool {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).values().any(|p| !p.urls.is_empty())
    }
}

/// `https://tools.example.com` → `tools.example.com` (with its port, if any).
fn host_of(origin: &str) -> Option<String> {
    let rest = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://"))?;
    let host = rest.split('/').next().unwrap_or("");
    (!host.is_empty()).then(|| host.to_owned())
}

/// A valid key: 8 to 128 letters, digits and dashes (the protocol's own rule).
pub fn valid_key(key: &str) -> bool {
    (8..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Blocking: one request.
fn post(endpoint: &str, origin: &str, host: &str, key: &str, urls: &[String]) -> Sent {
    let body = serde_json::json!({ "host": host, "key": key, "keyLocation": format!("{origin}/{key}.txt"), "urlList": urls });
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent(concat!("site-server/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let res = agent.post(endpoint).header("content-type", "application/json; charset=utf-8").send(body.to_string());
    match res {
        Ok(r) => {
            let code = r.status().as_u16();
            eprintln!("indexnow: {host} {code} — {} address(es)", urls.len());
            match code {
                200..=299 => Sent::Done,
                429 | 500.. => Sent::Later,
                _ => Sent::Refused,
            }
        }
        Err(e) => {
            eprintln!("indexnow: {host}: {e}");
            Sent::Later
        }
    }
}

/// The task that sends what [`IndexNow::submit`] queued.
pub fn spawn(st: Shared) {
    if st.indexnow.endpoint.is_none() {
        return;
    }
    tokio::spawn(async move {
        let mut backoff = st.indexnow.gap;
        loop {
            if !st.indexnow.waiting() {
                st.indexnow.wake.notified().await;
            }
            tokio::time::sleep(st.indexnow.debounce).await;
            let Some((origin, host, key, urls)) = st.indexnow.take() else { continue };
            let endpoint = st.indexnow.endpoint.clone().unwrap_or_default();
            let (o, h, k, u) = (origin.clone(), host.clone(), key.clone(), urls.clone());
            let sent = tokio::task::spawn_blocking(move || post(&endpoint, &o, &h, &k, &u)).await.unwrap_or(Sent::Later);
            let pause = if sent == Sent::Later {
                st.indexnow.put_back(origin, host, key, urls);
                backoff = (backoff * 2).min(MAX_BACKOFF);
                backoff
            } else {
                backoff = st.indexnow.gap;
                st.indexnow.gap
            };
            tokio::time::sleep(pause.saturating_sub(st.indexnow.debounce)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_hosts() {
        assert!(valid_key("0123456789abcdef0123456789abcdef"));
        assert!(valid_key("abc-DEF-12"));
        assert!(!valid_key("short"));
        assert!(!valid_key("has space in it"));
        assert!(!valid_key(&"a".repeat(129)));
        assert_eq!(host_of("https://tools.example.com").as_deref(), Some("tools.example.com"));
        assert_eq!(host_of("http://127.0.0.1:8080").as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(host_of("tools.example.com"), None);
    }

    #[test]
    fn queue_takes_batches_of_one_site() {
        let m = Manifest::parse(
            br#"{"id":"x","name":"X","origin":"https://x.test","defaultLang":"en","languages":[{"code":"en"}],"indexNowKey":"0123456789abcdef"}"#,
        )
        .unwrap();
        let q = IndexNow::new(Some("http://127.0.0.1:9".into()));
        q.submit(&m, (0..BATCH + 5).map(|i| format!("https://x.test/a/{i}/")));
        // the same address once; another site's address never
        q.submit(&m, ["https://x.test/a/0/".to_owned(), "https://elsewhere.test/b/".to_owned()]);
        let (origin, host, key, first) = q.take().unwrap();
        assert_eq!((origin.as_str(), host.as_str(), key.as_str(), first.len()), ("https://x.test", "x.test", "0123456789abcdef", BATCH));
        assert_eq!(q.take().unwrap().3.len(), 5);
        assert!(q.take().is_none());
        // without a key, or switched off: nothing is queued
        let plain = Manifest::parse(br#"{"id":"y","name":"Y","origin":"https://y.test","defaultLang":"en","languages":[{"code":"en"}]}"#).unwrap();
        q.submit(&plain, ["https://y.test/a/".to_owned()]);
        assert!(q.take().is_none());
        let off = IndexNow::off();
        off.submit(&m, ["https://x.test/a/".to_owned()]);
        assert!(off.take().is_none());
    }
}
