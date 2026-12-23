//! Google Search Console's API with a service account: a JWT signed with the account's key is
//! traded for an access token (good for an hour), which the calls carry. Read-only scope.

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use ring::{rand::SystemRandom, signature};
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
}

impl std::fmt::Display for GErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn gerr(status: u16, message: impl Into<String>) -> GErr {
    GErr { status, message: message.into() }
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
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if status == 200 {
            return Ok(v);
        }
        let msg = v["error"]["message"].as_str().unwrap_or("").to_owned();
        Err(match status {
            403 if msg.contains("permission") => gerr(status, format!("у {} нет доступа к этому ресурсу Search Console: добавьте его в «Пользователи и разрешения»", self.key.email)),
            403 if msg.contains("has not been used") || msg.contains("disabled") => {
                gerr(status, "в проекте Google Cloud не включён Search Console API: включите его и подождите пару минут")
            }
            429 => gerr(status, "Google ограничил число запросов: продолжу позже"),
            _ => gerr(status, format!("Google ответил {status}{}{msg}", if msg.is_empty() { "" } else { ": " })),
        })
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
    pub async fn query_full(&self, property: &str, body: &Value) -> Result<Value, GErr> {
        let path = format!("/webmasters/v3/sites/{}/searchAnalytics/query", utf8_percent_encode(property, NON_ALPHANUMERIC));
        self.call(reqwest::Method::POST, &path, Some(body)).await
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
/// domain) first, else the address property of its origin.
pub fn property_for(origin: &str, properties: &[(String, String)]) -> Option<String> {
    let host = origin.split_once("://").map_or(origin, |x| x.1).trim_end_matches('/').to_ascii_lowercase();
    let bare = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let mut best: Option<(usize, String)> = None;
    for (p, _) in properties {
        let pl = p.to_ascii_lowercase();
        let score = if let Some(d) = pl.strip_prefix("sc-domain:") {
            if d == bare {
                4
            } else if bare.ends_with(&format!(".{d}")) {
                3
            } else {
                0
            }
        } else {
            let ph = pl.split_once("://").map_or("", |x| x.1).trim_end_matches('/');
            if ph == host {
                2
            } else if ph.strip_prefix("www.") == Some(bare.as_str()) || bare.strip_prefix("www.") == Some(ph) {
                1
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
    }
}
