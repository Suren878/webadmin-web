//! Robots that read the pages: the search engines' and the AI services'. They do not run the
//! page's script, so the server counts them itself when it serves a page: how many pages each
//! one read a day, and which. A robot is known by the name it gives itself (anyone can give it;
//! the counts are a picture of interest, not proof).
//!
//! Kinds: `search` (a search engine's index), `ai_search` (the index an AI service answers
//! from), `ai_user` (a page fetched at the moment a person asked the AI about it: the closest
//! there is to "the answer used this page"), `ai_train` (collected to train models).

use rusqlite::Connection;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

/// (what the user agent contains, in lower case; the robot's name; its kind). The longer names
/// come before the ones they contain.
const BOTS: &[(&str, &str, &str)] = &[
    ("oai-searchbot", "OAI-SearchBot", "ai_search"),
    ("chatgpt-user", "ChatGPT-User", "ai_user"),
    ("gptbot", "GPTBot", "ai_train"),
    ("claude-searchbot", "Claude-SearchBot", "ai_search"),
    ("claude-user", "Claude-User", "ai_user"),
    ("claudebot", "ClaudeBot", "ai_train"),
    ("perplexity-user", "Perplexity-User", "ai_user"),
    ("perplexitybot", "PerplexityBot", "ai_search"),
    ("mistralai-user", "MistralAI-User", "ai_user"),
    ("duckassistbot", "DuckAssistBot", "ai_user"),
    ("meta-externalfetcher", "Meta-ExternalFetcher", "ai_user"),
    ("meta-externalagent", "Meta-ExternalAgent", "ai_train"),
    ("bytespider", "Bytespider", "ai_train"),
    ("ccbot", "CCBot", "ai_train"),
    ("amazonbot", "Amazonbot", "ai_train"),
    ("googlebot", "Googlebot", "search"),
    ("bingbot", "Bingbot", "search"),
    ("yandex.com/bots", "YandexBot", "search"),
    ("duckduckbot", "DuckDuckBot", "search"),
    ("baiduspider", "Baiduspider", "search"),
    ("applebot", "Applebot", "search"),
];

/// The robot a user agent names, if it is one of the known.
pub fn of(ua: &str) -> Option<&'static str> {
    if ua.len() > 600 {
        return None;
    }
    let l = ua.to_ascii_lowercase();
    BOTS.iter().find(|(word, ..)| l.contains(word)).map(|b| b.1)
}

pub fn kind(name: &str) -> &'static str {
    BOTS.iter().find(|b| b.1 == name).map_or("search", |b| b.2)
}

/// The robots of a period: each one's pages read, different pages and last day; the pages the AI
/// robots read most (all languages of a page together), with who read them; and a day at a time,
/// how many pages the AI robots and the search engines read.
pub fn report(c: &Connection, site: &str, from: i64, to: i64, limit: usize) -> rusqlite::Result<Json> {
    let (d0, d1) = (from.div_euclid(86_400), (to - 1).div_euclid(86_400));
    let mut q = c.prepare("SELECT bot, SUM(hits), COUNT(DISTINCT page || ' ' || lang), MAX(day) FROM bots WHERE site = ?1 AND day BETWEEN ?2 AND ?3 GROUP BY bot ORDER BY 2 DESC")?;
    let list: Vec<Json> = q
        .query_map((site, d0, d1), |r| {
            let name: String = r.get(0)?;
            Ok(json!({ "bot": name, "kind": kind(&name), "hits": r.get::<_, i64>(1)?, "pages": r.get::<_, i64>(2)?, "last": r.get::<_, i64>(3)? * 86_400 }))
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut q = c.prepare("SELECT page, bot, SUM(hits) FROM bots WHERE site = ?1 AND day BETWEEN ?2 AND ?3 GROUP BY page, bot")?;
    let mut pages: BTreeMap<String, (i64, i64, BTreeMap<String, i64>)> = BTreeMap::new();
    for row in q.query_map((site, d0, d1), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
        let (page, bot, n) = row?;
        let k = kind(&bot);
        if k == "search" {
            continue;
        }
        let e = pages.entry(page).or_default();
        e.0 += n;
        if k == "ai_user" {
            e.1 += n;
        }
        *e.2.entry(bot).or_default() += n;
    }
    let mut pages: Vec<_> = pages.into_iter().collect();
    // the pages people asked an AI about first, then the most read
    pages.sort_by(|a, b| (b.1.1, b.1.0).cmp(&(a.1.1, a.1.0)).then_with(|| a.0.cmp(&b.0)));
    let pages: Vec<Json> = pages.into_iter().take(limit).map(|(page, (hits, asked, by))| json!({ "page": page, "hits": hits, "asked": asked, "by": by })).collect();

    let mut q = c.prepare("SELECT day, bot, SUM(hits) FROM bots WHERE site = ?1 AND day BETWEEN ?2 AND ?3 GROUP BY day, bot")?;
    let mut days: BTreeMap<i64, [i64; 3]> = BTreeMap::new();
    for row in q.query_map((site, d0, d1), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
        let (day, bot, n) = row?;
        let e = days.entry(day).or_default();
        match kind(&bot) {
            "search" => e[0] += n,
            "ai_user" => e[2] += n,
            _ => e[1] += n,
        }
    }
    let series: Vec<Json> = (d0..=d1.min(d0 + 800)).map(|d| {
        let n = days.get(&d).copied().unwrap_or_default();
        json!({ "t": d * 86_400, "search": n[0], "ai": n[1] + n[2], "asked": n[2] })
    }).collect();
    Ok(json!({ "list": list, "pages": pages, "series": series }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(of("Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; OAI-SearchBot/1.0; +https://openai.com/searchbot"), Some("OAI-SearchBot"));
        assert_eq!(of("Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; ChatGPT-User/1.0; +https://openai.com/bot"), Some("ChatGPT-User"));
        assert_eq!(of("Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)"), Some("Googlebot"));
        assert_eq!(of("Mozilla/5.0 (compatible; YandexBot/3.0; +http://yandex.com/bots)"), Some("YandexBot"));
        assert_eq!(of("Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; Claude-User/1.0; +Claude-User@anthropic.com)"), Some("Claude-User"));
        assert_eq!(of("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36"), None);
        assert_eq!((kind("ChatGPT-User"), kind("GPTBot"), kind("PerplexityBot"), kind("Bingbot")), ("ai_user", "ai_train", "ai_search", "search"));
    }
}
