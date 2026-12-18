//! Site releases use independent, operator-registered channels. WebAdmin can
//! request a reviewed revision. No repository URL, shell command or path is accepted.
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
    fs,
    io::{self, Write},
    path::Path,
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

pub async fn list(State(st): State<Shared>) -> Response {
    super::reply(
        blocking(move || {
            let dir = st.updates.file("sites");
            let mut items = Vec::new();
            if !dir.exists() {
                return json_ok(&json!({"items":items}));
            }
            let entries = match fs::read_dir(&dir) {
                Ok(d) => d,
                Err(e) => return storage(e),
            };
            let addresses = match st.db.with(|c| {
                let mut s = c.prepare("SELECT id,url FROM servers")?;
                s.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()
            }) {
                Ok(a) => a,
                Err(e) => return db_error(e),
            };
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
                    items.push(v)
                }
            }
            items.sort_by_key(|s| s["site"].as_str().unwrap_or_default().to_owned());
            json_ok(&json!({"items":items}))
        })
        .await,
    )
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
