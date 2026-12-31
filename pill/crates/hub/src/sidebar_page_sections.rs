//! The parts of a View's page, by name: what `sidebar_page_read` answers with
//! `outline` or `section`, and what `sidebar_page_patch` looks for an edit in,
//! so an agent changes one part of a page of 70 KB without reading or sending
//! the rest.
//!
//! A part is marked by whoever wrote the page, with comments that change
//! nothing of it:
//!
//! ```text
//! /*sheet:begin*/ … /*sheet:end*/        <!--markup:begin--> … <!--markup:end-->
//! ```
//!
//! What has no mark is found anyway, so any View can be edited so:
//!
//! - its settings, `pill-customize`;
//! - each element with an `id`, `#sv-list`;
//! - the rules of its styles, those in a row that begin with one class as one,
//!   `.sv-row`;
//! - what its scripts declare at their top, or at the top of the one function
//!   that wraps them, `mount`; and a call made there, `mount()`.
//!
//! A reading aid, never a check: the page is read as text, not run, and a
//! wrong guess at where a part ends can only make an edit miss. What is
//! published is linted and run whole, as any page is.
//!
//! Pure, and one pass over the page for each kind of part: whoever may
//! publish a View writes what is read here.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde_json::{json, Value};

use crate::sidebar_page_lint::{attributes, html_unescape, regions, tag_end, tag_name_end, without_css_comments, Kind, Region};

/// The most parts an outline lists. One past them is still found by name.
pub const LISTED_MOST: usize = 300;
/// The longest name a part is given, in bytes: a longer `id`, class or
/// variable is no part of its own.
const NAME_MOST: usize = 64;
/// A call is a part once it runs over this many lines: `pill.ready()` is
/// none, a View handed whole to its runtime is.
const CALL_LINES: usize = 4;

/// What a part is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// Between its own marks.
    Marked,
    /// The settings block.
    Settings,
    /// An element, by its `id`.
    Element,
    /// Rules of a `<style>`.
    Style,
    /// A declaration of a `<script>`, or a call.
    Script,
}

impl PartKind {
    fn as_str(self) -> &'static str {
        match self {
            PartKind::Marked => "marked",
            PartKind::Settings => "settings",
            PartKind::Element => "element",
            PartKind::Style => "style",
            PartKind::Script => "script",
        }
    }
}

/// One part of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub kind: PartKind,
    /// Where it is in the page, in bytes.
    pub at: Range<usize>,
    /// It is inside a marked part, which is listed for it. It is found by its
    /// name all the same.
    pub inside: bool,
}

/// A page's parts, in its order, each with a name of its own.
pub struct Outline<'a> {
    html: &'a str,
    parts: Vec<Part>,
    /// Names marked, but not as a part is: twice, one inside another, or
    /// begun and never ended.
    broken: HashSet<&'a str>,
    /// Where each line after the first starts.
    lines: Vec<usize>,
}

impl<'a> Outline<'a> {
    pub fn of(html: &'a str) -> Outline<'a> {
        let (marked, broken) = marked(html);
        let regions = regions(html);
        let mut found = Vec::new();
        found.extend(settings(html));
        found.extend(elements(html, &regions));
        for region in &regions {
            let text = &html[region.start..region.end];
            match region.kind {
                Kind::Style => styles(text, region.start, &mut found),
                Kind::Script => scripts(text, region.start, &mut found),
                _ => {}
            }
        }
        // Marks first, then the settings, so neither is renamed for another.
        found.sort_by_key(|part| (part.kind != PartKind::Settings, part.at.start, std::cmp::Reverse(part.at.end)));
        for part in &mut found {
            let before = marked.partition_point(|mark| mark.at.start <= part.at.start);
            part.inside = before > 0 && marked[before - 1].at.end >= part.at.end;
        }
        let mut parts = marked;
        parts.append(&mut found);
        // The second of a name is `name~2`: `~` is in no name found above.
        let mut taken: HashMap<String, usize> = HashMap::new();
        for part in &mut parts {
            let times = taken.entry(part.name.clone()).or_default();
            *times += 1;
            if *times > 1 {
                part.name = format!("{}~{times}", part.name);
            }
        }
        parts.sort_by_key(|part| (part.at.start, std::cmp::Reverse(part.at.end)));
        let lines = html.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(at, _)| at + 1).collect();
        Outline { html, parts, broken, lines }
    }

    /// The part of this name; an element's or a class's without its `#` or
    /// `.` too, where nothing else is called that. Else why there is none.
    pub fn find(&self, name: &str) -> Result<&Part, String> {
        let name = name.trim();
        if let Some(part) = self.called(name) {
            return Ok(part);
        }
        let name = pill_proto::sidebar_page_cut(name, NAME_MOST);
        if self.broken.contains(name.as_str()) {
            return Err(format!("section `{name}` is marked twice, inside another, or never ended: name another, or none"));
        }
        Err(format!("the page has no section `{name}`: `sidebar_page_read` with `outline` lists them"))
    }

    /// [`Outline::find`]'s part, if there is one.
    fn called(&self, name: &str) -> Option<&Part> {
        let called = |name: &str| self.parts.iter().find(|part| part.name == name);
        called(name).or_else(|| called(&format!("#{name}"))).or_else(|| called(&format!(".{name}")))
    }

    /// The lines a stretch of the page is on, the first and the last.
    pub fn lines(&self, at: &Range<usize>) -> [usize; 2] {
        [at.start, at.end.saturating_sub(1).max(at.start)].map(|at| self.lines.partition_point(|line| *line <= at) + 1)
    }

    /// What a part is, without its text.
    fn said(&self, part: &Part) -> Value {
        json!({ "name": part.name, "kind": part.kind.as_str(), "lines": self.lines(&part.at), "bytes": part.at.len(), "hash": hash(&self.html[part.at.clone()]) })
    }

    /// Every part but those inside a marked one, without their text, and how
    /// many more there are than are listed.
    pub fn listed(&self) -> (Vec<Value>, usize) {
        let mut parts = self.parts.iter().filter(|part| !part.inside);
        let listed = parts.by_ref().take(LISTED_MOST).map(|part| self.said(part)).collect();
        (listed, parts.count())
    }

    /// One part, with its text.
    pub fn section(&self, name: &str) -> Result<Value, String> {
        let part = self.find(name)?;
        let mut said = self.said(part);
        said["text"] = json!(self.html[part.at.clone()]);
        Ok(said)
    }
}

/// A part's text told from another: enough of its sha256 to see it changed.
fn hash(text: &str) -> String {
    pill_proto::sidebar_page_sha256(text.as_bytes())["sha256:".len()..][..12].to_owned()
}

// ---- Edits ----

/// A page with its edits made, and the lines each is on now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patched {
    pub html: String,
    /// One for each edit, in their order: the first line and the last.
    pub lines: Vec<[usize; 2]>,
}

/// What an edit of a version that is not the live page is told where it misses.
const SHIPPED_UNREAD: &str = "`sidebar_page_read` shows the live page, not that version: use text both have, or leave the edit out";

/// Makes every edit on `html`, or none. Each `find` is looked for in the page
/// as it was read, whatever the other edits make of it, and is there once and
/// no more in the part it names. The refusal says which edit, and why.
///
/// `shipped`: the version of a built-in View `html` is, as this hub ships it,
/// where it is not the live page. What is not in it is then never said to be
/// found by a read, which answers with the live page.
pub fn patch(html: &str, edits: &[pill_proto::SidebarPagePatchEdit], shipped: Option<&str>) -> Result<Patched, String> {
    let outline = Outline::of(html);
    let mut found: Vec<(Range<usize>, usize)> = Vec::with_capacity(edits.len());
    for (n, edit) in edits.iter().enumerate() {
        let section = edit.section.as_deref().map(str::trim).filter(|name| !name.is_empty());
        let said = section.map_or_else(|| format!("`edits[{n}]`"), |name| format!("`edits[{n}]` (`{}`)", pill_proto::sidebar_page_cut(name, NAME_MOST)));
        let whole = 0..html.len();
        let within = match section {
            Some(name) => match (outline.called(name), shipped) {
                (Some(part), _) => part.at.clone(),
                (None, None) => return Err(format!("`edits[{n}]`: {}", outline.find(name).err().unwrap_or_default())),
                (None, Some(version)) => return Err(format!("{said}: {version} as shipped has no one section of that name: {SHIPPED_UNREAD}")),
            },
            None => whole,
        };
        let place = match (section, shipped) {
            (Some(_), None) => "that section".to_owned(),
            (None, None) => "the page".to_owned(),
            (Some(_), Some(version)) => format!("that section of {version} as shipped"),
            (None, Some(version)) => format!("{version} as shipped"),
        };
        if edit.find.is_empty() {
            return Err(format!("{said}: say the text to `find`"));
        }
        let text = &html[within.clone()];
        let Some(first) = text.find(&edit.find) else {
            let next = if shipped.is_some() { SHIPPED_UNREAD } else { "read it again, and copy the text exactly" };
            return Err(format!("{said}: its `find` matched 0 times in {place}: {next}"));
        };
        // One that overlaps the first is another place it could mean.
        let next = first + edit.find.chars().next().map_or(1, char::len_utf8);
        if text[next..].contains(&edit.find) {
            return Err(format!("{said}: its `find` matched more than once in {place}: take in more of the text round it"));
        }
        let start = within.start + first;
        found.push((start..start + edit.find.len(), n));
    }
    found.sort_by_key(|(at, _)| at.start);
    if let Some(pair) = found.windows(2).find(|pair| pair[0].0.end > pair[1].0.start) {
        let (one, other) = (pair[0].1.min(pair[1].1), pair[0].1.max(pair[1].1));
        return Err(format!("`edits[{other}]` changes text `edits[{one}]` does: make them one edit"));
    }
    let mut made = String::with_capacity(html.len());
    let mut spans = vec![0..0; edits.len()];
    let mut at = 0;
    for (range, n) in found {
        made.push_str(&html[at..range.start]);
        let start = made.len();
        made.push_str(&edits[n].replace);
        spans[n] = start..made.len();
        at = range.end;
    }
    made.push_str(&html[at..]);
    let starts: Vec<usize> = made.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(at, _)| at + 1).collect();
    let lines = spans.iter().map(|span| [span.start, span.end.saturating_sub(1).max(span.start)].map(|at| starts.partition_point(|line| *line <= at) + 1)).collect();
    Ok(Patched { html: made, lines })
}

// ---- Marks ----

/// The marked parts of a page, in its order, none inside another, and the
/// names marked otherwise.
fn marked(html: &str) -> (Vec<Part>, HashSet<&str>) {
    let mut parts: Vec<Part> = Vec::new();
    let mut broken: HashSet<&str> = HashSet::new();
    let mut begun: HashSet<&str> = HashSet::new();
    let mut open: Option<(&str, usize)> = None;
    let mut i = 0;
    let bytes = html.as_bytes();
    while i < bytes.len() {
        let Some((name, begins, end)) = matches!(bytes[i], b'/' | b'<').then(|| mark(html, i)).flatten() else {
            i += 1;
            continue;
        };
        if begins {
            if !begun.insert(name) {
                broken.insert(name);
            }
            // Another begins before this ends: this one holds it, and is none.
            if let Some((outer, _)) = open.replace((name, end)) {
                broken.insert(outer);
            }
        } else if let Some((_, start)) = open.take_if(|(at, _)| *at == name) {
            // The text between, from the line after the mark's own.
            let text = &html[start..i];
            let skip = if text.starts_with("\r\n") { 2 } else { usize::from(text.starts_with('\n')) };
            parts.push(Part { name: name.to_owned(), kind: PartKind::Marked, at: start + skip..i, inside: false });
        } else {
            broken.insert(name);
        }
        i = end;
    }
    broken.extend(open.map(|(name, _)| name));
    parts.retain(|part| !broken.contains(part.name.as_str()));
    (parts, broken)
}

/// The mark at `at`: its name, whether it begins, and where it ends.
fn mark(html: &str, at: usize) -> Option<(&str, bool, usize)> {
    let rest = &html.as_bytes()[at..];
    let (opens, closes): (&[u8], &[u8]) = if rest.starts_with(b"/*") { (b"/*", b"*/") } else { (b"<!--", b"-->") };
    let inner = rest.strip_prefix(opens)?;
    let long = inner.iter().take(33).position(|b| !(b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-'))?;
    if !inner[0].is_ascii_lowercase() {
        return None;
    }
    let after = inner[long..].strip_prefix(b":")?;
    let (begins, word) = if after.starts_with(b"begin") { (true, 5) } else if after.starts_with(b"end") { (false, 3) } else { return None };
    after[word..].starts_with(closes).then(|| {
        let name = at + opens.len();
        (&html[name..name + long], begins, name + long + 1 + word + closes.len())
    })
}

// ---- Markup ----

/// The settings block's text, between its tags.
fn settings(html: &str) -> Option<Part> {
    let text = crate::sidebar_page_lint::customize_text(html)?;
    let start = text.as_ptr() as usize - html.as_ptr() as usize;
    Some(Part { name: crate::sidebar_page_customize::BLOCK_ID.to_owned(), kind: PartKind::Settings, at: start..start + text.len(), inside: false })
}

/// Elements that hold nothing, so no end tag closes them.
const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];

/// Each element with an `id`, from its tag to where it closes: at its end
/// tag, else at that of what holds it, else at the page's end.
fn elements(html: &str, regions: &[Region]) -> Vec<Part> {
    /// One begun and not ended.
    struct Begun {
        tag: String,
        /// Which part it is, if it is one.
        part: Option<usize>,
    }
    let bytes = html.as_bytes();
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Vec<Begun> = Vec::new();
    // How many of each are open: an end tag of one that is not closes nothing,
    // and costs no look through them all.
    let mut opened: HashMap<String, usize> = HashMap::new();
    for region in regions.iter().filter(|region| region.kind == Kind::Markup) {
        let mut i = region.start;
        while i < region.end {
            let closes = bytes.get(i + 1) == Some(&b'/');
            if bytes[i] != b'<' || !bytes.get(i + 1 + usize::from(closes)).is_some_and(u8::is_ascii_alphabetic) {
                i += 1;
                continue;
            }
            let from = i + usize::from(closes);
            let name_end = tag_name_end(bytes, from).min(html.len());
            let tag = html[from + 1..name_end].to_ascii_lowercase();
            let end = tag_end(html, i).min(html.len());
            if closes {
                if opened.get(&tag).is_some_and(|open| *open > 0) {
                    while let Some(last) = open.pop() {
                        *opened.entry(last.tag.clone()).or_default() -= 1;
                        let own = last.tag == tag;
                        if let Some(part) = last.part {
                            parts[part].at.end = if own { end } else { i };
                        }
                        if own {
                            break;
                        }
                    }
                }
                i = end.max(i + 1);
                continue;
            }
            let inner = html[name_end..end].trim_end_matches('>');
            let id = attributes(inner, 0).into_iter().find(|(name, ..)| name.eq_ignore_ascii_case("id")).and_then(|(_, value, _)| value).map(html_unescape);
            let id = id.filter(|id| !id.is_empty() && id.len() <= NAME_MOST && !id.contains(|c: char| c.is_whitespace() || c == '~') && id != crate::sidebar_page_customize::BLOCK_ID);
            let empty = VOID.contains(&tag.as_str()) || inner.ends_with('/');
            let part = id.map(|id| {
                parts.push(Part { name: format!("#{id}"), kind: PartKind::Element, at: i..if empty { end } else { html.len() }, inside: false });
                parts.len() - 1
            });
            if !empty {
                *opened.entry(tag.clone()).or_default() += 1;
                open.push(Begun { tag, part });
            }
            i = end.max(i + 1);
        }
    }
    parts
}

// ---- Styles ----

/// The rules of a `<style>`: those in a row whose first class is the same, as
/// one part, and those of none as `css`. An `@media` is one rule, by the first
/// class in it.
fn styles(text: &str, base: usize, out: &mut Vec<Part>) {
    let blank = without_css_comments(text);
    let bytes = blank.as_bytes();
    let (mut start, mut depth, mut class) = (None, 0_usize, None);
    let mut last: Option<Part> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if start.is_none() && !b.is_ascii_whitespace() {
            (start, class) = (Some(i), None);
        }
        match b {
            b'"' | b'\'' => {
                i = string_end(bytes, i);
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            // A number's point begins no class.
            b'.' if class.is_none() && bytes.get(i + 1).is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'-')) => {
                let long = bytes[i + 1..].iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))).unwrap_or(bytes.len() - i - 1);
                class = (long <= NAME_MOST).then(|| i..i + 1 + long);
            }
            _ => {}
        }
        i += 1;
        if depth > 0 || !matches!(b, b'}' | b';') {
            continue;
        }
        let from = start.take().unwrap_or(i - 1);
        if b == b';' {
            continue;
        }
        let name = class.take().map_or("css", |at| &blank[at]);
        match last.as_mut().filter(|part| part.name == name) {
            Some(part) => part.at.end = base + i,
            None => out.extend(last.replace(Part { name: name.to_owned(), kind: PartKind::Style, at: base + from..base + i, inside: false })),
        }
    }
    out.extend(last);
}

/// Just past the string that opens at `at`, or at the end of its line where
/// nothing closes it.
fn string_end(bytes: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'\n' => return i,
            b if b == bytes[at] => return i + 1,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

// ---- Scripts ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    /// A name or a keyword.
    Word,
    /// A string, a template or a pattern.
    Text,
    Open(u8),
    Close(u8),
    /// `=>`.
    Arrow,
    Sign(u8),
}

/// One word or sign of a script.
#[derive(Clone, Debug)]
struct Token {
    is: Is,
    at: Range<usize>,
    /// How many brackets it is in; one that opens or closes is in those round
    /// it.
    depth: usize,
    /// It begins a line.
    new_line: bool,
}

/// Words after which something is still to come: a `/` begins a pattern, and
/// the statement goes on over the end of the line.
const GOES_ON: &[&str] = &["await", "case", "delete", "do", "else", "extends", "in", "instanceof", "new", "of", "return", "throw", "typeof", "void", "yield"];

/// The longest pattern looked for: past it a `/` divides, so a line of many
/// costs no look to its end for each.
const PATTERN_MOST: usize = 1024;

/// Words that open a block where a call's name would be.
const BLOCKS: &[&str] = &["catch", "do", "else", "finally", "for", "if", "return", "switch", "throw", "try", "while", "with"];

/// A script's words and signs, with no comment, and each string, template and
/// pattern as one.
fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let (mut i, mut depth, mut new_line) = (0, 0_usize, true);
    while i < bytes.len() {
        let from = i;
        let is = match bytes[i] {
            b'\n' => {
                new_line = true;
                i += 1;
                continue;
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = line_end(bytes, i);
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..].find("*/").map_or(bytes.len(), |end| i + 2 + end + 2);
                new_line |= bytes[i..end].contains(&b'\n');
                i = end;
                continue;
            }
            b'"' | b'\'' => {
                i = string_end(bytes, i);
                Is::Text
            }
            b'`' => {
                i = template_end(bytes, i);
                Is::Text
            }
            b'/' => match pattern_end(bytes, i).filter(|_| !out.last().is_some_and(|last| is_value(text, last))) {
                Some(end) => {
                    i = end;
                    Is::Text
                }
                None => {
                    i += 1;
                    Is::Sign(b'/')
                }
            },
            b if in_word(b) => {
                i += bytes[i..].iter().position(|b| !in_word(*b)).unwrap_or(bytes.len() - i);
                Is::Word
            }
            b @ (b'(' | b'[' | b'{') => {
                i += 1;
                Is::Open(b)
            }
            b @ (b')' | b']' | b'}') => {
                i += 1;
                depth = depth.saturating_sub(1);
                Is::Close(b)
            }
            b'=' if bytes.get(i + 1) == Some(&b'>') => {
                i += 2;
                Is::Arrow
            }
            b => {
                i += 1;
                Is::Sign(b)
            }
        };
        out.push(Token { is, at: from..i, depth, new_line });
        new_line = false;
        depth += usize::from(matches!(is, Is::Open(_)));
    }
    out
}

fn in_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'#') || !b.is_ascii()
}

fn line_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..].iter().position(|b| *b == b'\n').map_or(bytes.len(), |end| from + end)
}

/// Whether a value ends with this one: a `/` after it divides, and a new line
/// after it may end the statement.
fn is_value(text: &str, token: &Token) -> bool {
    match token.is {
        Is::Word => !GOES_ON.contains(&&text[token.at.clone()]),
        Is::Text | Is::Close(_) => true,
        _ => false,
    }
}

/// Just past the pattern that opens at `at`, if one does and closes on its
/// line, no more than [`PATTERN_MOST`] bytes on.
fn pattern_end(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = &bytes[..bytes.len().min(at + PATTERN_MOST)];
    let (mut i, mut class) = (at + 1, false);
    loop {
        match bytes.get(i)? {
            b'\n' => return None,
            b'\\' => i += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
}

/// Just past the template that opens at `at`, with the templates and strings
/// in what it works out.
fn template_end(bytes: &[u8], at: usize) -> usize {
    // For each template open, how many braces are in what it works out; none
    // while its own text is read.
    let mut open: Vec<Option<usize>> = vec![None];
    let mut i = at + 1;
    while i < bytes.len() {
        let Some(top) = open.last_mut() else { return i };
        match (bytes[i], &mut *top) {
            (b'\\', _) => i += 1,
            (b'`', None) => {
                open.pop();
            }
            (b'$', None) if bytes.get(i + 1) == Some(&b'{') => {
                *top = Some(0);
                i += 1;
            }
            (_, None) => {}
            (b'`', Some(_)) => open.push(None),
            (b'"' | b'\'', Some(_)) => {
                i = string_end(bytes, i);
                continue;
            }
            (b'{', Some(braces)) => *braces += 1,
            (b'}', Some(0)) => *top = None,
            (b'}', Some(braces)) => *braces -= 1,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

/// What a script declares at its top. Where one function wraps it whole, what
/// is at the top of that.
fn scripts(text: &str, base: usize, out: &mut Vec<Part>) {
    let all = tokens(text);
    for statement in statements(text, &all, 0) {
        match wrapped(&all[statement.clone()], statement.start) {
            Some(body) => {
                let body = &all[body];
                let depth = body.first().map_or(0, |first| first.depth);
                for inner in statements(text, body, depth) {
                    declared(text, &body[inner], base, out);
                }
            }
            None => declared(text, &all[statement], base, out),
        }
    }
}

/// The body of a function called where it is written, `(function () { … })()`
/// or `(() => { … })()`: the tokens between its braces, by their place in the
/// script's (the statement's own first is at `from`).
fn wrapped(statement: &[Token], from: usize) -> Option<Range<usize>> {
    let first = statement.first()?;
    if !matches!(first.is, Is::Open(b'(') | Is::Sign(b'!' | b'+' | b'-')) {
        return None;
    }
    let open = statement.windows(2).position(|two| two[1].is == Is::Open(b'{') && two[1].depth <= first.depth + 1 && matches!(two[0].is, Is::Close(b')') | Is::Arrow))? + 1;
    let depth = statement[open].depth;
    let close = statement[open + 1..].iter().position(|token| token.is == Is::Close(b'}') && token.depth == depth)? + open + 1;
    Some(from + open + 1..from + close)
}

/// The statements at `depth` of these tokens, each as a range of them, ended
/// where a script ends one: at its `;`, at a function's or a class's own `}`,
/// or at the end of a line that the next does not go on from.
fn statements(text: &str, tokens: &[Token], depth: usize) -> Vec<Range<usize>> {
    let word = |token: &Token| if token.is == Is::Word { &text[token.at.clone()] } else { "" };
    let mut out = Vec::new();
    // Where the one read now starts, and whether a `}` of its own ends it.
    let mut start: Option<(usize, bool)> = None;
    let mut before: Option<usize> = None;
    for (n, token) in tokens.iter().enumerate().filter(|(_, token)| token.depth == depth) {
        if let (Some((from, _)), Some(last)) = (start, before) {
            let goes_on = matches!(word(token), "in" | "instanceof" | "of") || !matches!(token.is, Is::Word | Is::Text | Is::Open(b'{') | Is::Sign(b'!'));
            let declares = matches!(word(token), "const" | "let" | "var");
            if is_value(text, &tokens[last]) && !goes_on && (token.new_line || declares) && !matches!(word(&tokens[last]), "export" | "default" | "async") {
                out.push(from..last + 1);
                start = None;
            }
        }
        if start.is_none() {
            if token.is == Is::Sign(b';') {
                continue;
            }
            // Past `export`, `default` and `async`, to what it is.
            let what = tokens[n..].iter().take(4).map(word).find(|word| !matches!(*word, "export" | "default" | "async"));
            start = Some((n, matches!(what, Some("function" | "class"))));
        }
        before = Some(n);
        if let Some((from, _)) = start.filter(|(_, own)| token.is == Is::Sign(b';') || (*own && token.is == Is::Close(b'}'))) {
            out.push(from..n + 1);
            start = None;
        }
    }
    out.extend(start.map(|(from, _)| from..tokens.len()));
    out
}

/// The parts one statement is: the function or the class it declares, each
/// variable, or the call it makes, where that is long.
fn declared(text: &str, statement: &[Token], base: usize, out: &mut Vec<Part>) {
    let word = |n: usize| statement.get(n).filter(|token| token.is == Is::Word).map(|token| &text[token.at.clone()]);
    let mut push = |name: &str, tokens: &[Token]| {
        let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else { return };
        if !name.is_empty() && name.len() <= NAME_MOST {
            out.push(Part { name: name.to_owned(), kind: PartKind::Script, at: base + first.at.start..base + last.at.end, inside: false });
        }
    };
    let skip = (0..statement.len()).take_while(|n| matches!(word(*n), Some("export" | "default" | "async"))).count();
    match word(skip) {
        Some("function" | "class") => {
            let named = skip + 1 + usize::from(statement.get(skip + 1).is_some_and(|token| token.is == Is::Sign(b'*')));
            push(word(named).unwrap_or_default(), statement);
        }
        Some("const" | "let" | "var") => {
            let depth = statement[skip].depth;
            let mut from = 0;
            let commas = statement.iter().enumerate().filter(|(_, token)| token.depth == depth && token.is == Is::Sign(b',')).map(|(n, _)| n);
            for to in commas.chain([statement.len()]) {
                let one = &statement[from..to];
                // One that takes a value apart is called what it takes first.
                let name = one.iter().skip(if from == 0 { skip + 1 } else { 0 }).find(|token| token.is == Is::Word).map(|token| &text[token.at.clone()]);
                push(name.unwrap_or_default(), one);
                from = to + 1;
            }
        }
        Some(first) if !BLOCKS.contains(&first) => {
            // `mount({ … })`, `pill.data.subscribe(…)`.
            let mut n = skip;
            while statement.get(n + 1).is_some_and(|token| token.is == Is::Sign(b'.')) && word(n + 2).is_some() {
                n += 2;
            }
            let (Some(first), Some(last)) = (statement.first(), statement.last()) else { return };
            let calls = statement.get(n + 1).is_some_and(|token| token.is == Is::Open(b'('));
            let long = text[first.at.start..last.at.end].bytes().filter(|b| *b == b'\n').count() + 1;
            if calls && long >= CALL_LINES {
                let name: String = statement[skip..=n].iter().map(|token| &text[token.at.clone()]).collect();
                push(&format!("{name}()"), statement);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::SidebarPagePatchEdit;

    fn names(html: &str) -> Vec<String> {
        let outline = Outline::of(html);
        outline.parts.iter().filter(|part| !part.inside).map(|part| part.name.clone()).collect()
    }

    fn text<'a>(html: &'a str, name: &str) -> &'a str {
        let outline = Outline::of(html);
        let at = outline.find(name).unwrap_or_else(|why| panic!("{why}: {:?}", outline.parts)).at.clone();
        &html[at]
    }

    fn script(body: &str) -> String {
        format!("<script>\n{body}\n</script>")
    }

    /// Edits of the live page.
    fn patch(html: &str, edits: &[SidebarPagePatchEdit]) -> Result<Patched, String> {
        super::patch(html, edits, None)
    }

    fn edit(section: &str, find: &str, replace: &str) -> SidebarPagePatchEdit {
        SidebarPagePatchEdit { section: (!section.is_empty()).then(|| section.to_owned()), find: find.to_owned(), replace: replace.to_owned() }
    }

    const PAGE: &str = "<!--markup:begin-->\n<main class=\"u-page\" id=\"app\">\n<p id=\"none\">Nothing</p>\n</main>\n<!--markup:end-->\n<div id=\"foot\"><img id=\"mark\" src=\"data:,\"><b>x</b></div>\n<style>\n/*sheet:begin*/\n.a { gap: 0; }\n/*sheet:end*/\n.row { gap: 4px; }\n.row:hover { gap: 8px; }\nhtml { margin: 0; }\n@media (max-width: 700.5px) { .cell { gap: 1px; } }\n.row > b { gap: 2px; }\n</style>\n<script>\nvar SAMPLE = /*sample:begin*/{\"rows\":[1,2]}/*sample:end*/;\nfunction drawDetail(row) {\n  return row;\n}\n</script>\n";

    #[test]
    fn marks_name_a_part_and_what_has_none_is_found_too() {
        assert_eq!(names(PAGE), ["markup", "#foot", "#mark", "sheet", ".row", "css", ".cell", ".row~2", "SAMPLE", "sample", "drawDetail"]);
        assert_eq!(text(PAGE, "markup"), "<main class=\"u-page\" id=\"app\">\n<p id=\"none\">Nothing</p>\n</main>\n");
        assert_eq!(text(PAGE, "sheet"), ".a { gap: 0; }\n");
        assert_eq!(text(PAGE, "sample"), "{\"rows\":[1,2]}");
        assert_eq!(text(PAGE, "SAMPLE"), "var SAMPLE = /*sample:begin*/{\"rows\":[1,2]}/*sample:end*/;");
        assert_eq!(text(PAGE, ".row"), ".row { gap: 4px; }\n.row:hover { gap: 8px; }");
        assert_eq!(text(PAGE, ".row~2"), ".row > b { gap: 2px; }");
        assert_eq!(text(PAGE, ".cell"), "@media (max-width: 700.5px) { .cell { gap: 1px; } }");
        assert_eq!(text(PAGE, "drawDetail"), "function drawDetail(row) {\n  return row;\n}");
        // Without its sign, and one inside a marked part.
        assert_eq!(text(PAGE, "foot"), "<div id=\"foot\"><img id=\"mark\" src=\"data:,\"><b>x</b></div>");
        assert_eq!(text(PAGE, "#none"), "<p id=\"none\">Nothing</p>");
        assert_eq!(text(PAGE, "#mark"), "<img id=\"mark\" src=\"data:,\">");
        assert!(Outline::of(PAGE).find("nope").unwrap_err().contains("no section `nope`"));
    }

    #[test]
    fn an_outline_says_where_each_part_is_and_never_its_text() {
        let outline = Outline::of(PAGE);
        let (listed, more) = outline.listed();
        assert_eq!((listed.len(), more), (11, 0));
        let sheet = &listed[3];
        assert_eq!((&sheet["name"], &sheet["kind"], &sheet["lines"], &sheet["bytes"]), (&json!("sheet"), &json!("marked"), &json!([9, 9]), &json!(15)));
        assert!(sheet["hash"].as_str().is_some_and(|hash| hash.len() == 12) && listed.iter().all(|part| part.get("text").is_none()));
        let one = outline.section("drawDetail").unwrap();
        assert_eq!((&one["lines"], &one["text"]), (&json!([19, 21]), &json!("function drawDetail(row) {\n  return row;\n}")));
        // A part that changed has another hash, and the rest have theirs.
        let changed = PAGE.replace("return row;", "return [row];");
        let hashes = |html: &str| Outline::of(html).listed().0.into_iter().map(|part| (part["name"].to_string(), part["hash"].to_string())).collect::<Vec<_>>();
        let differ: Vec<_> = hashes(PAGE).into_iter().zip(hashes(&changed)).filter(|(was, now)| was != now).map(|(was, _)| was.0).collect();
        assert_eq!(differ, ["\"drawDetail\""]);
        // Past the most listed, still found by name.
        let many: String = (0..LISTED_MOST + 5).map(|n| format!("<i id=\"n{n}\"></i>")).collect();
        let outline = Outline::of(&many);
        assert_eq!((outline.listed().0.len(), outline.listed().1), (LISTED_MOST, 5));
        assert!(outline.find("#n304").is_ok());
    }

    #[test]
    fn marks_made_wrong_name_no_part() {
        for (html, name) in [
            ("/*a:begin*/1/*a:end*//*a:begin*/2/*a:end*/", "a"),
            ("/*a:begin*/1/*b:begin*/2/*b:end*/3/*a:end*/", "a"),
            ("/*a:begin*/1", "a"),
            ("1/*a:end*/", "a"),
        ] {
            assert!(Outline::of(html).find(name).unwrap_err().contains("marked twice, inside another, or never ended"), "{html}");
        }
        // The one inside another is whole.
        assert_eq!(text("/*a:begin*/1/*b:begin*/2/*b:end*/3/*a:end*/", "b"), "2");
        let long = format!("/*{0}:begin*/1/*{0}:end*/", "a".repeat(33));
        for html in ["/*A:begin*/1/*A:end*/", "/* a:begin */1/* a:end */", "/*a:start*/1/*a:end*/", "/*1a:begin*/1/*1a:end*/", "/*a:begin-->1/*a:end*/", long.as_str()] {
            assert_eq!(names(html), Vec::<String>::new(), "{html}");
        }
        assert_eq!(text(&long.replace(&"a".repeat(33), &"a".repeat(32)), &"a".repeat(32)), "1");
    }

    #[test]
    fn the_settings_block_is_a_part() {
        let block = "{\"v\":1,\"controls\":[]}";
        let html = format!("{}{block}</script>\n<main id=\"m\"></main>", crate::sidebar_page_customize::BLOCK_OPEN);
        assert_eq!(names(&html), ["pill-customize", "#m"]);
        assert_eq!(text(&html, "pill-customize"), block);
    }

    #[test]
    fn an_element_ends_where_its_own_tag_or_what_holds_it_does() {
        let html = "<ul id=\"list\"><li id=\"one\">1<li id=\"two\">2</ul><div id=\"outer\"><div>x</div></b><svg id=\"i\"><path id=\"p\"/></svg></div><p id=\"open\">to the end";
        assert_eq!(text(html, "list"), "<ul id=\"list\"><li id=\"one\">1<li id=\"two\">2</ul>");
        assert_eq!(text(html, "two"), "<li id=\"two\">2");
        assert_eq!(text(html, "outer"), "<div id=\"outer\"><div>x</div></b><svg id=\"i\"><path id=\"p\"/></svg></div>");
        assert_eq!(text(html, "p"), "<path id=\"p\"/>");
        assert_eq!(text(html, "open"), "<p id=\"open\">to the end");
        // What only looks like markup is none.
        assert_eq!(names("<!--<p id=\"a\">--><script>\"<p id='b'>\"</script><title><p id=\"c\"></title><p data-x=\"<p id='d'>\" id=e>x</p>"), ["#e"]);
        assert_eq!(names("<p id=\"a\"></p><b id=\"a\"></b>"), ["#a", "#a~2"]);
    }

    #[test]
    fn a_scripts_top_is_what_it_declares() {
        let html = script("const $ = (id) => document.getElementById(id);\nlet rows = [], at = null, by = { a: 1, b: [2, 3] };\nconst { store, ui } = pill\nvar f = function () { return 1 }\nasync function load() {\n  const inner = 1;\n}\nclass Row extends Base { draw() {} }\nfunction* walk({ a } = {}) { yield a }\nif (rows) { let hidden = 1; }\nfor (const row of rows) {\n  a;\n  b;\n}\npill.ready();\npill.data.subscribe(\"items\", {\n  sort: \"-rev\",\n}, (rows) => {\n  draw(rows);\n});");
        assert_eq!(names(&html), ["$", "rows", "at", "by", "store", "f", "load", "Row", "walk", "pill.data.subscribe()"]);
        assert_eq!(text(&html, "$"), "const $ = (id) => document.getElementById(id);");
        assert_eq!(text(&html, "rows"), "let rows = []");
        assert_eq!(text(&html, "by"), "by = { a: 1, b: [2, 3] };");
        assert_eq!(text(&html, "store"), "const { store, ui } = pill");
        assert_eq!(text(&html, "f"), "var f = function () { return 1 }");
        assert_eq!(text(&html, "load"), "async function load() {\n  const inner = 1;\n}");
        assert_eq!(text(&html, "walk"), "function* walk({ a } = {}) { yield a }");
        assert!(text(&html, "pill.data.subscribe()").ends_with("draw(rows);\n});"));
    }

    #[test]
    fn a_script_in_one_function_is_read_inside_it() {
        for (open, close) in [("(function () {\n\"use strict\";", "})();"), ("(() => {", "})()"), ("(async ({ a }) => {", "})({});"), ("!function () {", "}()")] {
            let html = script(&format!("{open}\nvar skEl = function (tag) {{ return tag; }};\nfunction mount(cfg) {{\n  var save = 1;\n}}\nmount({{\n  key: \"sv\",\n  tabs: [],\n}});\n{close}"));
            assert_eq!(names(&html), ["skEl", "mount", "mount()"], "{open}");
            assert_eq!(text(&html, "mount"), "function mount(cfg) {\n  var save = 1;\n}", "{open}");
            assert_eq!(text(&html, "mount()"), "mount({\n  key: \"sv\",\n  tabs: [],\n});", "{open}");
        }
    }

    /// Brackets and quotes in strings, templates, patterns and comments are
    /// none of the script's own.
    #[test]
    fn text_in_a_script_opens_and_closes_nothing() {
        for value in ["\"{\"", "'it\\'s ('", "`${ rows.map((r) => `<b>${ r[\"}\"] }</b>`) } {`", "/[/\"'`{(]/g", "x.replace(/\\/{/, \"\")", "a / b / c", "1 /* { */", "2 // {\n", "[1, 2].length / 2"] {
            let html = script(&format!("const a = {value};\nfunction b() {{\n  return /}}/.test(a);\n}}\nconst c = 1;"));
            assert_eq!(names(&html), ["a", "b", "c"], "{value}");
            assert_eq!(text(&html, "b"), "function b() {\n  return /}/.test(a);\n}", "{value}");
        }
    }

    /// Every stock View this release ships is read into parts: what it marks,
    /// its elements and its runtime, each within the page and none under
    /// another's name; and an outline is a small part of the page.
    #[test]
    fn every_stock_view_has_an_outline() {
        for spec in crate::stock_views::STOCK_VIEWS {
            let outline = Outline::of(spec.html);
            let (listed, more) = outline.listed();
            let mut seen = HashSet::new();
            for part in &outline.parts {
                assert!(seen.insert(&part.name) && !part.at.is_empty() && spec.html.get(part.at.clone()).is_some(), "{}: {part:?}", spec.template_id);
                assert_eq!(outline.find(&part.name).unwrap(), part, "{}", spec.template_id);
            }
            assert!(outline.find("sample").is_ok_and(|part| part.kind == PartKind::Marked), "{}", spec.template_id);
            for kind in [PartKind::Element, PartKind::Style, PartKind::Script] {
                assert!(outline.parts.iter().any(|part| part.kind == kind), "{}: no {kind:?}", spec.template_id);
            }
            let size = json!(listed).to_string().len();
            assert!(more == 0 && size * 2 < spec.html.len(), "{}: {size} of {} bytes, {more} more", spec.template_id, spec.html.len());
        }
    }

    #[test]
    fn edits_all_land_or_none_does() {
        let made = patch(PAGE, &[edit("drawDetail", "return row;", "const one = row;\n  return one;"), edit("markup", "Nothing", "Nothing yet"), edit("", "gap: 8px", "gap: 6px")]).unwrap();
        assert_eq!(made.html, PAGE.replace("return row;", "const one = row;\n  return one;").replace("Nothing", "Nothing yet").replace("gap: 8px", "gap: 6px"));
        assert_eq!(made.lines, [[20, 21], [3, 3], [12, 12]]);
        // The same words elsewhere are not in the way of a named part.
        assert!(patch(PAGE, &[edit("sheet", "gap: ", "gap:")]).is_ok());
        for (edits, why) in [
            (vec![edit("markup", "Nothing", "x"), edit("drawDetail", "return rows;", "x")], "`edits[1]` (`drawDetail`): its `find` matched 0 times in that section"),
            (vec![edit("", "gap: ", "x")], "`edits[0]`: its `find` matched more than once in the page"),
            (vec![edit(".row", ".row", "x")], "`edits[0]` (`.row`): its `find` matched more than once in that section"),
            (vec![edit("nope", "a", "b")], "`edits[0]`: the page has no section `nope`"),
            (vec![edit("sheet", "", "b")], "say the text to `find`"),
            (vec![edit("", "Nothing", "x"), edit("markup", "Nothing</p>", "y")], "`edits[1]` changes text `edits[0]` does"),
        ] {
            let refused = patch(PAGE, &edits).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        // Two places that overlap are two; text of any script is whole.
        assert!(patch("aaa", &[edit("", "aa", "b")]).unwrap_err().contains("more than once"));
        assert_eq!(patch("éé·é", &[edit("", "é·", "ü")]).unwrap().html, "éüé");
        // Of a version that is not the live page, no refusal says to read it.
        for (edits, why) in [
            (vec![edit("", "nope", "x")], "`edits[0]`: its `find` matched 0 times in 2.0.0 as shipped: "),
            (vec![edit("drawDetail", "nope", "x")], "`edits[0]` (`drawDetail`): its `find` matched 0 times in that section of 2.0.0 as shipped: "),
            (vec![edit("nope", "a", "b")], "`edits[0]` (`nope`): 2.0.0 as shipped has no one section of that name: "),
        ] {
            let refused = super::patch(PAGE, &edits, Some("2.0.0")).unwrap_err();
            assert!(refused.starts_with(why) && refused.ends_with(SHIPPED_UNREAD) && !refused.contains("read it again"), "{refused}");
        }
        assert_eq!(super::patch("ab", &[edit("", "a", "b")], Some("2.0.0")).unwrap().html, "bb");
        // Side by side, and taken out.
        assert_eq!(patch("abcd", &[edit("", "cd", ""), edit("", "ab", "x")]).unwrap(), Patched { html: "x".into(), lines: vec![[1, 1], [1, 1]] });
        // Each is looked for in the page as it was, not as another leaves it.
        assert_eq!(patch("ab", &[edit("", "a", "b"), edit("", "b", "a")]).unwrap().html, "ba");
    }

    /// Whatever is sent, a page is read to its end in one pass.
    #[test]
    fn a_page_made_to_be_slow_is_not() {
        let started = std::time::Instant::now();
        for unit in ["<b id=\"x\">", "</i>", "<b></i>", "<!--a-->", "<!--a--!>", "<!--", "/*a:begin*/", "<style>.a{", "{", "(", "`${", "/", "/[", "a/[", "\"", "a,", "var a\n", ".a{}", "\\", "(function(){", "é"] {
            for (before, after) in [("", ""), ("<style>", "</style>"), ("<script>", "</script>")] {
                let html = format!("{before}{}{after}", unit.repeat(200_000 / unit.len()));
                let outline = Outline::of(&html);
                assert!(outline.parts.iter().all(|part| html.get(part.at.clone()).is_some()), "{unit}");
            }
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "{:?}", started.elapsed());
        // The largest page a View may be, all comments: each looked at once.
        for unit in ["<!--a-->", "<!--a--!>", "<!--", "<!---", "-"] {
            let html = format!("<!--{}", unit.repeat(pill_proto::SIDEBAR_PAGE_BUNDLE_MOST / unit.len()));
            let started = std::time::Instant::now();
            assert!(Outline::of(&html).parts.is_empty(), "{unit}");
            eprintln!("{} bytes of `{unit}` outlined in {:?}", html.len(), started.elapsed());
            assert!(started.elapsed() < std::time::Duration::from_secs(10), "{unit}: {:?}", started.elapsed());
        }
    }
}
