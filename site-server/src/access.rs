//! Access to `/admin/api/*`: the shared admin (a separate app) calls it server to server with
//! `Authorization: Bearer <ADMIN_API_KEY>`. No cookies, so other pages can not make a browser
//! call it; the key never reaches a browser.
//!
//! Drafts are shown through signed links (`/admin/preview/<id>/<lang>?until=…&sig=…`) that the
//! API hands out: the admin opens them on the article's own site, so the page looks as it will.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, header};
use ring::{
    hmac,
    rand::SystemRandom,
};

/// The shortest key accepted (`openssl rand -hex 32` gives 64 characters).
pub const MIN_LEN: usize = 24;

/// How long a preview link works, in seconds.
pub const PREVIEW_TTL: i64 = 3600;

pub struct ApiKey {
    /// The key's HMAC under a random key made at start: `hmac::verify` compares in constant time.
    check: hmac::Key,
    tag: hmac::Tag,
    /// Signs preview links: made from the API key, so links outlive a restart and die with the key.
    preview: hmac::Key,
}

impl ApiKey {
    pub fn new(key: &str) -> Result<Self, String> {
        let key = key.trim();
        if key.len() < MIN_LEN || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!("ADMIN_API_KEY: at least {MIN_LEN} characters without spaces (openssl rand -hex 32)"));
        }
        let check = hmac::Key::generate(hmac::HMAC_SHA256, &SystemRandom::new()).map_err(|_| "no system randomness".to_owned())?;
        let tag = hmac::sign(&check, key.as_bytes());
        let preview = hmac::Key::new(hmac::HMAC_SHA256, &[b"preview\0".as_slice(), key.as_bytes()].concat());
        Ok(Self { check, tag, preview })
    }

    /// The request carries `Authorization: Bearer <the key>`.
    pub fn allows(&self, headers: &HeaderMap) -> bool {
        let given = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
            .map(str::trim);
        given.is_some_and(|g| hmac::verify(&self.check, g.as_bytes(), self.tag.as_ref()).is_ok())
    }

    fn sign(&self, id: i64, lang: &str, until: i64) -> hmac::Tag {
        hmac::sign(&self.preview, format!("{id}\0{lang}\0{until}").as_bytes())
    }

    /// `/admin/preview/<id>/<lang>?until=…&sig=…`, valid for [`PREVIEW_TTL`].
    pub fn preview_path(&self, id: i64, lang: &str) -> String {
        let until = now() + PREVIEW_TTL;
        format!("/admin/preview/{id}/{lang}?until={until}&sig={}", hex(self.sign(id, lang, until).as_ref()))
    }

    /// A link from [`preview_path`](Self::preview_path) that has not run out.
    pub fn preview_ok(&self, id: i64, lang: &str, query: &str) -> bool {
        let get = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('='));
        let (Some(until), Some(sig)) = (get("until").and_then(|u| u.parse::<i64>().ok()), get("sig").and_then(unhex)) else {
            return false;
        };
        let now = now();
        until >= now
            && until <= now + PREVIEW_TTL
            && hmac::verify(&self.preview, format!("{id}\0{lang}\0{until}").as_bytes(), &sig).is_ok()
    }
}

/// Who made a change, for the revisions: the admin passes its user in `X-Admin-User`
/// (percent-encoded, or plain UTF-8).
pub fn author(headers: &HeaderMap) -> String {
    let raw = headers.get("x-admin-user").and_then(|v| std::str::from_utf8(v.as_bytes()).ok()).unwrap_or("");
    let name: String = percent_encoding::percent_decode_str(raw)
        .decode_utf8_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    let name = name.trim();
    if name.is_empty() { "admin".to_owned() } else { name.to_owned() }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || s.len() > 128 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}
