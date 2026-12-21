//! The browser, system and kind of device from the `User-Agent`, and the requests that are not
//! people. Only these coarse names are kept; the `User-Agent` itself is not stored.

use axum::http::HeaderMap;

/// `(browser, major version)`.
pub fn browser(ua: &str) -> (&'static str, u32) {
    // order matters: most browsers also say "Chrome" and "Safari"
    const RULES: &[(&str, &str)] = &[
        ("YaBrowser/", "Yandex Browser"),
        ("YaSearchBrowser/", "Yandex Browser"),
        ("EdgA/", "Edge"),
        ("EdgiOS/", "Edge"),
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("OPiOS/", "Opera"),
        ("OPT/", "Opera"),
        ("SamsungBrowser/", "Samsung Internet"),
        ("Vivaldi/", "Vivaldi"),
        ("UCBrowser/", "UC Browser"),
        ("MiuiBrowser/", "Mi Browser"),
        ("HuaweiBrowser/", "Huawei Browser"),
        // the browsers of apps, which open a link inside the app (see IN_APP)
        ("FBAV/", "Facebook"),
        ("FBAN/", "Facebook"),
        ("Instagram ", "Instagram"),
        ("BytedanceWebview", "TikTok"),
        ("musical_ly", "TikTok"),
        ("Telegram-Android/", "Telegram"),
        ("LinkedInApp", "LinkedIn"),
        ("Snapchat/", "Snapchat"),
        ("Pinterest/", "Pinterest"),
        ("MicroMessenger/", "WeChat"),
        ("KAKAOTALK", "KakaoTalk"),
        (" Line/", "LINE"),
        ("TwitterAndroid", "X"),
        ("GSA/", "Google App"),
        ("FxiOS/", "Firefox"),
        ("Firefox/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chromium/", "Chromium"),
        ("Chrome/", "Chrome"),
        ("Version/", "Safari"),
        ("Trident/", "Internet Explorer"),
        ("MSIE ", "Internet Explorer"),
    ];
    for (needle, name) in RULES {
        if let Some(i) = ua.find(needle) {
            if *name == "Safari" && !ua.contains("Safari/") {
                continue;
            }
            let major = ua[i + needle.len()..].bytes().take_while(u8::is_ascii_digit).fold(0u32, |n, b| n.saturating_mul(10).saturating_add(u32::from(b - b'0')));
            return (name, major);
        }
    }
    ("Other", 0)
}

/// The apps whose own browser [`browser`] names: a visit in one came by a link in that app.
pub const IN_APP: &[&str] = &["Facebook", "Instagram", "TikTok", "Telegram", "LinkedIn", "Snapchat", "Pinterest", "WeChat", "KakaoTalk", "LINE", "X", "Google App"];

pub fn os(ua: &str) -> &'static str {
    if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("iPhone") || ua.contains("iPod") {
        "iOS"
    } else if ua.contains("iPad") {
        "iPadOS"
    } else if ua.contains("HarmonyOS") {
        "HarmonyOS"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("CrOS") {
        "ChromeOS"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macOS"
    } else if ua.contains("Linux") || ua.contains("X11") {
        "Linux"
    } else {
        "Other"
    }
}

/// `phone`, `tablet` or `desktop`. `width`: the screen's width in CSS pixels; `touch`: the
/// screen takes touches (an iPad asks for the desktop site and says "Macintosh").
pub fn device(ua: &str, width: u32, touch: bool) -> &'static str {
    let android = ua.contains("Android");
    if ua.contains("iPad") || ua.contains("Tablet") || (android && !ua.contains("Mobile")) {
        "tablet"
    } else if ua.contains("Mobi") || ua.contains("iPhone") || ua.contains("iPod") || android {
        "phone"
    } else if touch && ua.contains("Macintosh") {
        "tablet"
    } else if width > 0 && width < 600 && touch {
        "phone"
    } else {
        "desktop"
    }
}

/// Not a person: crawlers, monitors, scripts and automated browsers. JavaScript-less crawlers
/// never send anything; these are the ones that run the page.
pub fn is_bot(ua: &str, headers: &HeaderMap) -> bool {
    if ua.len() < 20 || ua.len() > 600 || !ua.is_ascii() {
        return true;
    }
    let l = ua.to_ascii_lowercase();
    if !l.starts_with("mozilla/") && !l.starts_with("opera/") {
        return true;
    }
    const WORDS: &[&str] = &[
        "bot", "crawl", "spider", "slurp", "headless", "lighthouse", "pagespeed", "gtmetrix", "pingdom", "uptime",
        "monitor", "preview", "scanner", "python", "curl/", "wget", "httpclient", "go-http", "java/", "okhttp",
        "axios", "node-fetch", "undici", "phantomjs", "selenium", "puppeteer", "playwright", "cypress",
        "facebookexternalhit", "mediapartners", "adsbot", "apis-google", "feedfetcher", "google-inspectiontool",
        "archive.org", "ia_archiver", "yahoo! slurp", "bytespider", "petalbot", "gptbot", "chatgpt-user",
        "claudebot", "claude-web", "perplexity", "ccbot", "amazonbot", "applebot", "semrush", "ahrefs", "mj12",
        "dotbot", "screaming frog", "sitebulb", "httrack", "zgrab", "masscan", "nmap",
    ];
    // a phone maker whose name ends in "bot"
    let l = l.replace("cubot", "c_u_b_o_t");
    if WORDS.iter().any(|w| l.contains(w)) {
        return true;
    }
    // "compatible;" is how crawlers write themselves, apart from old Internet Explorer
    if l.contains("(compatible;") && !l.contains("msie") && !l.contains("trident") {
        return true;
    }
    if headers.get("sec-purpose").or_else(|| headers.get("purpose")).is_some_and(|v| v.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"prefetch"))) {
        return true;
    }
    // Chrome and Edge since 2021 send client hints over HTTPS; a desktop "Chrome" that does not
    // is a script wearing its name. Only Blink sends them: Chrome and Edge on iPhone and iPad
    // (CriOS/, EdgiOS/) are WebKit and say no "Chrome/".
    let (name, major) = browser(ua);
    let https = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("https"));
    https && matches!(name, "Chrome" | "Edge") && major >= 90 && ua.contains("Chrome/") && !ua.contains("Android") && headers.get("sec-ch-ua").is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
    const SAFARI_IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";
    const SAFARI_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15";
    const YANDEX: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 YaBrowser/25.8.0.0 Safari/537.36";
    const ANDROID: &str = "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Mobile Safari/537.36";
    const TAB: &str = "Mozilla/5.0 (Linux; Android 14; SM-X710) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
    const FIREFOX: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:144.0) Gecko/20100101 Firefox/144.0";
    const EDGE: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0";
    const CUBOT: &str = "Mozilla/5.0 (Linux; Android 10; CUBOT X30) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36";

    #[test]
    fn browsers_systems_devices() {
        assert_eq!(browser(CHROME_MAC), ("Chrome", 141));
        assert_eq!(browser(SAFARI_IPHONE), ("Safari", 18));
        assert_eq!(browser(YANDEX).0, "Yandex Browser");
        assert_eq!(browser(EDGE), ("Edge", 141));
        assert_eq!(browser(FIREFOX), ("Firefox", 144));
        assert_eq!(browser("Mozilla/5.0 something else entirely"), ("Other", 0));
        // apps' own browsers
        let tiktok = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 musical_ly_39.5.0 JsSdk/2.0 NetType/WIFI Channel/App Store ByteLocale/en Region/US BytedanceWebview/d8a21c6";
        let telegram = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Mobile Safari/537.36 Telegram-Android/11.14.1 (Google Pixel 8; Android 14; SDK 34; HIGH)";
        let google = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) GSA/389.0.809578419 Mobile/15E148 Safari/604.1";
        let facebook = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 [FBAN/FBIOS;FBAV/520.0.0.38.101;FBBV/123]";
        assert_eq!([tiktok, telegram, google, facebook].map(|u| browser(u).0), ["TikTok", "Telegram", "Google App", "Facebook"]);
        assert!(["TikTok", "Telegram", "Google App", "Facebook"].iter().all(|b| IN_APP.contains(b)));
        assert!(!IN_APP.contains(&browser(SAFARI_IPHONE).0) && !IN_APP.contains(&browser(CHROME_MAC).0));
        assert_eq!((os(CHROME_MAC), os(SAFARI_IPHONE), os(YANDEX), os(ANDROID), os(FIREFOX)), ("macOS", "iOS", "Windows", "Android", "Linux"));
        assert_eq!(device(SAFARI_IPHONE, 390, true), "phone");
        assert_eq!(device(ANDROID, 412, true), "phone");
        assert_eq!(device(TAB, 800, true), "tablet");
        assert_eq!(device(SAFARI_MAC, 1024, true), "tablet", "an iPad asking for the desktop site");
        assert_eq!(device(SAFARI_MAC, 1512, false), "desktop");
    }

    #[test]
    fn bots() {
        let mut tls = HeaderMap::new();
        tls.insert("x-forwarded-proto", "https".parse().unwrap());
        let mut hinted = tls.clone();
        hinted.insert("sec-ch-ua", "\"Chromium\";v=\"141\"".parse().unwrap());
        for ua in [
            "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/141.0.0.0 Safari/537.36",
            "Mozilla/5.0 (compatible; YandexMetrika/2.0)",
            "curl/8.7.1",
            "python-requests/2.32",
            "short",
            "Mozilla/5.0 (Linux; Android 6.0.1; Nexus 5X Build/MMB29P) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Mobile Safari/537.36 (compatible; GoogleOther)",
        ] {
            assert!(is_bot(ua, &hinted), "{ua}");
        }
        for ua in [CHROME_MAC, SAFARI_IPHONE, YANDEX, ANDROID, FIREFOX, EDGE, CUBOT, "Mozilla/4.0 (compatible; MSIE 8.0; Windows NT 6.1; Trident/4.0)"] {
            assert!(!is_bot(ua, &hinted), "{ua}");
        }
        // desktop Chrome without client hints over HTTPS: a script
        assert!(is_bot(CHROME_MAC, &tls));
        assert!(!is_bot(CHROME_MAC, &HeaderMap::new()), "plain HTTP: no hints anyway");
        assert!(!is_bot(ANDROID, &tls) && !is_bot(SAFARI_MAC, &tls) && !is_bot(FIREFOX, &tls));
        // Chrome and Edge on iOS are WebKit: they never send client hints
        const CHROME_IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/141.0.7390.41 Mobile/15E148 Safari/604.1";
        const EDGE_IPAD: &str = "Mozilla/5.0 (iPad; CPU OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 EdgiOS/141.0.3537.71 Mobile/15E148 Safari/605.1.15";
        assert_eq!(browser(CHROME_IPHONE), ("Chrome", 141));
        assert_eq!(browser(EDGE_IPAD), ("Edge", 141));
        assert!(!is_bot(CHROME_IPHONE, &tls) && !is_bot(EDGE_IPAD, &tls));
        let mut prefetch = hinted.clone();
        prefetch.insert("sec-purpose", "prefetch;prerender".parse().unwrap());
        assert!(is_bot(CHROME_MAC, &prefetch));
    }
}
