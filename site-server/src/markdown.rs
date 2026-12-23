//! Markdown → HTML for article bodies and FAQ answers: pulldown-cmark plus the site's rules.
//!
//! - GFM tables; the first column becomes `<th scope="row">`, every body cell gets `data-label`
//!   (its column header) so the site's CSS can stack tables on phones;
//! - `## Text {#id}` sets the heading id, otherwise it is the slugified text (unique per document);
//! - a paragraph that is just `{{tool}}` marks where the tool goes (without one, the tool stays
//!   where the shell puts it); without a tool it is dropped, and any other `{{tool}}` text too;
//! - link targets `tool:<id>` and `article:<slug>` are resolved by the caller; an unresolved one
//!   keeps its text without a link;
//! - with `auto_links`, the other articles' search phrases in the text link to them (`autolink.rs`);
//! - blockquotes become `<aside class="callout">`; external links get `rel="noopener"`;
//! - images get their width and height (from the file, when the caller can read it), load lazily
//!   after the first one, and an image alone in its paragraph becomes a `<figure>` whose caption
//!   is the image's title (`![alt](/a.webp "Caption")`);
//! - raw HTML is escaped (shown as text), never passed through; `javascript:` and other
//!   non-web link schemes are dropped.

use std::collections::HashSet;

use pulldown_cmark::{Alignment, CowStr, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream, html};

use crate::autolink::AutoLinks;
use crate::template::escape;

/// Placed in the HTML where the tool slot goes; the renderer swaps it for the shell's snippet.
pub const TOOL_MARKER: &str = "\u{1}tool-slot\u{1}";

pub enum LinkRef<'a> {
    Tool(&'a str),
    Article(&'a str),
}

pub struct Ctx<'a> {
    /// Turn a `{{tool}}` paragraph into `TOOL_MARKER` (the article has a tool).
    pub tool_slot: bool,
    /// `tool:` / `article:` targets → href.
    pub resolve: &'a dyn Fn(LinkRef) -> Option<String>,
    /// The site's origin (`https://tools.example.com`): absolute links to it are not external.
    pub origin: &'a str,
    /// Width and height of an image by its `src`, when the caller can read the file.
    pub image_size: &'a dyn Fn(&str) -> Option<(u32, u32)>,
    /// The site's other articles, linked from their search phrases in the text.
    pub auto_links: Option<&'a AutoLinks>,
}

pub struct Image {
    pub src: String,
    pub alt: String,
    pub size: Option<(u32, u32)>,
}

pub struct Rendered {
    pub html: String,
    /// `(id, text)` of every h2.
    pub toc: Vec<(String, String)>,
    /// Reading length in words (a CJK character counts as half a word).
    pub words: f64,
    /// The images, in order.
    pub images: Vec<Image>,
}

/// The image starting at `events[i]` (its `Start(Image)`): src, title, alt text, and the index
/// of its `End(Image)`.
fn read_image(events: &[Event], i: usize) -> Option<(String, String, String, usize)> {
    let Event::Start(Tag::Image { dest_url, title, .. }) = &events[i] else { return None };
    let mut alt = String::new();
    let mut j = i + 1;
    while j < events.len() && !matches!(events[j], Event::End(TagEnd::Image)) {
        if let Event::Text(t) | Event::Code(t) = &events[j] {
            alt.push_str(t);
        }
        j += 1;
    }
    Some((dest_url.trim().to_owned(), title.to_string(), alt.split_whitespace().collect::<Vec<_>>().join(" "), j))
}

fn image_html(src: &str, alt: &str, size: Option<(u32, u32)>, first: bool) -> String {
    let mut h = format!("<img src=\"{}\" alt=\"{}\"", escape(src), escape(alt));
    if let Some((w, hgt)) = size {
        h.push_str(&format!(" width=\"{w}\" height=\"{hgt}\""));
    }
    h.push_str(if first { " decoding=\"async\">" } else { " loading=\"lazy\" decoding=\"async\">" });
    h
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_HEADING_ATTRIBUTES | Options::ENABLE_STRIKETHROUGH
}

fn is_tool_paragraph(events: &[Event], i: usize) -> bool {
    matches!(
        (events.get(i), events.get(i + 1), events.get(i + 2)),
        (Some(Event::Start(Tag::Paragraph)), Some(Event::Text(t)), Some(Event::End(TagEnd::Paragraph)))
            if t.trim() == "{{tool}}"
    )
}

pub fn render(src: &str, ctx: &Ctx) -> Rendered {
    let events: Vec<Event> = TextMergeStream::new(Parser::new_ext(src, options())).collect();
    let mut out: Vec<Event> = Vec::with_capacity(events.len() + 16);
    let mut slot_placed = false;
    let mut ids: HashSet<String> = HashSet::new();
    let mut toc = Vec::new();
    let mut words = 0.0;
    let mut links: Vec<bool> = Vec::new();
    let mut images: Vec<Image> = Vec::new();
    // tables
    let mut aligns: Vec<Alignment> = Vec::new();
    let mut headers: Vec<String> = Vec::new();
    let mut in_head = false;
    let mut col = 0usize;
    let mut cell_text = String::new();
    // links from search phrases: not in headings, links or tables, one per article, never to one
    // the text already links to
    let auto = ctx.auto_links.filter(|a| !a.is_empty());
    let mut auto_used: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut auto_room = auto.map_or(0, |a| a.max);
    if let Some(a) = auto {
        for e in &events {
            if let Event::Start(Tag::Link { link_type, dest_url, .. }) = e
                && let Some((href, _)) = link_href(&if *link_type == LinkType::Email { format!("mailto:{dest_url}") } else { dest_url.to_string() }, ctx)
                && let Some(t) = a.target_of(&href)
            {
                auto_used.insert(t);
            }
        }
    }
    let mut in_heading = false;
    let mut in_table = false;

    let mut i = 0;
    while i < events.len() {
        if is_tool_paragraph(&events, i) {
            if ctx.tool_slot && !slot_placed {
                out.push(Event::Html(TOOL_MARKER.into()));
                slot_placed = true;
            }
            i += 3;
            continue;
        }
        match events[i].clone() {
            Event::Start(Tag::Heading { level, id, .. }) => {
                let mut text = String::new();
                for e in events[i + 1..].iter().take_while(|e| !matches!(e, Event::End(TagEnd::Heading(_)))) {
                    if let Event::Text(t) | Event::Code(t) = e {
                        text.push_str(t);
                    }
                }
                let base = match id.as_deref() {
                    Some(id) if !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') => {
                        id.to_owned()
                    }
                    Some(id) if !id.is_empty() => slugify(id),
                    _ => slugify(&text),
                };
                let id = unique(base, &mut ids);
                if level == HeadingLevel::H2 {
                    toc.push((id.clone(), text.trim().to_owned()));
                }
                out.push(Event::Html(format!("<{level} id=\"{}\">", escape(&id)).into()));
                in_heading = true;
            }
            Event::End(TagEnd::Heading(level)) => {
                in_heading = false;
                out.push(Event::Html(format!("</{level}>\n").into()));
            }
            Event::Start(Tag::BlockQuote(_)) => out.push(Event::Html("<aside class=\"callout\">\n".into())),
            Event::End(TagEnd::BlockQuote(_)) => out.push(Event::Html("</aside>\n".into())),
            // raw HTML: shown as text inside a paragraph
            Event::Start(Tag::HtmlBlock) => out.push(Event::Html("<p>".into())),
            Event::End(TagEnd::HtmlBlock) => out.push(Event::Html("</p>\n".into())),
            Event::Html(t) | Event::InlineHtml(t) => {
                words += count_words(&t);
                out.push(Event::Text(t));
            }
            Event::Start(Tag::Table(a)) => {
                in_table = true;
                aligns = a;
                headers.clear();
                out.push(Event::Html("<table>".into()));
            }
            Event::End(TagEnd::Table) => {
                in_table = false;
                out.push(Event::Html("</tbody></table>\n".into()));
            }
            Event::Start(Tag::TableHead) => {
                in_head = true;
                col = 0;
                out.push(Event::Html("<thead><tr>".into()));
            }
            Event::End(TagEnd::TableHead) => {
                in_head = false;
                out.push(Event::Html("</tr></thead><tbody>\n".into()));
            }
            Event::Start(Tag::TableRow) => {
                col = 0;
                out.push(Event::Html("<tr>".into()));
            }
            Event::End(TagEnd::TableRow) => out.push(Event::Html("</tr>\n".into())),
            Event::Start(Tag::TableCell) => {
                let style = match aligns.get(col) {
                    Some(Alignment::Left) => " style=\"text-align:left\"",
                    Some(Alignment::Center) => " style=\"text-align:center\"",
                    Some(Alignment::Right) => " style=\"text-align:right\"",
                    _ => "",
                };
                let tag = if in_head {
                    cell_text.clear();
                    format!("<th scope=\"col\"{style}>")
                } else {
                    let label = escape(headers.get(col).map_or("", String::as_str));
                    if col == 0 {
                        format!("<th scope=\"row\" data-label=\"{label}\"{style}>")
                    } else {
                        format!("<td data-label=\"{label}\"{style}>")
                    }
                };
                out.push(Event::Html(tag.into()));
            }
            Event::End(TagEnd::TableCell) => {
                let close = if in_head {
                    headers.push(cell_text.trim().to_owned());
                    "</th>"
                } else if col == 0 {
                    "</th>"
                } else {
                    "</td>"
                };
                out.push(Event::Html(close.into()));
                col += 1;
            }
            Event::Start(Tag::Link { link_type, dest_url, title, .. }) => match link_href(&if link_type == LinkType::Email { format!("mailto:{dest_url}") } else { dest_url.to_string() }, ctx) {
                Some((href, external)) => {
                    let mut a = format!("<a href=\"{}\"", escape(&href));
                    if !title.is_empty() {
                        a.push_str(&format!(" title=\"{}\"", escape(&title)));
                    }
                    if external {
                        a.push_str(" rel=\"noopener\"");
                    }
                    a.push('>');
                    out.push(Event::Html(a.into()));
                    links.push(true);
                }
                None => links.push(false),
            },
            Event::End(TagEnd::Link) => {
                if links.pop() == Some(true) {
                    out.push(Event::Html("</a>".into()));
                }
            }
            Event::Start(Tag::Image { ref dest_url, .. }) if !web_url(dest_url) => {
                // skip the image and its alt text
                while i < events.len() && !matches!(events[i], Event::End(TagEnd::Image)) {
                    i += 1;
                }
            }
            // an image alone in its paragraph: a figure, its title the caption
            Event::Start(Tag::Paragraph)
                if matches!(events.get(i + 1), Some(Event::Start(Tag::Image { dest_url, .. })) if web_url(dest_url))
                    && read_image(&events, i + 1)
                        .is_some_and(|(.., end)| matches!(events.get(end + 1), Some(Event::End(TagEnd::Paragraph)))) =>
            {
                let (src, title, alt, end) = read_image(&events, i + 1).expect("checked");
                let size = (ctx.image_size)(&src);
                let mut h = format!("<figure>{}", image_html(&src, &alt, size, images.is_empty()));
                if !title.trim().is_empty() {
                    h.push_str(&format!("<figcaption>{}</figcaption>", escape(title.trim())));
                    words += count_words(&title);
                }
                h.push_str("</figure>\n");
                out.push(Event::Html(h.into()));
                images.push(Image { src, alt, size });
                i = end + 2;
                continue;
            }
            Event::Start(Tag::Image { .. }) => {
                let (src, _, alt, end) = read_image(&events, i).expect("an image");
                let size = (ctx.image_size)(&src);
                out.push(Event::Html(image_html(&src, &alt, size, images.is_empty()).into()));
                images.push(Image { src, alt, size });
                i = end + 1;
                continue;
            }
            Event::Text(t) if t.contains("{{tool}}") => {
                let t = t.replace("{{tool}}", "");
                words += count_words(&t);
                out.push(Event::Text(t.into()));
            }
            Event::Text(t) if auto_room > 0 && !in_heading && !in_table && links.is_empty() => {
                let a = auto.expect("room only with links");
                words += count_words(&t);
                let found = a.find(&t, &auto_used, auto_room);
                let mut at = 0;
                for f in found {
                    if f.start > at {
                        out.push(Event::Text(t[at..f.start].to_owned().into()));
                    }
                    out.push(Event::Html(format!("<a href=\"{}\">", escape(a.href(f.target))).into()));
                    out.push(Event::Text(t[f.start..f.end].to_owned().into()));
                    out.push(Event::Html("</a>".into()));
                    auto_used.insert(f.target);
                    auto_room -= 1;
                    at = f.end;
                }
                if at == 0 {
                    out.push(Event::Text(t));
                } else if at < t.len() {
                    out.push(Event::Text(t[at..].to_owned().into()));
                }
            }
            e @ (Event::Text(_) | Event::Code(_)) => {
                if let Event::Text(t) | Event::Code(t) = &e {
                    words += count_words(t);
                    if in_head {
                        cell_text.push_str(t);
                    }
                }
                out.push(e);
            }
            e => out.push(e),
        }
        i += 1;
    }
    let mut html_out = String::with_capacity(src.len() * 3 / 2);
    html::push_html(&mut html_out, out.into_iter());
    Rendered { html: html_out, toc, words, images }
}

/// The `src` of every image in a Markdown text that would be shown (web addresses only).
pub fn image_srcs(src: &str) -> Vec<String> {
    Parser::new_ext(src, options())
        .filter_map(|e| match e {
            Event::Start(Tag::Image { dest_url, .. }) if web_url(&dest_url) => Some(dest_url.trim().to_owned()),
            _ => None,
        })
        .collect()
}

/// A Markdown text as plain text, for the search: its headings, and the rest (a `{{tool}}`
/// paragraph left out, image descriptions kept).
pub fn plain(src: &str) -> (Vec<String>, String) {
    let mut headings = Vec::new();
    let mut text = String::new();
    let mut heading: Option<String> = None;
    for e in Parser::new_ext(src, options()) {
        match e {
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => {
                if let Some(h) = heading.take().map(|h| h.trim().to_owned()).filter(|h| !h.is_empty()) {
                    headings.push(h);
                }
            }
            Event::Text(t) | Event::Code(t) => match heading.as_mut() {
                Some(h) => h.push_str(&t),
                None if t.trim() == "{{tool}}" => {}
                None => text.push_str(&t),
            },
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::End(end) if !matches!(end, TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image) => {
                if !text.ends_with(' ') && !text.is_empty() {
                    text.push(' ');
                }
            }
            _ => {}
        }
    }
    (headings, text.trim().to_owned())
}

/// Words of a Markdown text (for list items' reading time).
pub fn words(src: &str) -> f64 {
    Parser::new_ext(src, options())
        .map(|e| match e {
            Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t) => count_words(&t),
            _ => 0.0,
        })
        .sum()
}

/// Minutes to read: words / 220, at least 1.
pub fn minutes(words: f64) -> u32 {
    ((words / 220.0).round() as u32).max(1)
}

fn is_cjk(c: char) -> bool {
    // Han, kana; Hangul is written with spaces between words and counts as words
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FFFF)
}

/// A combining mark (a vowel sign of Hindi or Bengali, an accent written apart): not a letter
/// to `char::is_alphanumeric`, but part of the word. The Indic blocks hold their dandas too,
/// which end a sentence.
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0900..=0x0DFF | 0x0E31..=0x0E4E | 0x0EB1..=0x0ECD | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
        && !matches!(c, '\u{0964}' | '\u{0965}' | '\u{0970}' | '\u{0DF4}')
}

pub fn count_words(s: &str) -> f64 {
    let mut n = 0.0;
    let mut in_word = false;
    for c in s.chars() {
        if is_cjk(c) {
            n += 0.5;
            in_word = false;
        } else if c.is_alphanumeric() {
            if !in_word {
                n += 1.0;
                in_word = true;
            }
        } else if in_word && is_mark(c) {
            // a vowel sign or accent of the letter before it: still the same word
        } else if !(in_word && (c == '\'' || c == '’' || c == '-')) {
            in_word = false;
        }
    }
    n
}

/// Lowercase, letters and digits of any script, single dashes: `Why PDFs grow — 2×?` → `why-pdfs-grow-2`.
pub fn slugify(text: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if dash && !s.is_empty() {
                s.push('-');
            }
            dash = false;
            s.push(c);
        } else {
            dash = true;
        }
    }
    if s.is_empty() { "section".into() } else { s }
}

fn unique(base: String, ids: &mut HashSet<String>) -> String {
    let mut id = base.clone();
    let mut n = 2;
    while ids.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    ids.insert(id.clone());
    id
}

/// A URL as a browser reads it: without the spaces and control characters around it and the
/// tabs and line breaks inside (`java&#9;script:` is `javascript:` to a browser).
fn clean_url(url: &str) -> String {
    url.trim_matches(|c: char| c <= ' ' || c.is_whitespace()).chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect()
}

/// Scheme of a URL (`https`, `mailto`), if it has one.
fn scheme(url: &str) -> Option<String> {
    let colon = url.find(':')?;
    let s = &url[..colon];
    (!s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
        .then(|| s.to_ascii_lowercase())
}

/// Relative or http(s): safe in `src`/`href`.
fn web_url(url: &CowStr) -> bool {
    let url = clean_url(url);
    scheme(&url).is_none_or(|s| s == "http" || s == "https") && !url.starts_with("/\\")
}

/// `(href, external)`, or `None` to drop the link.
fn link_href(dest: &str, ctx: &Ctx) -> Option<(String, bool)> {
    let d = clean_url(dest);
    let d = d.as_str();
    let (target, fragment) = match d.split_once('#') {
        Some((t, f)) => (t, Some(f)),
        None => (d, None),
    };
    let with_fragment = |href: String| match fragment {
        Some(f) if !f.is_empty() => format!("{href}#{f}"),
        _ => href,
    };
    if let Some(id) = target.strip_prefix("tool:") {
        return (ctx.resolve)(LinkRef::Tool(id.trim())).map(|h| (with_fragment(h), false));
    }
    if let Some(slug) = target.strip_prefix("article:") {
        return (ctx.resolve)(LinkRef::Article(slug.trim())).map(|h| (with_fragment(h), false));
    }
    let origin = ctx.origin.trim_end_matches('/').to_ascii_lowercase();
    let lower = d.to_ascii_lowercase();
    let own = !origin.is_empty() && (lower == origin || lower.starts_with(&format!("{origin}/")));
    match scheme(d).as_deref() {
        Some("http" | "https") => Some((d.to_owned(), !own)),
        Some("mailto" | "tel") => Some((d.to_owned(), false)),
        Some(_) => None,
        // `/\host` is `//host` to a browser
        None if d.starts_with("/\\") => Some((format!("//{}", &d[2..]), true)),
        None if d.starts_with("//") => Some((d.to_owned(), true)),
        None => Some((d.to_owned(), false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(r: LinkRef) -> Option<String> {
        match r {
            LinkRef::Tool("compress") => Some("/ru/compress-pdf/".into()),
            LinkRef::Article("known") => Some("/ru/guides/known/".into()),
            _ => None,
        }
    }

    fn size(src: &str) -> Option<(u32, u32)> {
        (src == "/img/a.png").then_some((800, 600))
    }

    fn md(src: &str, tool: bool) -> Rendered {
        render(src, &Ctx { tool_slot: tool, resolve: &resolve, origin: "https://tools.example.com", image_size: &size, auto_links: None })
    }

    #[test]
    fn images_sizes_lazy_and_figures() {
        let r = md("Intro ![inline *x*](/img/a.png) text.\n\n![Alone](/img/b.webp \"The caption\")\n\n![](/img/c.jpg)\n", false);
        let h = &r.html;
        assert!(h.contains("<p>Intro <img src=\"/img/a.png\" alt=\"inline x\" width=\"800\" height=\"600\" decoding=\"async\"> text.</p>"), "{h}");
        assert!(h.contains("<figure><img src=\"/img/b.webp\" alt=\"Alone\" loading=\"lazy\" decoding=\"async\"><figcaption>The caption</figcaption></figure>"), "{h}");
        assert!(h.contains("<figure><img src=\"/img/c.jpg\" alt=\"\" loading=\"lazy\" decoding=\"async\"></figure>"), "{h}");
        assert!(!h.contains("<p><figure>"), "{h}");
        let srcs: Vec<&str> = r.images.iter().map(|i| i.src.as_str()).collect();
        assert_eq!(srcs, ["/img/a.png", "/img/b.webp", "/img/c.jpg"]);
        assert_eq!(r.images[0].size, Some((800, 600)));
        assert_eq!(image_srcs("![a](/x.png) ![b](javascript:1) [![c](/y.webp)](/z/)"), ["/x.png", "/y.webp"]);
    }

    #[test]
    fn heading_ids_explicit_slugged_and_unique() {
        let r = md("## Why it grows {#grow}\n\n## Сжатие файла: 2×\n\n### Сжатие файла: 2×\n\n## Why it grows\n", false);
        assert!(r.html.contains("<h2 id=\"grow\">Why it grows</h2>"), "{}", r.html);
        assert!(r.html.contains("<h2 id=\"сжатие-файла-2\">"), "{}", r.html);
        assert!(r.html.contains("<h3 id=\"сжатие-файла-2-2\">"), "{}", r.html);
        assert!(r.html.contains("<h2 id=\"why-it-grows\">"), "{}", r.html);
        let ids: Vec<&str> = r.toc.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["grow", "сжатие-файла-2", "why-it-grows"]);
        assert_eq!(r.toc[0].1, "Why it grows");
    }

    #[test]
    fn tool_slot_placement() {
        // the `{{tool}}` paragraph becomes the marker (only the first one)
        let r = md("Intro\n\n## One\n\n{{tool}}\n\n## Two\n\n{{tool}}\n", true);
        assert_eq!(r.html.matches(TOOL_MARKER).count(), 1);
        assert!(r.html.find(TOOL_MARKER).unwrap() > r.html.find("<h2 id=\"one\">").unwrap());
        assert!(!r.html.contains("{{tool}}") && !r.html.contains("<p></p>"));
        // no marker paragraph: nothing inserted (the shell keeps the slot where it is)
        assert!(!md("Intro\n\n## One\n\n## Two\n", true).html.contains(TOOL_MARKER));
        // no tool: marker paragraph dropped
        let r = md("A\n\n{{tool}}\n\n## B\n", false);
        assert!(!r.html.contains(TOOL_MARKER) && !r.html.contains("{{tool}}"));
        // `{{tool}}` inside a sentence is not a slot and is removed
        let r = md("Try {{tool}} now.\n", true);
        assert!(!r.html.contains(TOOL_MARKER) && !r.html.contains("{{tool}}"), "{}", r.html);
    }

    #[test]
    fn internal_link_targets() {
        let r = md("[Compress](tool:compress) [Guide](article:known#step-2) [Lost](article:nope) [Gone](tool:nope)", false);
        assert!(r.html.contains("<a href=\"/ru/compress-pdf/\">Compress</a>"), "{}", r.html);
        assert!(r.html.contains("<a href=\"/ru/guides/known/#step-2\">Guide</a>"), "{}", r.html);
        assert!(r.html.contains(" Lost ") && r.html.contains(" Gone"), "{}", r.html);
        assert!(!r.html.contains("tool:") && !r.html.contains("article:"), "{}", r.html);
    }

    #[test]
    fn external_links_and_bad_schemes() {
        let r = md(
            "[a](https://example.com/x) [b](https://tools.example.com/merge-pdf/) [c](/ru/) [d](javascript:alert(1)) \
             [e](mailto:x@y.z) ![i](javascript:alert(2)) ![ok](/img/a.png)",
            false,
        );
        assert!(r.html.contains("<a href=\"https://example.com/x\" rel=\"noopener\">a</a>"), "{}", r.html);
        assert!(r.html.contains("<a href=\"https://tools.example.com/merge-pdf/\">b</a>"), "{}", r.html);
        assert!(r.html.contains("<a href=\"/ru/\">c</a>"), "{}", r.html);
        assert!(!r.html.contains("javascript"), "{}", r.html);
        assert!(r.html.contains("<a href=\"mailto:x@y.z\">e</a>"), "{}", r.html);
        assert!(r.html.contains("<img src=\"/img/a.png\" alt=\"ok\""), "{}", r.html);
        assert!(!r.html.contains("alert(2)"), "{}", r.html);
        // a browser drops tabs, line breaks and leading control characters from a URL
        let r = md("[t](java&#9;script:alert(3)) [n](java&#10;script:alert(4)) [c](&#1;javascript:alert(5)) ![x](java&#9;script:alert(6))", false);
        assert!(!r.html.contains("alert("), "{}", r.html);
        // `/\host` is another site to a browser
        let r = md("[s](/\\evil.example/)", false);
        assert!(r.html.contains("<a href=\"//evil.example/\" rel=\"noopener\">s</a>"), "{}", r.html);
        // an e-mail autolink keeps its mailto:
        let r = md("Write to <help@tools.example.com>.", false);
        assert!(r.html.contains("<a href=\"mailto:help@tools.example.com\">help@tools.example.com</a>"), "{}", r.html);
    }

    #[test]
    fn raw_html_is_escaped() {
        let r = md("Hi <script>alert(1)</script> there\n\n<div onclick=\"x()\">block</div>\n", false);
        assert!(!r.html.contains("<script") && !r.html.contains("<div"), "{}", r.html);
        assert!(r.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"), "{}", r.html);
        assert!(r.html.contains("&lt;div onclick=\"x()\"&gt;block&lt;/div&gt;"), "{}", r.html);
    }

    #[test]
    fn blockquote_is_callout() {
        let r = md("> **Tip:** keep the original.\n", false);
        assert!(r.html.starts_with("<aside class=\"callout\">"), "{}", r.html);
        assert!(r.html.contains("<strong>Tip:</strong>") && r.html.trim_end().ends_with("</aside>"), "{}", r.html);
    }

    #[test]
    fn tables_have_row_headers_and_labels() {
        let r = md("| Size | Quality | Pages |\n|---|:---:|--:|\n| 1 MB | High | 10 |\n| 200 KB | Low \"x\" | 3 |\n", false);
        let h = &r.html;
        assert!(h.contains("<thead><tr><th scope=\"col\">Size</th><th scope=\"col\" style=\"text-align:center\">Quality</th>"), "{h}");
        assert!(h.contains("<tr><th scope=\"row\" data-label=\"Size\">1 MB</th><td data-label=\"Quality\" style=\"text-align:center\">High</td><td data-label=\"Pages\" style=\"text-align:right\">10</td></tr>"), "{h}");
        assert!(h.contains("<td data-label=\"Quality\" style=\"text-align:center\">Low \"x\"</td>"), "{h}");
        assert!(h.trim_end().ends_with("</tbody></table>"), "{h}");
    }

    #[test]
    fn word_counts() {
        assert_eq!(count_words("Hello, world! It's a well-known test."), 6.0);
        assert_eq!(count_words("Привет мир"), 2.0);
        assert_eq!(count_words("日本語のテキスト"), 4.0);
        assert_eq!(count_words("PDF を圧縮"), 2.5);
        // vowel signs belong to their word; a danda ends it
        assert_eq!(count_words("पीडीएफ को कंप्रेस करें"), 4.0);
        assert_eq!(count_words("हिंदी।अगला"), 2.0);
        assert_eq!(minutes(10.0), 1);
        assert_eq!(minutes(1100.0), 5);
        assert_eq!(words("# Title\n\nSome **bold** text with `code`."), 6.0);
    }

    #[test]
    fn slugs() {
        assert_eq!(slugify("Why PDFs grow — 2×?"), "why-pdfs-grow-2");
        assert_eq!(slugify("  ---  "), "section");
        assert_eq!(slugify("Größe ändern"), "größe-ändern");
    }
}
