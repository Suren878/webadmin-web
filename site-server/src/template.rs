//! Shell templates written by each site's build (`_shell/article/index.html`, `_shell/list/index.html`).
//!
//! - `@@name@@` → HTML-escaped value (text and attributes); `<!--@@name@@-->` → raw HTML;
//! - `<!--@@if:name-->…<!--@@end:name-->` kept when the value is truthy (non-empty, not `false`/`0`);
//! - `<!--@@each:list-->…<!--@@end:list-->` repeated, inside `@@list.field@@` / `<!--@@list.field@@-->`;
//! - `<!--@@cut:name-->…<!--@@end:name-->` kept aside as a rendered snippet; the caller decides
//!   whether it goes back to its place in the shell (`Rendered::finish`), elsewhere, or nowhere.
//!
//! Blocks nest and a name may be reused (`if:faq` around `each:faq`): `end:x` closes the innermost
//! open block. Unknown names render as empty; any other `<!--@@…-->` comment is removed, so no
//! marker is left in the page (the shells' tokens may sit inside Svelte hydration regions).

use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum Value {
    Text(String),
    List(Vec<Vars>),
}

#[derive(Clone, Debug, Default)]
pub struct Vars(HashMap<String, Value>);

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, name: &str, value: impl Into<String>) -> &mut Self {
        self.0.insert(name.to_owned(), Value::Text(value.into()));
        self
    }

    /// `true` → `"true"`, `false` → `""` (falsy in `if`).
    pub fn flag(&mut self, name: &str, on: bool) -> &mut Self {
        self.set(name, if on { "true" } else { "" })
    }

    pub fn list(&mut self, name: &str, items: Vec<Vars>) -> &mut Self {
        self.0.insert(name.to_owned(), Value::List(items));
        self
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    pub fn text(&self, name: &str) -> &str {
        match self.0.get(name) {
            Some(Value::Text(s)) => s,
            _ => "",
        }
    }
}

/// One `Vars` from `(name, value)` pairs.
pub fn vars<const N: usize>(pairs: [(&str, String); N]) -> Vars {
    let mut v = Vars::new();
    for (k, val) in pairs {
        v.set(k, val);
    }
    v
}

#[derive(Debug)]
enum Node {
    Text(String),
    Var { name: String, raw: bool },
    If { name: String, body: Vec<Node> },
    Each { name: String, body: Vec<Node> },
    Cut { name: String, body: Vec<Node> },
}

#[derive(Debug)]
pub struct Template {
    nodes: Vec<Node>,
}

pub struct Rendered {
    /// Still holds a placeholder where each `cut` block was: call `finish`.
    html: String,
    /// `cut` blocks, rendered with the same values.
    pub cuts: HashMap<String, String>,
}

fn cut_mark(name: &str) -> String {
    format!("\u{2}cut:{name}\u{2}")
}

impl Rendered {
    /// The page with the snippets named in `keep` back at their place and every other cut removed.
    pub fn finish(self, keep: &[&str]) -> String {
        let mut html = self.html;
        for (name, snippet) in &self.cuts {
            let content = if keep.contains(&name.as_str()) { snippet.as_str() } else { "" };
            html = html.replace(&cut_mark(name), content);
        }
        // nested cuts inside a removed snippet, if any
        while let Some(start) = html.find("\u{2}cut:") {
            match html[start + 1..].find('\u{2}') {
                Some(end) => html.replace_range(start..start + end + 2, ""),
                None => break,
            }
        }
        html
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Block {
    If,
    Each,
    Cut,
}

fn valid_name(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

impl Template {
    pub fn parse(src: &str) -> Result<Self, String> {
        // (block kind, name, nodes collected inside it); the root has no kind.
        let mut stack: Vec<(Option<Block>, String, Vec<Node>)> = vec![(None, String::new(), Vec::new())];
        let mut text = String::new();
        let mut i = 0;

        let flush = |text: &mut String, stack: &mut Vec<(Option<Block>, String, Vec<Node>)>| {
            if !text.is_empty() {
                stack.last_mut().expect("root").2.push(Node::Text(std::mem::take(text)));
            }
        };

        while i < src.len() {
            let rest = &src[i..];
            if rest.starts_with("<!--@@")
                && let Some(end) = rest.find("-->")
            {
                let inner = &rest[6..end];
                let token_len = end + 3;
                let (kind, name) = match inner.split_once(':') {
                    Some(("if", n)) => (Some(Some(Block::If)), n),
                    Some(("each", n)) => (Some(Some(Block::Each)), n),
                    Some(("cut", n)) => (Some(Some(Block::Cut)), n),
                    Some(("end", n)) => (Some(None), n),
                    _ => (None, ""),
                };
                match kind {
                    Some(open) if valid_name(name) => {
                        flush(&mut text, &mut stack);
                        match open {
                            Some(b) => stack.push((Some(b), name.to_owned(), Vec::new())),
                            None => {
                                let (b, n, body) = stack.pop().expect("root");
                                let Some(b) = b else {
                                    return Err(format!("<!--@@end:{name}--> without an opening block"));
                                };
                                if n != name {
                                    return Err(format!("<!--@@end:{name}--> closes block {n:?}"));
                                }
                                let node = match b {
                                    Block::If => Node::If { name: n, body },
                                    Block::Each => Node::Each { name: n, body },
                                    Block::Cut => Node::Cut { name: n, body },
                                };
                                stack.last_mut().expect("root").2.push(node);
                            }
                        }
                        i += token_len;
                        continue;
                    }
                    _ => {
                        if let Some(name) = inner.strip_suffix("@@").filter(|n| valid_name(n)) {
                            flush(&mut text, &mut stack);
                            stack.last_mut().expect("root").2.push(Node::Var { name: name.to_owned(), raw: true });
                        }
                        // anything else that looks like a marker is dropped
                        i += token_len;
                        continue;
                    }
                }
            } else if rest.starts_with("@@")
                && let Some(len) = rest[2..].find("@@").filter(|&l| valid_name(&rest[2..2 + l]))
            {
                flush(&mut text, &mut stack);
                stack.last_mut().expect("root").2.push(Node::Var { name: rest[2..2 + len].to_owned(), raw: false });
                i += len + 4;
                continue;
            }
            // plain text up to the next possible token (step over one whole character first)
            let first = rest.chars().next().map_or(1, char::len_utf8);
            let next = rest[first..].find(['<', '@']).map_or(rest.len(), |p| p + first);
            text.push_str(&rest[..next]);
            i += next;
        }
        flush(&mut text, &mut stack);
        if stack.len() != 1 {
            let (_, name, _) = stack.pop().expect("block");
            return Err(format!("block {name:?} is not closed"));
        }
        Ok(Self { nodes: stack.pop().expect("root").2 })
    }

    pub fn render(&self, vars: &Vars) -> Rendered {
        let mut out = Rendered { html: String::new(), cuts: HashMap::new() };
        let mut scopes: Vec<(&str, &Vars)> = Vec::new();
        render_nodes(&self.nodes, vars, &mut scopes, &mut out.html, &mut out.cuts);
        out
    }
}

fn lookup<'a>(name: &str, globals: &'a Vars, scopes: &[(&str, &'a Vars)]) -> Option<&'a Value> {
    if let Some((list, field)) = name.split_once('.')
        && let Some((_, item)) = scopes.iter().rev().find(|(n, _)| *n == list)
    {
        return item.get(field);
    }
    globals.get(name)
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Text(s)) => !(s.is_empty() || s == "false" || s == "0"),
        Some(Value::List(l)) => !l.is_empty(),
        None => false,
    }
}

fn render_nodes<'a>(
    nodes: &[Node],
    globals: &'a Vars,
    scopes: &mut Vec<(&'a str, &'a Vars)>,
    out: &mut String,
    cuts: &mut HashMap<String, String>,
) {
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(t),
            Node::Var { name, raw } => {
                if let Some(Value::Text(s)) = lookup(name, globals, scopes) {
                    if *raw {
                        out.push_str(s);
                    } else {
                        escape_into(out, s);
                    }
                }
            }
            Node::If { name, body } => {
                if truthy(lookup(name, globals, scopes)) {
                    render_nodes(body, globals, scopes, out, cuts);
                }
            }
            Node::Each { name, body } => {
                if let Some(Value::List(items)) = lookup(name, globals, scopes) {
                    // the scope is named after the last segment: `each:x` → `x.field`
                    let scope_name: &'a str = items_name(name, globals, scopes);
                    for item in items {
                        scopes.push((scope_name, item));
                        render_nodes(body, globals, scopes, out, cuts);
                        scopes.pop();
                    }
                }
            }
            Node::Cut { name, body } => {
                let mut snippet = String::new();
                render_nodes(body, globals, scopes, &mut snippet, cuts);
                cuts.insert(name.clone(), snippet);
                out.push_str(&cut_mark(name));
            }
        }
    }
}

/// The name a list's items are addressed by: the list's own name as it appears in the
/// template (borrowed from the globals' key so it lives long enough).
fn items_name<'a>(name: &str, globals: &'a Vars, scopes: &[(&'a str, &'a Vars)]) -> &'a str {
    if let Some((k, _)) = globals.0.get_key_value(name) {
        return k.as_str();
    }
    if let Some((list, field)) = name.split_once('.')
        && let Some((_, item)) = scopes.iter().rev().find(|(n, _)| *n == list)
        && let Some((k, _)) = item.0.get_key_value(field)
    {
        return k.as_str();
    }
    ""
}

/// Escapes for text and attribute values alike.
pub fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    escape_into(&mut out, s);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Out {
        html: String,
        cuts: HashMap<String, String>,
    }

    fn render(src: &str, v: &Vars) -> Out {
        let r = Template::parse(src).unwrap().render(v);
        let cuts = r.cuts.clone();
        Out { html: r.finish(&[]), cuts }
    }

    #[test]
    fn vars_are_escaped_unless_raw() {
        let mut v = Vars::new();
        v.set("t", "a < b & \"c\" 'd'").set("html", "<b>x</b>");
        let r = render("<p title=\"@@t@@\">@@t@@</p><!--@@html@@-->|@@html@@|@@nope@@|", &v);
        assert_eq!(
            r.html,
            "<p title=\"a &lt; b &amp; &quot;c&quot; &#39;d&#39;\">a &lt; b &amp; &quot;c&quot; &#39;d&#39;</p><b>x</b>|&lt;b&gt;x&lt;/b&gt;||"
        );
    }

    #[test]
    fn non_tokens_stay_text() {
        let v = vars([("a", "A".into())]);
        let src = "mail@@example.com @@ x@@ <!-- plain --> <!--@@not a token--> @@a@@ <!--@@a@@--> <!--@@--> <!--@@x:y--> <!--@@ no end";
        // unknown markers are removed, ordinary comments and stray @@ stay
        assert_eq!(render(src, &v).html, "mail@@example.com @@ x@@ <!-- plain -->  A A   <!--@@ no end");
    }

    #[test]
    fn if_blocks() {
        let mut v = Vars::new();
        v.set("yes", "x").set("no", "").set("f", "false").flag("on", true).flag("off", false);
        v.list("empty", vec![]).list("full", vec![Vars::new()]);
        let src = "<!--@@if:yes-->Y<!--@@end:yes--><!--@@if:no-->N<!--@@end:no--><!--@@if:f-->F<!--@@end:f-->\
                   <!--@@if:on-->O<!--@@end:on--><!--@@if:off-->X<!--@@end:off--><!--@@if:missing-->M<!--@@end:missing-->\
                   <!--@@if:empty-->E<!--@@end:empty--><!--@@if:full-->L<!--@@end:full-->";
        assert_eq!(render(src, &v).html, "YOL");
    }

    #[test]
    fn each_with_fields_nested_and_globals() {
        let mut v = Vars::new();
        v.set("site", "S");
        v.list(
            "langs",
            vec![
                vars([("code", "en".into()), ("current", "true".into())]),
                vars([("code", "r<u".into()), ("current", "false".into())]),
            ],
        );
        let src = "<ul><!--@@each:langs--><li class=\"@@langs.code@@\">@@site@@:<!--@@langs.code@@-->\
                   <!--@@if:langs.current--> (current)<!--@@end:langs.current--></li><!--@@end:langs--></ul>";
        assert_eq!(
            render(src, &v).html,
            "<ul><li class=\"en\">S:en (current)</li><li class=\"r&lt;u\">S:r<u</li></ul>"
        );
    }

    #[test]
    fn nested_lists() {
        let mut item = Vars::new();
        item.set("name", "A").list("tags", vec![vars([("t", "x".into())]), vars([("t", "y".into())])]);
        let mut v = Vars::new();
        v.list("groups", vec![item]);
        let src = "<!--@@each:groups-->@@groups.name@@[<!--@@each:groups.tags-->@@tags.t@@<!--@@end:groups.tags-->]<!--@@end:groups-->";
        assert_eq!(render(src, &v).html, "A[xy]");
    }

    #[test]
    fn cuts_are_removed_and_kept() {
        let v = vars([("tool", "compress".into())]);
        let src = "a<!--@@cut:tool-slot--><div data-tool=\"@@tool@@\"></div><!--@@end:tool-slot-->b<!--@@cut:t-->T<!--@@end:t-->";
        let r = render(src, &v);
        assert_eq!(r.html, "ab");
        assert_eq!(r.cuts["tool-slot"], "<div data-tool=\"compress\"></div>");
        // or put back where it was
        let t = Template::parse(src).unwrap();
        assert_eq!(t.render(&v).finish(&["tool-slot"]), "a<div data-tool=\"compress\"></div>b");
        assert_eq!(t.render(&v).finish(&["t"]), "abT");
    }

    #[test]
    fn same_name_blocks_nest() {
        let mut v = Vars::new();
        v.list("faq", vec![vars([("q", "Q1".into())]), vars([("q", "Q2".into())])]);
        let src = "<!--@@if:faq--><dl><!--@@each:faq--><dt>@@faq.q@@</dt><!--@@end:faq--></dl><!--@@end:faq-->|\
                   <!--@@if:none--><!--@@each:none-->x<!--@@end:none--><!--@@end:none-->";
        assert_eq!(render(src, &v).html, "<dl><dt>Q1</dt><dt>Q2</dt></dl>|");
    }

    #[test]
    fn broken_blocks_are_errors() {
        assert!(Template::parse("<!--@@if:a-->x").is_err());
        assert!(Template::parse("<!--@@if:a-->x<!--@@end:b-->").is_err());
        assert!(Template::parse("x<!--@@end:a-->").is_err());
        assert!(Template::parse("<!--@@each:a--><!--@@if:b--><!--@@end:a--><!--@@end:b-->").is_err());
    }

    #[test]
    fn unicode_text_survives() {
        let v = vars([("h1", "Сжать PDF — 速い".into())]);
        assert_eq!(render("<h1>@@h1@@</h1> ✓ é", &v).html, "<h1>Сжать PDF — 速い</h1> ✓ é");
        assert_eq!(render("Ж@@h1@@Ж<!--Ж-->", &v).html, "ЖСжать PDF — 速いЖ<!--Ж-->");
    }
}
