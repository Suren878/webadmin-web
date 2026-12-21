//! Where visits come from. Only the referring site's host and the landing address's `utm_*` tags
//! are stored; they are named and sorted into a channel when the report is made, so a better
//! list here also fixes the past.

/// Channels: `direct`, `search`, `social`, `ai`, `email`, `referral`, `paid` (a click on an ad:
/// `utm_medium=cpc` and the like).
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
    ("com.microsoft.office.outlook", "Outlook", "email"),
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
    ("com.google.android.apps.bard", "Gemini", "ai"),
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
    // Google's services that are not its search (before `google.*`)
    ("news.google.com", "Google News", "referral"),
    ("play.google.com", "Google Play", "referral"),
    ("docs.google.com", "Google Docs", "referral"),
    ("classroom.google.com", "Google Classroom", "referral"),
    ("sites.google.com", "Google Sites", "referral"),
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
    ("com.facebook.katana", "Facebook", "social"),
    ("com.facebook.orca", "Facebook", "social"),
    ("instagram.com", "Instagram", "social"),
    ("com.instagram.android", "Instagram", "social"),
    ("t.co", "X", "social"),
    ("x.com", "X", "social"),
    ("twitter.com", "X", "social"),
    ("linkedin.com", "LinkedIn", "social"),
    ("lnkd.in", "LinkedIn", "social"),
    ("com.linkedin.android", "LinkedIn", "social"),
    ("reddit.com", "Reddit", "social"),
    ("com.reddit.frontpage", "Reddit", "social"),
    ("youtube.com", "YouTube", "social"),
    ("youtu.be", "YouTube", "social"),
    ("vk.com", "ВКонтакте", "social"),
    ("vk.ru", "ВКонтакте", "social"),
    ("com.vkontakte.android", "ВКонтакте", "social"),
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

/// `utm_source` words that name a source the rules know by another name.
const UTM_WORDS: &[(&str, &str)] = &[
    ("openai", "chatgpt.com"),
    ("bard", "gemini.google.com"),
    ("gigachat", "giga.chat"),
    ("yandex", "yandex.ru"),
    ("ya", "ya.ru"),
    ("fb", "facebook.com"),
    ("meta", "facebook.com"),
    ("messenger", "facebook.com"),
    ("ig", "instagram.com"),
    ("insta", "instagram.com"),
    ("twitter", "x.com"),
    ("yt", "youtube.com"),
    ("tg", "t.me"),
    ("vk", "vk.com"),
    ("vkontakte", "vk.com"),
    ("odnoklassniki", "ok.ru"),
    ("dzen", "dzen.ru"),
    ("zen", "dzen.ru"),
    ("hn", "news.ycombinator.com"),
];

/// Letters and digits only, lower case: `Hacker News`, `hacker-news` → `hackernews`.
fn word(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The source a `utm_source` names, when the rules know it: a host (`chatgpt.com`,
/// `perplexity.ai`), a source's name (`perplexity`, `Google`, `Hacker News`) or a word for one
/// (`tg`, `fb`).
fn tagged(utm_source: &str) -> Option<Source> {
    let s = utm_source.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    let rule = |host: &str| RULES.iter().find(|(p, ..)| matches(host, p)).map(|(_, name, channel)| Source { name: (*name).to_owned(), channel });
    let host = strip_www(&s);
    if host.contains('.')
        && let Some(found) = rule(host)
    {
        return Some(found);
    }
    let w = word(&s);
    if let Some((_, host)) = UTM_WORDS.iter().find(|(x, _)| *x == w) {
        return rule(host);
    }
    RULES.iter().find(|(_, name, _)| word(name) == w).map(|(_, name, channel)| Source { name: (*name).to_owned(), channel })
}

/// The channel a `utm_medium` puts a visit in, whatever site it came through.
fn medium(utm_medium: &str, utm_source: &str) -> Option<&'static str> {
    let (m, s) = (word(utm_medium), word(utm_source));
    let paid = m.starts_with("paid") || ["cpc", "ppc", "cpm", "cpv", "cpa", "cpp", "ads", "retargeting", "remarketing", "display", "banner", "sponsored"].contains(&m.as_str());
    let email = |w: &str| ["email", "newsletter", "newsletters", "mailing"].contains(&w);
    if paid {
        Some("paid")
    } else if email(&m) || email(&s) {
        Some("email")
    } else if ["social", "socialnetwork", "socialmedia", "sm", "smm"].contains(&m.as_str()) {
        Some("social")
    } else if m == "organic" {
        Some("search")
    } else {
        None
    }
}

/// The name and channel of a visit, by its referrer (as stored, `""` for none) and the
/// `utm_source` and `utm_medium` of its landing address. The tags say more than the referrer: a
/// known `utm_source` (`chatgpt.com`, `perplexity`) names the source of an app that sends no
/// referrer, a link tagged with an unknown one and no referrer is a `referral` from it (not a
/// direct visit), and an ad (`utm_medium=cpc`) is `paid`, a newsletter `email`, whatever site the
/// click came through. A source the medium puts in another channel than its own is named with the
/// medium (`Google / cpc`), so that a name is one source in one channel.
pub fn of_visit(referrer: &str, utm_source: &str, utm_medium: &str) -> Source {
    let raw = utm_source.trim();
    let raw = if matches!(raw, "direct" | "(direct)" | "none" | "(none)") { "" } else { raw };
    let by_medium = medium(utm_medium, raw);
    let base = match tagged(raw) {
        Some(known) => known,
        None if !raw.is_empty() && (referrer.is_empty() || by_medium.is_some()) => Source { name: raw.to_owned(), channel: "referral" },
        None => classify(referrer),
    };
    match by_medium {
        Some(channel) if channel != base.channel => {
            let m = utm_medium.trim().to_lowercase();
            Source { name: if m.is_empty() { base.name } else { format!("{} / {m}", base.name) }, channel }
        }
        _ => base,
    }
}

/// Where the link a visit came by was. `site`: on a website (its host); `app`: in an app (an
/// Android app that says so, by its package, or an app that opens links in its own browser:
/// Facebook, Telegram…); `tagged`: only the link's `utm_source` tells (a newsletter, an ad, a
/// post in an app that hides where it was); `direct`: nothing tells (an address typed in, a
/// bookmark, a messenger or a document that sends no referrer).
pub struct Place {
    pub kind: &'static str,
    pub name: String,
}

/// The place of a visit, by its referrer (as stored), the `utm_source` of its landing address and
/// its browser (as named by `ua::browser`).
pub fn place_of(referrer: &str, utm_source: &str, browser: &str) -> Place {
    let rule = |r: &str| RULES.iter().find(|(p, ..)| matches(r, p)).map(|(_, name, _)| (*name).to_owned());
    if super::ua::IN_APP.contains(&browser) {
        return Place { kind: "app", name: browser.to_owned() };
    }
    if is_package(referrer) {
        return Place { kind: "app", name: rule(referrer).unwrap_or_else(|| referrer.to_owned()) };
    }
    if !referrer.is_empty() {
        return Place { kind: "site", name: strip_www(referrer).to_owned() };
    }
    let tag = utm_source.trim();
    if !tag.is_empty() && !matches!(tag, "direct" | "(direct)" | "none" | "(none)") {
        return Place { kind: "tagged", name: tag.to_owned() };
    }
    Place { kind: "direct", name: String::new() }
}

/// An Android app's package as stored for its referrer (`org.telegram.messenger`), not a site's
/// host: it begins with a domain's end and does not end in one.
fn is_package(r: &str) -> bool {
    // the ends of domains a package begins with, and other common ends of sites' hosts
    const STARTS: &[&str] = &[
        "com", "org", "net", "io", "ru", "de", "jp", "cn", "co", "me", "app", "tv", "uk", "fr", "it", "kr", "in", "us", "br", "ua", "by", "kz", "pl", "nl", "es", "tr",
        "vn", "id", "ch", "se",
    ];
    const ENDS: &[&str] = &[
        "info", "biz", "xyz", "site", "online", "ai", "dev", "edu", "gov", "eu", "ca", "au", "at", "be", "cz", "sk", "hu", "ro", "gr", "pt", "fi", "no", "dk", "il", "tw",
        "hk", "sg", "mx", "ar", "cl", "th", "my", "ph", "za", "to", "ly", "gl", "cc", "pro", "top", "link", "shop", "news", "blog",
    ];
    let (Some((first, _)), Some((_, last))) = (r.split_once('.'), r.rsplit_once('.')) else { return false };
    STARTS.contains(&first) && !STARTS.contains(&last) && !ENDS.contains(&last)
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
        || crate::sites::is_local_host(bare)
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
    fn places() {
        let p = |r: &str, u: &str, b: &str| {
            let x = place_of(r, u, b);
            (x.kind, x.name)
        };
        assert_eq!(p("www.habr.com", "", "Chrome"), ("site", "habr.com".into()));
        assert_eq!(p("l.facebook.com", "", "Safari"), ("site", "facebook.com".into()));
        assert_eq!(p("l.facebook.com", "", "Facebook"), ("app", "Facebook".into()), "Facebook's own browser");
        assert_eq!(p("org.telegram.messenger", "", "Chrome"), ("app", "Telegram".into()));
        assert_eq!(p("com.google.android.gm", "", "Chrome"), ("app", "Gmail".into()));
        assert_eq!(p("com.example.reader", "", "Chrome"), ("app", "com.example.reader".into()), "an app the rules do not know");
        assert_eq!(p("", "", "Telegram"), ("app", "Telegram".into()));
        assert_eq!(p("", "newsletter", "Chrome"), ("tagged", "newsletter".into()));
        assert_eq!(p("", "(direct)", "Chrome"), ("direct", String::new()));
        assert_eq!(p("", "", "Safari"), ("direct", String::new()));
        // sites whose host begins with a domain's end are sites
        for host in ["me.com", "in.linkedin.com", "de.wikipedia.org", "app.example.io", "co.uk"] {
            assert_eq!(p(host, "", "Chrome").0, "site", "{host}");
        }
    }

    #[test]
    fn google_services_and_android_apps() {
        let c = |r: &str| {
            let s = classify(r);
            (s.name, s.channel)
        };
        assert_eq!(c("news.google.com"), ("Google News".into(), "referral"));
        assert_eq!(c("play.google.com"), ("Google Play".into(), "referral"));
        assert_eq!(c("docs.google.com"), ("Google Docs".into(), "referral"));
        assert_eq!(c("classroom.google.com"), ("Google Classroom".into(), "referral"));
        assert_eq!(c("sites.google.com"), ("Google Sites".into(), "referral"));
        assert_eq!(c("www.google.de"), ("Google".into(), "search"), "the search itself still");
        for (package, name, channel) in [
            ("com.facebook.katana", "Facebook", "social"),
            ("com.facebook.orca", "Facebook", "social"),
            ("com.instagram.android", "Instagram", "social"),
            ("com.linkedin.android", "LinkedIn", "social"),
            ("com.reddit.frontpage", "Reddit", "social"),
            ("com.google.android.apps.bard", "Gemini", "ai"),
            ("com.microsoft.office.outlook", "Outlook", "email"),
            ("com.vkontakte.android", "ВКонтакте", "social"),
            ("com.google.android.gm", "Gmail", "email"),
            ("org.telegram.messenger", "Telegram", "social"),
        ] {
            assert_eq!(c(&referrer_host(&format!("android-app://{package}/"), &[])), (name.to_owned(), channel), "{package}");
        }
        // a name is one channel, so the reports can merge a source's hosts
        for (_, name, channel) in RULES {
            assert!(RULES.iter().all(|(_, n, ch)| n != name || ch == channel), "{name}");
        }
    }

    #[test]
    fn utm_tags() {
        let v = |r: &str, s: &str, m: &str| {
            let x = of_visit(r, s, m);
            (x.name, x.channel)
        };
        // no tags: by the referrer, as before
        assert_eq!(v("", "", ""), ("direct".into(), "direct"));
        assert_eq!(v("www.google.com", "", ""), ("Google".into(), "search"));
        // a known utm_source, with or without a referrer
        assert_eq!(v("", "chatgpt.com", ""), ("ChatGPT".into(), "ai"));
        assert_eq!(v("", "perplexity", ""), ("Perplexity".into(), "ai"));
        assert_eq!(v("www.perplexity.ai", "perplexity", "referral"), ("Perplexity".into(), "ai"));
        assert_eq!(v("", "Hacker News", ""), ("Hacker News".into(), "social"));
        assert_eq!(v("", "tg", ""), ("Telegram".into(), "social"));
        assert_eq!(v("", "Google", ""), ("Google".into(), "search"));
        assert_eq!(v("t.co", "copilot", ""), ("Copilot".into(), "ai"), "the tag over the referrer");
        // an unknown one: a link from it, by name; the referrer still names a known site
        assert_eq!(v("", "partner_x", ""), ("partner_x".into(), "referral"));
        assert_eq!(v("t.me", "channel42", ""), ("Telegram".into(), "social"));
        assert_eq!(v("", "(direct)", ""), ("direct".into(), "direct"));
        // the medium: ads, mail, social, organic
        assert_eq!(v("www.google.com", "google", "cpc"), ("Google / cpc".into(), "paid"));
        assert_eq!(v("www.google.com", "", "CPC"), ("Google / cpc".into(), "paid"));
        assert_eq!(v("l.facebook.com", "facebook", "paid_social"), ("Facebook / paid_social".into(), "paid"));
        assert_eq!(v("", "", "ppc"), ("direct / ppc".into(), "paid"));
        assert_eq!(v("", "newsletter", "email"), ("newsletter / email".into(), "email"));
        assert_eq!(v("mail.google.com", "gmail", "e-mail"), ("Gmail".into(), "email"));
        assert_eq!(v("", "newsletter", ""), ("newsletter".into(), "email"));
        assert_eq!(v("", "facebook", "social"), ("Facebook".into(), "social"));
        assert_eq!(v("", "spring_promo", "social"), ("spring_promo / social".into(), "social"));
        assert_eq!(v("", "google", "organic"), ("Google".into(), "search"));
        assert_eq!(v("www.google.com", "", "referral"), ("Google".into(), "search"), "an unknown medium changes nothing");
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
