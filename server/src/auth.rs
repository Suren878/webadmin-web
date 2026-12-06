//! Who may use the admin: whoever signs in with a passkey saved for the admin's domain (Face ID,
//! Touch ID, or a phone nearby). The first passkey is made with a one-time link the server prints
//! at start while it has none (`/#setup=…`); more are added from inside the admin. A browser that
//! signed in gets a session cookie for 30 days, kept in memory: after a restart one signs in again.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use crate::{
    Shared,
    passkey::{self, Place},
    util::{blocking, db_error, error, json_ok, now_rfc3339, same_origin},
};
/// Session cookie: `__Host-` (HTTPS only, this host only) behind TLS, a plain name on local HTTP.
const SESSION_TLS: &str = "__Host-admin";
const SESSION_PLAIN: &str = "admin";
const SESSION_DAYS: u64 = 30;
/// How long a passkey prompt may stay open.
const CHALLENGE_WAIT: Duration = Duration::from_secs(300);
const MAX_SESSIONS: usize = 200;
const MAX_CHALLENGES: usize = 500;
/// The user handle every admin passkey gets: one account, so a provider keeps one key for it.
const USER_ID: &[u8] = b"admin";

// ---------------------------------------------------------------- state

struct Session {
    /// The passkey it was opened with, so removing the key ends the session too.
    key: String,
    until: Instant,
}

struct Challenge {
    /// Making a key (true) or signing in.
    making: bool,
    until: Instant,
}

pub struct Auth {
    /// The admin's domain (`admin.pdfmx.com`); `None`: whatever host is asked, over HTTPS.
    pub host: Option<String>,
    /// SHA-256 of the cookie value → session.
    sessions: Mutex<HashMap<[u8; 32], Session>>,
    challenges: Mutex<HashMap<String, Challenge>>,
    /// The one-time code of the link that makes the first passkey.
    setup: Mutex<Option<String>>,
    rng: SystemRandom,
}

impl Auth {
    pub fn new(host: Option<String>) -> Self {
        Self {
            host,
            sessions: Mutex::new(HashMap::new()),
            challenges: Mutex::new(HashMap::new()),
            setup: Mutex::new(None),
            rng: SystemRandom::new(),
        }
    }

    fn token(&self, bytes: usize) -> String {
        let mut buf = vec![0u8; bytes];
        self.rng.fill(&mut buf).expect("system random");
        URL_SAFE_NO_PAD.encode(buf)
    }

    /// While there is no passkey: a code for the link that makes the first one.
    pub fn open_setup(&self) -> String {
        let code = self.token(24);
        *self.setup.lock().unwrap_or_else(|e| e.into_inner()) = Some(code.clone());
        code
    }

    fn setup_is(&self, code: &str) -> bool {
        let setup = self.setup.lock().unwrap_or_else(|e| e.into_inner());
        !code.is_empty() && setup.as_deref().is_some_and(|s| ct_eq(s.as_bytes(), code.as_bytes()))
    }

    fn close_setup(&self) {
        *self.setup.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Signed in in this browser.
    pub fn signed_in(&self, headers: &HeaderMap) -> bool {
        self.session_key(headers).is_some()
    }

    /// The passkey this browser signed in with.
    pub fn session_key(&self, headers: &HeaderMap) -> Option<String> {
        let hash = cookie(headers, SESSION_TLS).or_else(|| cookie(headers, SESSION_PLAIN)).map(hash)?;
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.get(&hash).filter(|s| s.until > Instant::now()).map(|s| s.key.clone())
    }

    /// A new session; returns the cookie value.
    fn start(&self, key: &str) -> String {
        let token = self.token(32);
        let now = Instant::now();
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|_, s| s.until > now);
        if sessions.len() >= MAX_SESSIONS
            && let Some(oldest) = sessions.iter().min_by_key(|(_, s)| s.until).map(|(k, _)| *k)
        {
            sessions.remove(&oldest);
        }
        let until = now + Duration::from_secs(SESSION_DAYS * 86_400);
        sessions.insert(hash(&token), Session { key: key.to_owned(), until });
        token
    }

    fn end(&self, headers: &HeaderMap) {
        let Some(h) = cookie(headers, SESSION_TLS).or_else(|| cookie(headers, SESSION_PLAIN)).map(hash) else { return };
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
    }

    fn end_key(&self, key: &str) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, s| s.key != key);
    }

    fn new_challenge(&self, making: bool) -> String {
        let ch = self.token(32);
        let now = Instant::now();
        let mut all = self.challenges.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, c| c.until > now);
        if all.len() >= MAX_CHALLENGES
            && let Some(oldest) = all.iter().min_by_key(|(_, c)| c.until).map(|(k, _)| k.clone())
        {
            all.remove(&oldest);
        }
        all.insert(ch.clone(), Challenge { making, until: now + CHALLENGE_WAIT });
        ch
    }

    /// The challenge a browser signed, once: it must be ours, fresh and of this kind.
    fn take_challenge(&self, ch: &str, making: bool) -> bool {
        let c = self.challenges.lock().unwrap_or_else(|e| e.into_inner()).remove(ch);
        c.is_some_and(|c| c.until > Instant::now() && c.making == making)
    }

    /// The relying party id and the page's origin, where passkeys work: the admin's domain over
    /// HTTPS, or `localhost` (and `*.localhost`) on one's own computer.
    pub fn place(&self, headers: &HeaderMap) -> Option<(String, String)> {
        let raw = headers.get(header::HOST)?.to_str().ok()?.trim().to_ascii_lowercase();
        let rp = host_only(&raw);
        if local(&rp) {
            let scheme = if https(headers) { "https" } else { "http" };
            return Some((rp, format!("{scheme}://{raw}")));
        }
        (https(headers) && !rp.is_empty() && self.host.as_deref().is_none_or(|h| h == rp)).then(|| (rp, format!("https://{raw}")))
    }

    #[cfg(test)]
    pub fn test_session(&self) -> String {
        self.start("test-key")
    }
}

/// `Admin.Example.com:443` → `admin.example.com`
fn host_only(raw: &str) -> String {
    let h = raw.trim();
    let h = if let Some(rest) = h.strip_prefix('[') { rest.split(']').next().unwrap_or("") } else { h.rsplit_once(':').map_or(h, |(a, p)| if p.bytes().all(|b| b.is_ascii_digit()) { a } else { h }) };
    h.trim_end_matches('.').to_ascii_lowercase()
}

fn local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost")
}

/// Constant-time comparison (time depends only on the lengths).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = u8::from(a.len() != b.len());
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    std::hint::black_box(diff) == 0
}

fn hash(token: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(digest(&SHA256, token.as_bytes()).as_ref());
    out
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// Behind the TLS proxy (Caddy says so in `X-Forwarded-Proto`).
fn https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https"))
}

fn session_cookie(headers: &HeaderMap, token: &str) -> String {
    let max_age = SESSION_DAYS * 86_400;
    if https(headers) {
        format!("{SESSION_TLS}={token}; Path=/; Max-Age={max_age}; HttpOnly; Secure; SameSite=Lax")
    } else {
        format!("{SESSION_PLAIN}={token}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax")
    }
}

fn with_cookies(mut res: Response, cookies: &[String]) -> Response {
    for c in cookies {
        if let Ok(v) = HeaderValue::from_str(c) {
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    res
}

// ---------------------------------------------------------------- what the page needs to know

/// `GET /api/auth/state`: signed in or not; whether any passkey exists; who holds this one.
pub async fn state(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let key = st.auth.session_key(&headers);
    let st2 = st.clone();
    let k2 = key.clone();
    let res = blocking(move || {
        st2.db.with(|c| {
            let n = count_keys(c)?;
            let who: Option<(String, String)> = match &k2 {
                Some(id) => c.query_row("SELECT name, person FROM keys WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?,
                None => None,
            };
            Ok((n, who))
        })
    })
    .await;
    match res {
        Ok(Ok((n, who))) => json_ok(&json!({
            "signedIn": key.is_some() && who.is_some(), "hasKeys": n > 0,
            "key": who.as_ref().map(|w| &w.0), "person": who.as_ref().map(|w| &w.1),
            "passkeysHere": st.auth.place(&headers).is_some(),
        })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// Who edits, for the sites' revisions: the person who holds the passkey, else its name.
pub fn person(st: &Shared, headers: &HeaderMap) -> String {
    let Some(id) = st.auth.session_key(headers) else { return "admin".into() };
    st.db
        .with(|c| c.query_row("SELECT CASE WHEN person != '' THEN person ELSE name END FROM keys WHERE id = ?1", [&id], |r| r.get::<_, String>(0)).optional())
        .ok()
        .flatten()
        .unwrap_or_else(|| "admin".into())
}

/// The common start of the passkey requests: the admin is on, the page is ours, passkeys work here.
async fn begin<'a>(st: &'a Shared, headers: &HeaderMap) -> Result<(&'a Auth, String, String), Response> {
    let auth = &st.auth;
    if !same_origin(headers) {
        return Err(error(StatusCode::FORBIDDEN, "запрос пришёл не со страницы админки"));
    }
    let Some((rp, origin)) = auth.place(headers) else {
        let at = auth.host.as_deref().map_or_else(|| "по https".to_owned(), |h| format!("на https://{h}"));

        return Err(error(StatusCode::BAD_REQUEST, &format!("ключи работают только {at} (или на localhost)")));
    };
    Ok((auth, rp, origin))
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|_| error(StatusCode::BAD_REQUEST, "непонятный запрос"))
}

fn b64(s: &str) -> Result<Vec<u8>, Response> {
    URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).map_err(|_| error(StatusCode::BAD_REQUEST, "непонятный запрос"))
}

// ---------------------------------------------------------------- signing in

/// `POST /admin/passkey/options`: a challenge for signing in.
pub async fn sign_in_options(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let (auth, rp, _) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    json_ok(&json!({ "challenge": auth.new_challenge(false), "rpId": rp, "timeout": CHALLENGE_WAIT.as_millis() as u64 }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignInIn {
    id: String,
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    authenticator_data: String,
    signature: String,
}

/// `POST /admin/passkey/sign-in`: the signed challenge; a session when the key is one of ours.
pub async fn sign_in(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let (auth, rp, origin) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let checked = (|| -> Result<(SignInIn, Vec<u8>, Vec<u8>, Vec<u8>, String), Response> {
        let input: SignInIn = parse(&body)?;
        let (cd, ad, sig) = (b64(&input.client_data_json)?, b64(&input.authenticator_data)?, b64(&input.signature)?);
        let ch = passkey::challenge_of(&cd).unwrap_or_default();
        if !auth.take_challenge(&ch, false) {
            return Err(error(StatusCode::BAD_REQUEST, "вход устарел: попробуйте ещё раз"));
        }
        Ok((input, cd, ad, sig, ch))
    })();
    let (input, cd, ad, sig, ch) = match checked {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (st2, id, rp2) = (st.clone(), input.id.clone(), rp.clone());
    let key = match blocking(move || st2.db.with(|c| public_key(c, &id, &rp2))).await {
        Ok(Ok(k)) => k,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    let Some(key) = key else {
        return error(StatusCode::UNAUTHORIZED, "этого ключа нет в админке: войдите другим или добавьте его изнутри админки");
    };
    if let Err(e) = passkey::check_sign_in(&cd, &ad, &sig, &key, &ch, &Place { rp_id: &rp, origin: &origin }) {
        eprintln!("admin sign-in refused: {e}");
        return error(StatusCode::UNAUTHORIZED, "ключ не подошёл");
    }
    let (st2, id) = (st.clone(), input.id.clone());
    let _ = blocking(move || st2.db.with(|c| c.execute("UPDATE keys SET used = ?2 WHERE id = ?1", params![id, now_rfc3339()])))
        .await;
    let token = auth.start(&input.id);
    with_cookies(json_ok(&json!({ "ok": true })), &[session_cookie(&headers, &token)])
}

/// `POST /admin/logout`
pub async fn logout(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let auth = &st.auth;
    if !same_origin(&headers) {
        return error(StatusCode::FORBIDDEN, "запрос пришёл не со страницы админки");
    }
    auth.end(&headers);
    let mut cookies = vec![format!("{SESSION_PLAIN}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax")];
    if https(&headers) {
        cookies.push(format!("{SESSION_TLS}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax"));
    }
    with_cookies(json_ok(&json!({ "ok": true })), &cookies)
}

// ---------------------------------------------------------------- making a passkey

#[derive(Deserialize, Default)]
struct SetupIn {
    #[serde(default)]
    setup: String,
}

/// Who may make a key: someone signed in, or (while there is none) whoever has the one-time link.
fn may_make(auth: &Auth, headers: &HeaderMap, setup: &str) -> Result<(), Response> {
    if !setup.is_empty() {
        return if auth.setup_is(setup) {
            Ok(())
        } else {
            Err(error(StatusCode::FORBIDDEN, "ссылка для первого ключа уже не действует: ключ создан или сервер перезапущен (новая ссылка — в журнале сервера)"))
        };
    }
    if auth.signed_in(headers) { Ok(()) } else { Err(error(StatusCode::UNAUTHORIZED, "сначала войдите")) }
}

/// `POST /admin/passkey/new-options` `{ setup? }`: what the browser needs to make a passkey.
pub async fn new_key_options(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let (auth, rp, _) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let input: SetupIn = if body.is_empty() { SetupIn::default() } else { match parse(&body) { Ok(i) => i, Err(r) => return r } };
    if let Err(r) = may_make(auth, &headers, &input.setup) {
        return r;
    }
    let (st2, rp2) = (st.clone(), rp.clone());
    let have = match blocking(move || st2.db.with(|c| key_ids(c, &rp2))).await {
        Ok(Ok(ids)) => ids,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    json_ok(&json!({
        "challenge": auth.new_challenge(true),
        "rp": { "id": rp, "name": "WebAdmin" },
        "user": { "id": URL_SAFE_NO_PAD.encode(USER_ID), "name": "admin", "displayName": "WebAdmin" },
        "timeout": CHALLENGE_WAIT.as_millis() as u64,
        "exclude": have,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewKeyIn {
    id: String,
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    authenticator_data: String,
    public_key: String,
    alg: i64,
    /// What the page guessed (the device), when the key's maker is unknown.
    #[serde(default)]
    name: String,
    #[serde(default)]
    setup: String,
}

/// `POST /admin/passkey/new`: the made passkey; with the one-time link it also signs in.
pub async fn new_key(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let (auth, rp, origin) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let input: NewKeyIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    if let Err(r) = may_make(auth, &headers, &input.setup) {
        return r;
    }
    let decoded = (|| Ok::<_, Response>((b64(&input.client_data_json)?, b64(&input.authenticator_data)?, b64(&input.public_key)?, b64(&input.id)?)))();
    let (cd, ad, spki, raw_id) = match decoded {
        Ok(x) => x,
        Err(r) => return r,
    };
    let ch = passkey::challenge_of(&cd).unwrap_or_default();
    if !auth.take_challenge(&ch, true) {
        return error(StatusCode::BAD_REQUEST, "создание ключа устарело: попробуйте ещё раз");
    }
    let key = match passkey::check_new_key(&cd, &ad, &spki, input.alg, &raw_id, &ch, &Place { rp_id: &rp, origin: &origin }) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("admin passkey refused: {e}");
            return error(StatusCode::BAD_REQUEST, "ключ не подошёл: попробуйте ещё раз");
        }
    };
    let guess: String = input.name.chars().filter(|c| !c.is_control()).take(60).collect();
    let name = passkey::maker(&key.aaguid).map(str::to_owned).unwrap_or_else(|| if guess.trim().is_empty() { "Ключ".into() } else { guess.trim().to_owned() });
    let id = URL_SAFE_NO_PAD.encode(&key.id);
    let (st2, id2, name2, rp2) = (st.clone(), id.clone(), name.clone(), rp.clone());
    let saved = blocking(move || {
        st2.db.with(|c| {
            c.execute(
                "INSERT INTO keys (id, public_key, rp_id, name, created) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id2, key.public_key, rp2, name2, now_rfc3339()],
            )
        })
    })
    .await;
    match saved {
        Ok(Ok(_)) => {}
        Ok(Err(rusqlite::Error::SqliteFailure(e, _))) if e.code == rusqlite::ErrorCode::ConstraintViolation => {
            return error(StatusCode::CONFLICT, "этот ключ уже добавлен");
        }
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    }
    if input.setup.is_empty() {
        return json_ok(&json!({ "ok": true, "name": name }));
    }
    auth.close_setup();
    let token = auth.start(&id);
    with_cookies(json_ok(&json!({ "ok": true, "name": name })), &[session_cookie(&headers, &token)])
}

// ---------------------------------------------------------------- the keys, in the admin

fn public_key(c: &Connection, id: &str, rp: &str) -> rusqlite::Result<Option<Vec<u8>>> {
    c.query_row("SELECT public_key FROM keys WHERE id = ?1 AND rp_id = ?2", [id, rp], |r| r.get(0)).optional()
}

fn key_ids(c: &Connection, rp: &str) -> rusqlite::Result<Vec<String>> {
    let mut q = c.prepare("SELECT id FROM keys WHERE rp_id = ?1")?;
    q.query_map([rp], |r| r.get(0))?.collect()
}

pub fn count_keys(c: &Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT count(*) FROM keys", [], |r| r.get(0))
}

/// `GET /api/keys`: the passkeys that open the admin.
pub async fn keys(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let current = st.auth.session_key(&headers).unwrap_or_default();
    let here = st.auth.place(&headers).map(|p| p.0).unwrap_or_default();
    let st2 = st.clone();
    let rows = blocking(move || {
        st2.db.with(|c| {
            let mut q = c.prepare("SELECT id, name, person, rp_id, created, used FROM keys ORDER BY created")?;
            q.query_map([], |r| {
                let id: String = r.get(0)?;
                let rp: String = r.get(3)?;
                Ok(json!({ "id": id, "name": r.get::<_, String>(1)?, "person": r.get::<_, String>(2)?, "site": rp, "here": rp == here,
                           "current": id == current, "created": r.get::<_, String>(4)?, "used": r.get::<_, Option<String>>(5)? }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
    })
    .await;
    match rows {
        Ok(Ok(keys)) => json_ok(&json!({ "keys": keys })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct KeyIn {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    person: Option<String>,
}

/// `POST /api/keys/{id}` `{ name?, person? }`: renames a key or says whose it is.
pub async fn update_key(State(st): State<Shared>, Path(id): Path<String>, body: Bytes) -> Response {
    let input: KeyIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let clean = |s: Option<String>| s.map(|s| s.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_owned());
    let (name, person) = (clean(input.name), clean(input.person));
    if name.as_deref() == Some("") {
        return error(StatusCode::BAD_REQUEST, "у ключа должно быть название");
    }
    let st2 = st.clone();
    let done = blocking(move || {
        st2.db.with(|c| {
            let mut n = 0;
            if let Some(name) = &name {
                n += c.execute("UPDATE keys SET name = ?2 WHERE id = ?1", params![id, name])?;
            }
            if let Some(person) = &person {
                n += c.execute("UPDATE keys SET person = ?2 WHERE id = ?1", params![id, person])?;
            }
            Ok(n)
        })
    })
    .await;
    match done {
        Ok(Ok(0)) => error(StatusCode::NOT_FOUND, "такого ключа нет"),
        Ok(Ok(_)) => json_ok(&json!({ "ok": true })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `DELETE /api/keys/{id}`: the key no longer opens the admin; its sessions end. The last key stays.
pub async fn remove_key(State(st): State<Shared>, Path(id): Path<String>) -> Response {
    let (st2, id2) = (st.clone(), id.clone());
    let done = blocking(move || {
        st2.db.with(|c| {
            let tx = c.transaction()?;
            let rp: Option<String> = tx.query_row("SELECT rp_id FROM keys WHERE id = ?1", [&id2], |r| r.get(0)).optional()?;
            let Some(rp) = rp else { return Ok(Err(StatusCode::NOT_FOUND)) };
            let left: i64 = tx.query_row("SELECT count(*) FROM keys WHERE rp_id = ?1", [&rp], |r| r.get(0))?;
            if left <= 1 {
                return Ok(Err(StatusCode::CONFLICT));
            }
            tx.execute("DELETE FROM keys WHERE id = ?1", [&id2])?;
            tx.commit()?;
            Ok(Ok(()))
        })
    })
    .await;
    match done {
        Ok(Ok(Ok(()))) => {
            st.auth.end_key(&id);
            json_ok(&json!({ "ok": true }))
        }
        Ok(Ok(Err(StatusCode::CONFLICT))) => error(StatusCode::CONFLICT, "это последний ключ: без него в админку не войти"),
        Ok(Ok(Err(_))) => error(StatusCode::NOT_FOUND, "такого ключа нет"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_and_places() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, HeaderValue::from_static("a=1; __Host-admin=tok; b=2"));
        h.append(header::COOKIE, HeaderValue::from_static("admin=plain"));
        assert_eq!(cookie(&h, SESSION_TLS), Some("tok"));
        assert_eq!(cookie(&h, SESSION_PLAIN), Some("plain"));
        assert_eq!(cookie(&h, "c"), None);

        let auth = Auth::new(Some("admin.pdfmx.com".into()));
        let place = |host: &'static str, tls: bool| {
            let mut h = HeaderMap::new();
            h.insert(header::HOST, HeaderValue::from_static(host));
            if tls {
                h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
            }
            auth.place(&h)
        };
        assert_eq!(place("admin.pdfmx.com", true), Some(("admin.pdfmx.com".into(), "https://admin.pdfmx.com".into())));
        assert_eq!(place("admin.pdfmx.com", false), None, "only over https");
        assert_eq!(place("pdfmx.com", true), None, "only on the admin's domain");
        assert_eq!(place("localhost:8080", false), Some(("localhost".into(), "http://localhost:8080".into())));
        assert_eq!(place("pdf.localhost:8080", false), Some(("pdf.localhost".into(), "http://pdf.localhost:8080".into())));
        assert_eq!(place("127.0.0.1:8080", false), None, "passkeys need a name, not an address");
        assert!(ct_eq(b"abc", b"abc") && !ct_eq(b"abc", b"abd") && !ct_eq(b"abc", b"ab"));
    }
}
