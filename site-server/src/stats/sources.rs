//! Where visits come from. Only the referring site's host is stored; it is named and sorted
//! into a channel when the report is made, so a better list here also fixes the past.

/// Channels: `direct`, `search`, `social`, `ai`, `email`, `referral`.
pub struct Source {
    pub name: String,
    pub channel: &'static str,
}

/// `(pattern, name, channel)`; first match wins. `google.*` matches `google.com`, `google.co.uk`
/// and their subdomains; `t.co` matches `t.co` and its subdomains. Android apps send
/// `android-app://<package>`, stored as the package name.
const RULES: &[(&str, &str, &str)] = &[
    // e-mail (before the search engines of the same companies)
    ("mail.google.com", "Gmail", "email"),
    ("com.google.android.gm", "Gmail", "email"),
    ("outlook.live.com", "Outlook", "email"),
    ("outlook.office.com", "Outlook", "email"),
    ("outlook.office365.com", "Outlook", "email"),
    ("mail.yandex.*", "Яндекс Почта", "email"),
    ("e.mail.ru", "Почта Mail.ru", "email"),
    ("mail.yahoo.com", "Yahoo Mail", "email"),
    ("mail.proton.me", "Proton Mail", "email"),
    // AI assistants
    ("chatgpt.com", "ChatGPT", "ai"),
    ("chat.openai.com", "ChatGPT", "ai"),
    ("com.openai.chatgpt", "ChatGPT", "ai"),
    ("claude.ai", "Claude", "ai"),
    ("perplexity.ai", "Perplexity", "ai"),
    ("gemini.google.com", "Gemini", "ai"),
    ("bard.google.com", "Gemini", "ai"),
    ("copilot.microsoft.com", "Copilot", "ai"),
    ("chat.deepseek.com", "DeepSeek", "ai"),
    ("grok.com", "Grok", "ai"),
    ("chat.mistral.ai", "Mistral", "ai"),
    ("meta.ai", "Meta AI", "ai"),
    ("giga.chat", "GigaChat", "ai"),
    ("kimi.com", "Kimi", "ai"),
    ("chat.qwen.ai", "Qwen", "ai"),
    ("you.com", "You.com", "ai"),
    ("phind.com", "Phind", "ai"),
    // search
    ("com.google.android.googlequicksearchbox", "Google", "search"),
    ("google.*", "Google", "search"),
    ("bing.com", "Bing", "search"),
    ("cn.bing.com", "Bing", "search"),
    ("ya.ru", "Яндекс", "search"),
    ("yandex.*", "Яндекс", "search"),
    ("ru.yandex.searchplugin", "Яндекс", "search"),
    ("duckduckgo.com", "DuckDuckGo", "search"),
    ("search.yahoo.com", "Yahoo", "search"),
    ("yahoo.*", "Yahoo", "search"),
    ("baidu.com", "Baidu", "search"),
    ("ecosia.org", "Ecosia", "search"),
    ("search.brave.com", "Brave Search", "search"),
    ("naver.com", "Naver", "search"),
    ("seznam.cz", "Seznam", "search"),
    ("go.mail.ru", "Поиск Mail.ru", "search"),
    ("search.mail.ru", "Поиск Mail.ru", "search"),
    ("qwant.com", "Qwant", "search"),
    ("startpage.com", "Startpage", "search"),
    ("kagi.com", "Kagi", "search"),
    ("so.com", "360 Search", "search"),
    ("sogou.com", "Sogou", "search"),
    ("daum.net", "Daum", "search"),
    ("coccoc.com", "Cốc Cốc", "search"),
    ("petalsearch.com", "Petal Search", "search"),
    ("search.aol.com", "AOL", "search"),
    ("ask.com", "Ask", "search"),
    ("mojeek.com", "Mojeek", "search"),
    ("swisscows.com", "Swisscows", "search"),
    ("presearch.com", "Presearch", "search"),
    // social and messengers
    ("facebook.com", "Facebook", "social"),
    ("fb.com", "Facebook", "social"),
    ("instagram.com", "Instagram", "social"),
    ("t.co", "X", "social"),
    ("x.com", "X", "social"),
    ("twitter.com", "X", "social"),
    ("linkedin.com", "LinkedIn", "social"),
    ("lnkd.in", "LinkedIn", "social"),
    ("reddit.com", "Reddit", "social"),
    ("youtube.com", "YouTube", "social"),
    ("youtu.be", "YouTube", "social"),
    ("vk.com", "ВКонтакте", "social"),
    ("vk.ru", "ВКонтакте", "social"),
    ("ok.ru", "Одноклассники", "social"),
    ("t.me", "Telegram", "social"),
    ("telegram.org", "Telegram", "social"),
    ("org.telegram.messenger", "Telegram", "social"),
    ("pinterest.*", "Pinterest", "social"),
    ("tiktok.com", "TikTok", "social"),
    ("whatsapp.com", "WhatsApp", "social"),
    ("com.whatsapp", "WhatsApp", "social"),
    ("discord.com", "Discord", "social"),
    ("bsky.app", "Bluesky", "social"),
    ("threads.net", "Threads", "social"),
    ("threads.com", "Threads", "social"),
    ("quora.com", "Quora", "social"),
    ("news.ycombinator.com", "Hacker News", "social"),
    ("habr.com", "Хабр", "social"),
    ("dzen.ru", "Дзен", "social"),
    ("pikabu.ru", "Пикабу", "social"),
    ("medium.com", "Medium", "social"),
    ("tumblr.com", "Tumblr", "social"),
    ("snapchat.com", "Snapchat", "social"),
    ("weibo.com", "Weibo", "social"),
    ("zhihu.com", "Zhihu", "social"),
    ("line.me", "LINE", "social"),
    ("mastodon.social", "Mastodon", "social"),
    ("slack.com", "Slack", "social"),
    ("com.slack", "Slack", "social"),
];

/// Second-level labels used under a country code (`co.uk`, `com.br`).
const SECOND_LEVEL: &[&str] = &["co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go"];

fn matches(host: &str, pattern: &str) -> bool {
    if let Some(name) = pattern.strip_suffix(".*") {
        // `name.<tld>` or `name.<sl>.<cc>`, at the end of the host, after a dot or at its start
        let labels: Vec<&str> = host.split('.').collect();
        let n = labels.len();
        let parts: Vec<&str> = name.split('.').collect();
        for tail in [1usize, 2] {
            if n < parts.len() + tail {
                continue;
            }
            let start = n - tail - parts.len();
            if labels[start..n - tail] == parts[..] && (tail == 1 || SECOND_LEVEL.contains(&labels[n - 2])) {
                return true;
            }
        }
        false
    } else {
        host == pattern || host.ends_with(&format!(".{pattern}"))
    }
}

/// The name and channel for a stored referrer (`""` = no referrer: direct).
pub fn classify(referrer: &str) -> Source {
    if referrer.is_empty() {
        return Source { name: "direct".into(), channel: "direct" };
    }
    let host = strip_www(referrer);
    for (pattern, name, channel) in RULES {
        if matches(host, pattern) {
            return Source { name: (*name).to_owned(), channel };
        }
    }
    Source { name: host.to_owned(), channel: "referral" }
}

fn strip_www(host: &str) -> &str {
    for p in ["www.", "m.", "mobile.", "l.", "lm."] {
        if let Some(rest) = host.strip_prefix(p)
            && rest.contains('.')
        {
            return rest;
        }
    }
    host
}

/// What is stored for a `document.referrer`: its host (lowercase, no port), the package name of
/// an Android app, or `""` when there is none or it is this site itself (`own`: the site's hosts).
pub fn referrer_host(referrer: &str, own: &[&str]) -> String {
    let r = referrer.trim();
    let rest = if let Some(app) = r.strip_prefix("android-app://") {
        app
    } else if let Some(x) = r.strip_prefix("https://").or_else(|| r.strip_prefix("http://")) {
        x
    } else {
        return String::new();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or("") };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 100 || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._[]:".contains(&b)) {
        return String::new();
    }
    let bare = host.strip_prefix("www.").unwrap_or(&host);
    if own.iter().any(|o| !o.is_empty() && (*o == bare || o.strip_prefix("www.") == Some(bare)))
        || matches!(bare, "localhost" | "127.0.0.1" | "[::1]")
        || bare.ends_with(".localhost")
    {
        return String::new();
    }
    host
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_channels() {
        let c = |r: &str| {
            let s = classify(r);
            (s.name, s.channel)
        };
        assert_eq!(c(""), ("direct".into(), "direct"));
        assert_eq!(c("www.google.com"), ("Google".into(), "search"));
        assert_eq!(c("google.co.uk"), ("Google".into(), "search"));
        assert_eq!(c("www.google.com.br"), ("Google".into(), "search"));
        assert_eq!(c("mail.google.com"), ("Gmail".into(), "email"));
        assert_eq!(c("gemini.google.com"), ("Gemini".into(), "ai"));
        assert_eq!(c("yandex.ru"), ("Яндекс".into(), "search"));
        assert_eq!(c("ya.ru"), ("Яндекс".into(), "search"));
        assert_eq!(c("mail.yandex.ru"), ("Яндекс Почта".into(), "email"));
        assert_eq!(c("l.facebook.com"), ("Facebook".into(), "social"));
        assert_eq!(c("t.co"), ("X".into(), "social"));
        assert_eq!(c("chatgpt.com"), ("ChatGPT".into(), "ai"));
        assert_eq!(c("org.telegram.messenger"), ("Telegram".into(), "social"));
        assert_eq!(c("www.example.org"), ("example.org".into(), "referral"));
        assert_eq!(c("notgoogle.com"), ("notgoogle.com".into(), "referral"));
        assert_eq!(c("googleusercontent.com"), ("googleusercontent.com".into(), "referral"));
        assert_eq!(c("pdf.google.example.com"), ("pdf.google.example.com".into(), "referral"));
    }

    #[test]
    fn stored_hosts() {
        let own = ["example.com"];
        assert_eq!(referrer_host("https://www.google.com/", &own), "www.google.com");
        assert_eq!(referrer_host("https://Example.ORG:8443/path?q=secret#x", &own), "example.org");
        assert_eq!(referrer_host("android-app://org.telegram.messenger/", &own), "org.telegram.messenger");
        assert_eq!(referrer_host("https://example.com/word/", &own), "", "this site");
        assert_eq!(referrer_host("https://www.example.com/", &own), "");
        assert_eq!(referrer_host("http://localhost:5173/", &own), "");
        assert_eq!(referrer_host("", &own), "");
        assert_eq!(referrer_host("javascript:alert(1)", &own), "");
        assert_eq!(referrer_host("https://user:pw@evil.example/", &own), "evil.example");
    }
}
