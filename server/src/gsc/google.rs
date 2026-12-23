//! Google Search Console's API with a service account: a JWT signed with the account's key is
//! traded for an access token (good for an hour), which the calls carry. Read-only scope.

use std::time::Duration;

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature,
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::util::now_secs;

pub const SCOPE: &str = "https://www.googleapis.com/auth/webmasters.readonly";
pub const API: &str = "https://searchconsole.googleapis.com";

/// A service account's key, from the JSON file Google gives.
#[derive(Clone)]
pub struct Key {
    pub email: String,
    pub token_uri: String,
    der: Vec<u8>,
}

impl Key {
    pub fn parse(text: &str) -> Result<Key, String> {
        let v: Value = serde_json::from_str(text.trim()).map_err(|_| "это не ключ: вставьте содержимое скачанного файла .json целиком".to_owned())?;
        if v["type"] != "service_account" {
            return Err("нужен ключ сервисного аккаунта (в файле \"type\": \"service_account\")".into());
        }
        let email = v["client_email"].as_str().filter(|e| e.contains('@')).ok_or("в ключе нет client_email")?.to_owned();
        let der = v["private_key"].as_str().and_then(pem_der).ok_or("в ключе нет читаемого private_key")?;
        signature::RsaKeyPair::from_pkcs8(&der).map_err(|_| "private_key в ключе не читается".to_owned())?;
        let token_uri = v["token_uri"].as_str().unwrap_or("https://oauth2.googleapis.com/token").to_owned();
        // the key is sent nowhere but to Google
        let google = token_uri.starts_with("https://oauth2.googleapis.com/") || token_uri.starts_with("https://www.googleapis.com/oauth2/");
        if !google && !(cfg!(test) && token_uri.starts_with("http://127.0.0.1:")) {
            return Err("token_uri в ключе ведёт не к Google".into());
        }
        Ok(Key { email, token_uri, der })
    }

    /// The signed request for a token (RS256).
    pub fn jwt(&self, now: i64) -> Result<String, String> {
        let head = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = json!({ "iss": self.email, "scope": SCOPE, "aud": self.token_uri, "iat": now, "exp": now + 3600 });
        let body = URL_SAFE_NO_PAD.encode(claims.to_string());
        let msg = format!("{head}.{body}");
        let pair = signature::RsaKeyPair::from_pkcs8(&self.der).map_err(|_| "private_key не читается".to_owned())?;
        let mut sig = vec![0; pair.public().modulus_len()];
        pair.sign(&signature::RSA_PKCS1_SHA256, &SystemRandom::new(), msg.as_bytes(), &mut sig).map_err(|_| "не удалось подписать запрос к Google".to_owned())?;
        Ok(format!("{msg}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }

    #[cfg(test)]
    pub fn public_key(&self) -> Vec<u8> {
        signature::RsaKeyPair::from_pkcs8(&self.der).unwrap().public().as_ref().to_vec()
    }
}

fn pem_der(pem: &str) -> Option<Vec<u8>> {
    let b64: String = pem.lines().filter(|l| !l.trim_start().starts_with("-----")).flat_map(|l| l.chars()).filter(|c| !c.is_whitespace()).collect();
    STANDARD.decode(b64).ok().filter(|d| !d.is_empty())
}

/// What went wrong talking to Google, in words, and the status (429: try later).
#[derive(Debug, Clone)]
pub struct GErr {
    pub status: u16,
    pub message: String,
    /// Google's `Retry-After`, in seconds
    pub retry_after: Option<u64>,
}

impl std::fmt::Display for GErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn gerr(status: u16, message: impl Into<String>) -> GErr {
    GErr { status, message: message.into(), retry_after: None }
}

/// Search Analytics answers 429 or 5xx now and then; such a request is asked again this many
/// times at most.
const RETRIES: u32 = 4;
/// The first pause before asking again; each next one is twice as long.
const RETRY_FIRST: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 2_000 });
/// No new try starts later than this after the first one (the pauses and the failed answers
/// together): a round never hangs on Google, and a longer `Retry-After` is not waited for (the
/// load is tried again later).
const RETRY_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 90 });

/// The pause before asking again (`attempt` from 0, `spent` since the first try), or none: the
/// error is not passing, the tries are spent, or it would start too late. `jitter` (0..1)
/// spreads parallel requests that failed together, so that they do not come back together.
fn retry_pause(e: &GErr, attempt: u32, spent: Duration, jitter: f64) -> Option<Duration> {
    if attempt >= RETRIES || !(e.status == 429 || (500..600).contains(&e.status)) {
        return None;
    }
    let pause = match e.retry_after {
        Some(s) => Duration::from_secs(s),
        // between half and the whole of a step that doubles
        None => {
            let half = RETRY_FIRST * 2u32.pow(attempt) / 2;
            half + Duration::from_nanos((half.as_nanos() as f64 * jitter.clamp(0.0, 1.0)) as u64)
        }
    };
    (spent + pause <= RETRY_WAIT).then_some(pause)
}

fn jitter() -> f64 {
    let mut b = [0u8; 4];
    let _ = SystemRandom::new().fill(&mut b);
    f64::from(u32::from_le_bytes(b)) / f64::from(u32::MAX)
}

pub struct Google {
    http: reqwest::Client,
    pub key: Key,
    api: String,
    token: Mutex<Option<(String, i64)>>,
}

impl Google {
    pub fn new(http: reqwest::Client, key: Key, api: &str) -> Self {
        Self { http, key, api: api.trim_end_matches('/').to_owned(), token: Mutex::new(None) }
    }

    async fn token(&self) -> Result<String, GErr> {
        let mut t = self.token.lock().await;
        let now = now_secs();
        if let Some((tok, exp)) = t.as_ref()
            && *exp > now + 60
        {
            return Ok(tok.clone());
        }
        let jwt = self.key.jwt(now).map_err(|e| gerr(0, e))?;
        let enc = |s: &str| utf8_percent_encode(s, NON_ALPHANUMERIC).to_string();
        let res = self
            .http
            .post(&self.key.token_uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("grant_type={}&assertion={}", enc("urn:ietf:params:oauth:grant-type:jwt-bearer"), enc(&jwt)))
            .send()
            .await
            .map_err(|e| gerr(0, format!("Google не ответил: {e}")))?;
        let status = res.status().as_u16();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        let Some(tok) = v["access_token"].as_str().filter(|_| status == 200) else {
            let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("");
            // A 400 from the token endpoint is an authentication failure affecting
            // every URL. Keep it separate from a 400 for an individual inspection.
            return Err(gerr(0, format!("Google не принял ключ сервисного аккаунта ({status}{}{why})", if why.is_empty() { "" } else { ": " })));
        };
        let exp = now + v["expires_in"].as_i64().unwrap_or(3600);
        *t = Some((tok.to_owned(), exp));
        Ok(tok.to_owned())
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value, GErr> {
        let token = self.token().await?;
        let mut req = self.http.request(method, format!("{}{path}", self.api)).bearer_auth(token);
        if let Some(b) = body {
            req = req.json(b);
        }
        let res = req.send().await.map_err(|e| gerr(0, if e.is_timeout() { "Google не ответил вовремя".to_owned() } else { format!("нет связи с Google: {e}") }))?;
        let status = res.status().as_u16();
        // seconds only: Google does not send the date form
        let retry_after = res.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok());
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if status == 200 {
            return Ok(v);
        }
        let msg = v["error"]["message"].as_str().unwrap_or("").to_owned();
        let err = match status {
            403 if msg.contains("permission") => gerr(status, format!("у {} нет доступа к этому ресурсу Search Console: добавьте его в «Пользователи и разрешения»", self.key.email)),
            403 if msg.contains("has not been used") || msg.contains("disabled") => {
                gerr(status, "в проекте Google Cloud не включён Search Console API: включите его и подождите пару минут")
            }
            429 => gerr(status, "Google ограничил число запросов: продолжу позже"),
            _ => gerr(status, format!("Google ответил {status}{}{msg}", if msg.is_empty() { "" } else { ": " })),
        };
        Err(GErr { retry_after, ..err })
    }

    /// The properties the account sees: `(siteUrl, permissionLevel)`.
    pub async fn sites(&self) -> Result<Vec<(String, String)>, GErr> {
        let v = self.call(reqwest::Method::GET, "/webmasters/v3/sites", None).await?;
        Ok(v["siteEntry"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Some((s["siteUrl"].as_str()?.to_owned(), s["permissionLevel"].as_str().unwrap_or("").to_owned())))
            .filter(|(_, p)| p != "siteUnverifiedUser")
            .collect())
    }

    /// Search analytics rows: `keys` in the order of `dimensions`.
    pub async fn query(&self, property: &str, body: &Value) -> Result<Vec<Value>, GErr> {
        let v = self.query_full(property, body).await?;
        Ok(v["rows"].as_array().cloned().unwrap_or_default())
    }

    /// The whole answer: `rows` and `metadata` (`firstIncompleteDate` by date with `dataState: all`).
    /// A passing 429 or 5xx is asked again (`retry_pause`): one of them would stop a load of
    /// hundreds of requests, and the next load comes an hour later.
    pub async fn query_full(&self, property: &str, body: &Value) -> Result<Value, GErr> {
        let path = format!("/webmasters/v3/sites/{}/searchAnalytics/query", utf8_percent_encode(property, NON_ALPHANUMERIC));
        let started = tokio::time::Instant::now();
        let mut attempt = 0;
        loop {
            let e = match self.call(reqwest::Method::POST, &path, Some(body)).await {
                Ok(v) => return Ok(v),
                Err(e) => e,
            };
            let Some(pause) = retry_pause(&e, attempt, started.elapsed(), jitter()) else { return Err(e) };
            tokio::time::sleep(pause).await;
            attempt += 1;
        }
    }

    pub async fn sitemaps(&self, property: &str) -> Result<Vec<Value>, GErr> {
        let path = format!("/webmasters/v3/sites/{}/sitemaps", utf8_percent_encode(property, NON_ALPHANUMERIC));
        let v = self.call(reqwest::Method::GET, &path, None).await?;
        Ok(v["sitemap"].as_array().cloned().unwrap_or_default())
    }

    /// Google's word on one address: `inspectionResult.indexStatusResult`.
    pub async fn inspect(&self, property: &str, url: &str) -> Result<Value, GErr> {
        let body = json!({ "inspectionUrl": url, "siteUrl": property, "languageCode": "en-US" });
        let v = self.call(reqwest::Method::POST, "/v1/urlInspection/index:inspect", Some(&body)).await?;
        Ok(v["inspectionResult"]["indexStatusResult"].clone())
    }
}

/// The property that is a site: a domain property (`sc-domain:tools.example.com`, also for its parent
/// domain) first, else the address property of its origin, or of its other `www.` form.
pub fn property_for(origin: &str, properties: &[(String, String)]) -> Option<String> {
    let (scheme, host) = origin.split_once("://").unwrap_or(("https", origin));
    let (scheme, host) = (scheme.to_ascii_lowercase(), host.trim_end_matches('/').to_ascii_lowercase());
    let bare = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let mut best: Option<(usize, String)> = None;
    for (p, _) in properties {
        let pl = p.to_ascii_lowercase();
        let score = if let Some(d) = pl.strip_prefix("sc-domain:") {
            if d == bare {
                6
            } else if bare.ends_with(&format!(".{d}")) {
                5
            } else {
                0
            }
        } else {
            let (ps, ph) = pl.split_once("://").unwrap_or(("", ""));
            let ph = ph.trim_end_matches('/');
            // An account often has all four forms (http, https, with www and without): the
            // origin's own scheme first, as an http property holds nothing of an https site.
            let same_scheme = usize::from(ps == scheme);
            if ph == host {
                3 + same_scheme
            } else if ph.strip_prefix("www.") == Some(bare.as_str()) || bare.strip_prefix("www.") == Some(ph) {
                1 + same_scheme
            } else {
                0
            }
        };
        if score > 0 && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, p.clone()));
        }
    }
    best.map(|(_, p)| p)
}

/// A page's address as Google is asked about it. An address property holds only what starts
/// with it, and `property_for` may give `https://www.x.com/` to the origin `https://x.com`: the
/// page goes under the property's own scheme and host. A property of another site keeps the
/// origin (Google refuses those pages one by one).
pub fn inspection_url(property: &str, origin: &str, path: &str) -> String {
    let origin = origin.trim_end_matches('/');
    if !path.starts_with('/') {
        return path.to_owned();
    }
    let bare = |h: &str| h.strip_prefix("www.").unwrap_or(h).to_ascii_lowercase();
    let origin_host = origin.split_once("://").map_or(origin, |x| x.1);
    if let Some((scheme, rest)) = property.split_once("://") {
        let host = rest.split('/').next().unwrap_or("");
        if !host.is_empty() && bare(host) == bare(origin_host) {
            return format!("{scheme}://{host}{path}");
        }
    }
    format!("{origin}{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties() {
        let list = |v: &[&str]| v.iter().map(|s| (s.to_string(), "siteOwner".to_string())).collect::<Vec<_>>();
        assert_eq!(property_for("https://tools.example.com", &list(&["https://tools.example.com/", "sc-domain:tools.example.com"])).as_deref(), Some("sc-domain:tools.example.com"));
        assert_eq!(property_for("https://tools.example.com", &list(&["https://tools.example.com/", "sc-domain:photos.example.org"])).as_deref(), Some("https://tools.example.com/"));
        assert_eq!(property_for("https://app.tools.example.com", &list(&["sc-domain:tools.example.com"])).as_deref(), Some("sc-domain:tools.example.com"));
        assert_eq!(property_for("https://photos.example.org", &list(&["sc-domain:tools.example.com"])), None);
        // the four forms of an old account: the origin's own, whatever Google's order
        let four = ["http://www.tools.example.com/", "http://tools.example.com/", "https://www.tools.example.com/", "https://tools.example.com/"];
        assert_eq!(property_for("https://tools.example.com", &list(&four)).as_deref(), Some("https://tools.example.com/"));
        assert_eq!(property_for("https://www.tools.example.com", &list(&four)).as_deref(), Some("https://www.tools.example.com/"));
        assert_eq!(property_for("https://tools.example.com", &list(&["http://tools.example.com/", "https://www.tools.example.com/"])).as_deref(), Some("http://tools.example.com/"));
        assert_eq!(property_for("https://tools.example.com", &list(&["http://www.tools.example.com/", "https://www.tools.example.com/"])).as_deref(), Some("https://www.tools.example.com/"));
    }

    #[test]
    fn inspection_urls() {
        assert_eq!(inspection_url("sc-domain:tools.example.com", "https://tools.example.com/", "/de/a/"), "https://tools.example.com/de/a/");
        assert_eq!(inspection_url("https://tools.example.com/", "https://tools.example.com", "/"), "https://tools.example.com/");
        // the property `property_for` gives to the other form of the host
        assert_eq!(inspection_url("https://www.tools.example.com/", "https://tools.example.com", "/de/a/"), "https://www.tools.example.com/de/a/");
        assert_eq!(inspection_url("https://tools.example.com/", "https://www.tools.example.com", "/a/"), "https://tools.example.com/a/");
        assert_eq!(inspection_url("http://tools.example.com/", "https://tools.example.com", "/a/"), "http://tools.example.com/a/");
        // a property with a path: the pages outside it are refused one by one
        assert_eq!(inspection_url("https://tools.example.com/blog/", "https://tools.example.com", "/a/"), "https://tools.example.com/a/");
        // a property of another site never sends Google to that site
        assert_eq!(inspection_url("https://photos.example.org/", "https://tools.example.com", "/a/"), "https://tools.example.com/a/");
        assert_eq!(inspection_url("https://www.tools.example.com/", "https://tools.example.com", "https://other.com/x"), "https://other.com/x");
    }

    #[test]
    fn retries() {
        let e = |status, retry_after| GErr { status, message: String::new(), retry_after };
        let zero = Duration::ZERO;
        // passing errors only
        for status in [0, 400, 401, 403, 404] {
            assert_eq!(retry_pause(&e(status, None), 0, zero, 0.5), None, "{status}");
        }
        // doubling, between half and the whole of the step
        for (attempt, step) in [(0, 1), (1, 2), (2, 4), (3, 8)] {
            let full = RETRY_FIRST * step;
            assert_eq!(retry_pause(&e(503, None), attempt, zero, 0.0), Some(full / 2));
            assert_eq!(retry_pause(&e(429, None), attempt, zero, 1.0), Some(full));
        }
        // a few times only
        assert_eq!(retry_pause(&e(500, None), RETRIES, zero, 0.5), None);
        // Google's own pause, unless it is longer than what is left of the wait
        assert_eq!(retry_pause(&e(429, Some(1)), 0, zero, 0.5), Some(Duration::from_secs(1)));
        assert_eq!(retry_pause(&e(429, Some(1)), 1, RETRY_WAIT - Duration::from_millis(500), 0.5), None);
        assert_eq!(retry_pause(&e(429, Some(RETRY_WAIT.as_secs() + 1)), 0, zero, 0.5), None);
    }
}
