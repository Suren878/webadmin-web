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
//!
//! A site may have tens of thousands of articles: their phrases are gathered once per language
//! (`Phrases`, kept in `PageCache`) as hashes, and a text is walked once, asking at each word
//! whether a phrase starts there, instead of looking for every phrase in it.

use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
};

/// The most links a site may ask for per page.
pub const MAX: usize = 10;
/// What `autoLinks: true` means.
pub const DEFAULT: usize = 3;

/// The search phrases of a site's published articles in one language.
pub struct Phrases {
    /// Where each article is.
    hrefs: Vec<String>,
    /// The article at an address (the hash of its `bare` form).
    at: HashMap<u64, u32>,
    /// The article a phrase means (the phrase's hash), or `SHARED`.
    means: HashMap<u64, u32>,
    /// How long (in bytes) the phrases starting with these two characters are.
    lengths: HashMap<[char; 2], Vec<u16>>,
}

/// A phrase of two articles or more.
const SHARED: u32 = u32::MAX;

fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// An address without `#…` and a trailing `/`.
fn bare(href: &str) -> &str {
    href.split('#').next().unwrap_or("").trim_end_matches('/')
}

fn first_two(s: &str) -> Option<[char; 2]> {
    let mut c = s.chars();
    Some([c.next()?, c.next()?])
}

impl Phrases {
    /// `targets`: the published articles, `(address, keywords)`.
    pub fn new<'a>(targets: impl IntoIterator<Item = (String, &'a str)>) -> Self {
        let mut p = Self { hrefs: Vec::new(), at: HashMap::new(), means: HashMap::new(), lengths: HashMap::new() };
        for (href, keywords) in targets {
            let t = *p.at.entry(hash(bare(&href))).or_insert_with(|| {
                p.hrefs.push(href);
                p.hrefs.len() as u32 - 1
            });
            for f in split_keywords(keywords).flat_map(forms) {
                let (Some(two), Ok(len)) = (first_two(&f), u16::try_from(f.len())) else { continue };
                p.means.entry(hash(&f)).and_modify(|m| if *m != t { *m = SHARED }).or_insert(t);
                let l = p.lengths.entry(two).or_default();
                if !l.contains(&len) {
                    l.push(len);
                }
            }
        }
        p
    }

    /// About how much memory it takes.
    pub fn bytes(&self) -> usize {
        let hrefs: usize = self.hrefs.iter().map(|h| h.len() + size_of::<String>()).sum();
        let lengths: usize = self.lengths.values().map(|l| l.capacity() * 2 + 40).sum();
        size_of::<Self>() + hrefs + lengths + (self.at.capacity() + self.means.capacity()) * 17
    }
}

/// The phrases as one page links them.
pub struct AutoLinks {
    phrases: Arc<Phrases>,
    /// The page's own keywords (their hashes): they link nowhere.
    own: HashSet<u64>,
    /// The page itself.
    this: Option<usize>,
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
    /// For the page at `href` with the keywords `own`.
    pub fn new(max: usize, href: &str, own: &str, phrases: Arc<Phrases>) -> Self {
        let mut a = Self { phrases, own: split_keywords(own).flat_map(forms).map(|f| hash(&f)).collect(), this: None, max: max.min(MAX) };
        a.this = a.target_of(href);
        a
    }

    pub fn is_empty(&self) -> bool {
        self.phrases.means.is_empty() || self.max == 0
    }

    pub fn href(&self, target: usize) -> &str {
        &self.phrases.hrefs[target]
    }

    /// The target at `href`, if any (ignoring `#…` and a trailing `/`).
    pub fn target_of(&self, href: &str) -> Option<usize> {
        self.phrases.at.get(&hash(bare(href))).map(|t| *t as usize)
    }

    /// Where `text` has a phrase of an article not in `used`, at most `room` of them, in order and
    /// not overlapping; one per article.
    pub fn find(&self, text: &str, used: &HashSet<usize>, room: usize) -> Vec<Found> {
        if room == 0 || self.is_empty() {
            return Vec::new();
        }
        let (folded, map) = fold(text);
        let mut found: Vec<(usize, usize, usize)> = Vec::new();
        let mut before = None;
        for (s, c) in folded.char_indices() {
            // inside a word of a script with spaces no phrase starts
            let inside = before.replace(c).is_some_and(spaced_word) && spaced_word(c);
            if inside {
                continue;
            }
            let Some(lengths) = first_two(&folded[s..]).and_then(|two| self.phrases.lengths.get(&two)) else { continue };
            for len in lengths {
                let e = s + *len as usize;
                let Some(h) = folded.get(s..e).map(hash) else { continue };
                let Some(t) = self.phrases.means.get(&h).filter(|t| **t != SHARED).map(|t| *t as usize) else { continue };
                if used.contains(&t) || self.this == Some(t) || self.own.contains(&h) {
                    continue;
                }
                if let Some((start, end)) = whole(text, &map, s, e) {
                    found.push((start, end, t));
                }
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
        AutoLinks::new(max, "/this/", own, Arc::new(Phrases::new(targets.iter().map(|(h, k)| (h.to_string(), *k)))))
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
    fn never_to_the_page_itself() {
        // the phrases are gathered once for all the pages, this one's among them
        let all = Arc::new(Phrases::new([("/a/".to_owned(), "merge pdf files, split pdf"), ("/b/".to_owned(), "split pdf, sign pdf")]));
        let t = "merge pdf files, split pdf, sign pdf";
        assert_eq!(texts(&AutoLinks::new(3, "/a/", "merge pdf files, split pdf", all.clone()), t), [("sign pdf", "/b/".into())]);
        assert_eq!(texts(&AutoLinks::new(3, "/b/", "split pdf, sign pdf", all.clone()), t), [("merge pdf files", "/a/".into())]);
        assert!(all.bytes() > 0);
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
