//! Links from an article's words to the site's other articles, made when the page is drawn: a
//! search phrase of a published article (its `keywords`) found in the text of another one becomes a
//! link to it. A site turns this on with `autoLinks` in its `_site.json` (the most links a page
//! gets this way); the texts themselves never change.
//!
//! So that it reads as a writer's links and not as a spammer's:
//! - a page gets at most `autoLinks` of them, one per article, on the first place the phrase is
//!   found, never to itself or to an article its text already links to;
//! - only in the article's body: not in headings, links, tables or code (nor in its FAQ);
//! - a phrase two articles share, or that the page itself aims at (its own `keywords`), links
//!   nowhere: which article it means is not clear;
//! - only whole words: a phrase in a language with spaces needs two words or more, and does not
//!   match inside a longer word; in Chinese, Japanese, Thai and the like, three characters or more,
//!   with or without the spaces the phrase has;
//! - case and `ё`/`е` do not matter, nor how many spaces there are.

use std::collections::{HashMap, HashSet};

/// The most links a site may ask for per page.
pub const MAX: usize = 10;
/// What `autoLinks: true` means.
pub const DEFAULT: usize = 3;

pub struct AutoLinks {
    /// Where each target article is.
    hrefs: Vec<String>,
    /// `(phrase as matched, target)`, longer phrases first.
    phrases: Vec<(String, usize)>,
    /// The most links a page gets.
    pub max: usize,
}

/// A phrase found in a text: its bytes in the text and the article it links to.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub target: usize,
}

/// Scripts written without spaces between words.
fn unspaced(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF // Thai, Lao
        | 0x1000..=0x109F // Myanmar
        | 0x1780..=0x17FF // Khmer
        | 0x3040..=0x30FF // Hiragana, Katakana
        | 0x3400..=0x4DBF // CJK Extension A
        | 0x4E00..=0x9FFF // CJK
        | 0xF900..=0xFAFF // CJK compatibility
        | 0xFF66..=0xFF9F // halfwidth Katakana
        | 0x20000..=0x3FFFF) // CJK Extensions B and on
}

/// A letter or digit of a script with spaces between words.
fn spaced_word(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !unspaced(c)
}

/// `s` as it is matched: lower case, `ё` as `е`, every run of spaces one space, trimmed; and for
/// every byte of it (and one past the end) the byte of `s` it came from.
fn fold(s: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(s.len());
    let mut map = Vec::with_capacity(s.len() + 1);
    // where the run of spaces before the next letter starts
    let mut space: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            if !out.is_empty() {
                space.get_or_insert(i);
            }
            continue;
        }
        if let Some(at) = space.take() {
            out.push(' ');
            map.push(at);
        }
        for l in c.to_lowercase() {
            let l = if l == 'ё' { 'е' } else { l };
            let before = out.len();
            out.push(l);
            map.extend(std::iter::repeat_n(i, out.len() - before));
        }
    }
    map.push(s.len());
    (out, map)
}

/// The forms of a search phrase that are matched; none when it is too short to be clear.
fn forms(keyword: &str) -> Vec<String> {
    let (p, _) = fold(keyword);
    let has_unspaced = p.chars().any(unspaced);
    let letters = p.chars().filter(|c| *c != ' ').count();
    let clear = if has_unspaced { letters >= 3 } else { p.split(' ').count() >= 2 && letters >= 5 };
    if !clear {
        return Vec::new();
    }
    let mut forms = vec![p.clone()];
    if has_unspaced {
        // `PDF 圧縮` is also written `PDF圧縮`: a space next to such a script is not needed
        let chars: Vec<char> = p.chars().collect();
        let joined: String = chars
            .iter()
            .enumerate()
            .filter(|&(i, &c)| c != ' ' || !(chars.get(i.wrapping_sub(1)).is_some_and(|&b| unspaced(b)) || chars.get(i + 1).is_some_and(|&n| unspaced(n))))
            .map(|(_, &c)| c)
            .collect();
        if joined != p {
            forms.push(joined);
        }
    }
    forms
}

fn split_keywords(keywords: &str) -> impl Iterator<Item = &str> {
    keywords.split([',', '\n']).map(str::trim).filter(|k| !k.is_empty())
}

impl AutoLinks {
    /// `targets`: the other published articles, `(address, keywords)`; `own`: the page's own
    /// keywords.
    pub fn new<'a>(max: usize, own: &str, targets: impl IntoIterator<Item = (String, &'a str)>) -> Self {
        let own: HashSet<String> = split_keywords(own).flat_map(forms).collect();
        let mut hrefs = Vec::new();
        let mut by_phrase: HashMap<String, HashSet<usize>> = HashMap::new();
        for (href, keywords) in targets {
            let t = match hrefs.iter().position(|h| *h == href) {
                Some(t) => t,
                None => {
                    hrefs.push(href);
                    hrefs.len() - 1
                }
            };
            for f in split_keywords(keywords).flat_map(forms) {
                by_phrase.entry(f).or_default().insert(t);
            }
        }
        let mut phrases: Vec<(String, usize)> = by_phrase
            .into_iter()
            .filter(|(p, ts)| ts.len() == 1 && !own.contains(p))
            .map(|(p, ts)| (p, ts.into_iter().next().expect("one")))
            .collect();
        // longer first: at one place `сжать pdf онлайн` wins over `сжать pdf`
        phrases.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()).then_with(|| a.0.cmp(&b.0)));
        Self { hrefs, phrases, max: max.min(MAX) }
    }

    pub fn is_empty(&self) -> bool {
        self.phrases.is_empty() || self.max == 0
    }

    pub fn href(&self, target: usize) -> &str {
        &self.hrefs[target]
    }

    /// The target at `href`, if any (ignoring `#…` and a trailing `/`).
    pub fn target_of(&self, href: &str) -> Option<usize> {
        let bare = |h: &str| h.split('#').next().unwrap_or("").trim_end_matches('/').to_owned();
        let h = bare(href);
        self.hrefs.iter().position(|t| bare(t) == h)
    }

    /// Where `text` has a phrase of an article not in `used`, at most `room` of them, in order and
    /// not overlapping; one per article.
    pub fn find(&self, text: &str, used: &HashSet<usize>, room: usize) -> Vec<Found> {
        if room == 0 || self.phrases.is_empty() {
            return Vec::new();
        }
        let (folded, map) = fold(text);
        let mut found: Vec<(usize, usize, usize)> = Vec::new();
        for (p, t) in &self.phrases {
            if used.contains(t) {
                continue;
            }
            let mut from = 0;
            while let Some(i) = folded[from..].find(p.as_str()) {
                let (s, e) = (from + i, from + i + p.len());
                if let Some((start, end)) = whole(text, &map, s, e) {
                    found.push((start, end, *t));
                    break;
                }
                from = s + folded[s..].chars().next().map_or(1, char::len_utf8);
            }
        }
        // the earliest first, the longest of those
        found.sort_by_key(|&(s, e, _)| (s, std::cmp::Reverse(e)));
        let mut out: Vec<Found> = Vec::new();
        let mut taken = HashSet::new();
        let mut end = 0;
        for (s, e, t) in found {
            if out.len() >= room {
                break;
            }
            if s < end || !taken.insert(t) {
                continue;
            }
            end = e;
            out.push(Found { start: s, end: e, target: t });
        }
        out
    }
}

/// Where `folded[s..e]` is in `text`, if it is whole words there.
fn whole(text: &str, map: &[usize], s: usize, e: usize) -> Option<(usize, usize)> {
    // a letter whose lower case is more than one letter, cut in two
    if (s > 0 && map[s] == map[s - 1]) || map[e] == map[e - 1] {
        return None;
    }
    let start = map[s];
    // after the last character the match took (not the spaces after it)
    let end = text[..map[e]].trim_end().len().max(start);
    let first = text[start..].chars().next();
    let last = text[..end].chars().next_back();
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let joined = |a: Option<char>, b: Option<char>| a.is_some_and(spaced_word) && b.is_some_and(spaced_word);
    (!joined(before, first) && !joined(last, after)).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(max: usize, own: &str, targets: &[(&str, &str)]) -> AutoLinks {
        AutoLinks::new(max, own, targets.iter().map(|(h, k)| (h.to_string(), *k)))
    }

    fn texts<'a>(a: &AutoLinks, text: &'a str) -> Vec<(&'a str, String)> {
        a.find(text, &HashSet::new(), 10).into_iter().map(|f| (&text[f.start..f.end], a.href(f.target).to_owned())).collect()
    }

    #[test]
    fn whole_words_any_case_and_spacing() {
        let a = links(3, "", &[("/ru/guides/compress/", "сжать pdf, уменьшить размер pdf"), ("/ru/guides/ocr/", "распознать текст")]);
        assert_eq!(
            texts(&a, "Сначала СЖАТЬ  PDF, потом Распознать текст."),
            [("СЖАТЬ  PDF", "/ru/guides/compress/".into()), ("Распознать текст", "/ru/guides/ocr/".into())]
        );
        // inside a longer word: no
        assert!(texts(&a, "пересжать pdfка").is_empty());
        // ё and е are one letter
        let a = links(3, "", &[("/ru/guides/e/", "всё о pdf")]);
        assert_eq!(texts(&a, "Тут все о PDF."), [("все о PDF", "/ru/guides/e/".into())]);
    }

    #[test]
    fn longer_phrases_first_one_link_per_article() {
        let a = links(3, "", &[("/a/", "compress pdf"), ("/b/", "compress pdf online")]);
        assert_eq!(texts(&a, "To compress PDF online, open it."), [("compress PDF online", "/b/".into())]);
        // the second time a phrase of the same article comes, no link
        let a = links(3, "", &[("/a/", "compress pdf, shrink a pdf")]);
        assert_eq!(texts(&a, "compress pdf or shrink a pdf").len(), 1);
    }

    #[test]
    fn unclear_phrases_link_nowhere() {
        // one word, a phrase two articles share, the page's own phrase
        let a = links(3, "merge pdf files", &[("/a/", "pdf, merge pdf files, split pdf"), ("/b/", "split pdf")]);
        assert!(texts(&a, "pdf: merge pdf files, then split pdf").is_empty());
        assert!(links(3, "", &[("/a/", "a b")]).is_empty());
    }

    #[test]
    fn scripts_without_spaces() {
        let a = links(3, "", &[("/ja/guides/compress/", "PDF 圧縮"), ("/ja/guides/x/", "圧縮")]);
        assert_eq!(texts(&a, "まずPDF圧縮を試す"), [("PDF圧縮", "/ja/guides/compress/".into())]);
        assert_eq!(texts(&a, "まず PDF 圧縮 を"), [("PDF 圧縮", "/ja/guides/compress/".into())]);
        // two characters are not enough
        assert!(texts(&a, "圧縮する").is_empty());
    }

    #[test]
    fn letters_that_grow_when_lowered() {
        // `İ` lowers to two characters: a phrase must not end in the middle of it
        let a = links(3, "", &[("/a/", "pdf i")]);
        assert!(texts(&a, "pdf İx").is_empty());
        let (f, map) = fold("  A  b\u{a0}C ");
        assert_eq!(f, "a b c");
        assert_eq!(map.len(), f.len() + 1);
    }

    #[test]
    fn room_used_and_addresses() {
        let a = links(2, "", &[("/a/", "first phrase"), ("/b/", "second phrase"), ("/c/", "third phrase")]);
        let t = "first phrase, second phrase, third phrase";
        assert_eq!(a.find(t, &HashSet::new(), 2).len(), 2);
        let used: HashSet<usize> = [a.target_of("/a/#x").unwrap()].into();
        assert_eq!(a.find(t, &used, 5).iter().map(|f| a.href(f.target)).collect::<Vec<_>>(), ["/b/", "/c/"]);
        assert_eq!(a.target_of("/b"), Some(1));
        assert_eq!(links(50, "", &[("/a/", "x y z")]).max, MAX);
    }
}
