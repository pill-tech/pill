//! A Code Mode script, read for the `integration_exec` runs it makes: whose
//! each is, for one profile's purge ([`super::Matcher`]). JavaScript or
//! TypeScript, as every harness's Code Mode is.
//!
//! Only what is certain is told apart: a run whose arguments are written out
//! in its own call. Any other (arguments made before it, spread, worked out,
//! or handed to a function of the script's own that may add a profile)
//! leaves the script [`Script::unread`], and one whose words cannot be
//! told from its strings and comments is not read at all ([`Script::read`]):
//! its matcher then goes by every word of it ([`left_unread`]), so what may
//! be the profile's is never missed for being read wrong.

use std::borrow::Cow;
use std::cell::LazyCell;
use std::collections::HashSet;
use std::ops::Range;

use pill_proto::tool_run::{normalized_name, served, RUN_ARGS_KEYS, RUN_NAME_KEYS};

const EXEC: &str = "integration_exec";

/// The most brackets a script read has open at once. Each object is read to
/// its end, so one within many is read as many times.
const DEEPEST: usize = 64;

/// The words a `/` after which begins a pattern, never divides.
const BEFORE_PATTERN: &[&str] = &["return", "typeof", "case", "in", "do", "else", "void", "delete", "throw", "new", "instanceof"];

/// Which profile a run names.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Named<'a> {
    /// None, or nothing (`null`).
    None,
    Said(&'a str),
    /// One the script works out.
    WorkedOut,
}

/// An `integration_exec` run's arguments, its integration written out.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Run<'a> {
    pub integration: &'a str,
    pub profile: Named<'a>,
}

#[derive(Debug)]
pub(super) struct Script<'a> {
    /// The script with its comments, and what the arguments of each of
    /// [`Self::runs`] say, blanked.
    pub rest: String,
    /// The runs whose arguments are written out in their own call.
    pub runs: Vec<Run<'a>>,
    /// Whether it names `integration_exec` in any other way.
    pub unread: bool,
    /// Every other object it writes that names an integration: what a run
    /// left unread may be given.
    pub objects: Vec<Run<'a>>,
    /// Each string [`Self::rest`] keeps, whole, any escape in it as written:
    /// a run left unread may be given an object in one. Empty where no run is.
    pub strings: Vec<Cow<'a, str>>,
    /// Of the strings [`Self::rest`] keeps, those just as written, trimmed.
    pub texts: Vec<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A name, keyword or number.
    Word,
    /// A string, its quotes aside; `plain`: just as written, with no escape
    /// and nothing filled in.
    Text { plain: bool },
    /// A regular expression.
    Pattern,
    /// Any other character.
    Mark(u8),
}

#[derive(Clone, Debug)]
struct Token {
    kind: Kind,
    at: Range<usize>,
}

/// What a run is called by.
enum By {
    /// The tool itself.
    Itself,
    /// What is given its name: the token it is called as, where told.
    Name(Option<usize>),
}

/// An object's `key: value`, its value by its tokens (none for `{ key }`).
struct Field {
    key: usize,
    value: Range<usize>,
}

impl<'a> Script<'a> {
    /// `code` (in lowercase) read; none where a quote, `/` or bracket of it
    /// may be read more than one way, or its brackets are past [`DEEPEST`].
    pub fn read(code: &'a str) -> Option<Script<'a>> {
        let (tokens, comments) = tokens(code, true)?;
        let words = Words { code, tokens };
        let (script, relayed) = words.script(comments.clone(), true)?;
        // What a run is handed on by may name a profile its call does not
        // (`tools[n]({ ...a, profile: 'work' })`): only where the script
        // says `profile` anywhere else.
        if relayed && script.rest.contains("profile") {
            return Some(words.script(comments, false)?.0);
        }
        Some(script)
    }
}

/// A script [`Script::read`] cannot read, by the `integration_exec` runs in
/// it that write out their arguments in their own calls.
#[derive(Debug)]
pub(super) struct Unreadable<'a> {
    pub runs: Vec<Run<'a>>,
    /// The script with what the arguments of each of [`Self::runs`] say
    /// blanked.
    pub rest: String,
    /// Whether [`Self::rest`] may say another run's arguments: one does not
    /// write out its own, or is called by its name as a string
    /// (`call('integration_exec', {…})`, which may be the script's own
    /// `call`) in a script that says `profile` elsewhere.
    pub unread: bool,
}

/// `code` (in lowercase), one [`Script::read`] cannot read, by its runs.
pub(super) fn left_unread(code: &str) -> Option<Unreadable<'_>> {
    let (mut own, mut unread, mut by_name) = (Vec::new(), false, false);
    let mut rest = code.as_bytes().to_vec();
    let mut runs = code.match_indices(EXEC).map(|(at, _)| at).peekable();
    while let Some(at) = runs.next() {
        // One within a longer name is no run, and is told before the name is
        // read back to its start: once for each name, however many it holds.
        let within = code[at + EXEC.len()..].starts_with(in_word);
        // Up to the next, so all of them are read in one pass.
        let after = &code[at + EXEC.len()..runs.peek().copied().unwrap_or(code.len())];
        let Some((run, named, blank)) = (!within).then(|| own_call(&code[..at], after)).flatten() else {
            unread = true;
            continue;
        };
        own.push(run);
        by_name |= named;
        for gone in blank {
            rest[at + EXEC.len() + gone.start..at + EXEC.len() + gone.end].fill(b' ');
        }
    }
    let rest = String::from_utf8(rest).ok()?;
    let unread = unread || (by_name && rest.contains("profile"));
    Some(Unreadable { runs: own, rest, unread })
}

/// The run named between `before` and `after`, whether it is called by its
/// name as a string, and what of `after` its arguments write out, as
/// [`Words::given`] and [`Words::run`] read them; none where they do not.
fn own_call<'a>(before: &str, after: &'a str) -> Option<(Run<'a>, bool, Vec<Range<usize>>)> {
    let word = before.rfind(|c| !in_word(c)).map_or(before, |at| before[at..].trim_start_matches(|c| !in_word(c)));
    if normalized_name(&format!("{word}{EXEC}"), &served) != EXEC {
        return None;
    }
    let quotes = ['\'', '"', '`'];
    let (quoted, mut next) = after.strip_prefix(quotes).map_or((false, after), |next| (true, next.trim_start()));
    let by_name = quoted && next.starts_with(',');
    if by_name {
        next = next[1..].trim_start();
        let key = next.strip_prefix(quotes).unwrap_or(next);
        if let Some(value) = RUN_ARGS_KEYS.iter().find_map(|name| key.strip_prefix(name)) {
            next = value.strip_prefix(quotes).unwrap_or(value).trim_start().strip_prefix(':')?.trim_start();
        }
    } else {
        if quoted {
            next = next.strip_prefix(']')?;
        }
        next = next.trim_start();
        next = next.strip_prefix("?.").unwrap_or(next).trim_start().strip_prefix('(')?.trim_start();
    }
    if !next.starts_with('{') {
        return None;
    }
    let (tokens, _) = tokens(next, false)?;
    let words = Words { code: next, tokens };
    let (fields, end) = words.object(0)?;
    let run = words.run(&fields)?;
    let from = after.len() - next.len();
    let ends = next[words.span(0..end).end..].trim_start();
    ends.starts_with([')', ',', '}']).then(|| (run, by_name, words.said_by(0, &fields, end).into_iter().map(|gone| from + gone.start..from + gone.end).collect()))
}

struct Words<'a> {
    code: &'a str,
    tokens: Vec<Token>,
}

impl<'a> Words<'a> {
    /// The script, its comments and what its runs say blanked, and whether
    /// a run in it is handed on by what may be a function of the script's
    /// own: one of its runs where `relays`, else left unread.
    fn script(&self, mut blank: Vec<Range<usize>>, relays: bool) -> Option<(Script<'a>, bool)> {
        let (words, code) = (self, self.code);
        let (mut runs, mut unread, mut relayed, mut taken) = (Vec::new(), false, false, Vec::new());
        let own = LazyCell::new(|| words.own());
        for at in 0..words.tokens.len() {
            if matches!(words.tokens[at].kind, Kind::Mark(_)) || !words.text(at).contains(EXEC) {
                continue;
            }
            let given = words.given(at).and_then(|(open, by)| {
                let (fields, end) = words.object(open)?;
                let run = words.run(&fields)?;
                let relay = match by {
                    By::Itself => false,
                    By::Name(by) => by.is_none_or(|by| words.tokens[by].kind != Kind::Word || own.contains(words.text(by))),
                };
                relayed |= relay;
                (relays || !relay).then_some((open, run, fields, end))
            });
            let Some((open, run, fields, end)) = given else {
                unread = true;
                continue;
            };
            taken.push(open);
            blank.extend(words.said_by(open, &fields, end));
            runs.push(run);
        }
        let mut objects = Vec::new();
        if unread {
            let others = (0..words.tokens.len()).filter(|at| words.mark(*at, b'{') && !taken.contains(at));
            objects.extend(others.filter_map(|at| words.run(&words.object(at)?.0)));
        }
        let mut rest = code.as_bytes().to_vec();
        for gone in &blank {
            rest[gone.clone()].fill(b' ');
        }
        let rest = String::from_utf8(rest).ok()?;
        let kept = |at: &Range<usize>| rest[at.clone()] == code[at.clone()];
        let texts = words.tokens.iter().filter(|token| token.kind == Kind::Text { plain: true } && kept(&token.at)).map(|token| code[token.at.clone()].trim()).collect();
        let mut strings = Vec::new();
        if unread {
            strings.extend((0..words.tokens.len()).filter(|at| kept(&words.tokens[*at].at)).filter_map(|at| words.string(at)));
        }
        Some((Script { rest, runs, unread, objects, strings, texts }, relayed))
    }

    /// The string begun at `at`, whole: a template's pieces as one, what is
    /// filled in between them left out. None for a piece that is not its
    /// first.
    fn string(&self, at: usize) -> Option<Cow<'a, str>> {
        let bytes = self.code.as_bytes();
        let begun = &self.tokens[at];
        if !matches!(begun.kind, Kind::Text { .. }) || bytes[begun.at.start - 1] == b'}' {
            return None;
        }
        let (mut string, mut at) = (Cow::Borrowed(self.text(at)), at);
        // A piece ends at its template's next `${`, any other string at its
        // quote; the next piece follows the `}` that closes it.
        while bytes.get(self.tokens[at].at.end) == Some(&b'$') {
            at = self.closes(at + 1)? + 1;
            string.to_mut().push_str(self.text(at));
        }
        Some(string)
    }

    /// What the object at `open..end`, a run's, says in full: all of it, or
    /// else its integration and profile, each where it is plain.
    fn said_by(&self, open: usize, fields: &[Field], end: usize) -> Vec<Range<usize>> {
        if self.written_out(open..end) {
            return vec![self.span(open..end)];
        }
        let said = |field: &&Field| matches!(self.text(field.key), "integration" | "profile") && self.plain(&field.value).is_some();
        fields.iter().filter(said).map(|field| self.span(field.key..field.value.end)).collect()
    }

    /// Every name the script may give a function of its own: each it has
    /// anywhere but as a call given a string or a `{ key: … }` first. A
    /// declaration (`function`, a method's, a generator's) is given no
    /// string, there or as that key's, and its body or type follows its `)`.
    fn own(&self) -> HashSet<&'a str> {
        let text = |at: usize| matches!(self.tokens.get(at).map(|token| token.kind), Some(Kind::Text { .. }));
        let declared = |open: usize| self.closes(open).is_some_and(|end| self.mark(end + 1, b'{') || self.mark(end + 1, b':'));
        let called = |at: usize| {
            let keyed = self.mark(at + 2, b'{') && self.mark(at + 4, b':');
            self.mark(at + 1, b'(') && (text(at + 2) || (keyed && (text(at + 5) || !declared(at + 1))))
        };
        (0..self.tokens.len()).filter(|at| matches!(self.tokens[*at].kind, Kind::Word | Kind::Text { .. }) && !called(*at)).map(|at| self.text(at)).collect()
    }

    fn text(&self, at: usize) -> &'a str {
        self.tokens.get(at).map_or("", |token| &self.code[token.at.clone()])
    }

    fn mark(&self, at: usize, mark: u8) -> bool {
        self.tokens.get(at).is_some_and(|token| token.kind == Kind::Mark(mark))
    }

    fn span(&self, tokens: Range<usize>) -> Range<usize> {
        self.tokens[tokens.start].at.start..self.tokens[tokens.end - 1].at.end
    }

    /// The token at `at` as an object's key.
    fn key(&self, at: usize) -> Option<&'a str> {
        matches!(self.tokens.get(at)?.kind, Kind::Word | Kind::Text { plain: true }).then(|| self.text(at))
    }

    /// The one string a value is, as written.
    fn plain(&self, value: &Range<usize>) -> Option<&'a str> {
        (value.len() == 1 && self.tokens[value.start].kind == Kind::Text { plain: true }).then(|| self.text(value.start).trim())
    }

    /// The `{` of the arguments that the call naming `integration_exec` at
    /// `at` writes out, and what is called with them:
    /// `integration_exec({…})`, `tools['integration_exec']({…})`,
    /// `call('integration_exec', {…})` or
    /// `tool_run({ name: 'integration_exec', args: {…} })` (or another of
    /// [`RUN_NAME_KEYS`] and [`RUN_ARGS_KEYS`]).
    fn given(&self, at: usize) -> Option<(usize, By)> {
        if normalized_name(self.text(at), &served) != EXEC {
            return None;
        }
        let ends = |open: usize, ends: &[u8]| self.object(open).filter(|(_, end)| ends.iter().any(|mark| self.mark(*end, *mark))).map(|(_, end)| end);
        let called = |mut next: usize| {
            if self.mark(next, b'?') && self.mark(next + 1, b'.') {
                next += 2;
            }
            (self.mark(next, b'(') && ends(next + 1, b"),").is_some()).then_some((next + 1, By::Itself))
        };
        match self.tokens[at].kind {
            Kind::Word => called(at + 1),
            Kind::Text { plain: true } if self.mark(at + 1, b']') => called(at + 2),
            Kind::Text { plain: true } if self.mark(at + 1, b',') => {
                let before = |back: usize, mark: u8| at.checked_sub(back).is_some_and(|at| self.mark(at, mark));
                if before(1, b'(') || before(1, b',') {
                    let by = if before(1, b'(') { at.checked_sub(2) } else { None };
                    return ends(at + 2, b"),").map(|_| (at + 2, By::Name(by)));
                }
                let named = before(1, b':') && at.checked_sub(2).and_then(|at| self.key(at)).is_some_and(|key| RUN_NAME_KEYS.contains(&key)) && before(3, b'{') && before(4, b'(');
                if !named || !RUN_ARGS_KEYS.contains(&self.key(at + 2)?) || !self.mark(at + 3, b':') {
                    return None;
                }
                let end = ends(at + 4, b"},")?;
                let end = if self.mark(end, b',') { end + 1 } else { end };
                (self.mark(end, b'}') && self.mark(end + 1, b')')).then_some((at + 4, By::Name(at.checked_sub(5))))
            }
            _ => None,
        }
    }

    /// The object whose `{` is at `open`: its fields, and what follows its
    /// `}`. None for a block, or one with a field not named as written (a
    /// spread, `[key]`, a method).
    fn object(&self, open: usize) -> Option<(Vec<Field>, usize)> {
        if !self.mark(open, b'{') {
            return None;
        }
        let (mut fields, mut at) = (Vec::new(), open + 1);
        while !self.mark(at, b'}') {
            self.key(at)?;
            let value = if self.mark(at + 1, b':') { at + 2..self.value_end(at + 2)? } else { at + 1..at + 1 };
            let end = value.end;
            fields.push(Field { key: at, value });
            at = match self.tokens.get(end)?.kind {
                Kind::Mark(b',') => end + 1,
                Kind::Mark(b'}') => end,
                _ => return None,
            };
        }
        Some((fields, at + 1))
    }

    /// Where the value begun at `at` ends: at its object's next `,` or `}`.
    fn value_end(&self, at: usize) -> Option<usize> {
        let mut deep = 0usize;
        for (next, token) in self.tokens.iter().enumerate().skip(at) {
            match token.kind {
                Kind::Mark(b'(' | b'[' | b'{') => deep += 1,
                Kind::Mark(b',') if deep == 0 => return Some(next),
                Kind::Mark(b')' | b']' | b'}') if deep == 0 => return Some(next),
                Kind::Mark(b')' | b']' | b'}') => deep -= 1,
                _ => {}
            }
        }
        None
    }

    /// What closes the bracket at `open`.
    fn closes(&self, open: usize) -> Option<usize> {
        let mut end = self.value_end(open + 1)?;
        while self.mark(end, b',') {
            end = self.value_end(end + 1)?;
        }
        Some(end)
    }

    /// `fields` as a run's arguments, where they write out its integration.
    fn run(&self, fields: &[Field]) -> Option<Run<'a>> {
        let last = |key: &str| fields.iter().rfind(|field| self.text(field.key) == key).map(|field| &field.value);
        let integration = self.plain(last("integration")?)?;
        let profile = match last("profile") {
            None => Named::None,
            Some(value) => match self.plain(value) {
                Some(said) => Named::Said(said),
                None if value.len() == 1 && matches!(self.text(value.start), "null" | "undefined") => Named::None,
                None => Named::WorkedOut,
            },
        };
        Some(Run { integration, profile })
    }

    /// Whether `tokens`, an object, are its keys and plain values alone.
    fn written_out(&self, tokens: Range<usize>) -> bool {
        tokens.into_iter().all(|at| match self.tokens[at].kind {
            Kind::Text { plain } => plain,
            Kind::Mark(mark) => b"{}[]:,-.".contains(&mark),
            Kind::Word => self.mark(at + 1, b':') || self.text(at).starts_with(|c: char| c.is_ascii_digit()) || matches!(self.text(at), "true" | "false" | "null" | "undefined"),
            Kind::Pattern => false,
        })
    }
}

/// `code`'s tokens, and where its comments are: `whole`, or of the bracket
/// it begins with alone.
fn tokens(code: &str, whole: bool) -> Option<(Vec<Token>, Vec<Range<usize>>)> {
    let bytes = code.as_bytes();
    let (mut out, mut comments): (Vec<Token>, Vec<Range<usize>>) = (Vec::new(), Vec::new());
    // What closes each bracket still open: a template's `${`, "`".
    let mut open: Vec<u8> = Vec::new();
    let mut at = 0;
    while let Some(c) = code[at..].chars().next() {
        if open.len() > DEEPEST {
            return None;
        }
        let end = at + c.len_utf8();
        let mut kind = Kind::Mark(bytes[at]);
        let mut token = at..end;
        let mut next = end;
        match c {
            _ if c.is_whitespace() || c == '\u{feff}' => {
                at = end;
                continue;
            }
            '/' if matches!(bytes.get(end), Some(b'/' | b'*')) => {
                let after = &code[end + 1..];
                let length = if bytes[end] == b'/' { after.find(line_ends).unwrap_or(after.len()) } else { after.find("*/")? + 2 };
                comments.push(at..end + 1 + length);
                at = end + 1 + length;
                continue;
            }
            '/' => {
                if let Some(end) = pattern(code, at, &out)? {
                    (kind, token, next) = (Kind::Pattern, at..end, end);
                }
            }
            '\'' | '"' => {
                let (close, plain) = quoted(bytes, end, bytes[at])?;
                (kind, token, next) = (Kind::Text { plain }, end..close, close + 1);
            }
            '`' => {
                at = template(bytes, end, true, &mut out, &mut open)?;
                continue;
            }
            '(' => open.push(b')'),
            '[' => open.push(b']'),
            '{' => open.push(b'}'),
            ')' | ']' | '}' => match open.pop()? {
                b'`' if c == '}' => {
                    out.push(Token { kind, at: token });
                    at = template(bytes, end, false, &mut out, &mut open)?;
                    continue;
                }
                closes if closes == bytes[at] => {}
                _ => return None,
            },
            // A name written with an escape reads as another.
            '\\' => return None,
            _ if in_word(c) => {
                next = at + code[at..].find(|c: char| !in_word(c)).unwrap_or(code.len() - at);
                (kind, token) = (Kind::Word, at..next);
            }
            _ => {}
        }
        out.push(Token { kind, at: token });
        at = next;
        if !whole && open.is_empty() {
            break;
        }
    }
    open.is_empty().then_some((out, comments))
}

fn in_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '$') || (!c.is_ascii() && !c.is_whitespace() && c != '\u{feff}')
}

fn line_ends(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The end of the string begun at `at`, and whether it is as written; none
/// for one its line ends in.
fn quoted(bytes: &[u8], mut at: usize, quote: u8) -> Option<(usize, bool)> {
    let mut plain = true;
    loop {
        match *bytes.get(at)? {
            b'\\' => (plain, at) = (false, at + 2),
            b'\n' | b'\r' => return None,
            byte if byte == quote => return Some((at, plain)),
            _ => at += 1,
        }
    }
}

/// A template's text from `at`, to its end or its next `${`: where to read on.
fn template(bytes: &[u8], from: usize, whole: bool, out: &mut Vec<Token>, open: &mut Vec<u8>) -> Option<usize> {
    let (mut at, mut plain) = (from, whole);
    loop {
        match *bytes.get(at)? {
            b'\\' => (plain, at) = (false, at + 2),
            b'`' => {
                out.push(Token { kind: Kind::Text { plain }, at: from..at });
                return Some(at + 1);
            }
            b'$' if bytes.get(at + 1) == Some(&b'{') => {
                out.push(Token { kind: Kind::Text { plain: false }, at: from..at });
                out.push(Token { kind: Kind::Mark(b'{'), at: at + 1..at + 2 });
                open.push(b'`');
                return Some(at + 2);
            }
            _ => at += 1,
        }
    }
}

/// The end of the pattern the `/` at `at` begins, after `before`; no end
/// where it divides, and none at all where it may do either.
fn pattern(code: &str, at: usize, before: &[Token]) -> Option<Option<usize>> {
    let mark = |back: usize| before.len().checked_sub(back).and_then(|at| before.get(at)).map(|token| token.kind);
    // Whether a word is one of `words`, not a name just like it (`x.in`, `#in`).
    let keyword = |word: usize, words: &[&str]| words.contains(&&code[before[word].at.clone()]) && !matches!(word.checked_sub(1).map(|at| before[at].kind), Some(Kind::Mark(b'.' | b'#')));
    // Never read further than it must be: a line may hold any number of `/`.
    let mut line = code[at + 1..].char_indices().take_while(|(_, c)| !line_ends(*c));
    let either = match mark(1) {
        Some(Kind::Text { .. } | Kind::Pattern | Kind::Mark(b']')) => return Some(None),
        Some(Kind::Word) => {
            let word = before.len() - 1;
            let begins = keyword(word, BEFORE_PATTERN);
            if !begins && !keyword(word, &["await", "yield", "of"]) {
                return Some(None);
            }
            !begins
        }
        Some(Kind::Mark(b')' | b'}')) => true,
        Some(Kind::Mark(sign @ (b'+' | b'-'))) => mark(2) == Some(Kind::Mark(sign)),
        // An arrow's (`x => /a/`), or what closes TypeScript's type
        // arguments (`x as Box<number> / 2`), else a comparison's.
        Some(Kind::Mark(b'>')) => mark(2) != Some(Kind::Mark(b'=')),
        // A number's own (`1. / 2`).
        Some(Kind::Mark(b'.')) => mark(2) == Some(Kind::Word),
        // TypeScript's, after a value (`n! / 2`), or a `not`.
        Some(Kind::Mark(b'!')) => before.iter().rposition(|token| token.kind != Kind::Mark(b'!')).is_some_and(|value| match before[value].kind {
            Kind::Word => !keyword(value, BEFORE_PATTERN),
            Kind::Mark(mark) => matches!(mark, b')' | b']' | b'}'),
            Kind::Text { .. } | Kind::Pattern => true,
        }),
        _ => false,
    };
    if either {
        return if line.any(|(_, c)| c == '/') { None } else { Some(None) };
    }
    let (mut class, mut escaped) = (false, false);
    for (length, c) in line {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => return Some(Some(at + 1 + length + 1)),
            _ => {}
        }
    }
    None
}
