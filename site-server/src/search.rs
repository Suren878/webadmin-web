//! `/_api/search?q=&lang=&limit=`: the site's own pages (`_search.json`, written by its build)
//! and its published articles (SQLite) in one language, found by their search phrases
//! (`keywords`), their names and the words and phrases of their texts.
//!
//! A site has tens of pages and articles per language, so there is no index on disk: the texts of
//! a language are folded once (lower case, no accents, words between single spaces), kept in
//! memory while the language is among those searched last (`Corpora` in `articles.rs`: a budget,
//! and the page cache's clearing), and every query scores them all.
//!
//! How a text is found:
//! - a word of the query matches a word of the text that starts with it (`comp` finds `compress`),
//!   or, for longer words, one that starts with its stem (`compression` finds `compress`,
//!   `сжатие` finds `сжать`), or in names and search phrases one typo away (`comprss`);
//! - scripts written without spaces (Chinese, Japanese, Thai…) match by pairs of characters;
//! - the whole query found as a phrase, or equal to a name or a search phrase, counts most;
//! - where a word is found matters: a search phrase (the main one most), the name, the title,
//!   the description, a heading, the FAQ, the text;
//! - in a language with more than `FULL_TEXTS` articles their texts are left out;
//! - pages with every word of the query are shown; only when there are none, those with at least
//!   half of them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    articles::{Answer, Page, Shelf, gunzip, gzip},
    db,
    manifest::Manifest,
    markdown,
};

/// Longest query read, in characters; words after the eighth are ignored.
const MAX_QUERY: usize = 200;
/// Pairs of characters looked for from one run of Chinese, Japanese or Thai: each is looked for in
/// every page, so a 200-character run would cost 199 scans of the site.
const MAX_GRAMS: usize = 24;
const MAX_TOKENS: usize = 8;
/// With more articles than this in a language, they are found by their search phrases, names and
/// descriptions only: their whole texts would take gigabytes and seconds per query.
const FULL_TEXTS: i64 = 1000;

// ---------------------------------------------------------------- folding

/// `U+00C0..=U+00FF` without accents; `.` keeps the letter.
const LATIN1: &[u8; 64] = b"aaaaaa.ceeeeiiiidnooooo.ouuuuy..aaaaaa.ceeeeiiiidnooooo.ouuuuy.y";
/// `U+0100..=U+017F` without accents; `.` keeps the letter.
const LATIN_A: &[u8; 128] =
    b"aaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiii..jjkk.llllllllllnnnnnn...oooooo..rrrrrrssssssssttttttuuuuuuuuuuuuwwyyyzzzzzzs";

/// Marks that are dropped: accents written apart from their letter, Hebrew points, Arabic
/// vowel marks and the stretching tatweel, soft hyphens and zero-width characters.
fn is_dropped(c: char) -> bool {
    matches!(c as u32,
        0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
        | 0x591..=0x5BD | 0x5BF | 0x5C1 | 0x5C2 | 0x5C4 | 0x5C5 | 0x5C7
        | 0x610..=0x61A | 0x640 | 0x64B..=0x65F | 0x670 | 0x6D6..=0x6DC | 0x6DF..=0x6E4 | 0x6E7 | 0x6E8 | 0x6EA..=0x6ED
        | 0xAD | 0x200B..=0x200D | 0x2060 | 0xFEFF)
}

/// Part of a word: letters and digits of any script, and the vowel signs and viramas of the
/// Indic and Southeast Asian scripts (marks Rust does not count as alphabetic).
fn is_word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c as u32, 0x900..=0xDFF | 0xE00..=0xE7F | 0xE80..=0xEFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3099 | 0x309A)
            && !matches!(c as u32, 0x964 | 0x965 | 0x970 | 0xDF4 | 0xE3F | 0xE4F | 0xE5A | 0xE5B)
}

/// Scripts written without spaces between words: Han, kana, Thai, Lao, Myanmar, Khmer.
fn is_dense(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F | 0x20000..=0x2FFFF
        | 0xE00..=0xE7F | 0xE80..=0xEFF | 0x1000..=0x109F | 0x1780..=0x17FF)
}

/// A lower-case letter without its accent (`é` → `e`, `ё` → `е`, `ß` → `ss`, full-width → ASCII).
fn fold_char(c: char, push: &mut impl FnMut(char)) {
    let u = c as u32;
    let b = match u {
        0xDF => {
            push('s');
            push('s');
            return;
        }
        0xC0..=0xFF => LATIN1[(u - 0xC0) as usize],
        0x100..=0x17F => LATIN_A[(u - 0x100) as usize],
        0x1A0 | 0x1A1 | 0x1D1 | 0x1D2 => b'o',
        0x1AF | 0x1B0 | 0x1D3..=0x1DC => b'u',
        0x1CD | 0x1CE => b'a',
        0x1CF | 0x1D0 => b'i',
        0x218 | 0x219 => b's',
        0x21A | 0x21B => b't',
        // Vietnamese
        0x1EA0..=0x1EB7 => b'a',
        0x1EB8..=0x1EC7 => b'e',
        0x1EC8..=0x1ECB => b'i',
        0x1ECC..=0x1EE3 => b'o',
        0x1EE4..=0x1EF1 => b'u',
        0x1EF2..=0x1EF9 => b'y',
        // full-width digits and Latin letters
        0xFF10..=0xFF19 | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A => ((u - 0xFEE0) as u8).to_ascii_lowercase(),
        _ => {
            push(match c {
                'ё' => 'е',
                'ά' => 'α',
                'έ' => 'ε',
                'ή' => 'η',
                'ί' | 'ΐ' | 'ϊ' => 'ι',
                'ό' => 'ο',
                'ύ' | 'ΰ' | 'ϋ' => 'υ',
                'ώ' => 'ω',
                'ς' => 'σ',
                _ => c,
            });
            return;
        }
    };
    push(if b == b'.' { c } else { b as char });
}

/// Text for matching: lower case, without accents, its words between single spaces. With `map`,
/// `map[i]` is where in `src` the folded text's byte `i` comes from (for snippets).
fn fold_into(src: &str, out: &mut String, mut map: Option<&mut Vec<usize>>) {
    let mut gap = true; // no space at the start
    for (at, c) in src.char_indices() {
        for l in c.to_lowercase() {
            if is_dropped(l) {
                continue;
            }
            if is_word(l) {
                fold_char(l, &mut |f| {
                    out.push(f);
                    if let Some(m) = map.as_deref_mut() {
                        m.extend(std::iter::repeat_n(at, f.len_utf8()));
                    }
                });
                gap = false;
            } else if !gap {
                out.push(' ');
                if let Some(m) = map.as_deref_mut() {
                    m.push(at);
                }
                gap = true;
            }
        }
    }
    if out.ends_with(' ') {
        out.pop();
        if let Some(m) = map {
            m.pop();
        }
    }
}

pub fn fold(src: &str) -> String {
    let mut s = String::with_capacity(src.len());
    fold_into(src, &mut s, None);
    s
}

// ---------------------------------------------------------------- the query

#[derive(Debug, PartialEq)]
enum Token {
    /// A word of a script with spaces, and its stem when it is long enough to have an ending.
    Word { word: String, stem: Option<String> },
    /// A run of a script without spaces, and its pairs of characters (itself when shorter).
    Dense { run: String, grams: Vec<String> },
}

/// `compression` → `compress`: a long word without its last third, at least four letters kept.
fn stem(word: &str) -> Option<String> {
    let n = word.chars().count();
    (n >= 5).then(|| word.chars().take((n - n / 3).max(4)).collect())
}

/// The query's words: a word that mixes scripts with and without spaces is split between them.
fn tokens(folded: &str) -> Vec<Token> {
    let mut out = Vec::new();
    for word in folded.split(' ').filter(|w| !w.is_empty()) {
        let mut piece = String::new();
        let mut dense = None;
        let mut flush = |piece: &mut String, dense: bool| {
            if piece.is_empty() {
                return;
            }
            let run = std::mem::take(piece);
            out.push(if dense {
                let chars: Vec<char> = run.chars().collect();
                let grams = if chars.len() <= 2 { vec![run.clone()] } else { chars.windows(2).take(MAX_GRAMS).map(|w| w.iter().collect()).collect() };
                Token::Dense { run, grams }
            } else {
                Token::Word { stem: stem(&run), word: run }
            });
        };
        for c in word.chars() {
            let d = is_dense(c);
            if dense.is_some_and(|was| was != d) {
                flush(&mut piece, dense == Some(true));
            }
            dense = Some(d);
            piece.push(c);
        }
        flush(&mut piece, dense == Some(true));
    }
    out.truncate(MAX_TOKENS);
    out
}

// ---------------------------------------------------------------- the texts

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    MainKeyword,
    Keyword,
    Name,
    Title,
    Summary,
    Heading,
    Question,
    Answer,
    Text,
}

impl Kind {
    fn weight(self) -> f32 {
        match self {
            Kind::MainKeyword => 10.0,
            Kind::Keyword => 7.0,
            Kind::Name => 10.0,
            Kind::Title => 5.0,
            Kind::Summary => 3.0,
            Kind::Heading => 2.5,
            Kind::Question => 2.0,
            Kind::Answer | Kind::Text => 1.0,
        }
    }

    /// Names and search phrases forgive a typo; long texts would match too much.
    fn forgives(self) -> bool {
        matches!(self, Kind::MainKeyword | Kind::Keyword | Kind::Name)
    }

    /// Fields the result shows anyway (its name and description): no snippet is needed for them.
    fn shown(self) -> bool {
        matches!(self, Kind::Name | Kind::Title | Kind::Summary)
    }

    /// Which fields make a snippet, the better first: sentences of the text, then questions; never
    /// a heading or the search phrases (0), which say little more than the name.
    fn snippet_rank(self) -> u8 {
        match self {
            Kind::Text | Kind::Answer => 2,
            Kind::Question => 1,
            _ => 0,
        }
    }
}

struct Field {
    kind: Kind,
    folded: String,
    /// The text itself, for snippets (empty for the fields that never make one); gzipped, as it
    /// is only read for the few results shown.
    text: Vec<u8>,
}

/// A page or an article in one language.
pub struct Doc {
    href: String,
    title: String,
    description: String,
    kind: String,
    tool: Option<String>,
    /// A tool's page: preferred when an article scores the same.
    is_tool: bool,
    fields: Vec<Field>,
}

struct Source<'a> {
    keywords: &'a str,
    name: &'a str,
    title: &'a str,
    description: &'a str,
    lead: &'a str,
    headings: &'a [String],
    faq: &'a [(String, String)],
    text: &'a str,
}

impl Doc {
    /// About how much memory it takes.
    pub fn bytes(&self) -> usize {
        let fields: usize = self.fields.iter().map(|f| f.folded.len() + f.text.len() + size_of::<Field>()).sum();
        size_of::<Self>() + self.href.len() + self.title.len() + self.description.len() + fields
    }

    #[cfg(test)]
    pub fn of_bytes(n: usize) -> Self {
        Self::new("x".repeat(n), String::new(), None, false, Source { keywords: "", name: "", title: "", description: "", lead: "", headings: &[], faq: &[], text: "" })
    }

    fn new(href: String, kind: String, tool: Option<String>, is_tool: bool, s: Source) -> Self {
        let mut fields = Vec::new();
        let mut add = |kind: Kind, text: &str| {
            let mut folded = fold(text);
            if !folded.is_empty() {
                folded.shrink_to_fit();
                fields.push(Field { kind, folded, text: if kind.snippet_rank() == 0 { Vec::new() } else { gzip(text.as_bytes()) } });
            }
        };
        for (i, k) in s.keywords.split(',').map(str::trim).filter(|k| !k.is_empty()).enumerate() {
            add(if i == 0 { Kind::MainKeyword } else { Kind::Keyword }, k);
        }
        add(Kind::Name, s.name);
        if s.title != s.name {
            add(Kind::Title, s.title);
        }
        add(Kind::Summary, s.description);
        add(Kind::Summary, s.lead);
        for h in s.headings {
            add(Kind::Heading, h);
        }
        for (q, a) in s.faq {
            add(Kind::Question, q);
            add(Kind::Answer, a);
        }
        add(Kind::Text, s.text);
        let name = if s.name.is_empty() { s.title } else { s.name };
        Self { href, title: name.to_owned(), description: s.description.to_owned(), kind, tool, is_tool, fields }
    }
}

/// What a site's build writes to `_search.json`: its pages (not the articles) in every language.
#[derive(Deserialize, Default)]
pub struct SearchFile {
    #[serde(default)]
    pages: Vec<StaticPage>,
}

#[derive(Deserialize)]
struct StaticPage {
    lang: String,
    href: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    h1: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    lead: String,
    #[serde(default)]
    keywords: String,
    #[serde(default)]
    headings: Vec<String>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    faq: Vec<Qa>,
}

#[derive(Deserialize)]
struct Qa {
    #[serde(default)]
    q: String,
    #[serde(default)]
    a: String,
}

impl SearchFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }
}

#[derive(Deserialize)]
struct ArticleQa {
    #[serde(default)]
    q: String,
    #[serde(default)]
    a: String,
}

/// The pages and published articles of a site in one language.
fn corpus(articles: Vec<db::SearchText>, file: Option<&SearchFile>, m: &Manifest, lang: &str) -> Vec<Doc> {
    let mut docs = Vec::new();
    for p in file.map(|f| f.pages.as_slice()).unwrap_or_default().iter().filter(|p| p.lang == lang && !p.href.is_empty()) {
        let faq: Vec<(String, String)> = p.faq.iter().map(|x| (x.q.clone(), x.a.clone())).collect();
        let is_tool = p.tool.is_some() || p.kind == "tools";
        docs.push(Doc::new(
            p.href.clone(),
            p.kind.clone(),
            p.tool.clone(),
            is_tool,
            Source {
                keywords: &p.keywords,
                name: if p.h1.is_empty() { &p.title } else { &p.h1 },
                title: &p.title,
                description: &p.description,
                lead: &p.lead,
                headings: &p.headings,
                faq: &faq,
                text: &p.text,
            },
        ));
    }
    for a in articles {
        let Some(href) = m.article_path(&a.kind, &a.slug, lang) else { continue };
        let (headings, text) = markdown::plain(&a.body);
        let faq: Vec<(String, String)> = serde_json::from_str::<Vec<ArticleQa>>(&a.faq)
            .unwrap_or_default()
            .into_iter()
            .map(|x| (x.q, markdown::plain(&x.a).1))
            .collect();
        docs.push(Doc::new(
            href,
            a.kind,
            a.tool,
            false,
            Source {
                keywords: &a.keywords,
                name: if a.h1.is_empty() { &a.title } else { &a.h1 },
                title: &a.title,
                description: &a.description,
                lead: &a.lead,
                headings: &headings,
                faq: &faq,
                text: &text,
            },
        ));
    }
    docs
}

// ---------------------------------------------------------------- matching

/// The character before byte `i` of a folded text, if any.
fn before(f: &str, i: usize) -> Option<char> {
    f[..i].chars().next_back()
}

/// Whether byte `i` of a folded text starts a word: after a space, at the start, or where a
/// script with spaces meets one without.
fn word_starts(f: &str, i: usize, first: char) -> bool {
    match before(f, i) {
        None | Some(' ') => true,
        Some(p) => is_dense(p) != is_dense(first),
    }
}

fn word_ends(f: &str, end: usize, last: char) -> bool {
    match f[end..].chars().next() {
        None | Some(' ') => true,
        Some(n) => is_dense(n) != is_dense(last),
    }
}

/// At most one edit apart: a letter changed, added, dropped, or two neighbours swapped.
fn one_typo(a: &[char], b: &[char]) -> bool {
    let (la, lb) = (a.len(), b.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    let p = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if p == la && p == lb {
        return true;
    }
    let (ra, rb) = (&a[p..], &b[p..]);
    let s = ra.iter().rev().zip(rb.iter().rev()).take_while(|(x, y)| x == y).count();
    let (ma, mb) = (ra.len() - s.min(ra.len()), rb.len() - s.min(rb.len()));
    (ma <= 1 && mb <= 1) || (ma == 2 && mb == 2 && ra[0] == rb[1] && ra[1] == rb[0])
}

/// How well a token matches a field, 0…1: a whole word 1, the start of a word 0.85, the stem
/// 0.6, a typo 0.5, inside a word 0.4 (words of four letters and more); for scripts without
/// spaces the share of the query's pairs of characters found (at least half).
fn quality(field: &Field, t: &Token) -> f32 {
    let f = field.folded.as_str();
    match t {
        Token::Word { word, stem } => {
            let first = word.chars().next().unwrap_or(' ');
            let last = word.chars().next_back().unwrap_or(' ');
            let long = word.chars().count() >= 4;
            let mut best: f32 = 0.0;
            for (i, _) in f.match_indices(word.as_str()) {
                let q = match (word_starts(f, i, first), word_ends(f, i + word.len(), last)) {
                    (true, true) => 1.0,
                    (true, false) => 0.85,
                    _ if long => 0.4,
                    _ => 0.0,
                };
                best = best.max(q);
                if best >= 1.0 {
                    return 1.0;
                }
            }
            if best < 0.6
                && let Some(s) = stem
                && f.match_indices(s.as_str()).any(|(i, _)| word_starts(f, i, first))
            {
                best = 0.6;
            }
            if best < 0.5 && field.kind.forgives() && word.chars().count() >= 5 {
                let w: Vec<char> = word.chars().collect();
                if f.split(' ').any(|x| {
                    let x: Vec<char> = x.chars().collect();
                    x.len() >= 4 && one_typo(&w, &x)
                }) {
                    best = 0.5;
                }
            }
            best
        }
        Token::Dense { run, grams } => {
            if f.contains(run.as_str()) {
                return 1.0;
            }
            let found = grams.iter().filter(|g| f.contains(g.as_str())).count();
            let share = found as f32 / grams.len().max(1) as f32;
            if grams.len() > 1 && share >= 0.5 { share * 0.8 } else { 0.0 }
        }
    }
}

struct Hit<'a> {
    doc: &'a Doc,
    score: f32,
    /// Every word of the query was found.
    full: bool,
    /// The field and token a snippet is cut around, when the match is in the text.
    snippet: Option<(&'a Field, &'a Token)>,
}

fn score<'a>(doc: &'a Doc, tokens: &'a [Token], phrase: &str) -> Option<Hit<'a>> {
    let n = tokens.len();
    let mut total = 0.0;
    let mut matched = 0;
    let mut seen_shown = vec![false; n];
    // (field, token) for every word found in a field the result does not show
    let mut unseen = Vec::new();
    for (k, t) in tokens.iter().enumerate() {
        let mut best: f32 = 0.0;
        for (i, field) in doc.fields.iter().enumerate() {
            let q = quality(field, t);
            if q <= 0.0 {
                continue;
            }
            if field.kind.shown() {
                seen_shown[k] = true;
            } else {
                unseen.push((i, k));
            }
            best = best.max(q * field.kind.weight());
        }
        if best > 0.0 {
            matched += 1;
            total += best;
        }
    }
    // at least half of the words, and the more of them the better
    if matched == 0 || matched * 2 < n {
        return None;
    }
    total *= (matched as f32 / n as f32).powi(2);
    // the whole query: a name or search phrase that is just it, or the phrase inside a text
    let words = phrase.split(' ').count();
    let dense = tokens.iter().any(|t| matches!(t, Token::Dense { run, .. } if run.chars().count() > 2));
    let mut bonus: f32 = 0.0;
    for field in &doc.fields {
        let w = field.kind.weight();
        if field.folded == phrase && matches!(field.kind, Kind::MainKeyword | Kind::Keyword | Kind::Name | Kind::Title) {
            bonus = bonus.max(w * 4.0);
        } else if (words > 1 || dense) && field.folded.contains(phrase) {
            bonus = bonus.max(w * 2.0);
        }
    }
    total += bonus;
    // a name with every word, the closer to the query the better: "PDFを圧縮" before
    // "PDFを100KB以下に圧縮" for "PDF圧縮", where no name is the query itself
    let size = |s: &str| s.chars().filter(|c| *c != ' ').count();
    if let Some(name) = doc.fields.iter().find(|f| f.kind == Kind::Name)
        && tokens.iter().all(|t| quality(name, t) > 0.0)
    {
        total *= 1.0 + 0.25 * (size(phrase) as f32 / size(&name.folded).max(1) as f32).min(1.0);
    }
    if doc.is_tool {
        total *= 1.1;
    }
    // a snippet only for words found in the text and not in the name or description: from the
    // field with most of them (then most words, then the better kind), cut around the first one
    let missing = |k: usize| !seen_shown[k];
    unseen.retain(|(i, _)| doc.fields[*i].kind.snippet_rank() > 0);
    let snippet = unseen
        .iter()
        .filter(|(_, k)| missing(*k))
        .map(|(i, _)| *i)
        .max_by_key(|&i| {
            let here = unseen.iter().filter(|(j, _)| *j == i);
            let missing_here = here.clone().filter(|(_, k)| missing(*k)).count();
            (missing_here, here.count(), doc.fields[i].kind.snippet_rank(), std::cmp::Reverse(i))
        })
        .and_then(|i| {
            let k = unseen.iter().find(|(j, k)| *j == i && missing(*k))?.1;
            Some((&doc.fields[i], &tokens[k]))
        });
    Some(Hit { doc, score: total, full: matched == n, snippet })
}

/// About 160 characters of `field` around the token's first match, with `…` where it is cut.
fn cut_snippet(field: &Field, t: &Token) -> Option<String> {
    let text = String::from_utf8(gunzip(&field.text)).ok()?;
    let text = text.as_str();
    let mut folded = String::new();
    let mut map = Vec::new();
    fold_into(text, &mut folded, Some(&mut map));
    let needle = match t {
        Token::Word { word, stem } => {
            let first = word.chars().next()?;
            folded
                .match_indices(word.as_str())
                .find(|(i, _)| word_starts(&folded, *i, first))
                .or_else(|| stem.as_deref().and_then(|s| folded.match_indices(s).find(|(i, _)| word_starts(&folded, *i, first))))
                .or_else(|| folded.match_indices(word.as_str()).next())
                .map(|(i, _)| i)
        }
        Token::Dense { run, grams } => folded.find(run.as_str()).or_else(|| grams.iter().find_map(|g| folded.find(g.as_str()))),
    }?;
    let at = *map.get(needle)?;
    // back up to 50 characters, to the start of a word
    let mut start = at;
    for (i, c) in text[..at].char_indices().rev().take(50) {
        start = i;
        if c.is_whitespace() && at - i > 20 {
            start = i + c.len_utf8();
            break;
        }
    }
    let mut end = text.len();
    let mut count = 0;
    for (i, c) in text[start..].char_indices() {
        count += 1;
        if count > 160 && c.is_whitespace() {
            end = start + i;
            break;
        }
        if count > 190 {
            end = start + i;
            break;
        }
    }
    let body = text[start..end].trim();
    if body.is_empty() {
        return None;
    }
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.push_str(body);
    if end < text.len() {
        s.push('…');
    }
    Some(s)
}

#[derive(Serialize)]
struct Item {
    href: String,
    title: String,
    description: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    snippet: Option<String>,
}

/// The best `limit` matches of `q`, best first.
fn search(docs: &[Doc], q: &str, limit: usize) -> Vec<Item> {
    let phrase = fold(q);
    let tokens = tokens(&phrase);
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<Hit> = docs.iter().filter_map(|d| score(d, &tokens, &phrase)).collect();
    if hits.iter().any(|h| h.full) {
        hits.retain(|h| h.full);
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.doc.is_tool.cmp(&a.doc.is_tool)).then_with(|| a.doc.title.cmp(&b.doc.title)));
    hits.truncate(limit);
    hits.into_iter()
        .map(|h| Item {
            href: h.doc.href.clone(),
            title: h.doc.title.clone(),
            description: h.doc.description.clone(),
            kind: h.doc.kind.clone(),
            tool: h.doc.tool.clone(),
            snippet: h.snippet.and_then(|(f, t)| cut_snippet(f, t)),
        })
        .collect()
}

// ---------------------------------------------------------------- the API

/// `/_api/search?q=&lang=&limit=`: `[{href, title, description, type, tool?, snippet?}]`, best
/// first; `lang` one of the site's (else its default), `limit` 1–20 (8 by default).
pub fn answer(st: &AppState, site_idx: usize, m: &Manifest, query: &str) -> Answer {
    let mut q = String::new();
    let mut lang = m.default_lang.clone();
    let mut limit = 8;
    for (k, v) in query.split('&').filter_map(|kv| kv.split_once('=')) {
        let v = percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned();
        match k {
            "q" => q = v.chars().take(MAX_QUERY).collect(),
            "lang" if m.lang(&v).is_some() => lang = v,
            "limit" => limit = v.parse::<usize>().map_or(limit, |l| l.clamp(1, 20)),
            _ => {}
        }
    }
    let key = format!("{site_idx}\0/_api/search\0{lang}\0{limit}\0{}", fold(&q));
    if let Some(p) = st.pages.get(Shelf::Api, &key) {
        return Answer::Page(p);
    }
    // before the texts are read: see `PageCache`
    let generation = st.pages.generation();
    let site = &st.sites[site_idx];
    let docs = st.pages.corpus(&format!("{site_idx}\0{lang}"), generation, || {
        let file = site.search.get().ok();
        // the DB is let go before the texts are prepared: the pages do not wait for that
        let articles = st.db.with(|c| {
            let full = db::published_count(c, &m.id, &lang)? <= FULL_TEXTS;
            db::search_texts(c, &m.id, &lang, full)
        })?;
        Ok::<_, rusqlite::Error>(Arc::new(corpus(articles, file.as_deref(), m, &lang)))
    });
    let items = match docs {
        Ok(docs) => search(&docs, &q, limit),
        Err(e) => {
            eprintln!("search error: {e}");
            return Answer::Pass;
        }
    };
    let page = Arc::new(Page::new(200, "application/json; charset=utf-8", "public, max-age=300", serde_json::to_vec(&items).unwrap_or_default()));
    st.pages.put(Shelf::Api, key, page.clone(), generation);
    Answer::Page(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(href: &str, name: &str, description: &str, keywords: &str, text: &str, is_tool: bool) -> Doc {
        Doc::new(
            href.into(),
            if is_tool { "tools".into() } else { "guides".into() },
            None,
            is_tool,
            Source { keywords, name, title: name, description, lead: "", headings: &[], faq: &[], text },
        )
    }

    fn hrefs(docs: &[Doc], q: &str) -> Vec<String> {
        search(docs, q, 10).into_iter().map(|i| i.href).collect()
    }

    #[test]
    fn tables_cover_their_blocks() {
        assert_eq!(LATIN1.len(), 64);
        assert_eq!(LATIN_A.len(), 128);
    }

    #[test]
    fn folding() {
        assert_eq!(fold("  Ça va? Größe — PDF’s «Ёлка»  "), "ca va grosse pdf s елка");
        assert_eq!(fold("Tiếng Việt: Nén PDF"), "tieng viet nen pdf");
        assert_eq!(fold("Συμπίεση ΑΡΧΕΊΟΥ"), "συμπιεση αρχειου");
        assert_eq!(fold("ＰＤＦを圧縮"), "pdfを圧縮");
        assert_eq!(fold("İstanbul ŞEHİR"), "istanbul sehir");
        assert_eq!(fold("स्कैन करें"), "स्कैन करें");
        let mut s = String::new();
        let mut map = Vec::new();
        fold_into("Ça, été", &mut s, Some(&mut map));
        assert_eq!(s, "ca ete");
        assert_eq!(map.len(), s.len());
        assert_eq!(&"Ça, été"[map[3]..], "été");
    }

    #[test]
    fn query_words() {
        assert_eq!(
            tokens(&fold("Compression PDF")),
            vec![
                Token::Word { word: "compression".into(), stem: Some("compress".into()) },
                Token::Word { word: "pdf".into(), stem: None }
            ]
        );
        assert_eq!(
            tokens(&fold("压缩PDF文件")),
            vec![
                Token::Dense { run: "压缩".into(), grams: vec!["压缩".into()] },
                Token::Word { word: "pdf".into(), stem: None },
                Token::Dense { run: "文件".into(), grams: vec!["文件".into()] }
            ]
        );
        assert_eq!(stem("сжатие").as_deref(), Some("сжат"));
        assert_eq!(stem("merge").as_deref(), Some("merg"));
        assert_eq!(stem("word"), None);
    }

    #[test]
    fn typos() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert!(one_typo(&c("compress"), &c("comprss")));
        assert!(one_typo(&c("compress"), &c("compresss")));
        assert!(one_typo(&c("compress"), &c("cmopress")));
        assert!(one_typo(&c("compress"), &c("compreds")));
        assert!(!one_typo(&c("compress"), &c("cmoprss")));
        assert!(!one_typo(&c("merge"), &c("split")));
    }

    #[test]
    fn ranking() {
        let docs = vec![
            page("/compress-pdf/", "Compress PDF", "Make a PDF smaller in your browser.", "", "Drop your file. Compression lowers image resolution.", true),
            page("/guides/email/", "How to send a big PDF by email", "Shrink it first.", "compress pdf for email, pdf too big for email", "Most mail services stop at 25 MB.", false),
            page("/merge-pdf/", "Merge PDF", "Join several PDF files into one.", "", "Put the files in order.", true),
            page("/ru/szhat/", "Сжать PDF", "Уменьшите размер PDF прямо в браузере.", "", "Сжатие изображений внутри файла.", true),
        ];
        // a tool's own name first, then the article whose search phrase has it
        assert_eq!(hrefs(&docs, "compress pdf"), vec!["/compress-pdf/", "/guides/email/"]);
        // the article's search phrase as typed
        assert_eq!(hrefs(&docs, "pdf too big for email")[0], "/guides/email/");
        // the start of a word, a typo in a name, another form of the word
        assert_eq!(hrefs(&docs, "comp")[0], "/compress-pdf/");
        assert_eq!(hrefs(&docs, "comprss")[0], "/compress-pdf/");
        assert_eq!(hrefs(&docs, "compression")[0], "/compress-pdf/");
        assert_eq!(hrefs(&docs, "сжатие пдф").len(), 1, "half of the words are enough");
        assert_eq!(hrefs(&docs, "уменьшить размер"), vec!["/ru/szhat/"]);
        assert_eq!(hrefs(&docs, "join files"), vec!["/merge-pdf/"]);
        // nothing for words found nowhere, and not for one word of three
        assert!(hrefs(&docs, "spreadsheet").is_empty());
        assert!(hrefs(&docs, "merge banana kiwi").is_empty());
        assert!(hrefs(&docs, "  ,.  ").is_empty());
    }

    #[test]
    fn snippets_from_the_text() {
        let docs = vec![page(
            "/compress-pdf/",
            "Compress PDF",
            "Make a PDF smaller.",
            "",
            "Almost always it is images: scanned pages, photos and screenshots stored at a higher resolution than anyone needs on screen. Compression lowers the resolution of those images to a sensible level and re-saves them as efficient JPEG.",
            true,
        )];
        let found = search(&docs, "screenshots", 5);
        let s = found[0].snippet.as_deref().unwrap();
        assert!(s.contains("screenshots") && s.len() < 260, "{s}");
        // the name already shows the words: no snippet
        assert!(search(&docs, "compress", 5)[0].snippet.is_none());
        // the text with more of the words wins over a heading with one of them, and a heading is
        // never one
        let headings = ["How to compress a PDF".to_string(), "Steps".to_string()];
        let docs = vec![Doc::new(
            "/compress-pdf/".into(),
            "tools".into(),
            None,
            true,
            Source {
                keywords: "",
                name: "Compress PDF",
                title: "Compress PDF",
                description: "Make a PDF smaller.",
                lead: "",
                headings: &headings,
                faq: &[],
                text: "Pick a level. How small it gets depends on the pictures; attach the smaller file to your email.",
            },
        )];
        let s = search(&docs, "how to attach to email", 5)[0].snippet.clone().unwrap();
        assert!(s.contains("attach the smaller file to your email"), "{s}");
        assert!(search(&docs, "compress steps", 5)[0].snippet.is_none());
    }

    #[test]
    fn closer_names_first() {
        let docs = vec![
            page("/ja/compress-pdf-to-100kb/", "PDFを100KB以下に圧縮", "", "", "", true),
            page("/ja/compress-pdf/", "PDFを圧縮", "", "", "", true),
            page("/ja/compress-pdf-to-1mb/", "PDFを1MB以下に圧縮", "", "", "", true),
        ];
        assert_eq!(hrefs(&docs, "PDF圧縮")[0], "/ja/compress-pdf/");
        assert_eq!(hrefs(&docs, "pdf 1mb 圧縮")[0], "/ja/compress-pdf-to-1mb/");
    }

    #[test]
    fn scripts_without_spaces() {
        let docs = vec![
            page("/zh/compress-pdf/", "压缩 PDF", "在浏览器中减小 PDF 文件的大小。", "", "", true),
            page("/zh/merge-pdf/", "合并 PDF", "把多个 PDF 合并成一个文件。", "", "", true),
            page("/ja/compress-pdf/", "PDF を圧縮", "ブラウザで PDF のサイズを小さくします。", "", "", true),
        ];
        assert_eq!(hrefs(&docs, "压缩PDF"), vec!["/zh/compress-pdf/"]);
        assert_eq!(hrefs(&docs, "减小文件大小")[0], "/zh/compress-pdf/");
        assert_eq!(hrefs(&docs, "PDFを圧縮"), vec!["/ja/compress-pdf/"]);
    }
}
