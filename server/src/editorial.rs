//! The host owns the replaceable plan, WebAdmin owns editorial decisions. A refresh
//! can never overwrite a decision. Only explicitly approved briefs can be drafted.
mod controls;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path as FilePath,
    sync::Mutex,
};

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Shared, gsc, servers,
    util::{blocking, error, json_ok, parse},
};

const LIMIT: usize = 1024 * 1024;
// Single WebAdmin process. The host only reads this state by atomic pathname.
static WRITER: Mutex<()> = Mutex::new(());

pub(crate) fn read(path: &FilePath, max: usize) -> io::Result<Value> {
    let file = File::open(path)?;
    let mut bytes = vec![];
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(io::Error::other("editorial file too large"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub(crate) fn replace(path: &FilePath, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other("editorial decisions full"));
    }
    let tmp = path.with_extension("tmp");
    if tmp.try_exists()? {
        fs::remove_file(&tmp)?;
    }
    let mut opts = OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut out = opts.open(&tmp)?;
    out.write_all(&bytes)?;
    out.sync_all()?;
    fs::rename(&tmp, path)?;
    #[cfg(unix)]
    File::open(path.parent().unwrap())?.sync_all()?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    revision: u64,
    automation: Option<Value>,
    run: Option<String>,
    observation: Option<Value>,
    profile: Option<Value>,
    id: Option<String>,
    status: Option<String>,
    date: Option<String>,
    reason: Option<String>,
    article: Option<i64>,
}

fn valid_profile(p: &Value) -> bool {
    let text = |s: &str, n: usize| s.chars().count() <= n && !s.contains('\0');
    p.as_object().is_some_and(|o| o.len() == 6)
        && p["paused"].is_boolean()
        && ["audience", "goal", "voice"]
            .iter()
            .all(|k| p[k].as_str().is_some_and(|s| text(s, 600)))
        && ["facts", "avoid"].iter().all(|k| {
            p[k].as_array().is_some_and(|arr| {
                arr.len() <= 20 && arr.iter().all(|v| v.as_str().is_some_and(|s| text(s, 400)))
            })
        })
}

fn valid_id(id: &str) -> bool {
    id.len() == 20 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn overlay(plan: &mut Value, state: &Value) {
    // Include the snapshot generation so a stale tab cannot approve a changed brief.
    let rev = state["revision"].as_u64().unwrap_or(0);
    plan["revision"] = json!(plan["generatedAt"].as_u64().unwrap_or(0) * 1_000_000 + rev);
    if plan["automation"].is_object() {
        if state["automation"].is_object() {
            plan["automation"] = state["automation"].clone();
        }
        plan["requested"] = json!(controls::pending(plan, state));
        if state["observations"].is_array() {
            plan["observations"] = state["observations"].clone();
        }
    }
    if state["profile"].is_object() {
        plan["profile"] = state["profile"].clone();
    }
    for task in plan["tasks"].as_array_mut().unwrap() {
        if task["action"] != "write" {
            continue;
        }
        let d = &state["decisions"][task["id"].as_str().unwrap_or_default()];
        if d.is_object() {
            for field in ["status", "reason", "date", "article"] {
                task[field] = d[field].clone();
            }
        }
        if task["status"] != "approved"
            || d["ticket"].is_null()
            || d["ticket"] != task["draftTicket"]
        {
            task["draftReady"] = json!(false);
            task["draftError"] = Value::Null;
        }
    }
}

fn update(plan: &Value, state: &mut Value, c: Change) -> Result<(), Response> {
    let invalid = || error(StatusCode::BAD_REQUEST, "Проверьте параметры плана");
    if plan["revision"] != c.revision {
        return Err(error(
            StatusCode::CONFLICT,
            "План уже изменился. Обновите страницу.",
        ));
    }
    let rev = state["revision"].as_u64().unwrap_or(0) + 1;
    let ops = [
        c.automation.is_some(),
        c.run.is_some(),
        c.observation.is_some(),
    ]
    .into_iter()
    .filter(|v| *v)
    .count();
    if ops > 0
        && (ops != 1
            || !plan["automation"].is_object()
            || c.profile.is_some()
            || c.id.is_some()
            || c.date.is_some()
            || c.reason.is_some()
            || c.article.is_some()
            || c.status.is_some())
    {
        return Err(invalid());
    }
    if let Some(a) = c.automation {
        if !controls::validate(&a, plan["origin"].as_str().unwrap_or_default()) {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "Проверьте расписание, лимиты и списки проекта",
            ));
        }
        state["automation"] = a;
    } else if let Some(role) = c.run {
        controls::enqueue(plan, state, &role, rev)
            .map_err(|why| error(StatusCode::BAD_REQUEST, why))?;
    } else if let Some(observation) = c.observation {
        if !controls::observation(state, observation) {
            return Err(invalid());
        }
    } else if let Some(p) = c.profile {
        if !valid_profile(&p)
            || c.id.is_some()
            || c.status.is_some()
            || c.reason.is_some()
            || c.article.is_some()
            || c.date.is_some()
        {
            return Err(invalid());
        }
        state["profile"] = p;
    } else {
        let id = c.id.filter(|id| valid_id(id)).ok_or_else(invalid)?;
        let task = plan["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id && t["action"] == "write")
            .ok_or_else(invalid)?;
        let status = c.status.as_deref().ok_or_else(invalid)?;
        let date = c.date.as_deref().ok_or_else(invalid)?;
        let reason = c.reason.unwrap_or_default();
        let day = gsc::day_of(date)
            .filter(|n| date.len() == 10 && gsc::date_of(*n) == date)
            .ok_or_else(invalid)?;
        let bound = |key: &str| {
            plan["calendar"][key]
                .as_str()
                .and_then(gsc::day_of)
                .ok_or_else(invalid)
        };
        if (task["date"] != date && !(bound("from")?..=bound("to")?).contains(&day))
            || reason.chars().count() > 300
            || reason.contains('\0')
            || task["status"] == "drafted"
            || !matches!(status, "pending" | "approved" | "declined" | "drafted")
            || (status == "drafted"
                && (task["status"] != "approved" || !c.article.is_some_and(|n| n > 0)))
            || (status != "drafted" && c.article.is_some())
        {
            return Err(invalid());
        }
        let old = &state["decisions"][&id];
        let ticket = if status == "approved" && old["status"] == "approved" {
            old["ticket"].as_u64().unwrap_or(rev)
        } else {
            rev
        };
        state["decisions"][&id] = json!({"status":status,"date":date,"reason":reason,"article":c.article,"ticket":ticket});
    }
    state["revision"] = json!(rev);
    Ok(())
}

enum Request {
    Show,
    Update(Change),
    Metrics(Value),
    Draft(String),
}

fn serve(dir: &FilePath, server: i64, site: &str, request: Request) -> io::Result<Response> {
    let _guard = matches!(&request, Request::Update(_) | Request::Metrics(_))
        .then(|| WRITER.lock().unwrap_or_else(|e| e.into_inner()));
    let name = format!("{server}-{site}");
    let mut plan = match read(&dir.join(format!("{name}.json")), LIMIT) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && matches!(request, Request::Show) => {
            return Ok(json_ok(&json!({"available": false})));
        }
        other => other?,
    };
    if plan["server"] != server
        || plan["site"] != site
        || plan["available"] != true
        || !plan["metrics"].is_object()
        || !plan["tasks"].is_array()
        || !plan["agents"].is_array()
    {
        return Err(io::Error::other("invalid plan or wrong site"));
    }
    if plan["strategyEnabled"] != true {
        return Ok(if matches!(request, Request::Show) {
            json_ok(&plan)
        } else {
            error(StatusCode::NOT_FOUND, "Стратегия не подключена")
        });
    }
    let path = dir.join(format!("{name}.state.json"));
    let mut state = match read(&path, LIMIT) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            json!({"server":server,"site":site,"revision":0,"decisions":{}})
        }
        other => other?,
    };
    if state["server"] != server
        || state["site"] != site
        || !state["decisions"].is_object()
        || !state["revision"].is_u64()
    {
        return Err(io::Error::other("invalid editorial decisions"));
    }
    overlay(&mut plan, &state);
    match request {
        Request::Show => (),
        Request::Metrics(value) => {
            if !plan["automation"].is_object()
                || !controls::keyword_file(&value, server, site)
                || serde_json::to_vec(&value)?.len() > 128 * 1024
            {
                return Ok(error(
                    StatusCode::BAD_REQUEST,
                    "Проверьте проект, дату, рынок и показатели фраз",
                ));
            }
            replace(&dir.join(format!("{name}.keywords.json")), &value)?;
            return Ok(json_ok(&json!({"ok":true})));
        }
        Request::Update(c) => {
            if let Err(r) = update(&plan, &mut state, c) {
                return Ok(r);
            }
            replace(&path, &state)?;
            overlay(&mut plan, &state);
        }
        Request::Draft(id) => {
            let Some(t) = plan["tasks"].as_array().unwrap().iter().find(|t| {
                valid_id(&id)
                    && t["id"] == id
                    && t["action"] == "write"
                    && t["status"] == "approved"
            }) else {
                return Ok(error(
                    StatusCode::NOT_FOUND,
                    "Нет такого одобренного задания",
                ));
            };
            let mut out = json!({"title":t["title"],"keywords":t["keyword"],"type":plan["articleType"],"revision":plan["revision"]});
            for k in ["date", "reason", "detail", "keyword", "evidence"] {
                out[k] = t[k].clone();
            }
            if t["draftReady"] == true {
                let draft = read(&dir.join(format!("{name}-{id}.draft.json")), 128 * 1024)?;
                if draft["server"] != server
                    || draft["site"] != site
                    || draft["id"] != id
                    || draft["ticket"] != t["draftTicket"]
                {
                    return Ok(error(StatusCode::CONFLICT, "Версия черновика изменилась"));
                }
                for k in ["h1", "lead", "description", "body", "slug", "faq"] {
                    out[k] = draft[k].clone();
                }
            }
            return Ok(json_ok(&out));
        }
    }
    Ok(json_ok(&plan))
}

async fn handle(st: Shared, server: i64, site: String, request: Request) -> Response {
    if server < 1
        || site.is_empty()
        || site.len() > 128
        || !site
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return error(StatusCode::BAD_REQUEST, "Неверный адрес проекта");
    }
    let result = blocking(move || {
        let dir = st
            .db
            .with(|conn| {
                Ok(conn
                    .path()
                    .map(|p| FilePath::new(p).with_file_name("editorial")))
            })
            .map_err(io::Error::other)?
            .ok_or(io::ErrorKind::NotFound)?;
        serve(&dir, server, &site, request)
    })
    .await;
    match result {
        Err(r) | Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            eprintln!("editorial plan: {e}");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось обработать план работ",
            )
        }
    }
}

pub async fn show(State(st): State<Shared>, Path((server, site)): Path<(i64, String)>) -> Response {
    handle(st, server, site, Request::Show).await
}

pub async fn edit(
    State(st): State<Shared>,
    Path((server, site)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    let change: Change = match parse(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if change.status.as_deref() == Some("drafted") {
        let Some(id) = change.article.filter(|id| *id > 0) else {
            return error(StatusCode::BAD_REQUEST, "Не указан номер черновика");
        };
        // One site server can host several projects. Only link the actual draft
        // returned by that server, never trust an article number from a browser.
        let s = match servers::find(&st, server).await {
            Ok(s) => s,
            Err(r) => return r,
        };
        let res = servers::call(
            &st,
            &s,
            axum::http::Method::GET,
            &format!("articles/{id}"),
            "editorial",
            None,
        )
        .await;
        match res {
            Ok((code, _, bytes)) if code.is_success() => {
                let v: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                let a = &v["article"];
                if a["id"] != id || a["site"] != site || a["status"] != "draft" {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "Указанная статья не является черновиком этого проекта",
                    );
                }
            }
            Ok((StatusCode::NOT_FOUND, _, _)) => {
                return error(StatusCode::NOT_FOUND, "Черновик не найден");
            }
            _ => {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "Не удалось проверить сохранённый черновик",
                );
            }
        }
    }
    handle(st, server, site, Request::Update(change)).await
}

pub async fn draft(
    State(st): State<Shared>,
    Path((server, site, id)): Path<(i64, String, String)>,
) -> Response {
    handle(st, server, site, Request::Draft(id)).await
}

pub async fn import_metrics(
    State(st): State<Shared>,
    Path((server, site)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    match parse(&body) {
        Ok(v) => handle(st, server, site, Request::Metrics(v)).await,
        Err(r) => r,
    }
}
