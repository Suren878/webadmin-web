//! The admin updates itself from a git repository (the settings, «Обновления»). It cannot rebuild
//! its own container, so it only keeps the repository's address and leaves requests in a folder it
//! shares with the updater (`deploy/updater.sh`, a container next to it that may drive Docker):
//!
//! - `config.json`, written here: `{url, branch}`, the repository to update from;
//! - `request.json`, written here: `{id, action: check | update | rollback, commit?, url, branch, by, at}`;
//! - `state.json`, `log.txt`, `alive`, written by the updater: what the admin's folder on the
//!   server has, what the repository has, the last job and its output, and (touched every few
//!   seconds) that it is running.
//!
//! The updater takes a request, fetches the repository into the admin's folder, rebuilds and
//! restarts the admin, and puts the old version back when the new one does not start.

pub mod sites;

use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use axum::{
    Extension,
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::Response,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Shared, auth,
    util::{blocking, error, json_ok, now_secs},
};

/// The updater counts as running when it touched `alive` this recently.
const ALIVE: Duration = Duration::from_secs(30);
/// A request the updater has not taken for this long is stale: a new one may replace it.
const STALE: i64 = 10 * 60;
/// Lines of the last job's output the page shows.
const LOG_LINES: usize = 80;

pub struct Updates {
    dir: PathBuf,
    /// The commit the running admin was built from (`WEBADMIN_COMMIT`), if it was told.
    commit: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Repo {
    pub url: String,
    pub branch: String,
}

impl Updates {
    pub fn new(dir: PathBuf, commit: String) -> Self {
        // made by the admin, so that it is the admin's (the updater runs as root)
        let _ = std::fs::create_dir_all(&dir);
        Self { dir, commit }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn repo(&self) -> Option<Repo> {
        read_json(&self.file("config.json"))
    }

    /// A host-managed updater can advertise its allowed repository and branch.
    /// The operator independently verifies them before fetching or deploying.
    fn managed_repo(state: &Value) -> Option<Repo> {
        let source = &state["managedRepo"];
        checked_repo(source["url"].as_str()?, source["branch"].as_str()?).ok()
    }

    fn state(&self) -> Value {
        read_json(&self.file("state.json")).unwrap_or(Value::Null)
    }

    /// Writes `name` whole or not at all (a temporary file renamed over it): the updater never
    /// reads half of it.
    fn write(&self, name: &str, v: &Value) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.file(&format!(".{name}.tmp"));
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(v.to_string().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, self.file(name))
    }

    /// What the page shows: the repository, the running version, the updater, the last check and job.
    fn status(&self) -> Value {
        let seen = std::fs::metadata(self.file("alive")).and_then(|m| m.modified()).ok();
        let alive = seen.is_some_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < ALIVE);
        let seen = seen.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs());
        let log = std::fs::read_to_string(self.file("log.txt")).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        let state = self.state();
        json!({
            "repo": self.repo(),
            "running": self.commit,
            "updater": { "alive": alive, "seen": seen, "managedRepo": Self::managed_repo(&state) },
            "pending": read_json::<Value>(&self.file("request.json")),
            "state": state,
            "log": lines[lines.len().saturating_sub(LOG_LINES)..].join("\n"),
        })
    }

    /// Leaves a request for the updater, unless it is busy with another one.
    fn ask(&self, action: &str, commit: Option<&str>, by: &str) -> Result<(), (StatusCode, String)> {
        let Some(repo) = self.repo() else { return Err((StatusCode::BAD_REQUEST, "сначала дайте ссылку на репозиторий".into())) };
        let state = self.state();
        if Self::managed_repo(&state).is_some_and(|source| source != repo) {
            return Err((StatusCode::CONFLICT, "Восстановите источник обновлений WebAdmin в настройках.".into()));
        }
        if let Some(p) = read_json::<Value>(&self.file("request.json")) {
            if now_secs().saturating_sub(p["at"].as_i64().unwrap_or(0)) < STALE {
                return Err((StatusCode::CONFLICT, "обновлятель ещё не взял прошлый запрос".into()));
            }
        }
        let running = state["job"]["phase"] == "running";
        if running && action != "check" {
            return Err((StatusCode::CONFLICT, "обновление уже идёт".into()));
        }
        let mut id = [0u8; 8];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "нет случайных чисел".to_owned()))?;
        let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let mut req = json!({ "id": id, "action": action, "url": repo.url, "branch": repo.branch, "by": by, "at": now_secs() });
        if let Some(c) = commit {
            req["commit"] = json!(c);
        }
        self.write("request.json", &req).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("не удалось записать запрос обновлятелю в {}: {e}", self.dir.display())))
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// `github.com/owner/repo`, `https://github.com/owner/repo.git` → an https address without a
/// password in it (the file it is kept in and the page show it), and a branch name git accepts.
pub fn checked_repo(url: &str, branch: &str) -> Result<Repo, &'static str> {
    let url = url.trim();
    let url = if url.contains("://") { url.to_owned() } else { format!("https://{url}") };
    let parsed = reqwest::Url::parse(&url).map_err(|_| "это не похоже на адрес репозитория: нужна ссылка вида https://github.com/владелец/репозиторий")?;
    if parsed.scheme() != "https" {
        return Err("нужна ссылка https:// (git по ssh или http обновлятель не умеет)");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("уберите из ссылки логин и пароль или токен: она хранится и показывается открыто");
    }
    if parsed.host_str().is_none_or(|h| !h.contains('.')) || parsed.path().trim_matches('/').is_empty() || parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("нужна ссылка на сам репозиторий: https://github.com/владелец/репозиторий");
    }
    if url.len() > 300 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("слишком длинная или странная ссылка");
    }
    let branch = branch.trim();
    let branch = if branch.is_empty() { "main" } else { branch };
    let fine = branch.len() <= 100
        && !branch.starts_with(['-', '/', '.'])
        && !branch.ends_with(['/', '.'])
        && !branch.contains("..")
        && !branch.contains("//")
        && !branch.ends_with(".lock")
        && branch.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'));
    if !fine {
        return Err("такого имени ветки не бывает: латиница, цифры, - _ . /");
    }
    Ok(Repo { url: parsed.as_str().trim_end_matches('/').to_owned(), branch: branch.to_owned() })
}

fn reply(r: Result<Response, Response>) -> Response {
    r.unwrap_or_else(|e| e)
}

async fn name_of(st: &Shared, who: &auth::Who) -> String {
    let (db, person) = (st.clone(), who.person);
    blocking(move || db.db.with(|c| c.query_row("SELECT name FROM people WHERE id = ?1", [person], |r| r.get::<_, String>(0))).unwrap_or_default())
        .await
        .unwrap_or_default()
}

/// `GET /api/update`
pub async fn status(State(st): State<Shared>) -> Response {
    reply(blocking(move || json_ok(&st.updates.status())).await)
}

#[derive(Deserialize)]
struct RepoIn {
    url: String,
    #[serde(default)]
    branch: String,
}

/// `POST /api/update/repo` `{url, branch}`: the repository to update from; checked at once.
pub async fn set_repo(State(st): State<Shared>, Extension(who): Extension<auth::Who>, body: Bytes) -> Response {
    let Ok(input) = serde_json::from_slice::<RepoIn>(&body) else { return error(StatusCode::BAD_REQUEST, "непонятный запрос") };
    let repo = match checked_repo(&input.url, &input.branch) {
        Ok(r) => r,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let by = name_of(&st, &who).await;
    reply(
        blocking(move || {
            let u = &st.updates;
            // Reject unsupported changes before touching the current source or any request.
            let repo = match Updates::managed_repo(&u.state()) {
                Some(source) if source.branch == repo.branch &&
                    source.url.strip_suffix(".git").unwrap_or(&source.url) == repo.url.strip_suffix(".git").unwrap_or(&repo.url) => source,
                Some(_) => return Err(error(StatusCode::CONFLICT,
                    "Источник обновлений WebAdmin задан на сервере. Сайты обновляются отдельно.")),
                None => repo,
            };
            let changed = u.repo().as_ref() != Some(&repo);
            u.write("config.json", &json!(repo)).map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, &format!("не удалось сохранить в {}: {e}", u.dir.display())))?;
            if changed {
                // a pending request was for the old address
                let _ = std::fs::remove_file(u.file("request.json"));
            }
            // a new address is checked at once; when the updater is busy, it checks by itself later
            let _ = u.ask("check", None, &by);
            Ok(json_ok(&u.status()))
        })
        .await
        .and_then(|r| r),
    )
}

/// `DELETE /api/update/repo`: forget the repository (the admin stays as it is).
pub async fn forget_repo(State(st): State<Shared>) -> Response {
    reply(blocking(move || {
        let u = &st.updates;
        for f in ["config.json", "request.json"] {
            let _ = std::fs::remove_file(u.file(f));
        }
        json_ok(&u.status())
    })
    .await)
}

#[derive(Deserialize, Default)]
struct ActIn {
    commit: Option<String>,
}

/// `POST /api/update/{check|apply|rollback}` (`apply` takes `{commit}`: the version the page showed).
pub async fn act(State(st): State<Shared>, Extension(who): Extension<auth::Who>, axum::extract::Path(act): axum::extract::Path<String>, body: Bytes) -> Response {
    let input: ActIn = if body.is_empty() { ActIn::default() } else { serde_json::from_slice(&body).unwrap_or_default() };
    let (action, commit) = match act.as_str() {
        "check" => ("check", None),
        "rollback" => ("rollback", None),
        "apply" => match input.commit.filter(|c| (7..=64).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_hexdigit())) {
            Some(c) => ("update", Some(c.to_ascii_lowercase())),
            None => return error(StatusCode::BAD_REQUEST, "какую версию ставить? (нужен её коммит)"),
        },
        _ => return error(StatusCode::NOT_FOUND, "нет такого действия"),
    };
    let by = name_of(&st, &who).await;
    reply(
        blocking(move || {
            let u = &st.updates;
            u.ask(action, commit.as_deref(), &by).map_err(|(code, e)| error(code, &e))?;
            Ok(json_ok(&u.status()))
        })
        .await
        .and_then(|r| r),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_addresses() {
        let ok = |u: &str, b: &str| checked_repo(u, b).unwrap();
        assert_eq!(ok("github.com/Suren878/webadmin-web", ""), Repo { url: "https://github.com/Suren878/webadmin-web".into(), branch: "main".into() });
        assert_eq!(ok(" https://github.com/Suren878/webadmin-web.git/ ", " release/2.x ").branch, "release/2.x");
        assert_eq!(ok("https://gitlab.example.org/group/sub/repo", "dev").url, "https://gitlab.example.org/group/sub/repo");
        for bad in [
            "http://github.com/a/b",
            "git@github.com:a/b.git",
            "ssh://github.com/a/b",
            "https://token@github.com/a/b",
            "https://u:p@github.com/a/b",
            "https://github.com/",
            "https://localhost/a/b",
            "https://github.com/a/b?x=1",
            "file:///etc",
            "не ссылка",
        ] {
            assert!(checked_repo(bad, "main").is_err(), "{bad}");
        }
        for bad in ["-x", "a..b", "a b", "/a", "a/", "a.lock", "a:b", "a;rm"] {
            assert!(checked_repo("github.com/a/b", bad).is_err(), "{bad}");
        }
    }
}
