//! Site releases use independent, operator-registered channels. WebAdmin can
//! request a reviewed revision. No repository URL, shell command or path is accepted.
//! Once a day the admin asks each site's updater for a check by itself (`daily`), so that a
//! new version of a site shows in the bell.
use crate::{
    Shared, auth, servers,
    util::{blocking, db_error, error, json_ok, now_secs, parse},
};
use axum::{
    Extension,
    body::Bytes,
    extract::{Path as Params, State},
    http::StatusCode,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    action: String,
    current: String,
    commit: Option<String>,
}

fn slug(site: &str) -> bool {
    !site.is_empty()
        && site.len() <= 100
        && site
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn sha(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn channel(dir: &Path, server: i64, site: &str, address: &str) -> Option<Value> {
    if server <= 0 || !slug(site) {
        return None;
    }
    let stem = format!("{server}-{site}");
    let file = dir.join(format!("{stem}.status"));
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut v = crate::editorial::read(&file, 128 * 1024).ok()?;
    if v["site"] != site
        || v["server"] != server
        || v["serverUrl"] != address
        || !sha(&v["current"])
    {
        return None;
    }
    let repo = super::checked_repo(v["repo"].as_str()?, v["branch"].as_str()?).ok()?;
    if repo.url != v["repo"] || repo.branch != v["branch"] {
        return None;
    }
    let alive = dir
        .join(format!("{stem}.alive"))
        .symlink_metadata()
        .ok()
        .filter(|m| m.is_file())
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age.as_secs() < 30);
    v.as_object_mut()?.retain(|k, _| {
        matches!(
            k.as_str(),
            "site"
                | "server"
                | "origin"
                | "repo"
                | "branch"
                | "current"
                | "latest"
                | "previous"
                | "job"
                | "checked"
                | "commits"
                | "files"
                | "behind"
                | "fileCount"
                | "history"
                | "error"
                | "ready"
                | "reason"
        )
    });
    v["alive"] = json!(alive);
    v["pending"] = json!(dir.join(format!("{stem}.request")).exists());
    Some(v)
}

fn storage(err: io::Error) -> Response {
    eprintln!("site updates: {err}");
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Не удалось открыть очередь обновлений сайта",
    )
}

/// Every connected site's channel, with its server's address, by the site's id.
fn channels(st: &Shared) -> Result<Vec<(String, Value)>, Response> {
    let dir = st.updates.file("sites");
    let mut items = Vec::new();
    if !dir.exists() {
        return Ok(items);
    }
    let entries = fs::read_dir(&dir).map_err(storage)?;
    let addresses = st
        .db
        .with(|c| {
            let mut s = c.prepare("SELECT id,url FROM servers")?;
            s.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()
        })
        .map_err(db_error)?;
    for e in entries.flatten() {
        let name = e.file_name();
        let Some((id, site)) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".status"))
            .and_then(|n| n.split_once('-'))
        else {
            continue;
        };
        let Ok(server) = id.parse::<i64>() else {
            continue;
        };
        if id != server.to_string() {
            continue;
        }
        if let Some(url) = addresses.get(&server)
            && let Some(v) = channel(&dir, server, site, url)
        {
            items.push((url.clone(), v))
        }
    }
    items.sort_by_key(|(_, s)| s["site"].as_str().unwrap_or_default().to_owned());
    Ok(items)
}

pub async fn list(State(st): State<Shared>) -> Response {
    super::reply(
        blocking(move || match channels(&st) {
            Ok(items) => json_ok(&json!({"items": items.into_iter().map(|(_, v)| v).collect::<Vec<_>>()})),
            Err(r) => r,
        })
        .await,
    )
}

/// How long a site's last check holds: after it, the admin asks for a new one.
const DAY: i64 = 86_400;
/// When the admin last asked each site's updater for a check by itself (its channel → Unix
/// seconds), so that an updater that never reports `checked` is not asked every hour.
static ASKED: Mutex<BTreeMap<PathBuf, i64>> = Mutex::new(BTreeMap::new());

/// Once a day, asks each connected site's updater to look for a new version, as «Проверить
/// GitHub» does (a check never installs anything), so that one shows in the bell without anyone
/// asking. A site checked in the last day, busy, or whose updater does not answer is left alone.
/// The number of checks asked.
pub fn daily(st: &Shared) -> usize {
    let Ok(items) = channels(st) else { return 0 };
    let dir = st.updates.file("sites");
    let now = now_secs();
    let mut asked = 0;
    for (url, v) in items {
        let (Some(server), Some(site), Some(current)) = (v["server"].as_i64(), v["site"].as_str(), v["current"].as_str()) else {
            continue;
        };
        if v["checked"].as_i64().is_some_and(|t| now - t < DAY) {
            continue;
        }
        let key = dir.join(format!("{server}-{site}"));
        let mut last = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        if last.get(&key).is_some_and(|t| now - t < DAY) {
            continue;
        }
        let check = Action { action: "check".into(), current: current.into(), commit: None };
        if process(&dir, server, site, &url, "WebAdmin, проверка раз в день", check).status().is_success() {
            last.insert(key, now);
            asked += 1;
        }
    }
    asked
}

// Atomic no-replace prevents simultaneous tabs from replacing an approved request.
fn enqueue(dir: &Path, stem: &str, id: &str, req: &Value) -> io::Result<()> {
    let tmp = dir.join(format!(".{stem}-{id}"));
    let mut f = fs::File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(&serde_json::to_vec(req)?)?;
        f.sync_all()?;
        fs::hard_link(&tmp, dir.join(format!("{stem}.request")))
    })();
    let _ = fs::remove_file(tmp);
    result
}

pub async fn act(
    State(st): State<Shared>,
    Extension(who): Extension<auth::Who>,
    Params((server, site)): Params<(i64, String)>,
    body: Bytes,
) -> Response {
    let req: Action = match parse(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if !slug(&site) || server < 1 || !matches!(req.action.as_str(), "check" | "apply" | "rollback")
    {
        return error(StatusCode::BAD_REQUEST, "Проверьте проект и действие");
    }
    // installing a version of a site runs its build on the server: the passkey confirms it
    if req.action != "check" && !who.fresh {
        return auth::confirm_needed();
    }
    let srv = match servers::find(&st, server).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let by = super::name_of(&st, &who).await;
    super::reply(
        blocking(move || process(&st.updates.file("sites"), server, &site, &srv.url, &by, req))
            .await,
    )
}

fn process(dir: &Path, server: i64, site: &str, address: &str, by: &str, req: Action) -> Response {
    let Some(v) = channel(dir, server, site, address) else {
        return error(
            StatusCode::NOT_FOUND,
            "Для сайта не настроено обновление из Git",
        );
    };
    let conflict = |s| error(StatusCode::CONFLICT, s);
    if v["alive"] != true {
        return conflict("Служба обновлений сайта не отвечает");
    }
    if v["pending"] == true || v["job"]["phase"] == "running" {
        return conflict("Заявка на этот сайт уже выполняется");
    }
    if req.current != v["current"] {
        return conflict("Версия сайта изменилась. Проверьте обновления заново.");
    }
    let target = match req.action.as_str() {
        "check" if req.commit.is_none() => Value::Null,
        "apply"
            if v["ready"] == true
                && v["error"].is_null()
                && v["behind"].as_u64().unwrap_or(0) > 0 =>
        {
            v["latest"].clone()
        }
        "rollback" => v["previous"].clone(),
        _ => return conflict("Запустите проверку версий сайта"),
    };
    if req.action != "check"
        && (!sha(&target) || target == v["current"] || target.as_str() != req.commit.as_deref())
    {
        return conflict("Выбранная версия недоступна. Обновите список.");
    }
    let mut bytes = [0u8; 16];
    if ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).is_err() {
        return storage(io::Error::other("random id"));
    }
    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let data = json!({"id":id,"server":server,"site":site,"action":req.action,"current":req.current,"commit":target,"at":now_secs(),"by":by});
    match enqueue(dir, &format!("{server}-{site}"), &id, &data) {
        Ok(()) => json_ok(&json!({"id":id})),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => conflict("Заявка уже принята"),
        Err(e) => storage(e),
    }
}
