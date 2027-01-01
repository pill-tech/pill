//! The keys Pill's own links carry, and the tokens a sandbox's provider puts
//! in it or asks for at its door, cut from text that quotes them.
//!
//! Two kinds of link are a secret by themselves, whoever holds one:
//!
//! - a sandbox's private preview, whose address ends in `_token=<key>`;
//! - a file's download link, `https://<relay>/d/<hub_id>/<token>[/<name>]`
//!   (pill-link's `download::parse_download_path`).
//!
//! Pasted into a job's command, one would stay readable in the job's row,
//! its events, and every line that quotes the command, long after the job
//! ran. [`redact`] is the one cut all of those use: both keys, and the user
//! part of any address ([`crate::userinfo::redact`]).
//!
//! So does what a job prints of its sandbox's own token: boat.dev puts one
//! that acts on the sandbox in every command's environment (`ASCII_TOKEN`),
//! so a job that prints its environment prints it. It is cut by its name,
//! and, where it stands alone, by what it says it is ([`is_box_token`]).
//!
//! And so does a request to a private preview: the headers and the cookie
//! that open one ([`NAMES`]) are cut by their names as that is, and an
//! `Authorization` of a bearer's ([`bearer`]) where what it gives reads as a
//! token, for its name alone stands in many a line that holds none.
//!
//! No key stands on more than one line, so a text may be cut a line at a
//! time. What is still being printed is cut as it comes, up to where a key
//! may still be on its way ([`settled`]).

use crate::userinfo;

/// What a key is said as.
pub const HIDDEN: &str = "[redacted]";

/// How a preview's key starts in a query, in any ASCII case, plain or
/// percent-encoded: the marks `pill_sandbox_sdk::redact_url_tokens` hides,
/// here only where a parameter's name starts ([`starts_a_name`]).
const TOKEN_MARKS: [&[u8]; 4] = [b"_token=", b"_token%3d", b"%5ftoken=", b"%5ftoken%3d"];

/// The length of a hub's id (`pill_link_protocol::HubId`): `a-z`, `2-7`.
const HUB_ID_LEN: usize = 32;
/// The shortest token a download link has (`is_card_token`): letters,
/// digits, `-` and `_`. A run longer than the longest is hidden too.
const LINK_TOKEN_LEAST: usize = 16;
/// The shortest text in quotes of its own (`_token="..."`) taken for a key.
const QUOTED_LEAST: usize = 8;
/// The shortest text after `_token==` (a query parameter as HTTPie and xh
/// take it) taken for a key: anything shorter may be a comparison.
const DOUBLED_LEAST: usize = 16;

/// The variable boat.dev puts a sandbox's own token in.
const BOX_TOKEN: &[u8] = b"ascii_token";
/// The cookie Hyper's previews are opened with.
const PREVIEW_COOKIE: &[u8] = b"__host-hsbx_ep";
/// What is given a secret whatever its value looks like, in any ASCII case: a
/// sandbox's own token, the headers Blaxel, Daytona and E2B open a private
/// preview by, and a preview's cookie.
const NAMES: [&[u8]; 5] = [BOX_TOKEN, b"x-blaxel-preview-token", b"x-daytona-preview-token", b"e2b-traffic-access-token", PREVIEW_COOKIE];
/// The header a bearer's token is given in, in any ASCII case.
const AUTHORIZATION: &[u8] = b"authorization";
/// How its value says that what follows is such a token: as RFC 6750 has it,
/// and as Fly.io has its macaroons.
const SCHEMES: [&[u8]; 2] = [b"bearer", b"flyv1"];
/// The shortest text a bearer's token is taken for: a word of a sentence is
/// shorter, or of one kind of character ([`opaque`]).
const BEARER_LEAST: usize = 16;
/// What gives a name its value, in a shell, a query, JSON or a program.
const GIVES: [&[u8]; 7] = [b"=>", b":=", b"=", b":", b"%3d", b"%3a", b"\\u003d"];
/// What a JSON object starts with (`{"`) in base64url: how each of the first
/// two parts of a JWT starts.
const JWT_PART: &[u8] = b"eyJ";

/// `text` with every key a Pill link carries, a sandbox's own token, what
/// opens its private previews, and the user part of every `scheme://`
/// address, cut. What is cut once stays as it
/// is when cut again.
///
/// Only a key written out is cut: a variable, a pattern or a format
/// (`_token=$TOKEN`, `_token=[^&]*`, `_token=%s`) is none, and is left. So
/// is a longer name that ends the same (`MAX_TOKEN=4096`): a shell's
/// variable, never a preview's key.
pub fn redact(text: &str) -> String {
    let mut marked = Marked::of(text);
    marked.cut_keys();
    marked.text
}

/// As [`redact`], every one of `hidden` in `text` cut too. Both are looked
/// for in `text` as it is, and what either finds is cut: neither ever hides
/// from the other what it is known by, a key's name or its first letters.
pub fn redact_with<H: AsRef<[u8]>>(text: &str, hidden: &[H]) -> String {
    redact_after("", text, hidden)
}

/// A piece of a text that is said as something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub start: usize,
    pub end: usize,
    pub said: &'static str,
}

/// Each piece of `text` [`redact`] cuts, in order, none crossing another.
pub fn cuts(text: &str) -> Vec<Cut> {
    let mut marked = Marked::of(text);
    marked.cut_keys();
    marked.cuts
}

/// What the user part of an address is said as ([`userinfo::redact`]).
const USER: &str = "***";

/// A text being cut, each cut kept as where it is in the whole.
struct Marked<'a> {
    whole: &'a str,
    cuts: Vec<Cut>,
    /// The whole as it is said, its cuts made.
    text: String,
}

impl<'a> Marked<'a> {
    fn of(whole: &'a str) -> Marked<'a> {
        Marked { whole, cuts: Vec::new(), text: whole.to_owned() }
    }

    fn cut_keys(&mut self) {
        // The user part first: a password may hold a mark, and hiding what
        // follows the mark would hide the `@` that shows it is a password.
        // Then again, for an `@` that only stands in the address once a
        // key's `/` is gone.
        self.cut(users, USER);
        self.cut(named_values, HIDDEN);
        self.cut(box_jwts, HIDDEN);
        // Preview keys on both sides of the links' too: a link's token may
        // run into a mark, and, once cut, leave one where a name starts.
        self.cut(preview_keys, HIDDEN);
        self.cut(link_tokens, HIDDEN);
        self.cut(preview_keys, HIDDEN);
        self.cut(users, USER);
    }

    /// Cuts what `find` gives of the text as it is said now, in order. One
    /// that reaches into what was cut before takes it in whole.
    fn cut(&mut self, find: fn(&str) -> Vec<(usize, usize)>, said: &'static str) {
        let found = find(&self.text);
        if found.is_empty() {
            return;
        }
        let mut cuts = Vec::with_capacity(self.cuts.len() + found.len());
        let mut before = std::mem::take(&mut self.cuts).into_iter().peekable();
        // Where the text goes on after the last cut passed: in the whole,
        // and as it is said.
        let (mut whole, mut shown) = (0, 0);
        for (from, to) in found {
            while let Some(cut) = before.next_if(|cut| shown + (cut.start - whole) + cut.said.len() <= from) {
                (whole, shown) = (cut.end, shown + (cut.start - whole) + cut.said.len());
                cuts.push(cut);
            }
            let mut start = whole + from.saturating_sub(shown);
            while let Some(cut) = before.next_if(|cut| shown + (cut.start - whole) < to) {
                start = start.min(cut.start);
                (whole, shown) = (cut.end, shown + (cut.start - whole) + cut.said.len());
            }
            let end = whole + to.saturating_sub(shown);
            if start < end {
                cuts.push(Cut { start, end, said });
            }
        }
        cuts.extend(before);
        self.cuts = cuts;
        self.say();
    }

    /// Cuts `found`, pieces of the whole in any order: one that crosses a
    /// cut is cut with it. Two that only touch stay two, so a text is said
    /// alike however it is parted.
    fn cut_whole(&mut self, found: Vec<(usize, usize)>) {
        if found.is_empty() {
            return;
        }
        let mut all = std::mem::take(&mut self.cuts);
        all.extend(found.into_iter().map(|(start, end)| Cut { start, end, said: HIDDEN }));
        all.sort_by_key(|cut| (cut.start, std::cmp::Reverse(cut.end)));
        for cut in all {
            match self.cuts.last_mut() {
                Some(last) if cut.start < last.end => {
                    if cut.end > last.end {
                        *last = Cut { start: last.start, end: cut.end, said: HIDDEN };
                    }
                }
                _ => self.cuts.push(cut),
            }
        }
        self.say();
    }

    fn say(&mut self) {
        self.text = self.said_from(0);
    }

    /// What is said of the whole from `from` on: a cut that began before it
    /// and goes on past it is said there.
    fn said_from(&self, from: usize) -> String {
        let mut out = String::with_capacity(self.whole.len() - from);
        let mut at = from;
        for cut in self.cuts.iter().filter(|cut| cut.end > from) {
            out.push_str(&self.whole[at..cut.start.max(from)]);
            out.push_str(cut.said);
            at = cut.end;
        }
        out.push_str(&self.whole[at..]);
        out
    }
}

/// Where each of `hidden` is in `text`.
fn exactly<H: AsRef<[u8]>>(text: &str, hidden: &[H]) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    for secret in hidden.iter().map(AsRef::as_ref).filter(|secret| !secret.is_empty()) {
        let mut at = 0;
        while at + secret.len() <= bytes.len() {
            if bytes[at] == secret[0] && bytes[at..].starts_with(secret) {
                found.push((at, at + secret.len()));
                at += secret.len();
            } else {
                at += 1;
            }
        }
    }
    found
}

/// The pieces `find` gives, each looked for from where the last ended.
fn each(mut find: impl FnMut(usize) -> Option<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some((start, end)) = find(at) {
        found.push((start, end));
        at = end;
    }
    found
}

/// The user part of every address [`userinfo::redact`] cuts one from.
fn users(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("://") {
        let scheme_end = from + at + 3;
        let host = scheme_end + text[scheme_end..].bytes().take_while(|b| *b == b'/').count();
        let end = text[host..].find(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace()).map_or(text.len(), |end| host + end);
        let Some(user_end) = text[host..end].rfind('@').map(|at| host + at) else {
            from = host;
            continue;
        };
        // Whether it is one to cut is told there alone.
        let address = &text[from..end];
        if userinfo::redact(address) != address {
            found.push((host, user_end));
            from = user_end;
        } else {
            from = host;
        }
    }
    found
}

/// The value of every `_token=`.
fn preview_keys(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    each(|from| {
        (from..bytes.len()).filter(|&i| matches!(bytes[i], b'_' | b'%')).find_map(|i| {
            let mark = TOKEN_MARKS.iter().find(|mark| starts_ci(&bytes[i..], mark))?;
            if !starts_a_name(&bytes[..i]) {
                return None;
            }
            let value = i + mark.len();
            key_at(&text[value..]).map(|(start, end)| (value + start, value + end))
        })
    })
}

/// Whether a parameter's name may start right after `before`: at the start,
/// or after anything but a letter or a digit (`?`, `&`, a quote, a space).
/// One of those written as an escape ends in a letter or a digit, and counts
/// as what it stands for: `%3F` and `%26` in an address, `\u0026` (how JSON
/// is often written with an `&`), `\x26`, `\n`. So does a terminal's colour
/// code, which ends in an `m`, or its code to clear a line, in a `K`.
fn starts_a_name(before: &[u8]) -> bool {
    let Some(last) = before.last() else { return true };
    if !last.is_ascii_alphanumeric() || ends_in_colour(before) {
        return true;
    }
    // The character an escape of `digits` hex digits after `lead` is.
    let escaped = |lead: &[u8], digits: usize| {
        let (head, hex) = before.split_at_checked(before.len().checked_sub(digits)?)?;
        let hex = std::str::from_utf8(hex).ok().filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))?;
        head.ends_with(lead).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
    };
    let stands_for = escaped(b"%", 2).or_else(|| escaped(b"\\u", 4)).or_else(|| escaped(b"\\x", 2));
    match stands_for {
        Some(code) => char::from_u32(code).is_none_or(|c| !c.is_ascii_alphanumeric()),
        None => [&b"\\n"[..], b"\\r", b"\\t"].iter().any(|escape| before.ends_with(escape)),
    }
}

/// Whether `before` ends in a whole colour or style code a terminal reads
/// (`ESC[1;31m`), or the one that clears a line (`ESC[K`, which `grep` puts
/// after each colour): it is shown as nothing.
fn ends_in_colour(before: &[u8]) -> bool {
    last_colour(before) > 0
}

/// The length of the colour code `before` ends in ([`ends_in_colour`]).
fn last_colour(before: &[u8]) -> usize {
    let Some((b'm' | b'K', code)) = before.split_last() else { return 0 };
    let numbers = code.iter().rev().take_while(|b| b.is_ascii_digit() || matches!(b, b';' | b':')).count();
    if code[..code.len() - numbers].ends_with(b"\x1b[") { numbers + 3 } else { 0 }
}

/// Where the key at the start of `value` (what follows `_token=`) is.
fn key_at(value: &str) -> Option<(usize, usize)> {
    if written_out(value) {
        let end = value
            .char_indices()
            .find(|&(i, c)| ends_a_key(value, i, c))
            .map_or(value.len(), |(i, _)| i);
        if end > 0 {
            return Some((0, end));
        }
    }
    let key_run = |from: &[u8]| from.iter().take_while(|b| b.is_ascii_alphanumeric() || b"-._~%+/".contains(b)).count();
    // Doubled, as HTTPie and xh take a query parameter: `_token==KEY`.
    if let Some(doubled) = value.strip_prefix('=') {
        let run = key_run(doubled.as_bytes());
        if run >= DOUBLED_LEAST {
            return Some((1, 1 + run));
        }
    }
    // In quotes of its own: `_token="..."`, `_token='...'`, `_token=\"...\"`,
    // `_token=$'...'`. Only where the same quote closes it, so the quote that
    // ends `Q="_token="` never starts one.
    let bytes = value.as_bytes();
    let mut open = usize::from(bytes.first() == Some(&b'$'));
    let escaped = bytes.get(open) == Some(&b'\\');
    open += usize::from(escaped);
    let quote = *bytes.get(open).filter(|b| matches!(b, b'"' | b'\''))?;
    let start = open + 1;
    let run = bytes[start..].iter().take_while(|b| b.is_ascii_alphanumeric() || b"-._~%+/=".contains(b)).count();
    let close = start + run;
    let closed = if escaped { bytes[close..].starts_with(&[b'\\', quote]) } else { bytes.get(close) == Some(&quote) };
    (closed && run >= QUOTED_LEAST).then_some((start, close))
}

/// Whether what `value` starts with is a key as it is, not what stands for
/// one: a variable (`$TOKEN`), a pattern (`[^&]*`), a placeholder
/// (`{token}`, `***`), a comparison (`==`), a format (`%s`), or a key
/// already cut.
fn written_out(value: &str) -> bool {
    match value.as_bytes() {
        [b'$' | b'[' | b'{' | b'(' | b'*' | b'=', ..] => false,
        [b'%', rest @ ..] => matches!(rest, [a, b, ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit()),
        _ => true,
    }
}

/// The value of every one of [`NAMES`], however it is given, and every
/// bearer's token ([`bearer`]).
fn named_values(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    each(|from| {
        (from..bytes.len()).find_map(|i| match NAMES.iter().find(|name| starts_ci(&bytes[i..], name)) {
            Some(name) => named_at(text, i, name),
            None if starts_ci(&bytes[i..], AUTHORIZATION) => match bearer(bytes, i) {
                Bearer::Token { start, end, .. } => Some((start, end)),
                _ => None,
            },
            None => None,
        })
    })
}

/// Where the value given to the `name` at `at` (an `ASCII_TOKEN`, say) is: as
/// a shell, a file of variables or a query gives it (`ASCII_TOKEN=...`,
/// `%3D`), or as JSON, YAML, a header or a program's own source does
/// (`"ASCII_TOKEN": "..."`, `ASCII_TOKEN: ...`, `ASCII_TOKEN => "..."`), its
/// quotes escaped or not, in colour or not. None where it is only named
/// (`$ASCII_TOKEN`, `${ASCII_TOKEN:-x}`, `unset ASCII_TOKEN;`), a part of
/// another name (`ASCII_TOKEN_FILE`), or given what stands for a value
/// ([`written_out`]).
///
/// A header is given by a call too (`set("X-...", "...")`), and a cookie by a
/// tab, in a jar of curl's.
fn named_at(text: &str, at: usize, name: &[u8]) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let before = &bytes[..at];
    if !starts_a_name(before) || before.ends_with(b"${") {
        return None;
    }
    let mut i = at + name.len();
    if bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return None;
    }
    let jar = name == PREVIEW_COOKIE && bytes.get(i) == Some(&b'\t');
    // The end of a name in quotes, then what gives it a value.
    i += colours(&bytes[i..]);
    let quoted = quote(&bytes[i..]).map_or(0, |(len, _)| len);
    i += quoted;
    let (gap, blank) = gap(&bytes[i..]);
    i += gap;
    let spaced = quoted > 0 || blank;
    let call = quoted > 0 && name != BOX_TOKEN && bytes.get(i) == Some(&b',') && in_a_call(before);
    let gives = match GIVES.into_iter().find(|gives| starts_ci(&bytes[i..], gives)) {
        Some(gives) => gives,
        None if call => b",",
        None if jar => b"",
        None => return None,
    };
    i += gives.len();
    i += colours(&bytes[i..]);
    // `ASCII_TOKEN= run` gives nothing, to a shell: `run` is its command.
    if spaced || !matches!(gives, b"=" | b"%3d") {
        i += self::gap(&bytes[i..]).0;
    }
    let value = &text[i..];
    // A path in a program's source (`ASCII_TOKEN::new`).
    if value.starts_with(':') {
        return None;
    }
    // As HTTPie takes a query parameter, or a comparison ([`DOUBLED_LEAST`]).
    if value.starts_with('=') {
        return key_at(value).map(|(start, end)| (i + start, i + end));
    }
    let lead = string_lead(value.as_bytes());
    if let Some((open, mark)) = quote(&value.as_bytes()[lead..]) {
        // In quotes: up to the one that closes it, or, cut short, the end of
        // its line. A quote with nothing of a value after it closed what the
        // name stands in (`grep -v "ASCII_TOKEN=" | sort`).
        let start = lead + open + colours(&value.as_bytes()[lead + open..]);
        let body = &value[start..];
        if body.starts_with(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '|' | '&' | ')' | ']' | '}' | ',' | '>' | '<')) || !written_out(body) {
            return None;
        }
        let end = quoted_value(body, open - 1, mark);
        return (end > 0).then_some((i + start, i + start + end));
    }
    // A call given no text is given a variable.
    if call || !written_out(value) {
        return None;
    }
    // What closes the list or the object it stands in, and a colour's end,
    // are none of it.
    let mut said = &value[..plain_value(value)];
    loop {
        let less = said.trim_end_matches([',', '}', ']']);
        let less = &less[..less.len() - last_colour(less.as_bytes())];
        if less == said {
            break;
        }
        said = less;
    }
    (!matches!(said, "" | "null" | "None")).then_some((i, i + said.len()))
}

/// Whether the quoted name that starts right after `before` is the first a
/// call is given, or a pair's (`set("`, `(b'`).
fn in_a_call(before: &[u8]) -> bool {
    let Some(escapes) = opened_by(before) else { return false };
    let quoted = before.iter().rposition(|b| matches!(b, b'"' | b'\'')).unwrap_or(0) - escapes;
    let before = &before[..quoted];
    before.strip_suffix(b"b").unwrap_or(before).ends_with(b"(")
}

/// The length of what may stand right before a text's quote: `$'...'`, a
/// shell's, and `b'...'`, Python's.
fn string_lead(value: &[u8]) -> usize {
    usize::from(matches!(value, [b'$', ..] | [b'b', b'"' | b'\'' | b'\\', ..]))
}

/// What an `Authorization` gives ([`bearer`]).
enum Bearer {
    /// No token, whatever comes after it.
    None,
    /// None yet: all there is may still be the start of one.
    Begun,
    /// One, and where it is; `open`: it may go on in what comes after it.
    Token { start: usize, end: usize, open: bool },
}

/// What the `Authorization` named at `at` gives: a bearer's token, given as
/// any of [`NAMES`] is, its scheme before it (`Bearer ...`, `FlyV1 ...`, or
/// both, as a Fly.io token is often sent), and only where it reads as one
/// ([`opaque`]). A variable, a placeholder, a plain word and a sentence
/// (`Authorization: Bearer token required`) are none, nor is any other scheme.
///
/// Read as bytes, as what was printed may be cut inside a character.
fn bearer(text: &[u8], at: usize) -> Bearer {
    let before = &text[..at];
    let mut i = at + AUTHORIZATION.len();
    if !starts_a_name(before) || before.ends_with(b"${") || text.get(i).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return Bearer::None;
    }
    i += colours(&text[i..]);
    let quoted = quote(&text[i..]).map_or(0, |(len, _)| len);
    i += quoted;
    i += gap(&text[i..]).0;
    if only_begun(&text[i..]) {
        return Bearer::Begun;
    }
    // In quotes, it may be a call's, or one of a list of both.
    let gives = || GIVES.into_iter().chain((quoted > 0).then_some(&b","[..]));
    match gives().find(|gives| starts_ci(&text[i..], gives)) {
        Some(gives) => i += gives.len(),
        None if gives().any(|gives| starts_ci(gives, &text[i..])) => return Bearer::Begun,
        None => return Bearer::None,
    }
    i += gap(&text[i..]).0;
    let lead = string_lead(&text[i..]);
    if only_begun(&text[i + lead..]) {
        return Bearer::Begun;
    }
    if let Some((open, _)) = quote(&text[i + lead..]) {
        i += lead + open;
        i += gap(&text[i..]).0;
    }
    let mut schemed = false;
    loop {
        let rest = &text[i..];
        if only_begun(rest) || SCHEMES.iter().any(|scheme| starts_ci(scheme, rest)) {
            return Bearer::Begun;
        }
        let Some(scheme) = SCHEMES.iter().find(|scheme| starts_ci(rest, scheme)) else { break };
        let (gap, blank) = gap(&rest[scheme.len()..]);
        if only_begun(&rest[scheme.len() + gap..]) {
            return Bearer::Begun;
        }
        // Letters a token starts with.
        if !blank {
            break;
        }
        i += scheme.len() + gap;
        schemed = true;
    }
    if schemed { opaque(text, i) } else { Bearer::None }
}

/// The token `text` has from `start` on, if what is there reads as one: at
/// least [`BEARER_LEAST`] of the characters RFC 6750 gives a token, letters
/// and digits or letters of both cases among them, not a path. With them go
/// those that part a longer one (`v1:...`, `12|...`), a character written as
/// an escape, which counts as the one it stands for, and, once it reads as
/// one, its other parts after a comma (`fm2_A,fm2_B`). It ends before
/// anything else: a blank, a quote, a bracket.
fn opaque(text: &[u8], start: usize) -> Bearer {
    let (mut at, mut end) = (start, start);
    let (mut long, mut lower, mut upper, mut digit) = (0, false, false, false);
    let mut open = true;
    while at < text.len() {
        let colour = colours(&text[at..]);
        if colour > 0 {
            at += colour;
            continue;
        }
        let rest = &text[at..];
        if only_begun(rest) {
            break;
        }
        let reads = long >= BEARER_LEAST && ((lower && upper) || (digit && (lower || upper)));
        let (said, next) = match rest {
            [b'\\', ..] => match stands_for(text, at) {
                Some((c, next)) => (c, next),
                // One cut short.
                None if escape_cut(rest) => break,
                None => ('\\', at),
            },
            [b'%', hex @ ..] if long > 0 => match hex {
                [a, b, ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => (char::from(hex_digit(*a) << 4 | hex_digit(*b)), at + 3),
                [] => break,
                [a] if a.is_ascii_hexdigit() => break,
                _ => ('~', at + 1),
            },
            [b, ..] => (char::from(*b), at + 1),
            [] => break,
        };
        match said {
            'a'..='z' => lower = true,
            'A'..='Z' => upper = true,
            '0'..='9' => digit = true,
            '-' | '.' | '_' | '~' | '+' | '=' => {}
            '/' if long > 0 => {}
            // None of it unless more of it follows.
            ':' | '|' if long > 0 => {
                at = next;
                continue;
            }
            ',' if reads => {
                at = next;
                continue;
            }
            _ => {
                open = false;
                break;
            }
        }
        long += 1;
        (at, end) = (next, next);
    }
    if long >= BEARER_LEAST && ((lower && upper) || (digit && (lower || upper))) {
        Bearer::Token { start, end, open }
    } else if open {
        Bearer::Begun
    } else {
        Bearer::None
    }
}

fn hex_digit(b: u8) -> u8 {
    char::from(b).to_digit(16).map_or(0, |digit| digit as u8)
}

/// Whether `rest`, all there is, is nothing, or only the start of an escape
/// or of a colour code: what it is cannot be told yet.
fn only_begun(rest: &[u8]) -> bool {
    rest.iter().all(|b| *b == b'\\') || colour_begun(rest) == rest.len()
}

/// Whether `rest`, all there is, is a `\u` escape cut before its last digit.
fn escape_cut(rest: &[u8]) -> bool {
    let after = rest.iter().take_while(|b| **b == b'\\').count();
    matches!(rest[after..], [b'u', ref hex @ ..] if hex.len() < 4 && hex.iter().all(u8::is_ascii_hexdigit))
}

/// What the escape at `at` stands for, as JSON writes a token's own
/// characters, and where it ends: `\/` and `\u003d`, escaped however deep.
fn stands_for(bytes: &[u8], at: usize) -> Option<(char, usize)> {
    let after = at + bytes[at..].iter().take_while(|b| **b == b'\\').count();
    match bytes.get(after)? {
        b'/' => Some(('/', after + 1)),
        b'u' => {
            let hex = std::str::from_utf8(bytes.get(after + 1..after + 5)?).ok().filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))?;
            Some((char::from_u32(u32::from_str_radix(hex, 16).ok()?)?, after + 5))
        }
        _ => None,
    }
}

/// Where the value `body` starts with ends: at the `mark` that closes it,
/// itself escaped by `depth` backslashes (none in a plain string, one in a
/// string within a string, three in one within that), or else at the end of
/// its line. A `mark` with any other number before it is a part of the
/// value, as is all else a backslash escapes (`\/`, `\n`, `\u003d`); of more
/// than close it, the first are the value's own (`"a\\"`). The colours in it
/// are passed over, and those at its end are none of it.
fn quoted_value(body: &str, depth: usize, mark: u8) -> usize {
    let bytes = body.as_bytes();
    let (mut at, mut end) = (0, 0);
    while let Some(c) = body[at..].chars().next() {
        let colour = colours(&bytes[at..]);
        if colour > 0 {
            at += colour;
            continue;
        }
        if c.is_control() {
            break;
        }
        let escapes = bytes[at..].iter().take_while(|b| **b == b'\\').count();
        if bytes.get(at + escapes) == Some(&mark) {
            if escapes % (2 * depth + 2) == depth {
                if escapes > depth {
                    end = at + escapes - depth;
                }
                break;
            }
            at += escapes + 1;
        } else if escapes > 0 {
            at += escapes;
        } else {
            at += c.len_utf8();
        }
        end = at;
    }
    end
}

/// Where the value `value` starts with, in no quotes of its own, ends: as a
/// preview's key does ([`key_at`]), but for the colours in it, and for what
/// JSON writes a token's own characters as (`\/`, `\u003d`).
fn plain_value(value: &str) -> usize {
    let bytes = value.as_bytes();
    let (mut at, mut end) = (0, 0);
    while let Some(c) = value[at..].chars().next() {
        let colour = colours(&bytes[at..]);
        if colour > 0 {
            at += colour;
            continue;
        }
        if c == '\\' {
            match stands_for(bytes, at) {
                Some((c, next)) if c.is_ascii_alphanumeric() || "-._~+/=".contains(c) => at = next,
                _ => break,
            }
        } else if c.is_control() || ends_a_key(value, at, c) {
            break;
        } else {
            at += c.len_utf8();
        }
        end = at;
    }
    end
}

/// Whether `c`, at `at` in `value`, ends a key in no quotes of its own.
fn ends_a_key(value: &str, at: usize, c: char) -> bool {
    matches!(c, '&' | '#' | '"' | '\'' | '`' | '<' | '>' | '\\' | ';' | ')' | '|') || c.is_whitespace() || (c == '%' && matches!(value.as_bytes().get(at + 1..at + 3), Some(b"26" | b"23")))
}

/// The length of the quote `bytes` starts with, escaped however deep
/// (`"`, `\"`, `\\\"`), and which it is.
fn quote(bytes: &[u8]) -> Option<(usize, u8)> {
    let escapes = bytes.iter().take_while(|b| **b == b'\\').count();
    bytes.get(escapes).filter(|b| matches!(b, b'"' | b'\'')).map(|mark| (escapes + 1, *mark))
}

/// How many backslashes escape the quote that opens the value right after
/// `before`, its colours passed over; None where no quote does.
fn opened_by(mut before: &[u8]) -> Option<usize> {
    while ends_in_colour(before) {
        before = &before[..before.len() - last_colour(before)];
    }
    let (b'"' | b'\'', head) = before.split_last()? else { return None };
    Some(head.iter().rev().take_while(|b| **b == b'\\').count())
}

/// The length of the spaces, tabs and colour codes `bytes` starts with, and
/// whether any is a space or a tab.
fn gap(bytes: &[u8]) -> (usize, bool) {
    let (mut at, mut blank) = (0, false);
    loop {
        at += colours(&bytes[at..]);
        if !matches!(bytes.get(at), Some(b' ' | b'\t')) {
            return (at, blank);
        }
        at += 1;
        blank = true;
    }
}

/// The length of the colour codes ([`ends_in_colour`]) `bytes` starts with.
fn colours(bytes: &[u8]) -> usize {
    let mut at = 0;
    while bytes[at..].starts_with(b"\x1b[") {
        let code = at + 2 + bytes[at + 2..].iter().take_while(|b| b.is_ascii_digit() || matches!(b, b';' | b':')).count();
        if !matches!(bytes.get(code), Some(b'm' | b'K')) {
            break;
        }
        at = code + 1;
    }
    at
}

/// Every JWT that is a sandbox's own token ([`is_box_token`]), and no other.
fn box_jwts(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let run = |from: usize| from + bytes[from..].iter().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')).count();
    each(|from| {
        let mut at = from;
        loop {
            at += bytes[at..].windows(JWT_PART.len()).position(|w| w == JWT_PART)?;
            // One that starts later in the same run has the same parts after
            // it, so the run is read once, however many are in it.
            let head = run(at);
            let claims = head + 1;
            if bytes.get(head) != Some(&b'.') || !bytes[claims..].starts_with(JWT_PART) {
                at = head;
                continue;
            }
            let signature = run(claims) + 1;
            if bytes.get(signature - 1) == Some(&b'.') && run(signature) > signature && is_box_token(&bytes[claims..signature - 1]) {
                return Some((at, run(signature)));
            }
            at = claims;
        }
    })
}

/// Whether `claims`, a JWT's middle part, says it is the token of one
/// boat.dev sandbox: its `type` is `box-scoped`, or its `scope` is `host`
/// and it names a sandbox (`bx_...`). A program's own JWT says neither.
fn is_box_token(claims: &[u8]) -> bool {
    let Some(serde_json::Value::Object(claims)) = base64url(claims).and_then(|json| serde_json::from_slice(&json).ok()) else { return false };
    let says = |claim: &str, what: &str| claims.get(claim).and_then(serde_json::Value::as_str) == Some(what);
    let a_box = |said: &str| said.strip_prefix("bx_").is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()));
    says("type", "box-scoped") || (says("scope", "host") && claims.values().filter_map(serde_json::Value::as_str).any(a_box))
}

/// What `text`, base64url with no padding, holds.
fn base64url(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    let (mut held, mut bits) = (0u32, 0u32);
    for b in text {
        let six = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        held = (held << 6) | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// How much of `text`, the start of something still being printed, is cut
/// ([`redact`]) as it would be with whatever comes after it: a key may
/// still be on its way from there on, so what follows waits. All of it, but
/// where its last word (its last line, for one of [`NAMES`]) holds what
/// stands before a key, or ends in a part of it. After an `Authorization` it
/// waits only while a bearer's token may still be on its way, so a question
/// that names one is shown as it is asked.
///
/// Read as bytes, as what was printed may be cut inside a character.
pub fn settled(text: &[u8]) -> usize {
    let line = text.iter().rposition(|b| matches!(b, b'\n' | b'\r')).map_or(0, |at| at + 1);
    let word = |end: usize| text[line..end].iter().rposition(u8::is_ascii_whitespace).map_or(line, |at| line + at + 1);
    let named = NAMES.iter().filter_map(|name| find_ci(&text[line..], name)).min();
    let bearers: Vec<(usize, Bearer)> = (line..text.len()).filter(|at| starts_ci(&text[*at..], AUTHORIZATION)).map(|at| (at, bearer(text, at))).collect();
    let authorized = bearers.iter().find(|(_, given)| matches!(given, Bearer::Begun | Bearer::Token { open: true, .. })).map(|(at, _)| at - line);
    // What waits may have a token in it that is told by what stands in a word
    // before (`Bearer <token>","url":"https:`): that waits with it.
    let with_its_name = |mut from: usize| {
        while let Some((at, _)) = bearers.iter().find(|(at, given)| *at < from && matches!(given, Bearer::Token { end, .. } if *end > from)) {
            from = word(*at);
        }
        from
    };
    if let Some(at) = named.into_iter().chain(authorized).min() {
        return with_its_name(word(line + at));
    }
    let start = word(text.len());
    let last = &text[start..];
    let holds = [&b"_token"[..], b"%5ftoken"].iter().any(|mark| find_ci(last, mark).is_some());
    // A download link's `/d/`, whole or cut short, however its slashes are
    // written.
    let link = || {
        (0..last.len()).any(|at| {
            slash(&last[at..]).is_some_and(|len| match &last[at + len..] {
                [] | [b'd'] => true,
                [b'd', rest @ ..] => slash(rest).is_some(),
                _ => false,
            })
        })
    };
    let jwt = last.windows(JWT_PART.len()).any(|w| w == JWT_PART);
    // An address whose user part may still end in an `@`, or one cut inside
    // its `://`.
    let address = || {
        if last.ends_with(b":") || last.ends_with(b":/") {
            return true;
        }
        let mut from = 0;
        while let Some(at) = find_ci(&last[from..], b"://") {
            from += at + 3;
            let slashes = last[from..].iter().take_while(|b| **b == b'/').count();
            if !last[from + slashes..].iter().any(|b| matches!(b, b'/' | b'?' | b'#')) {
                return true;
            }
        }
        false
    };
    // Cut inside a mark, however little of it came: what is shown is not
    // read again once the hub restarts, so its rest would stand for nothing.
    let begins = |mark: &[u8]| (1..mark.len()).any(|n| ends_ci(last, &mark[..n]) && starts_a_name(&last[..last.len() - n]));
    let begun = || {
        NAMES.iter().chain([&AUTHORIZATION, &&b"_token"[..], &&b"%5ftoken"[..]]).any(|mark| begins(mark))
            || escape_begun(last)
            // What a call's first name is told by ([`in_a_call`]).
            || last.ends_with(b"(")
            || last.ends_with(b"(b")
            || in_a_call(last)
            || (1..JWT_PART.len()).any(|n| last.ends_with(&JWT_PART[..n]) && starts_a_name(&last[..last.len() - n]))
    };
    if holds || jwt || address() || link() || begun() {
        with_its_name(start)
    } else {
        text.len()
    }
}

/// Whether `bytes` ends inside an escape a name may start after
/// ([`starts_a_name`]): the rest of it alone would read as a letter or a
/// digit of a longer name.
fn escape_begun(bytes: &[u8]) -> bool {
    let cut = |lead: &[u8], digits: usize| {
        (0..digits).any(|n| bytes.len() >= n && bytes[bytes.len() - n..].iter().all(u8::is_ascii_hexdigit) && bytes[..bytes.len() - n].ends_with(lead))
    };
    bytes.ends_with(b"\\") || colour_begun(bytes) > 0 || cut(b"%", 2) || cut(b"\\x", 2) || cut(b"\\u", 4)
}

/// The length of the colour code `bytes` is cut inside of, if it is.
fn colour_begun(bytes: &[u8]) -> usize {
    let numbers = bytes.iter().rev().take_while(|b| b.is_ascii_digit() || matches!(b, b';' | b':')).count();
    if bytes[..bytes.len() - numbers].ends_with(b"\x1b[") {
        numbers + 2
    } else {
        usize::from(bytes.ends_with(b"\x1b"))
    }
}

/// `text` cut ([`redact_with`]) as what follows `before`, the end of what
/// was shown already (cut itself): a mark that starts there and ends in
/// `text` is seen whole, and so is a longer name that only ends as one does.
pub fn redact_after<H: AsRef<[u8]>>(before: &str, text: &str, hidden: &[H]) -> String {
    said_after(before, text, hidden, false)
}

/// As [`redact_after`], for a `text` that is let go of before all of it
/// came: a key whose value has begun at its end, though it may not be told
/// for one yet (half of a password, with no `@` after it), is cut too. One
/// only named so far is not, nor is an address that is just a host's.
pub fn redact_unfinished<H: AsRef<[u8]>>(before: &str, text: &str, hidden: &[H]) -> String {
    said_after(before, text, hidden, true)
}

fn said_after<H: AsRef<[u8]>>(before: &str, text: &str, hidden: &[H], unfinished: bool) -> String {
    let both = format!("{before}{text}");
    let mut marked = Marked::of(&both);
    marked.cut_keys();
    let mut found = exactly(&both, hidden);
    if unfinished {
        found.extend(begun(&both).map(|at| (at, both.len())));
    }
    if !found.is_empty() {
        marked.cut_whole(found);
        // What only reads as a key once those are gone (a `/` in a password).
        marked.cut_keys();
    }
    marked.said_from(before.len())
}

/// Letters and digits enough for any key to be told by: put where one may go
/// on. Of every kind a bearer's token is told by ([`opaque`]), and the first
/// of them no hex digit, so they finish no escape.
const MORE: &str = "xX0xX0xX0xX0xX0xX0xX0xX0";

/// The length of the end of `bytes` past the backslashes of a `\u` escape it
/// is cut inside of, if it is: its `u` and the digits that came.
fn escape_begun_past(bytes: &[u8]) -> usize {
    let digits = bytes.iter().rev().take(4).take_while(|b| b.is_ascii_hexdigit()).count();
    if digits < 4 && bytes[..bytes.len() - digits].ends_with(b"\\u") { digits + 1 } else { 0 }
}

/// The key that `text` ends inside of, `more` coming next: what a colour
/// code or an escape it is cut inside of will stand for is not known yet, so
/// it is left out, however long: where the key ends is said as if it were
/// there, `more` right after `text`.
fn reaches(text: &str, more: &str) -> Option<Cut> {
    let whole = &text[..text.len() - colour_begun(text.as_bytes())];
    let whole = whole[..whole.len() - escape_begun_past(whole.as_bytes())].trim_end_matches('\\');
    let cut = cuts(&format!("{whole}{more}")).into_iter().find(|cut| cut.start < whole.len() && cut.end >= whole.len())?;
    Some(Cut { end: cut.end + (text.len() - whole.len()), ..cut })
}

/// Where a key whose value has begun by the end of `text` starts, told by
/// what would make it one ([`redact_unfinished`]).
fn begun(text: &str) -> Option<usize> {
    let goes_on = ["", "\"", "'", "\\\""].into_iter().filter_map(|close| reaches(text, &format!("{MORE}{close}")).filter(|cut| cut.end > text.len()).map(|cut| cut.start));
    let user = reaches(text, "@").filter(|cut| cut.said == USER && !is_host(&text[cut.start..])).map(|cut| cut.start);
    // A JWT says what it is only once it is whole.
    let bytes = text.as_bytes();
    let run = bytes.len() - bytes.iter().rev().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')).count();
    let jwt = bytes[run..].windows(JWT_PART.len()).position(|w| w == JWT_PART).map(|at| run + at);
    goes_on.chain(user).chain(jwt).min()
}

/// Whether `said`, all that came of an address past its `://`, is a host as
/// it is written out, with a port or none (`localhost:3000`, `10.0.0.1`,
/// `docs.example.com`), rather than a user name or a token.
fn is_host(said: &str) -> bool {
    let (host, port) = said.split_once(':').unwrap_or((said, ""));
    let labels: Vec<&str> = host.split('.').collect();
    let named = labels.iter().all(|label| !label.is_empty() && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
    let last = labels[labels.len() - 1];
    let ends_as_one = (labels.len() > 1 && last.len() > 1 && last.bytes().all(|b| b.is_ascii_lowercase())) || (labels.len() == 4 && labels.iter().all(|label| label.parse::<u8>().is_ok()));
    port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) && (host == "localhost" || (named && ends_as_one))
}

/// A key cut before all of it came: what tells where it ends, never any of
/// the key.
#[derive(Clone, Debug)]
pub struct OpenKey {
    /// What stands before its value, some letters in the value's place, and
    /// the escape or the colour code it was cut inside of.
    so_far: String,
}

impl OpenKey {
    /// How much of what stands before a value is kept.
    const LEAD: usize = 64;

    /// The key `text` ends inside of, if it does.
    pub fn at_end(text: &str) -> Option<OpenKey> {
        let inside = |text: &str| reaches(text, MORE).filter(|cut| cut.end > text.len());
        let start = inside(text)?.start;
        let mut from = start.saturating_sub(OpenKey::LEAD);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        let bytes = text.as_bytes();
        let code = bytes.len() - colour_begun(bytes);
        let past = code - escape_begun_past(&bytes[..code]);
        let escapes = bytes[start.min(past)..past].iter().rev().take_while(|b| **b == b'\\').count();
        // As many as tell the same, however many came: a quote is told by
        // what is left of them past whole turns ([`quoted_value`]), and with
        // none around the value one tells as much as more.
        let turn = opened_by(&bytes[from..start]).map_or(1, |depth| 2 * depth + 2);
        let kept = if escapes == 0 { 0 } else { (escapes - 1) % turn + 1 };
        // Of a colour code, that one has begun: its numbers tell nothing.
        let so_far = format!("{}{MORE}{}", &text[from..start], &text[past - kept..bytes.len().min(code + 2)]);
        Some(if inside(&so_far).is_some() { OpenKey { so_far } } else { OpenKey::unnamed() })
    }

    /// One nothing is known of: it ends where a key in no quotes does.
    fn unnamed() -> OpenKey {
        OpenKey { so_far: format!("_token={MORE}") }
    }

    /// The key that `shown`, the end of what was shown (cut itself), may
    /// still be inside of: where it ends in a cut. None for the user part of
    /// an address, which is told by its `@`, given what was shown before it.
    pub fn after(shown: &str) -> Option<OpenKey> {
        let before = shown.strip_suffix(HIDDEN)?;
        let begun = format!("{before}{MORE}");
        if reaches(&begun, "@").is_some_and(|cut| cut.said == USER) {
            return None;
        }
        Some(OpenKey::at_end(&begun).unwrap_or_else(OpenKey::unnamed))
    }

    /// How much of `more`, what comes next, is still the key: none, where
    /// all of it is and the key goes on.
    pub fn ends_in(&mut self, more: &str) -> Option<usize> {
        if more.is_empty() {
            return None;
        }
        let known = self.so_far.len();
        let text = format!("{}{more}", self.so_far);
        if reaches(&text, MORE).is_some_and(|cut| cut.start < known && cut.end > text.len()) {
            *self = OpenKey::at_end(&text).unwrap_or_else(OpenKey::unnamed);
            return None;
        }
        Some(cuts(&text).iter().rev().find(|cut| cut.start < known).map_or(0, |cut| cut.end.saturating_sub(known)))
    }
}

/// The token of every `/d/<hub_id>/<token>`, its slashes plain,
/// percent-encoded (`%2F`) or JSON-escaped (`\/`).
fn link_tokens(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    each(|from| (from..bytes.len()).filter(|&i| matches!(bytes[i], b'/' | b'%' | b'\\')).find_map(|i| link_token_at(bytes, i)))
}

/// Where the token of the download link whose `/d/` starts at `at` is.
fn link_token_at(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let d = at + slash(&bytes[at..])?;
    if bytes.get(d) != Some(&b'd') {
        return None;
    }
    let hub = d + 1 + slash(&bytes[d + 1..])?;
    let id = bytes.get(hub..hub + HUB_ID_LEN)?;
    if !id.iter().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(b)) {
        return None;
    }
    let start = hub + HUB_ID_LEN + slash(&bytes[hub + HUB_ID_LEN..])?;
    let run = bytes[start..].iter().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')).count();
    (run >= LINK_TOKEN_LEAST).then_some((start, start + run))
}

/// The length of the slash `bytes` starts with, if it does.
fn slash(bytes: &[u8]) -> Option<usize> {
    [&b"/"[..], b"\\/", b"%2f"].into_iter().find(|slash| starts_ci(bytes, slash)).map(<[u8]>::len)
}

fn starts_ci(bytes: &[u8], what: &[u8]) -> bool {
    bytes.get(..what.len()).is_some_and(|head| head.eq_ignore_ascii_case(what))
}

fn ends_ci(bytes: &[u8], what: &[u8]) -> bool {
    bytes.len() >= what.len() && bytes[bytes.len() - what.len()..].eq_ignore_ascii_case(what)
}

fn find_ci(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w.eq_ignore_ascii_case(what))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUB: &str = "abcdefghijklmnopqrstuvwxyz234567";
    const TOKEN: &str = "Q2FyZHNBcmVQdWJsaWNMaW5rAAAA-_BBBBCCCCDDDDEE";

    /// Every text a key is written out in, and what it is said as.
    #[test]
    fn a_previews_key_is_cut_wherever_it_is_written_out() {
        for (text, said) in [
            ("curl https://host:7443/f?_token=abc123&x=1", "curl https://host:7443/f?_token=[redacted]&x=1"),
            (r#"Q="_token=abc123"; curl "$U?$Q""#, r#"Q="_token=[redacted]"; curl "$U?$Q""#),
            ("Q='_token=abc123' curl x", "Q='_token=[redacted]' curl x"),
            ("curl https://h/?a=1&_TOKEN=Abc#top", "curl https://h/?a=1&_TOKEN=[redacted]#top"),
            ("next=https%3A%2F%2Fa%3F_token%3Ds3cr3t%26x%3D1", "next=https%3A%2F%2Fa%3F_token%3D[redacted]%26x%3D1"),
            ("u=%5Ftoken%3Dabc%23top and %5ftoken=def", "u=%5Ftoken%3D[redacted]%23top and %5ftoken=[redacted]"),
            ("x=https://h?_token=a.b-c_d;echo", "x=https://h?_token=[redacted];echo"),
            ("$(curl https://h?_token=abc)", "$(curl https://h?_token=[redacted])"),
            ("[it](https://h?_token=abc) now", "[it](https://h?_token=[redacted]) now"),
            ("curl h?_token=abc|jq .", "curl h?_token=[redacted]|jq ."),
            ("a?_token=one\nb?_token=two\tc", "a?_token=[redacted]\nb?_token=[redacted]\tc"),
            ("a?_token=%2Babc&b", "a?_token=[redacted]&b"),
            ("é _token=x é", "é _token=[redacted] é"),
            (r#"{"url":"https://h?_token=abc\u0026x=1"}"#, r#"{"url":"https://h?_token=[redacted]\u0026x=1"}"#),
            // In quotes of its own.
            (r#"_token="abc12345" run"#, r#"_token="[redacted]" run"#),
            ("_token='abc12345' run", "_token='[redacted]' run"),
            (r#"bash -c "_token=\"abc12345\" run""#, r#"bash -c "_token=\"[redacted]\" run""#),
            ("_token=$'abc12345' run", "_token=$'[redacted]' run"),
            // At the start, and after each thing a name may start after.
            ("_token=abc", "_token=[redacted]"),
            ("https%3a%2f%2fh%3f%5ftoken%3dabc", "https%3a%2f%2fh%3f%5ftoken%3d[redacted]"),
            ("x%3D1%26_token%3Dabc%26y", "x%3D1%26_token%3D[redacted]%26y"),
            ("%22_token%3Dabc %27_token=abc %20_token=abc %3b_token=abc", "%22_token%3D[redacted] %27_token=[redacted] %20_token=[redacted] %3b_token=[redacted]"),
            (r#"{"u":"https://h?x=1\u0026_token=abc"}"#, r#"{"u":"https://h?x=1\u0026_token=[redacted]"}"#),
            (r"'x=1\x26_token=abc' 'a\n_token=abc'", r"'x=1\x26_token=[redacted]' 'a\n_token=[redacted]'"),
            ("é_token=abc -_token=abc", "é_token=[redacted] -_token=[redacted]"),
            // In colour.
            ("\x1b[1m_token=abc", "\x1b[1m_token=[redacted]"),
            ("\x1b[m_token=abc \x1b[1;38:5:9m_token=abc", "\x1b[m_token=[redacted] \x1b[1;38:5:9m_token=[redacted]"),
            // As HTTPie and xh take a query parameter.
            ("http https://h _token==abcdef0123456789 x==1", "http https://h _token==[redacted] x==1"),
        ] {
            assert_eq!(redact(text), said, "{text}");
            assert_eq!(redact(said), said, "cut again: {text}");
        }
    }

    #[test]
    fn a_download_links_token_is_cut_and_the_rest_kept() {
        for (text, said) in [
            (format!("curl -O https://relay.example/d/{HUB}/{TOKEN}/App%20One.ipa"), format!("curl -O https://relay.example/d/{HUB}/[redacted]/App%20One.ipa")),
            (format!("curl 'https://relay.example/d/{HUB}/{TOKEN}' -o a"), format!("curl 'https://relay.example/d/{HUB}/[redacted]' -o a")),
            (format!("P=/d/{HUB}/{TOKEN}"), format!("P=/d/{HUB}/[redacted]")),
            (format!("u=https%3A%2F%2Fr%2Fd%2F{HUB}%2f{TOKEN}%2Fa.zip"), format!("u=https%3A%2F%2Fr%2Fd%2F{HUB}%2f[redacted]%2Fa.zip")),
            (format!(r#"{{"u":"https:\/\/r\/d\/{HUB}\/{TOKEN}\/a.zip"}}"#), format!(r#"{{"u":"https:\/\/r\/d\/{HUB}\/[redacted]\/a.zip"}}"#)),
            // The shortest and longest tokens the relay serves, and two links.
            (format!("/d/{HUB}/{} /d/{HUB}/{}", "a".repeat(16), "b".repeat(128)), format!("/d/{HUB}/[redacted] /d/{HUB}/[redacted]")),
            // Both kinds, and a user part, in one line.
            (format!("curl https://u:pw@h/?_token=abc https://r/d/{HUB}/{TOKEN}"), format!("curl https://***@h/?_token=[redacted] https://r/d/{HUB}/[redacted]")),
        ] {
            assert_eq!(redact(&text), said, "{text}");
            assert_eq!(redact(&said), said, "cut again: {text}");
        }
    }

    /// No secret of the job's own.
    const NONE: &[&str] = &[];

    fn base64url_of(text: &str) -> String {
        const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        text.as_bytes()
            .chunks(3)
            .flat_map(|three| {
                let held = three.iter().fold(0u32, |held, b| (held << 8) | u32::from(*b)) << (8 * (3 - three.len()));
                (0..=three.len()).map(move |n| char::from(DIGITS[(held >> (18 - 6 * n) & 63) as usize]))
            })
            .collect()
    }

    /// A JWT that says `claims`, its signature made up.
    fn jwt(claims: &str) -> String {
        format!("{}.{}.c2lnbmF0dXJl-_x", base64url_of(r#"{"alg":"HS256","typ":"JWT"}"#), base64url_of(claims))
    }

    fn box_jwt() -> String {
        jwt(r#"{"sub":"bx_0example","type":"box-scoped","scope":"host","exp":1800000000}"#)
    }

    /// Every way a sandbox's own token is given its name, and what it is
    /// said as: a token of any kind, not only a JWT.
    #[test]
    fn a_sandboxs_own_token_is_cut_by_its_name_however_it_is_given() {
        for token in ["abc123", "asc_live-0123.ABC~def+/=", &box_jwt()] {
            for (before, after) in [
                ("ASCII_TOKEN=", ""),
                ("ASCII_TOKEN=", "\nHOME=/root"),
                ("PATH=/bin\nASCII_TOKEN=", "\r\nHOME=/root"),
                ("ascii_token=", " x"),
                ("export ASCII_TOKEN=", "; env"),
                ("declare -x ASCII_TOKEN=\"", "\""),
                ("export ASCII_TOKEN='", "' && env"),
                ("ASCII_TOKEN=$'", "' env"),
                ("a\0ASCII_TOKEN=", "\0HOME=/root"),
                // An environment said in a query, or in a text of its own.
                ("https://h/?ASCII_TOKEN=", "&x=1"),
                ("e=%26ASCII_TOKEN%3D", "%26x%3D1"),
                (r#"{"env":"A=1\nASCII_TOKEN="#, r#"\nHOME=/root"}"#),
                // JSON, plain, spaced, in a text of its own, and in one in that.
                (r#"{"ASCII_TOKEN":""#, r#"","HOME":"/root"}"#),
                (r#"  "ASCII_TOKEN": ""#, r#"","#),
                (r#""{\"ASCII_TOKEN\":\""#, r#"\",\"HOME\":\"/root\"}""#),
                (r#"\\\"ASCII_TOKEN\\\": \\\""#, r#"\\\"}"#),
                (r#"{"v":"ASCII_TOKEN\u003d"#, r#""}"#),
                // YAML, a header, a program's own source.
                ("ASCII_TOKEN: ", ""),
                ("ASCII_TOKEN: \"", "\""),
                ("  - ASCII_TOKEN: '", "'"),
                ("{'ASCII_TOKEN': '", "', 'HOME': '/root'}"),
                ("ASCII_TOKEN = \"", "\""),
                ("ASCII_TOKEN := ", " x"),
                ("[ASCII_TOKEN] => x \"ASCII_TOKEN\" => \"", "\""),
                ("{ ASCII_TOKEN: ", ", HOME }"),
                // In colour, as `grep --color` says it.
                ("\x1b[1mASCII_TOKEN=", ""),
                ("\x1b[01;31m\x1b[KASCII_TOKEN\x1b[m\x1b[K=", "\n"),
                ("\x1b[32mASCII_TOKEN\x1b[0m: \x1b[33m", "\x1b[0m"),
                ("\x1b[34;1m\"ASCII_TOKEN\"\x1b[0m\x1b[1;39m:\x1b[0m \x1b[0;32m\"", "\"\x1b[0m"),
                ("MY_ASCII_TOKEN=", ""),
                // Cut short, with no quote to close it.
                ("\"ASCII_TOKEN\": \"", ""),
            ] {
                let (text, said) = (format!("{before}{token}{after}"), format!("{before}{HIDDEN}{after}"));
                assert_eq!(redact(&text), said, "{text}");
                assert_eq!(redact(&said), said, "cut again: {text}");
            }
        }
        // More than one, and a value in quotes with what no token has in it.
        assert_eq!(redact("ASCII_TOKEN=a ASCII_TOKEN=b"), "ASCII_TOKEN=[redacted] ASCII_TOKEN=[redacted]");
        assert_eq!(redact(r#"ASCII_TOKEN="a b\"c;d" x"#), r#"ASCII_TOKEN="[redacted]" x"#);
    }

    /// `grep --color` parts a value anywhere, in quotes or not: all of it is
    /// cut, and the colours around it kept.
    #[test]
    fn a_sandboxs_token_in_colours_is_cut_whole() {
        const ON: &str = "\x1b[01;31m\x1b[K";
        const OFF: &str = "\x1b[m\x1b[K";
        for (text, said) in [
            (format!("ASCII_TOKEN=\"{ON}opaque{OFF}\" x"), format!("ASCII_TOKEN=\"{ON}[redacted]{OFF}\" x")),
            (format!("ASCII_TOKEN=\"opa{ON}que{OFF}-t0ken\" x"), "ASCII_TOKEN=\"[redacted]\" x".into()),
            (format!("ASCII_TOKEN='opa{ON}que{OFF}' x"), format!("ASCII_TOKEN='[redacted]{OFF}' x")),
            (format!("ASCII_TOKEN=opa{ON}que{OFF}-t0ken x"), "ASCII_TOKEN=[redacted] x".into()),
            (format!("ASCII_TOKEN={ON}opa{OFF}que{ON}\ny"), format!("ASCII_TOKEN={ON}[redacted]{ON}\ny")),
            (format!("{{\"ASCII_TOKEN\": \"{ON}opa{OFF}que\", \"x\": 1}}"), format!("{{\"ASCII_TOKEN\": \"{ON}[redacted]\", \"x\": 1}}")),
            (format!("{{ASCII_TOKEN: opaque{OFF}, x}}"), format!("{{ASCII_TOKEN: [redacted]{OFF}, x}}")),
            (format!(r#"{{\"ASCII_TOKEN\":\"opa{ON}que{OFF}\"}}"#), format!(r#"{{\"ASCII_TOKEN\":\"[redacted]{OFF}\"}}"#)),
            // A variable, coloured, is none still.
            (format!("ASCII_TOKEN=\"{ON}$X{OFF}\""), format!("ASCII_TOKEN=\"{ON}$X{OFF}\"")),
        ] {
            assert_eq!(redact(&text), said, "{text:?}");
            assert_eq!(redact(&said), said, "cut again: {text:?}");
        }
    }

    /// In a string within a string, only the quote that closes the value at
    /// its own depth ends it: no escape in it does.
    #[test]
    fn a_sandboxs_token_ends_only_at_the_quote_that_closes_it() {
        for (text, said) in [
            (r#"{\"ASCII_TOKEN\":\"abc\/def\",\"x\":1}"#, r#"{\"ASCII_TOKEN\":\"[redacted]\",\"x\":1}"#),
            (r#"{\"ASCII_TOKEN\":\"abc\\ndef\"}"#, r#"{\"ASCII_TOKEN\":\"[redacted]\"}"#),
            (r#"{\"ASCII_TOKEN\":\"abc\u003ddef\"}"#, r#"{\"ASCII_TOKEN\":\"[redacted]\"}"#),
            (r#"{\"ASCII_TOKEN\":\"abc\\\"def\"}"#, r#"{\"ASCII_TOKEN\":\"[redacted]\"}"#),
            (r#"{\"ASCII_TOKEN\":\"abc\\\\\",\"x\":1}"#, r#"{\"ASCII_TOKEN\":\"[redacted]\",\"x\":1}"#),
            (r#"\\\"ASCII_TOKEN\\\":\\\"abc\\/d\\\\\\\"ef\\\"}"#, r#"\\\"ASCII_TOKEN\\\":\\\"[redacted]\\\"}"#),
            (r#""ASCII_TOKEN":"abc\/d\"e'f\\","x""#, r#""ASCII_TOKEN":"[redacted]","x""#),
            (r#"{\"ASCII_TOKEN\":\"\",\"x\":\"y\"}"#, r#"{\"ASCII_TOKEN\":\"\",\"x\":\"y\"}"#),
            // In no quotes of its own, within JSON.
            (r#"{"env":"ASCII_TOKEN=abc\/def\u003d\u003d\nHOME=/root"}"#, r#"{"env":"ASCII_TOKEN=[redacted]\nHOME=/root"}"#),
            (r#"{"q":"ASCII_TOKEN=abc\u0026x=1"}"#, r#"{"q":"ASCII_TOKEN=[redacted]\u0026x=1"}"#),
        ] {
            assert_eq!(redact(text), said, "{text}");
            assert_eq!(redact(said), said, "cut again: {text}");
        }
    }

    /// A job's own secret and a key that share any of their letters: both
    /// are cut whole, whichever begins in the other.
    #[test]
    fn a_secret_and_a_key_that_overlap_are_both_cut_whole() {
        let token = box_jwt();
        let jwt_line = format!("a {token} b");
        for (text, hidden, said) in [
            ("ASCII_TOKEN=k3y-rest x", vec!["k3y"], "ASCII_TOKEN=[redacted] x"),
            ("https://h/f?_token=k3y-0&x=1", vec!["k3y"], "https://h/f?_token=[redacted]&x=1"),
            ("https://h/f?_token=a-k3y&x=1", vec!["k3y&x"], "https://h/f?_token=[redacted]=1"),
            // The secret takes in the key's name, or some of it.
            ("PATH=/bin\nASCII_TOKEN=opaque\nx", vec!["PATH=/bin\nASCII"], "[redacted]_TOKEN=[redacted]\nx"),
            ("ASCII_TOKEN=opaque x", vec!["TOKEN"], "ASCII_[redacted]=[redacted] x"),
            (jwt_line.as_str(), vec![&token[..6]], "a [redacted] b"),
            (jwt_line.as_str(), vec!["a eyJ"], "[redacted] b"),
            // One of more than a line that begins in the value.
            ("ASCII_TOKEN=opaque\nline2 x", vec!["que\nline2"], "ASCII_TOKEN=[redacted] x"),
            ("ASCII_TOKEN=opaque\nline2 x", vec!["opaque\nline2"], "ASCII_TOKEN=[redacted] x"),
            // Within an address's user part, or what hides its `@`.
            ("https://bot:pa55@h/r", vec!["pa55"], "https://***@h/r"),
            ("https://bot:p/w@h/r", vec!["p/w"], "https://***@h/r"),
            // Two secrets that cross, and two that touch.
            ("x abcdef y", vec!["abcd", "cdef"], "x [redacted] y"),
            ("x abcabc y", vec!["abc", ""], "x [redacted][redacted] y"),
            ("none here", vec!["k3y"], "none here"),
        ] {
            assert_eq!(redact_with(text, &hidden), said, "{text} {hidden:?}");
            assert_eq!(redact(said), said, "cut again: {text}");
        }
    }

    /// Each cut says where it is in the text as it was.
    #[test]
    fn each_cut_is_where_its_key_is() {
        let text = format!("é _token=one {} https://u:p@h/?_token=two /d/{HUB}/{TOKEN} _token=https://u:p@h/_token=x", "y".repeat(100));
        let cut = cuts(&text);
        let keys: Vec<(&str, &str)> = cut.iter().map(|cut| (&text[cut.start..cut.end], cut.said)).collect();
        assert_eq!(keys, [("one", HIDDEN), ("u:p", "***"), ("two", HIDDEN), (TOKEN, HIDDEN), ("https://u:p@h/_token=x", HIDDEN)]);
        assert!(cuts("none").is_empty());
    }

    /// What is let go of unfinished shows no part of a value begun, and all
    /// else.
    #[test]
    fn what_is_let_go_of_unfinished_shows_no_part_of_a_key() {
        let link = format!("/d/{HUB}/{}", &TOKEN[..5]);
        for (text, said) in [
            ("Serving on http://localhost:3000", "Serving on http://localhost:3000"),
            ("at http://127.0.0.1:80", "at http://127.0.0.1:80"),
            ("at https://docs.example.com", "at https://docs.example.com"),
            ("go https:", "go https:"),
            ("go https://", "go https://"),
            ("x ASCII_TOK", "x ASCII_TOK"),
            ("x ASCII_TOKEN=", "x ASCII_TOKEN="),
            ("h?_tok", "h?_tok"),
            ("ssh://git", "ssh://git"),
            ("https://u:pa", "https://[redacted]"),
            ("https://ghp_abc", "https://[redacted]"),
            ("https://bot:123456", "https://[redacted]"),
            ("env ASCII_TOKEN=opaque-", "env ASCII_TOKEN=[redacted]"),
            ("ASCII_TOKEN=\"opa que\x1b[0", "ASCII_TOKEN=\"[redacted]"),
            ("h?_token=\"ab", "h?_token=\"[redacted]"),
            ("> Authorization: Bearer", "> Authorization: Bearer"),
            ("> Authorization: Bearer ab", "> Authorization: Bearer [redacted]"),
            ("X-Daytona-Preview-Token: ab", "X-Daytona-Preview-Token: [redacted]"),
            ("X-Daytona-Preview-Token: ab\\u00", "X-Daytona-Preview-Token: [redacted]"),
            ("h _token==abc", "h _token==[redacted]"),
            ("a eyJhbGci", "a [redacted]"),
            (link.as_str(), link.replace(&TOKEN[..5], HIDDEN).as_str()),
        ] {
            assert_eq!(redact_unfinished("", text, NONE), said, "{text}");
        }
        assert_eq!(redact_unfinished("https://", "u:pa", NONE), "[redacted]");
        // However many backslashes, or however long a colour code, end it.
        for ends in ["\\".repeat(23), "\\".repeat(24), "\\".repeat(500), "\x1b[38;2;255;255;255;48;2;10;10;10".to_owned()] {
            assert_eq!(redact_unfinished("", &format!("ASCII_TOKEN=\"opa que{ends}"), NONE), "ASCII_TOKEN=\"[redacted]", "{ends:?}");
        }
        assert_eq!(redact_unfinished("", "x secret ASCII_TOKEN=a", &["secret ASC"]), "x [redacted]II_TOKEN=[redacted]");
    }

    /// Where a key cut before its end does end, however little of it comes
    /// at a time.
    #[test]
    fn a_key_cut_before_its_end_is_followed_to_it() {
        for (begun, rest, left) in [
            ("ASCII_TOKEN=abc", "de,f}g, x", " x"),
            ("h?_token=abc", "de,f}g&x", "&x"),
            ("ASCII_TOKEN=\"abc", "d, e; f\\\" g\" x", "\" x"),
            ("{\\\"ASCII_TOKEN\\\": \\\"abc", "d\\/e\\\\nf\\\"} x", "\"} x"),
            ("ASCII_TOKEN=abc", "d\x1b[01;31me\x1b[mf x", " x"),
            ("ASCII_TOKEN=abc\x1b[0", "1;31mdef x", " x"),
            ("X-Blaxel-Preview-Token: abc", "def x", " x"),
            ("{\"Authorization\": \"Bearer abc", "d\\/e+f%2B:g=,hij\" x", "\" x"),
            ("{\"Authorization\": \"Bearer abc\\u00", "3def\" x", "\" x"),
            ("> Authorization: FlyV1 abc", "def,ghi: x", " x"),
            ("ASCII_TOKEN=\"abc\x1b[38;2;255;255;255;48;2;10;10;10", ";1md e\" x", "\" x"),
        ] {
            for size in 1..=rest.len() {
                let mut key = OpenKey::at_end(begun).expect(begun);
                assert!(!format!("{key:?}").contains("abc"), "none of it is kept: {key:?}");
                let mut at = 0;
                let ended = loop {
                    let end = (at + size).min(rest.len());
                    match key.ends_in(&rest[at..end]) {
                        Some(n) => break at + n,
                        None => at = end,
                    }
                    assert!(at < rest.len(), "{begun} never ended, {size} at a time");
                };
                // A quote's own backslashes may go with the key.
                assert!(rest[ended..].ends_with(left) && rest.len() - ended <= left.len() + 1, "{begun}, {size} at a time: {:?}", &rest[ended..]);
            }
        }
        assert!(OpenKey::at_end("ASCII_TOKEN=abc x").is_none() && OpenKey::at_end("ASCII_TOKEN=").is_none());
        // From what was shown of it alone.
        for (shown, rest, left) in [("ASCII_TOKEN='[redacted]", "a b' x", "' x"), ("a [redacted]", "x.y z", " z"), ("_token=[redacted]", "\nx", "\nx")] {
            let end = OpenKey::after(shown).expect(shown).ends_in(rest).expect(rest);
            assert_eq!(&rest[end..], left, "{shown}");
        }
        assert!(OpenKey::after("https://[redacted]").is_none() && OpenKey::after("[redacted] ").is_none());
    }

    /// A value of backslashes alone, however long, is followed in no more
    /// room than one of a few, and to the same end.
    #[test]
    fn a_key_of_backslashes_is_followed_in_little_room() {
        for (begun, close) in [("ASCII_TOKEN=\"a", "\""), ("{\\\"ASCII_TOKEN\\\": \\\"a", "\\\""), (r#"\\\"ASCII_TOKEN\\\": \\\"a"#, r#"\\\""#), ("ASCII_TOKEN=\"\x1b[1ma", "\"")] {
            for many in 0..40 {
                let value = "\\".repeat(many);
                let rest = format!("{value}{close} x\" y\n");
                let whole = cuts(&format!("{begun}{rest}"))[0].end - begun.len();
                for size in 1..=rest.len() {
                    let mut key = OpenKey::at_end(begun).expect(begun);
                    let mut at = 0;
                    let ended = loop {
                        let end = (at + size).min(rest.len());
                        match key.ends_in(&rest[at..end]) {
                            Some(n) => break at + n,
                            None => at = end,
                        }
                        assert!(at < rest.len(), "{begun}{rest:?} never ended, {size} at a time");
                    };
                    // The backslashes before what closes it may go with it.
                    let left = |end: usize| rest[end..].trim_start_matches('\\');
                    assert_eq!(left(ended), left(whole), "{begun}{rest:?}, {size} at a time");
                }
            }
            let mut key = OpenKey::at_end(begun).expect(begun);
            for _ in 0..50 {
                assert_eq!(key.ends_in(&"\\".repeat(1001)), None);
                assert!(key.so_far.len() < 100, "{} kept", key.so_far.len());
            }
        }
        // Nor does a colour code that never ends take more.
        let mut key = OpenKey::at_end("ASCII_TOKEN=\"a\x1b[").unwrap();
        assert_eq!(key.ends_in(&"1;".repeat(5000)), None);
        assert!(key.so_far.len() < 100, "{} kept", key.so_far.len());
        assert_eq!((key.ends_in("1mb"), key.ends_in("\" x")), (None, Some(0)));
        // With no quote around it, what a backslash escapes tells its end.
        let mut key = OpenKey::at_end("ASCII_TOKEN=a").unwrap();
        assert_eq!(key.ends_in(&"\\".repeat(5000)), None);
        assert!(key.so_far.len() < 100, "{} kept", key.so_far.len());
        assert_eq!((key.ends_in("/b"), key.ends_in(" x")), (None, Some(0)));
    }

    /// Where it is only named, or given what stands for a value, nothing is
    /// cut.
    #[test]
    fn a_sandboxs_token_only_named_is_left() {
        for text in [
            "unset ASCII_TOKEN; env",
            "unset ASCII_TOKEN\nmake",
            "ASCII_TOKEN is not set",
            "ASCII_TOKEN=",
            "ASCII_TOKEN= ./run",
            "ASCII_TOKEN=\"\" ./run",
            "ASCII_TOKEN='' ./run",
            "ASCII_TOKEN=$ASCII_TOKEN ./run",
            "ASCII_TOKEN=${ASCII_TOKEN} ./run",
            "ASCII_TOKEN=\"$ASCII_TOKEN\" ./run",
            "ASCII_TOKEN=\"${ASCII_TOKEN}\" ./run",
            "ASCII_TOKEN=$(cat token) ./run",
            "echo ${ASCII_TOKEN:-none} ${ASCII_TOKEN:+set} ${ASCII_TOKEN=x}",
            "[ -z \"$ASCII_TOKEN\" ] && [ \"$ASCII_TOKEN\" = \"\" ]",
            "printf 'ASCII_TOKEN=%s\\n' \"$ASCII_TOKEN\"",
            "ASCII_TOKEN=[redacted]",
            "ASCII_TOKEN=*** \"ASCII_TOKEN\": \"***\"",
            "ASCII_TOKEN=<token>",
            "env | grep -v \"ASCII_TOKEN=\" | sort \"x\"",
            "env | grep -v 'ASCII_TOKEN='; echo 'x'",
            "os.environ[\"ASCII_TOKEN\"] or env.ASCII_TOKEN == other",
            "const ASCII_TOKEN: &str = X; ASCII_TOKEN::new()",
            "{\"ASCII_TOKEN\": null} {\"ASCII_TOKEN\": \"\"}",
            // Other names.
            "ASCII_TOKEN_FILE=/run/t ASCII_TOKENS=4 MYASCII_TOKEN=4096",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    /// A sandbox's own token is cut wherever it stands with no name; any
    /// other JWT is left as it is.
    #[test]
    fn a_box_scoped_jwt_is_cut_alone_and_no_other_is() {
        for claims in [
            r#"{"sub":"bx_0example","type":"box-scoped","scope":"host","exp":1800000000}"#,
            r#"{"type":"box-scoped"}"#,
            r#"{"box":"bx_0example","scope":"host"}"#,
        ] {
            let token = jwt(claims);
            for (before, after) in [("", ""), ("Authorization: Bearer ", "\n"), ("{\"value\":\"", "\"}"), ("token=", "&x"), ("(", ")."), ("\x1b[1m", "\x1b[0m"), ("eyJ.eyJ ", " eyJ"), ("eyJhIjoxfQ.", "")] {
                let said = format!("{before}{HIDDEN}{after}");
                assert_eq!(redact(&format!("{before}{token}{after}")), said, "{claims}");
                assert_eq!(redact(&said), said);
            }
        }
        for claims in [
            r#"{"sub":"1234567890","name":"John Doe","iat":1516239022}"#,
            r#"{"sub":"bx_0example"}"#,
            r#"{"scope":"host"}"#,
            r#"{"scope":"host","sub":"box_1"}"#,
            r#"{"scope":"host","sub":"bx_"}"#,
            r#"{"scope":"host openid","sub":"bx_0example"}"#,
            r#"{"type":"access","scope":"read","note":"box-scoped"}"#,
            r#"{"a":{"type":"box-scoped"}}"#,
        ] {
            let text = format!("token {}", jwt(claims));
            assert_eq!(redact(&text), text, "{claims}");
        }
        // Not whole, or no JWT.
        let token = box_jwt();
        let unsigned = &token[..token.rfind('.').unwrap()];
        for text in [unsigned.to_owned(), format!("{unsigned}."), format!("{unsigned}.."), "eyJ.eyJ.eyJ".into(), "eyJé.eyJ.x eyJ".into(), "eyJ.eyJé.x".into()] {
            assert_eq!(redact(&text), text);
        }
    }

    /// Text made to look like the start of a JWT all through is still read
    /// in one pass.
    #[test]
    fn a_long_run_of_jwt_starts_is_read_once() {
        for text in ["eyJ".repeat(200_000), "eyJ.".repeat(150_000), "ASCII_TOKEN".repeat(50_000), "Authorization: Bearer ".repeat(30_000), "authorization:".repeat(40_000), "Authorization: Bearer a:".repeat(20_000), format!("Authorization: Bearer {}", "a".repeat(600_000))] {
            let began = std::time::Instant::now();
            assert_eq!(redact(&text), text);
            settled(text.as_bytes());
            assert!(began.elapsed() < std::time::Duration::from_secs(10), "{:?}", began.elapsed());
        }
    }

    /// What is printed in pieces, each cut only as far as it is settled and
    /// after what was shown, is said as the whole is, wherever it is parted.
    #[test]
    fn what_comes_in_pieces_is_cut_as_the_whole_is() {
        let token = box_jwt();
        let text = format!(
            "a line e\nPATH=/bin:/usr ASCII_TOKEN={token} x\nASCII_TOKEN: \"a b\" MAX_TOKEN=4096\n{token}\tcurl https://h/f?_token=abc123&x=1 https://bot:pw@h/r http://localhost:3000/a/b\r/d/{HUB}/{TOKEN}/a.zip NEXT_TOKEN=1 \x1b[1m_token=c0lour h%3F_token%3Dp3rcent%26x a\\u0026_token=un1code r%2Fd/{HUB}\\/{TOKEN} \x1b[01;31mASCII_TOKEN\x1b[m: \x1b[32mgr33n\x1b[m done"
        );
        let want = redact(&text);
        let secrets = ["abc123", "pw@", TOKEN, &token, "a b", "c0lour", "p3rcent", "un1code", "gr33n"];
        for secret in secrets {
            assert!(!want.contains(secret), "{want}");
        }
        assert!(want.contains("MAX_TOKEN=4096") && want.contains("NEXT_TOKEN=1"), "{want}");
        let bytes = text.as_bytes();
        for at in 0..=bytes.len() {
            let settled = settled(&bytes[..at]);
            assert!(settled <= at);
            let first = redact(&text[..settled]);
            assert!(want.starts_with(&first), "parted at {at}: {first}");
            let shown = &first[first.rfind(char::is_whitespace).map_or(0, |at| at + 1)..];
            assert_eq!(first.clone() + &redact_after(shown, &text[settled..], NONE), want, "parted at {at}");
            // Read on with nothing of what was shown, as a hub that
            // restarted does: a name may be taken for a mark, never a key
            // for none.
            let rest = redact(&text[settled..]);
            for secret in secrets {
                assert!(!rest.contains(secret), "restarted at {at}: {secret} in {rest}");
            }
        }
    }

    /// A word that starts no key is shown at once, with no space after it.
    #[test]
    fn only_what_may_be_a_key_waits() {
        for text in ["", "hello", "....", "Password: ", "one", "done", "src/lib.rs", "http://localhost:3000/y", "MAX_", "data", "x = 1", "https", "true", "1;31", "\x1b[1m", "%3F"] {
            assert_eq!(settled(text.as_bytes()), text.len(), "{text}");
        }
        for (text, waits) in [("x ASCII_TOK", "ASCII_TOK"), ("x ASCII_TOKEN = \"a b", "ASCII_TOKEN = \"a b"), ("x\nh?_token=a", "h?_token=a"), ("go https://u:p", "https://u:p"), ("x eyJ", "eyJ"), ("x=ey", "x=ey"), ("ls /d", "/d"), ("is a", "a"), ("h?_", "h?_"), ("src/", "src/"), ("a https:", "https:"), ("a https:/", "https:/"), ("\x1b[1;3", "\x1b[1;3"), ("a 5%3", "5%3"), ("x\\u00", "x\\u00"), ("x r%2Fd/", "r%2Fd/"), ("a x", "x"), ("h.set(", "h.set("), ("h.set(\\\"", "h.set(\\\""), ("a E2b-Traf", "E2b-Traf"), ("a \"X-Blaxel-Preview-Token\", \"b c", "\"X-Blaxel-Preview-Token\", \"b c")] {
            assert_eq!(&text[settled(text.as_bytes())..], waits, "{text}");
        }
    }

    /// After an `Authorization` only what may be a bearer's token waits: a
    /// question that names one is shown before its line ends.
    #[test]
    fn a_question_that_names_a_bearers_token_is_shown_as_it_is_asked() {
        for text in [
            "Paste your authorization code: ",
            "Authorization: Bearer failed (401), retry? ",
            "Authorization: Bearer token required. Continue? [y/N] ",
            "Authorization: FlyV1 token required. Continue? [y/N] ",
            "Authorization: Bearer bearer token? ",
            "Authorization: Basic dXNlcjpwYXNz ",
            "{\"Authorization\": \"Bearer $TOKEN\", ",
            "authorization, bearer: ",
            "The Authorization header? ",
        ] {
            assert_eq!(settled(text.as_bytes()), text.len(), "{text}");
            assert_eq!(redact(text), text);
        }
        for (text, waits) in [
            ("-H Author", "Author"),
            ("-H \"Authorization", "\"Authorization"),
            ("> Authorization: ", "Authorization: "),
            ("> Authorization: Bear", "Authorization: Bear"),
            ("> Authorization: Bearer", "Authorization: Bearer"),
            ("> Authorization: FlyV1 ", "Authorization: FlyV1 "),
            ("> Authorization: Bearer abcdef", "Authorization: Bearer abcdef"),
            ("> Authorization: Bearer abcdef0123456789abcdef", "Authorization: Bearer abcdef0123456789abcdef"),
            ("> Authorization: Bearer abcdef0123456789abcdef,", "Authorization: Bearer abcdef0123456789abcdef,"),
            ("> Authorization: Bearer abcdef\\u00", "Authorization: Bearer abcdef\\u00"),
            ("> Authorization: Bearer abcdef%2", "Authorization: Bearer abcdef%2"),
        ] {
            assert_eq!(&text[settled(text.as_bytes())..], waits, "{text}");
        }
        // Past its end nothing more waits.
        let ended = "> Authorization: Bearer abcdef0123456789abcdef > ";
        assert_eq!(settled(ended.as_bytes()), ended.len());
    }

    /// Every way a request to a private preview gives what opens it.
    #[test]
    fn what_opens_a_private_preview_is_cut_by_its_name() {
        for name in ["X-Blaxel-Preview-Token", "x-daytona-preview-token", "e2b-traffic-access-token", "E2B-Traffic-Access-Token", "__Host-hsbx_ep"] {
            for token in ["abc123", "bl_live-0123.ABC~def+/=", "abcdefghijklmnop"] {
                for (before, after) in [
                    ("curl -H '{}: ", "' https://h/"),
                    ("curl -H \"{}: ", "\" https://h/"),
                    ("curl -H {}:", " https://h/"),
                    ("> {}: ", "\r\n> Accept: */*"),
                    ("* [HTTP/2] [1] [{}: ", "]"),
                    ("http https://h {}:", " x==1"),
                    ("{\"{}\":\"", "\",\"x\":1}"),
                    ("{\"headers\": {\"{}\": \"", "\"}}"),
                    (r#""{\"{}\":\""#, r#"\",\"x\":1}""#),
                    ("{'{}': '", "'}"),
                    ("(b'{}', b'", "')"),
                    ("b'{}: ", "\\r\\n'"),
                    ("headers.set(\"{}\", \"", "\");"),
                    ("headers.set('{}','", "')"),
                    ("\x1b[1m{}\x1b[0m: ", "\n"),
                    ("?{}=", "&x=1"),
                    ("?{}%3D", "%26x"),
                    ("Cookie: a=b; {}=", "; c=d"),
                    ("Set-Cookie: {}=", "; Path=/; Secure; HttpOnly"),
                    ("env {} => ", ""),
                ] {
                    let before = before.replace("{}", name);
                    let (text, said) = (format!("{before}{token}{after}"), format!("{before}{HIDDEN}{after}"));
                    assert_eq!(redact(&text), said, "{text}");
                    assert_eq!(redact(&said), said, "cut again: {text}");
                }
            }
        }
        assert_eq!(redact("#HttpOnly_h.example\tFALSE\t/\tTRUE\t0\t__Host-hsbx_ep\tabc123"), "#HttpOnly_h.example\tFALSE\t/\tTRUE\t0\t__Host-hsbx_ep\t[redacted]");
        for text in [
            "curl -H \"X-Blaxel-Preview-Token: $TOKEN\" https://h/",
            "curl -H \"X-Daytona-Preview-Token: ${TOKEN}\" https://h/",
            "-H 'x-daytona-preview-token: <token>' -H 'e2b-traffic-access-token: {token}'",
            "X-Blaxel-Preview-Token is missing",
            "X-Blaxel-Preview-Token-Expiry: 300",
            "no __Host-hsbx_ep cookie; __Host-hsbx_ep_next=1",
            "headers.get(\"X-Blaxel-Preview-Token\")",
            "headers.set(\"X-Blaxel-Preview-Token\", token)",
            "[\"X-Blaxel-Preview-Token\", \"X-Daytona-Preview-Token\"]",
            "MyX-Blaxel-Preview-Token: 4",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    /// Every way a bearer's token is given, in either scheme, and what it is
    /// said as.
    #[test]
    fn a_bearers_token_is_cut_where_it_reads_as_one() {
        for token in [
            "abcdef0123456789",
            "abcdefghijklmnOP",
            "sk_live-0123.ABC~def+/gh==",
            "fm2_lJPECAAAAA/b+c=,fm2_lJPETgAAA==,fo1_abc",
            "v1:abcdefghijklmnopq",
            "12|abcdefghijklmnopqrst",
            "abcdef%2Bghijkl%3D0123",
            &jwt(r#"{"sub":"1"}"#),
        ] {
            for scheme in ["Bearer", "bearer", "FlyV1", "Bearer FlyV1"] {
                for (before, after) in [
                    ("Authorization: {} ", ""),
                    ("> authorization: {} ", "\r\n> Accept: */*"),
                    ("curl -H 'Authorization: {} ", "' https://h/"),
                    ("curl -H \"Proxy-Authorization:{}  ", "\" https://h/"),
                    ("* [HTTP/2] [1] [authorization: {} ", "]"),
                    ("{\"Authorization\":\"{} ", "\",\"x\":1}"),
                    (r#"{\"Authorization\": \"{} "#, r#"\"}"#),
                    ("{'authorization': b'{} ", "'}"),
                    ("[(b'authorization', b'{} ", "')]"),
                    (".header(\"Authorization\", \"{} ", "\")"),
                    ("\x1b[1mAuthorization\x1b[0m: {} \x1b[33m", "\x1b[0m"),
                    ("Authorization={} ", "&x=1"),
                    ("Authorization => '{} ", "'"),
                    ("{authorization: {} ", ", x: 1}"),
                    ("sent Authorization: {} ", ": 401"),
                    ("sent (Authorization: {} ", ")"),
                ] {
                    let before = before.replacen("{}", scheme, 1);
                    let (text, said) = (format!("{before}{token}{after}"), format!("{before}{HIDDEN}{after}"));
                    assert_eq!(redact(&text), said, "{text}");
                    assert_eq!(redact(&said), said, "cut again: {text}");
                }
            }
        }
        // Its own characters as JSON writes them, and parted by a colour.
        assert_eq!(redact(r#"{"Authorization":"Bearer abc\/def0123\u003dghij\u003d\u003d"}"#), r#"{"Authorization":"Bearer [redacted]"}"#);
        assert_eq!(redact("Authorization: Bearer abcdef\x1b[01;31m01234\x1b[m56789 x"), "Authorization: Bearer [redacted] x");
    }

    #[test]
    fn what_is_no_bearers_token_is_left() {
        for text in [
            "Authorization: Bearer $TOKEN",
            "-H \"Authorization: Bearer ${TOKEN}\"",
            "-H \"Authorization: Bearer $(cat token0123456789)\"",
            "Authorization: Bearer <access_token_0123456789>",
            "Authorization: Bearer {access_token_0123456789}",
            "printf 'Authorization: Bearer %s' \"$T\"",
            "Authorization: Bearer YOUR_ACCESS_TOKEN_HERE",
            "Authorization: Bearer token required",
            "Authorization: Bearer authentication-required",
            "Authorization: Bearer /run/secrets/token-0123",
            "Authorization: Bearer: abcdef0123456789",
            "Authorization: Bearer [redacted] ***",
            "Authorization: Basic dXNlcjpwYXNzd29yZDEyMw==",
            "Authorization: Bearerabcdef0123456789",
            "MyAuthorization: Bearer abcdef0123456789",
            "Authorization_x: Bearer abcdef0123456789",
            "the bearer abcdef0123456789 of Authorization",
            // What an escape is written with counts for nothing.
            r"Authorization: Bearer abc\u003ddefg",
            r"Authorization: Bearer abcdefghijkl\u003d\u003d\u003d",
            "Authorization: Bearer abc%3Ddef%3Dghi",
            "Authorization: Bearer a:b:c:d:e1:::::::::::",
            "Authorization: Bearer short1,abcdef0123456789",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    /// Every one of them, parted anywhere and let go of anywhere.
    #[test]
    fn what_opens_a_preview_is_cut_the_same_in_pieces() {
        let text = format!(
            "> X-Blaxel-Preview-Token: n4m3d\n{{\"x-daytona-preview-token\": \"n4m3d\", \"Authorization\": \"Bearer b34rer-0123456789AB\"}}\n> authorization: FlyV1 fm2_b34rerABCDEFGHI,fm2_b34rerXYZ next {{\"authorization\":\"Bearer b34rer0123456789AB\",\"url\":\"https://h/d/a_token\",\"a\":[\"eyJ\"]}} Cookie: __Host-hsbx_ep=n4m3d; a=1\nAuthorization: Bearer token required? set(\"e2b-traffic-access-token\", \"n4m3d\")\nc\tTRUE\t__Host-hsbx_ep\tn4m3d\nAuthorization: Bearer v1:b34rerabcdefghijklmn: 401 \"Authorization\": \"Bearer b34rer\\/ABCD\\u003d0123456789%2Bab\" {} done\n",
            "\x1b[1mAuthorization\x1b[0m: Bearer \x1b[33mb34rer0123456789abc\x1b[0m"
        );
        let want = redact(&text);
        assert_eq!(want.matches(HIDDEN).count(), 11, "{want}");
        assert!(!want.contains("n4m3d") && !want.contains("b34rer") && want.contains("token required?"), "{want}");
        for at in 0..=text.len() {
            let settled = settled(&text.as_bytes()[..at]);
            let first = redact(&text[..settled]);
            assert!(want.starts_with(&first), "parted at {at}: {first}");
            let shown = &first[first.rfind(char::is_whitespace).map_or(0, |at| at + 1)..];
            assert_eq!(first.clone() + &redact_after(shown, &text[settled..], NONE), want, "parted at {at}");
            let rest = redact(&text[settled..]);
            assert!(!rest.contains("n4m3d") && !rest.contains("b34rer"), "restarted at {at}: {rest}");
            // Let go of here, no part of a value is shown.
            let unfinished = redact_unfinished("", &text[..at], NONE);
            assert!(!["n4", "b34", "fm2"].iter().any(|part| unfinished.contains(part)), "let go of at {at}: {unfinished}");
        }
    }

    /// What holds no key is left word for word.
    #[test]
    fn ordinary_commands_are_left_as_they_are() {
        let long = "x".repeat(44);
        for text in [
            "cargo nextest run -p pill-proto --locked && cargo clippy -- -D warnings".to_owned(),
            "no token here, _token= alone".into(),
            r#"Q="_token=" && echo "$Q""#.into(),
            "curl https://h/?_token=&x=1".into(),
            "curl 'https://h/?token=abc123' --token=abc --token abc".into(),
            r#"curl "https://h/?_token=$TOKEN&x=1" "https://h/?_token=${T}""#.into(),
            "GH_TOKEN=$(gh auth token) make release".into(),
            r#"GH_TOKEN="$(gh auth token)" make release"#.into(),
            "sed -E 's/_token=[^&]*/X/' log.txt".into(),
            r"rg '_token=\w+' src".into(),
            "printf '_token=%s' \"$T\"".into(),
            "python -c 'print(my_token==other)'".into(),
            "python -c 'print(_token==other)'".into(),
            "http https://h _token==$TOKEN".into(),
            // A longer name is another variable, whatever it holds.
            "MAX_TOKEN=4096 make".into(),
            "NEXT_TOKEN=1 MY_TOKEN=abc12345 ./run --csrf_token=off".into(),
            "MY_TOKEN==abcdef0123456789".into(),
            "MAX%5ftoken=4096 x%41_token=4096".into(),
            r"'\u0041_token=4096'".into(),
            // No whole colour code.
            "[1m_token=4096 \x1b[1;xm_token=4096 \x1b[1mMAX_token=4096".into(),
            r#"node -e 'u = "?_token=" + key + "&x=1"'"#.into(),
            "ls /d/data/file.txt ./d/a/b c/d/e/f".into(),
            format!("open https://docs.google.com/document/d/{long}/edit"),
            // Not a hub's id, or not a token's length.
            format!("cat /d/{}/{TOKEN}", "a".repeat(31)),
            format!("cat /d/{}/{TOKEN}", "a".repeat(33)),
            format!("cat /d/{}/{TOKEN}", HUB.to_uppercase()),
            format!("cat /d/{HUB}/readme.md /d/{HUB}/ /d/{HUB}"),
            String::new(),
        ] {
            assert_eq!(redact(&text), text);
        }
    }

    /// A password holding a mark never hides the `@` that shows it is one.
    #[test]
    fn a_password_with_a_mark_in_it_is_cut_whole() {
        assert_eq!(redact("git clone https://bot:p-_token=abc@host/r"), "git clone https://***@host/r");
        assert_eq!(redact("https://a-_token=x/y;z@h"), "https://***@h");
    }

    fn floor(text: &str, mut at: usize) -> usize {
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// Over any mix of the pieces it reads: never a panic, and what is cut
    /// once stays as it is.
    #[test]
    fn cutting_again_changes_nothing() {
        let link = format!("/d/{HUB}/{TOKEN}");
        let token = box_jwt();
        let pieces: Vec<&str> = vec![
            "_token=", "_TOKEN%3D", "%5ftoken=", "abc12345", "[redacted]", "***", "$", "\"", "'", "\\", "\\\"", "&", "%26", "%", "%2", ";", ")", "|", " ", "\n", "://", "https://", "@", ":", "/", "//", "?", "#", "=",
            "é", "😀", "%3f", "%41", "\\u0026", "\\u0041", "\\n", "\x1b[1m", "m", "MAX", "-", "==", "/d/", "%2Fd%2F", HUB, TOKEN, &link, "d", "_", "ssh://", "file://",
            "ASCII_TOKEN", "ascii_token=", "\"ASCII_TOKEN\": \"", "\\\"ASCII_TOKEN\\\":\\\"", "%3D", " = ", "=>", ":=", "\\u003d", "}", "]", ",", "null", "\x1b[K", "${", "eyJ", ".", &token, "\0", "\r",
            "X-Blaxel-Preview-Token", "x-daytona-preview-token: ", "(\"e2b-traffic-access-token\", \"", "__Host-hsbx_ep", "\t", "b'", "Authorization", "authorization: Bearer ", "\"Authorization\": \"", "Bearer ", "FlyV1 ", "Bear", "fm2_", "(", "xe",
        ];
        let mut seed: u64 = 0x5eed_1234_abcd_ef01;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize
        };
        for _ in 0..200_000 {
            let text: String = (0..next() % 9 + 1).map(|_| pieces[next() % pieces.len()]).collect();
            let once = redact(&text);
            assert_eq!(redact(&once), once, "{text:?}");
            // Each cut is a piece of its own, and they say what is said.
            let (mut said, mut at) = (String::new(), 0);
            for cut in cuts(&text) {
                assert!(at <= cut.start && cut.start < cut.end, "{text:?}: {cut:?}");
                said += &text[at..cut.start];
                said += cut.said;
                at = cut.end;
            }
            assert_eq!(said + &text[at..], once, "{text:?}");
            // No key stands on more than one line.
            let by_line: String = text.split_inclusive('\n').map(redact).collect();
            assert_eq!(by_line, once, "{text:?}");
            // What was settled stays as it is, whatever comes next.
            let at = floor(&text, next() % (text.len() + 1));
            let end = settled(&text.as_bytes()[..at]);
            let first = redact(&text[..end]);
            // But the first letters of a JWT glued to a word ([`settled`]).
            assert!(once.starts_with(first.trim_end_matches(['e', 'y'])), "{text:?} parted at {at}: {first:?}, not {once:?}");
            // Nor is a key whose start was shown given after a restart.
            if !once.contains(TOKEN) {
                let rest = redact(&text[end..]);
                assert!(!rest.contains(TOKEN), "{text:?} restarted at {at}: {rest:?}");
            }
        }
    }
}
