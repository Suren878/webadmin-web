//! Strict operator boundary. Browser input never contains command strings, file
//! names, model arguments, timezone changes, or URLs for the host to fetch.
use crate::{gsc, util::now_secs};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const ROLES: &[&str] = &[
    "index",
    "editor",
    "research",
    "keyword",
    "competitor",
    "architect",
    "overlap",
    "strategist",
    "writer",
    "mentions",
];

fn text(v: &Value, max: usize) -> bool {
    v.as_str().is_some_and(|s| {
        !s.trim().is_empty()
            && s.trim() == s
            && s.chars().count() <= max
            && !s.chars().any(char::is_control)
    })
}
fn host(s: &str) -> bool {
    if s.len() > 253 || !s.contains('.') || !s.is_ascii() {
        return false;
    }
    let top = s.rsplit('.').next().unwrap_or("");
    if top.len() < 2 || !top.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    if [
        "localhost",
        "internal",
        "local",
        "home",
        "lan",
        "arpa",
        "test",
        "invalid",
        "localdomain",
        "onion",
        "nip.io",
        "sslip.io",
        "localtest.me",
        "lvh.me",
        "xip.io",
        "local.gd",
    ]
    .iter()
    .any(|t| s == *t || s.ends_with(&format!(".{t}")))
    {
        return false;
    }
    s.split('.').all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}
fn strings(v: &Value, n: usize, max: usize, ok: impl Fn(&str) -> bool) -> bool {
    let mut seen = HashSet::new();
    v.as_array().is_some_and(|a| {
        a.len() <= n
            && a.iter().all(|item| {
                let s = item.as_str().unwrap_or_default();
                text(item, max) && ok(s) && seen.insert(s.to_lowercase())
            })
    })
}
fn rule(r: &Value) -> bool {
    let Some(t) = r["time"].as_str() else {
        return false;
    };
    let mut seen = HashSet::new();
    r.as_object().is_some_and(|o| o.len() == 3)
        && r["enabled"].is_boolean()
        && t.len() == 5
        && t.as_bytes().iter().enumerate().all(|(i, b)| {
            if i == 2 {
                *b == b':'
            } else {
                b.is_ascii_digit()
            }
        })
        && &t[..2] <= "23"
        && &t[3..] <= "59"
        && r["days"].as_array().is_some_and(|days| {
            !days.is_empty()
                && days.len() <= 7
                && days.iter().all(|d| {
                    d.as_u64()
                        .is_some_and(|n| (1..=7).contains(&n) && seen.insert(n))
                })
        })
}

pub(super) fn validate(a: &Value, origin: &str) -> bool {
    let own = origin
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .trim_start_matches("www.");
    let price = |k: &str| {
        a[k].as_f64()
            .filter(|n| (0.0..=1_000_000.0).contains(n) && (n * 100.0).round() / 100.0 == *n)
    };
    a.as_object().is_some_and(|o| o.len() == 10)
        && a["enabled"].is_boolean()
        && a["timezone"] == "Europe/Berlin"
        && a["dailyLimit"].as_u64().is_some_and(|n| n <= 20)
        && a["draftLimit"].as_u64().is_some_and(|n| n <= 1)
        && price("costPerRun").is_some()
        && price("monthlyBudget").is_some()
        && (price("monthlyBudget") == Some(0.) || price("costPerRun").unwrap_or(0.) > 0.)
        && a["roles"]
            .as_object()
            .is_some_and(|o| o.len() == ROLES.len() && ROLES.iter().all(|k| rule(&a["roles"][k])))
        && strings(&a["competitors"], 20, 253, |s| {
            host(s) && !s.starts_with("www.") && s != own && !s.ends_with(&format!(".{own}"))
        })
        && strings(&a["keywords"], 50, 120, |_| true)
        && strings(&a["questions"], 10, 240, |s| {
            !s.contains('@') && !s.contains("://")
        })
}

pub(super) fn pending(plan: &Value, state: &Value) -> Vec<String> {
    let mut pending = Vec::new();
    for &key in ROLES {
        let r = &state["requests"][key];
        if r["at"]
            .as_i64()
            .is_some_and(|t| (0..86400).contains(&(now_secs() - t)))
            && r["id"].is_u64()
            && plan["runs"]["lastRequests"][key] != r["id"]
            && !plan["runs"]["history"].as_array().is_some_and(|rows| {
                rows.iter().any(|h| {
                    h["role"] == key && h["requestId"] == r["id"] && h["status"] != "running"
                })
            })
        {
            pending.push(key.to_owned());
        }
    }
    pending
}

pub(super) fn enqueue(
    plan: &Value,
    state: &mut Value,
    role: &str,
    rev: u64,
) -> Result<(), &'static str> {
    let a = &plan["automation"];
    if !ROLES.contains(&role) || !a["roles"][role].is_object() {
        return Err("Нет такой роли");
    }
    if a["enabled"] != true
        || a["dailyLimit"] == 0
        || (role == "writer" && a["draftLimit"] == 0)
        || (plan["profile"]["paused"] == true
            && matches!(role, "writer" | "competitor" | "keyword" | "mentions"))
    {
        return Err("Выполнение приостановлено в настройках проекта");
    }
    if role == "mentions" && a["questions"].as_array().is_none_or(|v| v.is_empty()) {
        return Err("Сначала задайте вопросы для проверки упоминаний");
    }
    if pending(plan, state).iter().any(|p| p == role) {
        return Err("Этот агент уже в очереди");
    }
    state["requests"][role] = json!({"id":rev,"at":now_secs()});
    Ok(())
}

pub(super) fn keyword_file(v: &Value, server: i64, site: &str) -> bool {
    let market = v["market"].as_str().unwrap_or_default();
    let date = v["date"].as_str().unwrap_or_default();
    let mut seen = HashSet::new();
    v.as_object().is_some_and(|o| o.len() == 6)
        && v["server"] == server
        && v["site"] == site
        && text(&v["source"], 80)
        && (market == "GLOBAL"
            || (market.len() == 2 && market.bytes().all(|b| b.is_ascii_uppercase())))
        && date.len() == 10
        && gsc::day_of(date)
            .is_some_and(|n| n >= 0 && n <= now_secs() / 86400 && gsc::date_of(n) == date)
        && v["rows"].as_array().is_some_and(|rows| {
            !rows.is_empty()
                && rows.len() <= 200
                && rows.iter().all(|r| {
                    let valid = |k: &str, limit| {
                        r.get(k)
                            .is_some_and(|n| n.is_null() || n.as_u64().is_some_and(|i| i <= limit))
                    };
                    r.as_object().is_some_and(|o| o.len() == 3)
                        && text(&r["query"], 120)
                        && seen.insert(r["query"].as_str().unwrap().to_lowercase())
                        && valid("volume", 10_000_000_000)
                        && valid("difficulty", 100)
                        && !(r["volume"].is_null() && r["difficulty"].is_null())
                })
        })
}

pub(super) fn observation(state: &mut Value, v: Value) -> bool {
    let fields = if v["remove"].is_u64() { 1 } else { 4 };
    if v.as_object().is_none_or(|o| o.len() != fields) {
        return false;
    }
    let mut list = state["observations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if let Some(id) = v["remove"].as_u64() {
        let n = list.len();
        list.retain(|a| a["id"] != id);
        if list.len() == n {
            return false;
        }
    } else {
        let date = v["date"].as_str().unwrap_or_default();
        let body = v["answer"].as_str().unwrap_or_default();
        if !matches!(
            v["provider"].as_str(),
            Some("ChatGPT" | "Gemini" | "Perplexity" | "Claude")
        ) || !text(&v["question"], 240)
            || body.trim().is_empty()
            || body.chars().count() > 3000
            || body.contains('\0')
            || date.len() != 10
            || !gsc::day_of(date)
                .is_some_and(|n| n >= 0 && n <= now_secs() / 86400 && gsc::date_of(n) == date)
        {
            return false;
        }
        if list.len() >= 60
            || list.iter().any(|a| {
                a["date"] == date
                    && a["provider"] == v["provider"]
                    && a["question"] == v["question"]
                    && a["answer"] == body.trim()
            })
        {
            return false;
        }
        list.insert(0,json!({"id":state["revision"].as_u64().unwrap_or(0)+1,"provider":v["provider"],"date":date,"question":v["question"],"answer":body.trim()}));
    }
    state["observations"] = json!(list);
    true
}
