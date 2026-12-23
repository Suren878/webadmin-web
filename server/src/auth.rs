//! Who may use the admin: the people in it (`people`), each signing in with their own passkeys
//! saved for the admin's domain (Face ID, Touch ID, or a phone nearby). The first person, an
//! admin, makes their passkey with a one-time link the server prints at start while there is no
//! key (`/webadmin/#setup=…`); an admin invites the others with a link of their own
//! (`#invite=…`, `people.rs`), as an admin or a manager. A browser that signed in gets a session
//! cookie for 30 days, held in memory and kept in the database (`sessions`, only the SHA-256 of
//! the cookie): a restart, an update of the admin, signs nobody out.
//!
//! A weighty action — what could hand the server, its keys or the admin to someone else: the
//! source of updates and putting one in, the site servers, the people and their keys, the Google
//! account, the AI runner's key — needs the passkey to have been used in the last ten minutes:
//! at sign-in, or by confirming (`/api/auth/confirm`). A script that got into a signed-in page
//! (another page of the same domain) cannot do one without the person touching their key.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Extension,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use crate::{
    Shared,
    passkey::{self, Place},
    util::{blocking, db_error, error, json_ok, now_rfc3339, now_secs, same_origin},
};
/// Session cookie: `__Host-` (HTTPS only, this host only) behind TLS, a plain name on local HTTP.
/// Under a path (`BASE_PATH`, e.g. tools.example.com/webadmin) it is `__Secure-admin` and is sent only to
/// that path: the site on the same domain never gets it.
const SESSION_TLS: &str = "__Host-admin";
const SESSION_TLS_UNDER: &str = "__Secure-admin";
const SESSION_PLAIN: &str = "admin";
const SESSION_DAYS: u64 = 30;
/// How long a passkey prompt may stay open.
const CHALLENGE_WAIT: Duration = Duration::from_secs(300);
/// The signed part of a challenge: 16 random bytes, its end (seconds), its kind.
const CHALLENGE_PART: usize = 25;
const MAX_SESSIONS: usize = 200;
/// How long after the passkey was last used a weighty action goes through.
const FRESH: Duration = Duration::from_secs(10 * 60);
/// The passkey user handle of the first admin (and of the keys made before there were people).
const FIRST_HANDLE: &[u8] = b"admin";

// ---------------------------------------------------------------- state

/// Who a signed-in browser is: the passkey it signed in with and the person who holds it.
#[derive(Clone, Debug)]
pub struct Who {
    pub key: String,
    pub person: i64,
    /// An admin (servers, Google, people) or a manager.
    pub admin: bool,
    /// The passkey was used in the last ten minutes: weighty actions go through.
    pub fresh: bool,
}

struct Session {
    /// Removing the key or the person ends the session; a new role applies at once.
    who: Who,
    until: Instant,
    /// When the passkey was last used (at sign-in, or confirming an action), if lately enough to
    /// matter: a session brought back after a restart may have none.
    confirmed: Option<Instant>,
}

impl Session {
    fn fresh(&self) -> bool {
        self.confirmed.is_some_and(|c| c.elapsed() < FRESH)
    }
}

/// What a challenge is for: it cannot be used for another.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    SignIn = 0,
    Make = 1,
    Confirm = 2,
}

pub struct Auth {
    /// The admin's domain (`admin.example.com`); `None`: whatever host is asked, over HTTPS.
    pub host: Option<String>,
    /// The path the admin is served under (`/webadmin`), or empty: the whole domain.
    base: String,
    /// SHA-256 of the cookie value → session.
    sessions: Mutex<HashMap<[u8; 32], Session>>,
    /// The database the sessions are kept in (`keep_in`); none in tests.
    store: Mutex<Option<Connection>>,
    /// Challenges are signed with this key (of this run) and carry their kind and end: nothing
    /// is kept for one given out, so no number of strangers asking for challenges can push out
    /// the one a person is signing (a list of them could be flooded).
    challenge_key: hmac::Key,
    /// The challenges used up, by their random part, until they end. A challenge counts as used
    /// only once a key has signed it, so strangers cannot fill this.
    spent: Mutex<HashMap<[u8; 16], i64>>,
    /// The one-time code of the link that makes the first passkey.
    setup: Mutex<Option<String>>,
    rng: SystemRandom,
}

impl Auth {
    pub fn new(host: Option<String>) -> Self {
        let rng = SystemRandom::new();
        Self {
            host,
            base: String::new(),
            sessions: Mutex::new(HashMap::new()),
            store: Mutex::new(None),
            challenge_key: hmac::Key::generate(hmac::HMAC_SHA256, &rng).expect("system random"),
            spent: Mutex::new(HashMap::new()),
            setup: Mutex::new(None),
            rng,
        }
    }

    /// Served under a path (`/webadmin`): the session cookie goes only there.
    pub fn under(mut self, base: &str) -> Self {
        self.base = base.to_owned();
        self
    }

    /// Sessions kept in the admin's database (its table `sessions`), on a connection of their own:
    /// the open ones come back, with the role their person has now; those of a key or a person
    /// removed meanwhile do not.
    pub fn keep_in(self, path: &std::path::Path) -> Result<Self, String> {
        let c = Connection::open(path).map_err(|e| e.to_string())?;
        let now = now_secs();
        let rows = (|| -> rusqlite::Result<Vec<(Vec<u8>, Who, i64, i64)>> {
            c.busy_timeout(Duration::from_secs(5))?;
            c.execute("DELETE FROM sessions WHERE until <= ?1 OR key NOT IN (SELECT id FROM keys)", [now])?;
            let mut q = c.prepare(
                "SELECT s.hash, s.key, s.person, p.role, s.until, s.confirmed FROM sessions s
                   JOIN keys k ON k.id = s.key AND k.owner = s.person JOIN people p ON p.id = s.person",
            )?;
            q.query_map([], |r| {
                let who = Who { key: r.get(1)?, person: r.get(2)?, admin: r.get::<_, String>(3)? == "admin", fresh: false };
                Ok((r.get(0)?, who, r.get(4)?, r.get(5)?))
            })?
            .collect()
        })()
        .map_err(|e| e.to_string())?;
        {
            let at = Instant::now();
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            for (hash, who, until, confirmed) in rows {
                let Ok(hash) = <[u8; 32]>::try_from(hash) else { continue };
                let ago = Duration::from_secs(now.saturating_sub(confirmed).max(0) as u64);
                let confirmed = (ago < FRESH).then(|| at.checked_sub(ago)).flatten();
                sessions.insert(hash, Session { who, until: at + Duration::from_secs(until.saturating_sub(now).max(0) as u64), confirmed });
            }
        }
        *self.store.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
        Ok(self)
    }

    /// A change of the sessions, in the database too (when they are kept there). A failure is
    /// logged: the session still works until a restart.
    fn keep(&self, sql: &str, args: impl rusqlite::Params) {
        if let Some(c) = self.store.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && let Err(e) = c.execute(sql, args)
        {
            eprintln!("admin sessions: cannot save a change: {e}");
        }
    }

    /// The path the admin is served under, or empty.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// This browser's session cookie, if it sent one.
    fn session_of<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        let tls = if self.base.is_empty() { SESSION_TLS } else { SESSION_TLS_UNDER };
        cookie(headers, tls).or_else(|| cookie(headers, SESSION_PLAIN))
    }

    /// `Set-Cookie` for a session (`Some(token)`) or for its end (`None`).
    fn session_cookie(&self, headers: &HeaderMap, token: Option<&str>) -> Vec<String> {
        let (tls, path) = if self.base.is_empty() { (SESSION_TLS, "/") } else { (SESSION_TLS_UNDER, self.base.as_str()) };
        match token {
            Some(t) if https(headers) => vec![format!("{tls}={t}; Path={path}; Max-Age={}; HttpOnly; Secure; SameSite=Lax", SESSION_DAYS * 86_400)],
            Some(t) => vec![format!("{SESSION_PLAIN}={t}; Path={path}; Max-Age={}; HttpOnly; SameSite=Lax", SESSION_DAYS * 86_400)],
            None => {
                let mut out = vec![format!("{SESSION_PLAIN}=; Path={path}; Max-Age=0; HttpOnly; SameSite=Lax")];
                if https(headers) {
                    out.push(format!("{tls}=; Path={path}; Max-Age=0; HttpOnly; Secure; SameSite=Lax"));
                }
                out
            }
        }
    }

    pub(crate) fn token(&self, bytes: usize) -> String {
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

    /// Who is signed in in this browser.
    pub fn who(&self, headers: &HeaderMap) -> Option<Who> {
        let hash = self.session_of(headers).map(hash)?;
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.get(&hash).filter(|s| s.until > Instant::now()).map(|s| Who { fresh: s.fresh(), ..s.who.clone() })
    }

    /// The person of this browser's session has just used their passkey.
    fn confirm(&self, headers: &HeaderMap) {
        let Some(hash) = self.session_of(headers).map(hash) else { return };
        if let Some(s) = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&hash) {
            s.confirmed = Some(Instant::now());
        }
        self.keep("UPDATE sessions SET confirmed = ?2 WHERE hash = ?1", params![hash.as_slice(), now_secs()]);
    }

    /// A new session; returns the cookie value.
    fn start(&self, who: Who) -> String {
        let token = self.token(32);
        let now = Instant::now();
        let (secs, days) = (now_secs(), SESSION_DAYS * 86_400);
        let (oldest, key, person) = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.retain(|_, s| s.until > now);
            let oldest = (sessions.len() >= MAX_SESSIONS).then(|| sessions.iter().min_by_key(|(_, s)| s.until).map(|(k, _)| *k)).flatten();
            if let Some(o) = &oldest {
                sessions.remove(o);
            }
            let (key, person) = (who.key.clone(), who.person);
            sessions.insert(hash(&token), Session { who, until: now + Duration::from_secs(days), confirmed: Some(now) });
            (oldest, key, person)
        };
        self.keep("DELETE FROM sessions WHERE until <= ?1", [secs]);
        if let Some(o) = oldest {
            self.keep("DELETE FROM sessions WHERE hash = ?1", [o.as_slice()]);
        }
        self.keep(
            "INSERT OR REPLACE INTO sessions (hash, key, person, until, confirmed) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![hash(&token).as_slice(), key, person, secs + days as i64, secs],
        );
        token
    }

    fn end(&self, headers: &HeaderMap) {
        let Some(h) = self.session_of(headers).map(hash) else { return };
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
        self.keep("DELETE FROM sessions WHERE hash = ?1", [h.as_slice()]);
    }

    fn end_key(&self, key: &str) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, s| s.who.key != key);
        self.keep("DELETE FROM sessions WHERE key = ?1", [key]);
    }

    /// The person is gone: their sessions end.
    pub fn end_person(&self, person: i64) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, s| s.who.person != person);
        self.keep("DELETE FROM sessions WHERE person = ?1", [person]);
    }

    /// The person's new role, in their open sessions too.
    pub fn set_role(&self, person: i64, admin: bool) {
        for s in self.sessions.lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
            if s.who.person == person {
                s.who.admin = admin;
            }
        }
    }

    /// A challenge: 16 random bytes, when it ends, what it is for, and the signature of the three.
    fn new_challenge(&self, kind: Kind) -> String {
        let mut part = [0u8; CHALLENGE_PART];
        self.rng.fill(&mut part[..16]).expect("system random");
        part[16..24].copy_from_slice(&(now_secs() + CHALLENGE_WAIT.as_secs() as i64).to_be_bytes());
        part[24] = kind as u8;
        let mut ch = part.to_vec();
        ch.extend_from_slice(hmac::sign(&self.challenge_key, &part).as_ref());
        URL_SAFE_NO_PAD.encode(ch)
    }

    /// The challenge a browser signed: ours, fresh, of this kind and not used yet. Its random
    /// part and end, for `spend_challenge` once the key has checked out.
    fn check_challenge(&self, ch: &str, kind: Kind) -> Option<([u8; 16], i64)> {
        let raw = URL_SAFE_NO_PAD.decode(ch).ok()?;
        let (part, tag) = raw.split_at_checked(CHALLENGE_PART)?;
        hmac::verify(&self.challenge_key, part, tag).ok()?;
        let until = i64::from_be_bytes(part[16..24].try_into().ok()?);
        let id: [u8; 16] = part[..16].try_into().ok()?;
        let fresh = until >= now_secs() && part[24] == kind as u8;
        (fresh && !self.spent.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id)).then_some((id, until))
    }

    /// Uses a checked challenge up: false when it already was (the same signature sent twice).
    fn spend_challenge(&self, (id, until): ([u8; 16], i64)) -> bool {
        let now = now_secs();
        let mut spent = self.spent.lock().unwrap_or_else(|e| e.into_inner());
        spent.retain(|_, end| *end >= now);
        spent.insert(id, until).is_none()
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
        self.test_session_as(0, true)
    }

    #[cfg(test)]
    pub fn test_session_as(&self, person: i64, admin: bool) -> String {
        self.start(Who { key: format!("test-key-{person}"), person, admin, fresh: true })
    }

    /// Every session as if its passkey was last used `ago`.
    #[cfg(test)]
    pub fn test_age(&self, ago: Duration) {
        for s in self.sessions.lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
            s.confirmed = Instant::now().checked_sub(ago);
        }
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

/// SHA-256 of a code: what is kept of session cookies and invitation codes.
pub(crate) fn hash(token: &str) -> [u8; 32] {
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

fn with_cookies(mut res: Response, cookies: &[String]) -> Response {
    for c in cookies {
        if let Ok(v) = HeaderValue::from_str(c) {
            res.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    res
}

// ---------------------------------------------------------------- what the page needs to know

/// `GET /api/auth/state`: signed in or not; whether any passkey exists; who this is.
pub async fn state(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let who = st.auth.who(&headers);
    let (st2, w2) = (st.clone(), who.clone());
    let res = blocking(move || {
        st2.db.with(|c| {
            let n = count_keys(c)?;
            let me: Option<(String, String)> = match &w2 {
                Some(w) => c
                    .query_row("SELECT k.name, p.name FROM keys k JOIN people p ON p.id = k.owner WHERE k.id = ?1 AND p.id = ?2", params![w.key, w.person], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?,
                None => None,
            };
            Ok((n, me))
        })
    })
    .await;
    match res {
        Ok(Ok((n, me))) => {
            let me = me.zip(who);
            json_ok(&json!({
                "signedIn": me.is_some(), "hasKeys": n > 0,
                "key": me.as_ref().map(|m| &m.0.0), "person": me.as_ref().map(|m| &m.0.1),
                "personId": me.as_ref().map(|m| m.1.person),
                "role": me.as_ref().map(|m| if m.1.admin { "admin" } else { "manager" }),
                "passkeysHere": st.auth.place(&headers).is_some(),
            }))
        }
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// Who edits, for the sites' revisions: the name of the person signed in.
pub fn person(st: &Shared, headers: &HeaderMap) -> String {
    let Some(who) = st.auth.who(headers) else { return "admin".into() };
    st.db
        .with(|c| c.query_row("SELECT name FROM people WHERE id = ?1", [who.person], |r| r.get::<_, String>(0)).optional())
        .ok()
        .flatten()
        .unwrap_or_else(|| "admin".into())
}

/// The name a person is shown by: no control characters, at most 60 letters.
pub(crate) fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_owned()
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
    json_ok(&json!({ "challenge": auth.new_challenge(Kind::SignIn), "rpId": rp, "timeout": CHALLENGE_WAIT.as_millis() as u64 }))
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
    let checked = (|| -> Result<(SignInIn, Vec<u8>, Vec<u8>, Vec<u8>, String, ([u8; 16], i64)), Response> {
        let input: SignInIn = parse(&body)?;
        let (cd, ad, sig) = (b64(&input.client_data_json)?, b64(&input.authenticator_data)?, b64(&input.signature)?);
        let ch = passkey::challenge_of(&cd).unwrap_or_default();
        let Some(spend) = auth.check_challenge(&ch, Kind::SignIn) else {
            return Err(error(StatusCode::BAD_REQUEST, "вход устарел: попробуйте ещё раз"));
        };
        Ok((input, cd, ad, sig, ch, spend))
    })();
    let (input, cd, ad, sig, ch, spend) = match checked {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (st2, id, rp2) = (st.clone(), input.id.clone(), rp.clone());
    let key = match blocking(move || st2.db.with(|c| public_key(c, &id, &rp2))).await {
        Ok(Ok(k)) => k,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    let Some((key, person, role)) = key else {
        return error(StatusCode::UNAUTHORIZED, "этого ключа нет в админке: войдите другим или попросите админа прислать новое приглашение");
    };
    if let Err(e) = passkey::check_sign_in(&cd, &ad, &sig, &key, &ch, &Place { rp_id: &rp, origin: &origin }) {
        eprintln!("admin sign-in refused: {e}");
        return error(StatusCode::UNAUTHORIZED, "ключ не подошёл");
    }
    if !auth.spend_challenge(spend) {
        return error(StatusCode::BAD_REQUEST, "вход устарел: попробуйте ещё раз");
    }
    let (st2, id) = (st.clone(), input.id.clone());
    let _ = blocking(move || st2.db.with(|c| c.execute("UPDATE keys SET used = ?2 WHERE id = ?1", params![id, now_rfc3339()])))
        .await;
    let token = auth.start(Who { key: input.id, person, admin: role == "admin", fresh: true });
    with_cookies(json_ok(&json!({ "ok": true })), &auth.session_cookie(&headers, Some(&token)))
}

/// The answer to a weighty action when the passkey was not used in the last ten minutes: the
/// page asks for it (`/api/auth/confirm`) and sends the action again.
pub fn confirm_needed() -> Response {
    use axum::response::IntoResponse;
    let body = json!({ "error": "Это действие нужно подтвердить ключом входа", "confirm": true });
    crate::util::private((StatusCode::FORBIDDEN, axum::Json(body)).into_response())
}

/// `POST /api/auth/confirm-options`: a challenge for confirming a weighty action, with the keys
/// of the person signed in.
pub async fn confirm_options(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let (auth, rp, _) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let Some(who) = auth.who(&headers) else { return error(StatusCode::UNAUTHORIZED, "нужно войти") };
    let (st2, rp2) = (st.clone(), rp.clone());
    let keys = match blocking(move || st2.db.with(|c| key_ids(c, &rp2, who.person))).await {
        Ok(Ok(k)) => k,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    json_ok(&json!({ "challenge": auth.new_challenge(Kind::Confirm), "rpId": rp, "timeout": CHALLENGE_WAIT.as_millis() as u64, "allow": keys }))
}

/// `POST /api/auth/confirm`: the challenge signed by a key of the person signed in; their
/// weighty actions go through for the next ten minutes.
pub async fn confirm(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let (auth, rp, origin) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let Some(who) = auth.who(&headers) else { return error(StatusCode::UNAUTHORIZED, "нужно войти") };
    let checked = (|| -> Result<(SignInIn, Vec<u8>, Vec<u8>, Vec<u8>, String, ([u8; 16], i64)), Response> {
        let input: SignInIn = parse(&body)?;
        let (cd, ad, sig) = (b64(&input.client_data_json)?, b64(&input.authenticator_data)?, b64(&input.signature)?);
        let ch = passkey::challenge_of(&cd).unwrap_or_default();
        let Some(spend) = auth.check_challenge(&ch, Kind::Confirm) else {
            return Err(error(StatusCode::BAD_REQUEST, "подтверждение устарело: попробуйте ещё раз"));
        };
        Ok((input, cd, ad, sig, ch, spend))
    })();
    let (input, cd, ad, sig, ch, spend) = match checked {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (st2, id, rp2) = (st.clone(), input.id.clone(), rp.clone());
    let key = match blocking(move || st2.db.with(|c| public_key(c, &id, &rp2))).await {
        Ok(Ok(k)) => k,
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    let Some((key, _, _)) = key.filter(|(_, person, _)| *person == who.person) else {
        return error(StatusCode::UNAUTHORIZED, "это не ваш ключ: подтвердите своим");
    };
    if let Err(e) = passkey::check_sign_in(&cd, &ad, &sig, &key, &ch, &Place { rp_id: &rp, origin: &origin }) {
        eprintln!("admin confirmation refused: {e}");
        return error(StatusCode::UNAUTHORIZED, "ключ не подошёл");
    }
    if !auth.spend_challenge(spend) {
        return error(StatusCode::BAD_REQUEST, "подтверждение устарело: попробуйте ещё раз");
    }
    auth.confirm(&headers);
    let (st2, id) = (st.clone(), input.id.clone());
    let _ = blocking(move || st2.db.with(|c| c.execute("UPDATE keys SET used = ?2 WHERE id = ?1", params![id, now_rfc3339()]))).await;
    json_ok(&json!({ "ok": true }))
}

/// `POST /admin/logout`
pub async fn logout(State(st): State<Shared>, headers: HeaderMap) -> Response {
    let auth = &st.auth;
    if !same_origin(&headers) {
        return error(StatusCode::FORBIDDEN, "запрос пришёл не со страницы админки");
    }
    auth.end(&headers);
    with_cookies(json_ok(&json!({ "ok": true })), &auth.session_cookie(&headers, None))
}

// ---------------------------------------------------------------- making a passkey

/// How a passkey is made: whose it will be.
#[derive(Deserialize, Default)]
struct MakeIn {
    /// the code of the first key's link (`#setup=…`)
    #[serde(default)]
    setup: String,
    /// the code of an invitation (`#invite=…`)
    #[serde(default)]
    invite: String,
    /// with the first key's link: the name of its person
    #[serde(default)]
    who: String,
}

/// Whose the new passkey is.
enum For {
    /// The first person, an admin, by the link the server printed.
    First(String),
    /// An invited person, by their link.
    Invited(i64, [u8; 32]),
    /// The person signed in, for another device.
    Me(i64),
}

/// Who may make a key: whoever has the first key's link (while there is no key), whoever has an
/// invitation, or someone signed in (for themselves).
async fn may_make(st: &Shared, headers: &HeaderMap, input: &MakeIn) -> Result<For, Response> {
    if !input.setup.is_empty() {
        return if st.auth.setup_is(&input.setup) {
            let name = clean_name(&input.who);
            Ok(For::First(if name.is_empty() { "Администратор".into() } else { name }))
        } else {
            Err(error(StatusCode::FORBIDDEN, "ссылка для первого ключа уже не действует: ключ создан или сервер перезапущен (новая ссылка — в журнале сервера)"))
        };
    }
    if !input.invite.is_empty() {
        let code = hash(&input.invite);
        let st2 = st.clone();
        return match blocking(move || st2.db.with(|c| invited(c, &code))).await {
            Ok(Ok(Some((person, _, _, _)))) => Ok(For::Invited(person, code)),
            Ok(Ok(None)) => Err(error(StatusCode::FORBIDDEN, GONE_INVITE)),
            Ok(Err(e)) => Err(db_error(e)),
            Err(r) => Err(r),
        };
    }
    // a key for oneself is a way in for good: the passkey confirms it
    match st.auth.who(headers) {
        Some(w) if w.fresh => Ok(For::Me(w.person)),
        Some(_) => Err(confirm_needed()),
        None => Err(error(StatusCode::UNAUTHORIZED, "сначала войдите")),
    }
}

const GONE_INVITE: &str = "приглашение не действует: оно уже использовано, отменено или устарело. Попросите у админа новое";

/// The person an invitation (by the SHA-256 of its code) is for, while it is good: id, name, role, until.
fn invited(c: &Connection, code: &[u8; 32]) -> rusqlite::Result<Option<(i64, String, String, i64)>> {
    c.query_row(
        "SELECT p.id, p.name, p.role, i.until FROM invites i JOIN people p ON p.id = i.person WHERE i.code = ?1 AND i.until > ?2",
        params![code.as_slice(), crate::util::now_secs()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()
}

/// `POST /api/auth/invite` `{ code }`: whom an invitation is for, before they make their key.
pub async fn invite_info(State(st): State<Shared>, body: Bytes) -> Response {
    let input: MakeIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let code = hash(&input.invite);
    match blocking(move || st.db.with(|c| invited(c, &code))).await {
        Ok(Ok(Some((_, name, role, until)))) => json_ok(&json!({ "name": name, "role": role, "until": until })),
        Ok(Ok(None)) => error(StatusCode::NOT_FOUND, GONE_INVITE),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `POST /api/auth/new-options` `{ setup?, invite?, who? }`: what the browser needs to make a passkey.
pub async fn new_key_options(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let (auth, rp, _) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let input: MakeIn = if body.is_empty() { MakeIn::default() } else { match parse(&body) { Ok(i) => i, Err(r) => return r } };
    let whose = match may_make(&st, &headers, &input).await {
        Ok(f) => f,
        Err(r) => return r,
    };
    // the person's name and user handle, and the keys they have here already
    let (st2, rp2) = (st.clone(), rp.clone());
    let found = blocking(move || {
        st2.db.with(|c| match whose {
            For::First(name) => Ok(Some((name, FIRST_HANDLE.to_vec(), Vec::new()))),
            For::Invited(person, _) | For::Me(person) => {
                let Some((name, handle)) = c.query_row("SELECT name, handle FROM people WHERE id = ?1", [person], |r| Ok((r.get(0)?, r.get(1)?))).optional()? else {
                    return Ok(None);
                };
                Ok(Some((name, handle, key_ids(c, &rp2, person)?)))
            }
        })
    })
    .await;
    let (name, handle, have): (String, Vec<u8>, Vec<String>) = match found {
        Ok(Ok(Some(f))) => f,
        Ok(Ok(None)) => return error(StatusCode::NOT_FOUND, "такого участника нет"),
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    json_ok(&json!({
        "challenge": auth.new_challenge(Kind::Make),
        "rp": { "id": rp, "name": "WebAdmin" },
        "user": { "id": URL_SAFE_NO_PAD.encode(handle), "name": name, "displayName": name },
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
    #[serde(flatten)]
    make: MakeIn,
}

/// `POST /api/auth/new`: the made passkey; with the first key's link or an invitation it also
/// signs in.
pub async fn new_key(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let (auth, rp, origin) = match begin(&st, &headers).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    let input: NewKeyIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let whose = match may_make(&st, &headers, &input.make).await {
        Ok(f) => f,
        Err(r) => return r,
    };
    let decoded = (|| Ok::<_, Response>((b64(&input.client_data_json)?, b64(&input.authenticator_data)?, b64(&input.public_key)?, b64(&input.id)?)))();
    let (cd, ad, spki, raw_id) = match decoded {
        Ok(x) => x,
        Err(r) => return r,
    };
    let ch = passkey::challenge_of(&cd).unwrap_or_default();
    let Some(spend) = auth.check_challenge(&ch, Kind::Make) else {
        return error(StatusCode::BAD_REQUEST, "создание ключа устарело: попробуйте ещё раз");
    };
    let key = match passkey::check_new_key(&cd, &ad, &spki, input.alg, &raw_id, &ch, &Place { rp_id: &rp, origin: &origin }) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("admin passkey refused: {e}");
            return error(StatusCode::BAD_REQUEST, "ключ не подошёл: попробуйте ещё раз");
        }
    };
    if !auth.spend_challenge(spend) {
        return error(StatusCode::BAD_REQUEST, "создание ключа устарело: попробуйте ещё раз");
    }
    let guess: String = input.name.chars().filter(|c| !c.is_control()).take(60).collect();
    let name = passkey::maker(&key.aaguid).map(str::to_owned).unwrap_or_else(|| if guess.trim().is_empty() { "Ключ".into() } else { guess.trim().to_owned() });
    let id = URL_SAFE_NO_PAD.encode(&key.id);
    let signs_in = !matches!(whose, For::Me(_));
    let (st2, id2, name2, rp2) = (st.clone(), id.clone(), name.clone(), rp.clone());
    // the key, of its person (the first one is made now; an invitation is used up)
    let saved = blocking(move || {
        st2.db.with(|c| {
            let tx = c.transaction()?;
            let (person, role): (i64, String) = match whose {
                For::First(who) => {
                    if count_keys(&tx)? > 0 {
                        return Ok(Err(StatusCode::FORBIDDEN));
                    }
                    tx.execute("INSERT INTO people (name, role, handle, created) VALUES (?1, 'admin', ?2, ?3)", params![who, FIRST_HANDLE, now_rfc3339()])?;
                    (tx.last_insert_rowid(), "admin".into())
                }
                For::Invited(person, code) => {
                    if tx.execute("DELETE FROM invites WHERE person = ?1 AND code = ?2", params![person, code.as_slice()])? == 0 {
                        return Ok(Err(StatusCode::GONE));
                    }
                    (person, tx.query_row("SELECT role FROM people WHERE id = ?1", [person], |r| r.get(0))?)
                }
                For::Me(person) => (person, tx.query_row("SELECT role FROM people WHERE id = ?1", [person], |r| r.get(0))?),
            };
            // a key made by a link signs in right away: that is its first use
            let now = now_rfc3339();
            tx.execute(
                "INSERT INTO keys (id, public_key, rp_id, name, owner, created, used) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id2, key.public_key, rp2, name2, person, now, signs_in.then_some(&now)],
            )?;
            tx.commit()?;
            Ok(Ok((person, role)))
        })
    })
    .await;
    let (person, role) = match saved {
        Ok(Ok(Ok(p))) => p,
        Ok(Ok(Err(StatusCode::GONE))) => return error(StatusCode::FORBIDDEN, GONE_INVITE),
        Ok(Ok(Err(_))) => return error(StatusCode::FORBIDDEN, "первый ключ уже создан: войдите им"),
        Ok(Err(rusqlite::Error::SqliteFailure(e, _))) if e.code == rusqlite::ErrorCode::ConstraintViolation => {
            return error(StatusCode::CONFLICT, "этот ключ уже добавлен");
        }
        Ok(Err(e)) => return db_error(e),
        Err(r) => return r,
    };
    if !signs_in {
        return json_ok(&json!({ "ok": true, "name": name }));
    }
    if !input.make.setup.is_empty() {
        auth.close_setup();
    }
    let token = auth.start(Who { key: id, person, admin: role == "admin", fresh: true });
    with_cookies(json_ok(&json!({ "ok": true, "name": name })), &auth.session_cookie(&headers, Some(&token)))
}

// ---------------------------------------------------------------- the keys, in the admin

/// A key that opens the admin here: its public key, its person and their role.
fn public_key(c: &Connection, id: &str, rp: &str) -> rusqlite::Result<Option<(Vec<u8>, i64, String)>> {
    c.query_row("SELECT k.public_key, p.id, p.role FROM keys k JOIN people p ON p.id = k.owner WHERE k.id = ?1 AND k.rp_id = ?2", [id, rp], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .optional()
}

fn key_ids(c: &Connection, rp: &str, person: i64) -> rusqlite::Result<Vec<String>> {
    let mut q = c.prepare("SELECT id FROM keys WHERE rp_id = ?1 AND owner = ?2")?;
    q.query_map(params![rp, person], |r| r.get(0))?.collect()
}

pub fn count_keys(c: &Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT count(*) FROM keys", [], |r| r.get(0))
}

/// `GET /api/keys`: the passkeys of the person signed in.
pub async fn keys(State(st): State<Shared>, Extension(who): Extension<Who>, headers: HeaderMap) -> Response {
    let here = st.auth.place(&headers).map(|p| p.0).unwrap_or_default();
    let st2 = st.clone();
    let rows = blocking(move || {
        st2.db.with(|c| {
            let mut q = c.prepare("SELECT id, name, rp_id, created, used FROM keys WHERE owner = ?1 ORDER BY created")?;
            q.query_map([who.person], |r| {
                let id: String = r.get(0)?;
                let rp: String = r.get(2)?;
                Ok(json!({ "id": id, "name": r.get::<_, String>(1)?, "site": rp, "here": rp == here,
                           "current": id == who.key, "created": r.get::<_, String>(3)?, "used": r.get::<_, Option<String>>(4)? }))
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
    name: String,
}

/// `POST /api/keys/{id}` `{ name }`: renames one's own key.
pub async fn update_key(State(st): State<Shared>, Extension(who): Extension<Who>, Path(id): Path<String>, body: Bytes) -> Response {
    let input: KeyIn = match parse(&body) {
        Ok(i) => i,
        Err(r) => return r,
    };
    let name = clean_name(&input.name);
    if name.is_empty() {
        return error(StatusCode::BAD_REQUEST, "у ключа должно быть название");
    }
    let st2 = st.clone();
    let done = blocking(move || st2.db.with(|c| c.execute("UPDATE keys SET name = ?3 WHERE id = ?1 AND owner = ?2", params![id, who.person, name]))).await;
    match done {
        Ok(Ok(0)) => error(StatusCode::NOT_FOUND, "такого ключа нет"),
        Ok(Ok(_)) => json_ok(&json!({ "ok": true })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `DELETE /api/keys/{id}`: one's own key no longer opens the admin; its sessions end. One's last
/// key stays (without it one could not come back).
pub async fn remove_key(State(st): State<Shared>, Extension(who): Extension<Who>, Path(id): Path<String>) -> Response {
    let (st2, id2) = (st.clone(), id.clone());
    let done = blocking(move || {
        st2.db.with(|c| {
            let tx = c.transaction()?;
            let rp: Option<String> = tx.query_row("SELECT rp_id FROM keys WHERE id = ?1 AND owner = ?2", params![id2, who.person], |r| r.get(0)).optional()?;
            let Some(rp) = rp else { return Ok(Err(StatusCode::NOT_FOUND)) };
            let left: i64 = tx.query_row("SELECT count(*) FROM keys WHERE rp_id = ?1 AND owner = ?2", params![rp, who.person], |r| r.get(0))?;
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
        Ok(Ok(Err(StatusCode::CONFLICT))) => error(StatusCode::CONFLICT, "это ваш последний ключ: без него вы не войдёте. Сначала добавьте другой"),
        Ok(Ok(Err(_))) => error(StatusCode::NOT_FOUND, "такого ключа нет"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_cannot_be_flooded_forged_or_used_twice() {
        let auth = Auth::new(None);
        let mine = auth.new_challenge(Kind::SignIn);
        // strangers asking for any number of challenges do not push out the one being signed
        for _ in 0..5_000 {
            auth.new_challenge(Kind::SignIn);
        }
        let spend = auth.check_challenge(&mine, Kind::SignIn).expect("still good");
        // of its kind only, and ours only
        assert!(auth.check_challenge(&mine, Kind::Make).is_none());
        assert!(auth.check_challenge(&mine, Kind::Confirm).is_none());
        assert!(Auth::new(None).check_challenge(&mine, Kind::SignIn).is_none());
        let mut forged = URL_SAFE_NO_PAD.decode(&mine).unwrap();
        forged[24] = Kind::Confirm as u8;
        assert!(auth.check_challenge(&URL_SAFE_NO_PAD.encode(&forged), Kind::Confirm).is_none());
        assert!(auth.check_challenge("", Kind::SignIn).is_none() && auth.check_challenge("not base64!", Kind::SignIn).is_none());
        // once a key has signed it, it is used up
        assert!(auth.spend_challenge(spend));
        assert!(!auth.spend_challenge(spend));
        assert!(auth.check_challenge(&mine, Kind::SignIn).is_none());
        // and one that has ended is refused
        let mut old = [0u8; CHALLENGE_PART];
        old[16..24].copy_from_slice(&(now_secs() - 1).to_be_bytes());
        let mut ch = old.to_vec();
        ch.extend_from_slice(hmac::sign(&auth.challenge_key, &old).as_ref());
        assert!(auth.check_challenge(&URL_SAFE_NO_PAD.encode(ch), Kind::SignIn).is_none());
    }

    #[test]
    fn cookies_and_places() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, HeaderValue::from_static("a=1; __Host-admin=tok; b=2"));
        h.append(header::COOKIE, HeaderValue::from_static("admin=plain"));
        assert_eq!(cookie(&h, SESSION_TLS), Some("tok"));
        assert_eq!(cookie(&h, SESSION_PLAIN), Some("plain"));
        assert_eq!(cookie(&h, "c"), None);

        let auth = Auth::new(Some("admin.example.com".into()));
        let place = |host: &'static str, tls: bool| {
            let mut h = HeaderMap::new();
            h.insert(header::HOST, HeaderValue::from_static(host));
            if tls {
                h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
            }
            auth.place(&h)
        };
        assert_eq!(place("admin.example.com", true), Some(("admin.example.com".into(), "https://admin.example.com".into())));
        assert_eq!(place("admin.example.com", false), None, "only over https");
        assert_eq!(place("tools.example.com", true), None, "only on the admin's domain");
        assert_eq!(place("localhost:8080", false), Some(("localhost".into(), "http://localhost:8080".into())));
        assert_eq!(place("tools.localhost:8080", false), Some(("tools.localhost".into(), "http://tools.localhost:8080".into())));
        assert_eq!(place("127.0.0.1:8080", false), None, "passkeys need a name, not an address");
        assert!(ct_eq(b"abc", b"abc") && !ct_eq(b"abc", b"abd") && !ct_eq(b"abc", b"ab"));
    }
}
