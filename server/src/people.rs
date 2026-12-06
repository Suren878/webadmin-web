//! The people in the admin, for admins: who is there and in which role, invitations (a one-time
//! link that makes the invited person's passkey), a new role, a new link for someone who lost
//! their device, removal.
//!
//! Roles: an admin can do everything; a manager works with the sites (articles, visits, SEO) but
//! not with the servers, Google or the people. There is always an admin who can sign in.

use axum::{
    Extension,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;

use crate::{
    Shared,
    auth::{Who, clean_name, hash},
    util::{blocking, db_error, error, json_ok, now_rfc3339, now_secs},
};

/// How long an invitation link works.
pub const INVITE_DAYS: i64 = 7;

fn role_of(s: &str) -> Option<&'static str> {
    match s {
        "admin" => Some("admin"),
        "manager" => Some("manager"),
        _ => None,
    }
}

/// A new invitation for a person (an older one stops working): the code for their link.
fn invite(st: &Shared, c: &Connection, person: i64) -> rusqlite::Result<(String, i64)> {
    let code = st.auth.token(24);
    let until = now_secs() + INVITE_DAYS * 86_400;
    c.execute("INSERT OR REPLACE INTO invites (person, code, until) VALUES (?1, ?2, ?3)", params![person, hash(&code).as_slice(), until])?;
    Ok((code, until))
}

/// Admins other than `person` who can sign in (have a key).
fn other_admins(c: &Connection, person: i64) -> rusqlite::Result<i64> {
    c.query_row(
        "SELECT count(*) FROM people p WHERE p.role = 'admin' AND p.id != ?1 AND EXISTS (SELECT 1 FROM keys k WHERE k.owner = p.id)",
        [person],
        |r| r.get(0),
    )
}

/// `GET /api/people`
pub async fn list(State(st): State<Shared>, Extension(who): Extension<Who>) -> Response {
    let st2 = st.clone();
    let rows = blocking(move || {
        st2.db.with(|c| {
            let now = now_secs();
            let mut q = c.prepare(
                "SELECT p.id, p.name, p.role, p.created, (SELECT count(*) FROM keys k WHERE k.owner = p.id), (SELECT max(used) FROM keys k WHERE k.owner = p.id),
                        (SELECT until FROM invites i WHERE i.person = p.id AND i.until > ?1)
                 FROM people p ORDER BY p.id",
            )?;
            q.query_map([now], |r| {
                let id: i64 = r.get(0)?;
                Ok(json!({
                    "id": id, "name": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?, "created": r.get::<_, String>(3)?,
                    "keys": r.get::<_, i64>(4)?, "used": r.get::<_, Option<String>>(5)?, "invite": r.get::<_, Option<i64>>(6)?,
                    "me": id == who.person,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
    })
    .await;
    match rows {
        Ok(Ok(people)) => json_ok(&json!({ "people": people, "inviteDays": INVITE_DAYS })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct PersonIn {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    role: Option<String>,
}

/// `POST /api/people` `{ name, role }`: a new person and the link that makes their passkey.
pub async fn add(State(st): State<Shared>, body: Bytes) -> Response {
    let Ok(input) = serde_json::from_slice::<PersonIn>(&body) else { return error(StatusCode::BAD_REQUEST, "непонятный запрос") };
    let name = clean_name(input.name.as_deref().unwrap_or(""));
    if name.is_empty() {
        return error(StatusCode::BAD_REQUEST, "как зовут участника?");
    }
    let Some(role) = role_of(input.role.as_deref().unwrap_or("manager")) else { return error(StatusCode::BAD_REQUEST, "роль: admin или manager") };
    let st2 = st.clone();
    let made = blocking(move || {
        st2.db.with(|c| {
            let mut handle = [0u8; 16];
            SystemRandom::new().fill(&mut handle).expect("system random");
            let tx = c.transaction()?;
            tx.execute("INSERT INTO people (name, role, handle, created) VALUES (?1, ?2, ?3, ?4)", params![name, role, handle.as_slice(), now_rfc3339()])?;
            let id = tx.last_insert_rowid();
            let (code, until) = invite(&st2, &tx, id)?;
            tx.commit()?;
            Ok((id, code, until))
        })
    })
    .await;
    match made {
        Ok(Ok((id, code, until))) => json_ok(&json!({ "id": id, "code": code, "until": until })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `POST /api/people/{id}` `{ name?, role? }`: renames a person or gives them another role.
pub async fn update(State(st): State<Shared>, Path(id): Path<i64>, body: Bytes) -> Response {
    let Ok(input) = serde_json::from_slice::<PersonIn>(&body) else { return error(StatusCode::BAD_REQUEST, "непонятный запрос") };
    let name = input.name.as_deref().map(clean_name);
    if name.as_deref() == Some("") {
        return error(StatusCode::BAD_REQUEST, "у участника должно быть имя");
    }
    let role = match input.role.as_deref().map(role_of) {
        Some(None) => return error(StatusCode::BAD_REQUEST, "роль: admin или manager"),
        Some(Some(r)) => Some(r),
        None => None,
    };
    let st2 = st.clone();
    let done = blocking(move || {
        st2.db.with(|c| {
            let tx = c.transaction()?;
            let Some(was): Option<String> = tx.query_row("SELECT role FROM people WHERE id = ?1", [id], |r| r.get(0)).optional()? else {
                return Ok(Err(StatusCode::NOT_FOUND));
            };
            if was == "admin" && role == Some("manager") && other_admins(&tx, id)? == 0 {
                return Ok(Err(StatusCode::CONFLICT));
            }
            if let Some(name) = &name {
                tx.execute("UPDATE people SET name = ?2 WHERE id = ?1", params![id, name])?;
            }
            if let Some(role) = role {
                tx.execute("UPDATE people SET role = ?2 WHERE id = ?1", params![id, role])?;
            }
            tx.commit()?;
            Ok(Ok(()))
        })
    })
    .await;
    match done {
        Ok(Ok(Ok(()))) => {
            if let Some(r) = role {
                st.auth.set_role(id, r == "admin");
            }
            json_ok(&json!({ "ok": true }))
        }
        Ok(Ok(Err(StatusCode::CONFLICT))) => error(StatusCode::CONFLICT, "это единственный админ: сначала сделайте админом кого-то ещё"),
        Ok(Ok(Err(_))) => error(StatusCode::NOT_FOUND, "такого участника нет"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `DELETE /api/people/{id}`: the person, their passkeys and invitation go; their sessions end.
pub async fn remove(State(st): State<Shared>, Path(id): Path<i64>) -> Response {
    let st2 = st.clone();
    let done = blocking(move || {
        st2.db.with(|c| {
            let tx = c.transaction()?;
            let Some(role): Option<String> = tx.query_row("SELECT role FROM people WHERE id = ?1", [id], |r| r.get(0)).optional()? else {
                return Ok(Err(StatusCode::NOT_FOUND));
            };
            if role == "admin" && other_admins(&tx, id)? == 0 {
                return Ok(Err(StatusCode::CONFLICT));
            }
            tx.execute("DELETE FROM keys WHERE owner = ?1", [id])?;
            tx.execute("DELETE FROM invites WHERE person = ?1", [id])?;
            tx.execute("DELETE FROM people WHERE id = ?1", [id])?;
            tx.commit()?;
            Ok(Ok(()))
        })
    })
    .await;
    match done {
        Ok(Ok(Ok(()))) => {
            st.auth.end_person(id);
            json_ok(&json!({ "ok": true }))
        }
        Ok(Ok(Err(StatusCode::CONFLICT))) => error(StatusCode::CONFLICT, "это единственный админ: без него в админке некому будет управлять"),
        Ok(Ok(Err(_))) => error(StatusCode::NOT_FOUND, "такого участника нет"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `POST /api/people/{id}/invite`: a new link for the person (the old one stops working); also for
/// someone who lost their device: the link adds a passkey to their own.
pub async fn reinvite(State(st): State<Shared>, Path(id): Path<i64>) -> Response {
    let st2 = st.clone();
    let made = blocking(move || {
        st2.db.with(|c| {
            if c.query_row("SELECT 1 FROM people WHERE id = ?1", [id], |_| Ok(())).optional()?.is_none() {
                return Ok(None);
            }
            invite(&st2, c, id).map(Some)
        })
    })
    .await;
    match made {
        Ok(Ok(Some((code, until)))) => json_ok(&json!({ "code": code, "until": until })),
        Ok(Ok(None)) => error(StatusCode::NOT_FOUND, "такого участника нет"),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}

/// `DELETE /api/people/{id}/invite`: the link stops working.
pub async fn cancel_invite(State(st): State<Shared>, Path(id): Path<i64>) -> Response {
    match blocking(move || st.db.with(|c| c.execute("DELETE FROM invites WHERE person = ?1", [id]))).await {
        Ok(Ok(_)) => json_ok(&json!({ "ok": true })),
        Ok(Err(e)) => db_error(e),
        Err(r) => r,
    }
}
