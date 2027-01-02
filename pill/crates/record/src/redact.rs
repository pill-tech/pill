//! Secrets taken out of text before it is indexed or recalled: Memory's
//! curated index (`curated_fts`) and the passages, pages and answered asks
//! it hands a model never carry a card number, a key or a password whole.
//! The rows themselves are never changed: what an ask's answer said stays
//! as it was in `r_ask`; only what is searched and shown is redacted.
//!
//! Deterministic and dependency-free, one pass per kind:
//!
//! - PEM private key blocks (`-----BEGIN ... PRIVATE KEY-----` to its
//!   `-----END ...-----`) → `[redacted private key]`;
//! - API and bearer tokens: `sk-…` (OpenAI, Anthropic and their kin),
//!   GitHub's `ghp_`/`gho_`/`ghu_`/`ghs_`/`ghr_`/`github_pat_`, Slack's
//!   `xoxb-`/`xoxp-`/`xoxa-`/`xoxr-`/`xoxs-`/`xapp-`, GitLab's `glpat-`
//!   and `gldt-`, AWS access key ids (`AKIA…`), Google API keys (`AIza…`),
//!   JSON web tokens (`eyJ….….…`) and whatever follows `Bearer ` →
//!   `[redacted token]`;
//! - a value given to a password, secret, token or key (`password: …`,
//!   `DB_PASSWORD=…`, `api_key = "…"`) → its name kept, the value
//!   `[redacted]`;
//! - a login as people write it down (`**Password:** …`, `pass: …`, `the
//!   password is …`, `root / …` beside a host, `https://user:…@host`) →
//!   its password `[redacted]` ([`logins`]);
//! - a card number (13 to 19 digits, in groups or not, that passes the
//!   Luhn check and starts as a card does, 2 to 6) → `****` and its last
//!   four digits.

use std::borrow::Cow;

mod logins;

/// The version of what [`secrets`] takes out. **Raise it with any change to
/// what it leaves of a text** (a shape read otherwise, a mark reworded):
/// Memory's curated index is redacted again, every document, the first time
/// a build with another version opens a record (`crate::curated`), and only
/// then. A prefix or a name added to, or taken out of, [`TOKEN_PREFIXES`],
/// [`LONG_NAMES`], [`SHORT_NAMES`] or the words a login is told by
/// ([`logins::WORDS`]) needs no new version: [`fingerprint`] tells it. A
/// test holds this version to the code of both files, so none of it changes
/// unseen (`the_rules_change_only_with_their_version`).
///
/// Version 2: logins as people write them down ([`logins`]).
/// Version 3: a label closed by nested emphasis, an HTML tag or a bracket
/// (`**_Password:_** …`, `<b>Password:</b> …`, `[Password]: …`), a password
/// below its user name with the next label after it, what version 2 left
/// after a label it took the closing marks of for its value, a password that
/// starts as a placeholder and closes none (`${A:+x7…`, `$(x…`, `<x…`), the
/// one a placeholder gives where its name is not set (`${NAME:-…}`), and what
/// follows a value longer than what is looked at of one.
/// Version 4: the password after a user name in brackets or quotes
/// (`Password: (root@pam) …`), and one in the brackets between a label and
/// its mark (`password (rack42, pass: …): …`).
/// Version 5: a password whose only word is one a label may be, a `:` or `=`
/// after it (`_Password:_ $(!![!!:OK:[!!`), one that ends as a label does
/// (`;NUfg%A<}7g2_pW:`), and one beside a user name that starts as a label
/// (`K3-Pat%Qu_;…`).
/// Version 6: a password that holds a closing tag and a `<` after it
/// (`…</p><a!a0`), or a label's word in more marks than a label has
/// (`((((((((((user:`, `-#&+|/<>*-OK====`); and the next label kept where
/// digits are in it (`…,DB2Password: …`) or code sets a field by it; and one
/// that starts as JSON's numbers do, its label in no quotes (`0,'A':!a00a`).
/// Version 7: what a label gives that follows a secret with no space between
/// (`Password: …</td><td>Token: …`, `token: cfg.secret = …`) or in the same
/// quotes (`cookie="[redacted token]; session=…"`); all of what a
/// field in a chain is set to (`password = self.password="two words"`); a
/// password that ends in a closing tag cut short (`…</p></abc`) or in labels
/// joined by more marks than one (`ok/#&+|no=`); and a tag with attributes
/// kept after one, whatever its name (`…</p><my-row id="x">`).
/// Version 8: what a label gives in quotes that were taken for the end of a
/// value before it (`"…?key=", session = "…"`), also where quotes in that one
/// never close (`'…?key: db_pass="; pw='; password="…"`).
pub(crate) const RULES_VERSION: u32 = 8;

/// What the rules are now, for whoever keeps redacted text and redacts it
/// again once they change: [`RULES_VERSION`] and [`fingerprint`]. Memory's
/// curated index and the hub's store of past sessions both keep this.
pub fn rules() -> String {
    format!("{RULES_VERSION}-{:016x}", fingerprint())
}

/// A stable stamp of the words secrets are told by, as the tables of this
/// file hold them: another where any of them is changed.
pub(crate) fn fingerprint() -> u64 {
    let names: Vec<&[&str]> = [LONG_NAMES, SHORT_NAMES].iter().chain(logins::WORDS).copied().collect();
    fingerprint_of(TOKEN_PREFIXES, &names)
}

/// FNV-1a, 64 bits, over each table's length, then its words, each ended
/// by a byte no text holds.
fn fingerprint_of(prefixes: &[(&str, usize)], tables: &[&[&str]]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: &[u8]| {
        for byte in bytes.iter().chain(&[0xff]) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    add(&(prefixes.len() as u64).to_le_bytes());
    for (prefix, least) in prefixes {
        add(prefix.as_bytes());
        add(&(*least as u64).to_le_bytes());
    }
    for names in tables {
        add(&(names.len() as u64).to_le_bytes());
        for name in *names {
            add(name.as_bytes());
        }
    }
    hash
}

/// What a redacted token reads as.
pub const TOKEN: &str = "[redacted token]";
/// What a redacted private key block reads as.
pub const PRIVATE_KEY: &str = "[redacted private key]";
/// What a redacted value reads as.
pub const VALUE: &str = "[redacted]";

/// `text` with every secret it holds redacted; borrowed when it holds none.
pub fn secrets(text: &str) -> Cow<'_, str> {
    // Most text holds none: one look for anything that could start one.
    if !could_hold(text) {
        return Cow::Borrowed(text);
    }
    let out = pem_blocks(text);
    let out = tokens(&out);
    // Before the assignments: they take a login's user for its value, and
    // stop at a mark inside a password.
    let out = logins::logins(&out);
    let out = assignments(&out);
    let out = cards(&out);
    if out == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(out)
    }
}

/// Whether anything in `text` could start a secret: a digit run long
/// enough for a card or a bot token, a PEM header, a token's prefix,
/// `Bearer` or a word that names a secret.
fn could_hold(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("-----begin") || lower.contains("bearer") || lower.contains("eyj") {
        return true;
    }
    if TOKEN_PREFIXES.iter().any(|(prefix, _)| lower.contains(&prefix.to_ascii_lowercase())) {
        return true;
    }
    if LONG_NAMES.iter().chain(SHORT_NAMES).any(|name| lower.contains(name)) || logins::could_hold(&lower) {
        return true;
    }
    let mut run = 0usize;
    for b in text.bytes() {
        if b.is_ascii_digit() {
            run += 1;
            if run >= 4 {
                return true;
            }
        } else if !(b == b' ' || b == b'-') {
            run = 0;
        }
    }
    false
}

// ------------------------------------------------------------------- PEM

/// Whether a line is part of a key's body: base64 alone, or one of the
/// headers an encrypted PEM block carries.
fn key_line(line: &str) -> bool {
    // A line as written in a quote (`> `) or with a Windows line end.
    let line = line.trim().trim_start_matches(['>', ' ']).trim_end_matches('\r').trim();
    !line.is_empty() && (line.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) || line.starts_with("Proc-Type:") || line.starts_with("DEK-Info:"))
}

/// Private key blocks, header to `END` line, as one mark. Only the key's
/// own lines go with it: where a header is named in prose, or a block has
/// no `END`, what follows its body (the first line that is not base64) is
/// kept, never the rest of the text.
///
/// One pass: the next `END` marker is looked for once and remembered
/// ([`NextEnd`]), so many headers before one `END`, or none, never read
/// the text again each.
fn pem_blocks(text: &str) -> String {
    const BEGIN: &str = "-----BEGIN ";
    let mut out = String::with_capacity(text.len());
    let mut ends = NextEnd::default();
    // Copied to `out` up to `kept`; headers looked for from `scan`.
    let (mut kept, mut scan) = (0usize, 0usize);
    while let Some(start) = find_ci(&text[scan..], BEGIN).map(|n| scan + n) {
        let after = start + BEGIN.len();
        let Some(close) = text[after..].find("-----").map(|n| after + n) else { break };
        let label = &text[after..close];
        if label.contains('\n') {
            // No header: its dashes may be the next header's own, so look
            // again just past this one, never past them.
            scan = after;
            continue;
        }
        if !label.to_ascii_uppercase().contains("PRIVATE KEY") {
            // Not a key's: its closing dashes may open the next header on
            // the same line (`-----BEGIN notes -----BEGIN RSA PRIVATE
            // KEY-----`), so look again from them, never past them.
            scan = close;
            continue;
        }
        out.push_str(&text[kept..start]);
        out.push_str(PRIVATE_KEY);
        // Past its dashes, unless they open the next header (a header
        // with no dashes of its own just before a real one): those stay
        // whole, for the next look to find that key.
        let body = marker_close_end(text, close);
        // Its END within reach: everything to it goes, however its lines
        // are written (escaped `\n` on one line in JSON or a `.env`, CRLF,
        // a quote's `> `). Else only its own lines go, escaped or not.
        let end = private_key_end(text, body, &mut ends).or_else(|| escaped_body_end(text, body)).unwrap_or_else(|| line_body_end(text, body));
        (kept, scan) = (end, end);
    }
    out.push_str(&text[kept..]);
    out
}

/// The first `-----END ` marker at or after a place, and where the
/// `-----` closing its label is, remembered: asked again from anywhere
/// before it, it is not looked for again.
#[derive(Default)]
struct NextEnd {
    /// Looked for from here; `None` before the first look.
    from: Option<usize>,
    /// The marker's start and its label's close, or `None` for no marker
    /// in the rest of the text.
    found: Option<(usize, Option<usize>)>,
}

impl NextEnd {
    const MARK: &'static str = "-----END ";

    fn at_or_after(&mut self, text: &str, at: usize) -> Option<(usize, Option<usize>)> {
        if let Some(from) = self.from {
            match self.found {
                Some((end, close)) if from <= at && at <= end => return Some((end, close)),
                None if from <= at => return None,
                _ => {}
            }
        }
        let found = find_ci(&text[at..], Self::MARK).map(|n| {
            let end = at + n;
            let label_from = end + Self::MARK.len();
            (end, text[label_from..].find("-----").map(|n| label_from + n))
        });
        (self.from, self.found) = (Some(at), found);
        found
    }
}

/// The most bytes between a private key's header and its END line that
/// are taken as its body, whatever its lines look like.
const PRIVATE_KEY_SPAN: usize = 16 * 1024;

/// Where a private key's END marker ends, for a header ending at `body`:
/// the first `END` after it, where that is a private key's and is within
/// [`PRIVATE_KEY_SPAN`].
fn private_key_end(text: &str, body: usize, ends: &mut NextEnd) -> Option<usize> {
    let mut limit = (body + PRIVATE_KEY_SPAN).min(text.len());
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    let (end, close) = ends.at_or_after(text, body)?;
    let close = close.filter(|&close| close + 5 <= limit)?;
    let label = &text[end + NextEnd::MARK.len()..close];
    (label.to_ascii_uppercase().contains("PRIVATE KEY") && !label.contains('\n')).then(|| marker_close_end(text, close))
}

/// Where a marker whose label closes at `close` ends, an `END` marker's
/// or a key header's (`-----BEGIN RSA PRIVATE KEY-----`) alike: past its
/// dashes, unless they open the next header (`…KEY-----BEGIN RSA PRIVATE
/// KEY-----`), which is then left whole for the next look.
fn marker_close_end(text: &str, close: usize) -> usize {
    if starts_with_ci(&text[close..], "-----BEGIN ") {
        close
    } else {
        close + 5
    }
}

/// Whether `text` starts with `prefix` (ASCII), any case.
fn starts_with_ci(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// A base64 byte, as a key's body is written.
fn base64_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')
}

/// How many bytes from `at` are a key's base64, an escaped `/` (`\/`, as
/// JSON and PHP may write it) taken as part of it.
fn escaped_base64_run(bytes: &[u8], at: usize) -> usize {
    let mut to = at;
    while to < bytes.len() {
        if base64_byte(bytes[to]) {
            to += 1;
            continue;
        }
        let slashes = bytes[to..].iter().take_while(|&&b| b == b'\\').count();
        if slashes > 0 && bytes.get(to + slashes) == Some(&b'/') {
            to += slashes + 1;
            continue;
        }
        break;
    }
    to - at
}

/// Where a run of escaped line ends (`\n`, `\r\n`, `\\n`: backslashes and
/// an `n` or `r`) that starts at `at` stops; `None` where there is none.
fn escaped_break(bytes: &[u8], at: usize) -> Option<usize> {
    let mut to = at;
    loop {
        let slashes = bytes[to..].iter().take_while(|&&b| b == b'\\').count();
        match bytes.get(to + slashes) {
            Some(b'n' | b'r') if slashes > 0 => to += slashes + 1,
            _ => break,
        }
    }
    (to > at).then_some(to)
}

/// Where the body of a key escaped onto one line (as JSON or a `.env`
/// holds it) ends, for a header ending at `body` with no END in reach: a
/// snippet cut off, or a read stopped partway through the key. Its lines
/// go while each is base64 or one of an encrypted key's headers; `None`
/// where no escaped line end follows the header.
fn escaped_body_end(text: &str, body: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut end, mut at) = (body, body);
    while let Some(line) = escaped_break(bytes, at) {
        let rest = &text[line..];
        if rest.starts_with("Proc-Type:") || rest.starts_with("DEK-Info:") {
            let to = line + bytes[line..].iter().position(|&b| b == b'\\' || b == b'\n').unwrap_or(rest.len());
            (end, at) = (to, to);
            continue;
        }
        let run = escaped_base64_run(bytes, line);
        let to = line + run;
        match bytes.get(to) {
            // A whole line: on to the next.
            None | Some(b'\\') if run > 0 => (end, at) = (to, to),
            // A blank line (after an encrypted key's headers): on, but
            // its line end is kept unless more key follows.
            Some(b'\\') => at = to,
            // A line cut short by what is not base64: its run goes where
            // it is long enough to be a key's, or a quote closes it after
            // other lines of the key.
            Some(&b) => {
                if run >= 16 || (run > 0 && end > body && matches!(b, b'"' | b'\'')) {
                    end = to;
                }
                break;
            }
            None => break,
        }
    }
    (end > body).then_some(end)
}

/// Where the body of a key written on its own lines ends, for a header
/// ending at `body` with no END in reach. A header named in a sentence
/// (more than blanks after it on its line) has none.
fn line_body_end(text: &str, body: usize) -> usize {
    let bytes = text.as_bytes();
    let mut at = body;
    while at < bytes.len() && bytes[at] != b'\n' {
        if !bytes[at].is_ascii_whitespace() {
            return body;
        }
        at += 1;
    }
    let (mut header_seen, mut has_body) = (false, false);
    while at < text.len() {
        let from = if text[at..].starts_with('\n') { at + 1 } else { at };
        let end = text[from..].find('\n').map_or(text.len(), |n| from + n);
        let line = &text[from..end];
        if let Some(n) = find_ci(line, "-----END ").filter(|&n| line[..n].trim().is_empty()) {
            let tail_from = from + n + 9;
            return text[tail_from..end].find("-----").map_or(end, |close| marker_close_end(text, tail_from + close));
        }
        let keyish = key_line(line) || (line.trim().is_empty() && header_seen);
        if !keyish {
            // A last line cut short (`…`, a closing `"}`): its run goes
            // where it is long enough to be a key's, or a quote closes it
            // after other lines of the key, as on one escaped line.
            let lead = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
            let bytes = line.as_bytes();
            let run = bytes[lead..].iter().take_while(|&&b| base64_byte(b)).count();
            if run >= 16 || (run > 0 && has_body && matches!(bytes.get(lead + run).copied(), Some(b'"' | b'\''))) {
                at = from + lead + run;
            }
            break;
        }
        has_body |= key_line(line) && !line.trim_start().starts_with("Proc-Type:") && !line.trim_start().starts_with("DEK-Info:");
        header_seen = line.trim_start().starts_with("Proc-Type:") || line.trim_start().starts_with("DEK-Info:");
        at = end;
    }
    at
}

/// The first place `needle` (ASCII) is in `hay`, any case.
fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&at| h[at..at + n.len()].eq_ignore_ascii_case(n) && hay.is_char_boundary(at))
}

// ---------------------------------------------------------------- tokens

/// A token's prefix, and the fewest characters a token with it has in all.
const TOKEN_PREFIXES: &[(&str, usize)] = &[
    ("sk-", 20),
    ("sk_live_", 24),
    ("sk_test_", 24),
    ("rk_live_", 24),
    ("sk_", 24),
    ("pplx-", 30),
    ("hf_", 30),
    ("lin_api_", 30),
    ("npm_", 30),
    ("ghp_", 24),
    ("gho_", 24),
    ("ghu_", 24),
    ("ghs_", 24),
    ("ghr_", 24),
    ("github_pat_", 30),
    ("xoxb-", 15),
    ("xoxp-", 15),
    ("xoxa-", 15),
    ("xoxr-", 15),
    ("xoxs-", 15),
    ("xapp-", 15),
    ("glpat-", 20),
    ("gldt-", 20),
    ("AKIA", 20),
    ("AIza", 35),
];

/// The prefixes forges begin their tokens with: GitHub's OAuth, personal,
/// user-to-server, server-to-server, refresh and fine-grained ones, and
/// GitLab's personal and deploy ones. Each is in [`TOKEN_PREFIXES`] too. The
/// hub hides what follows one in a tool's words whether or not it reads as
/// random, so a prefix ordinary words begin with (`sk-`, `npm_`) has no
/// place here.
pub const FORGE_TOKEN_PREFIXES: &[&str] = &["github_pat_", "gho_", "ghp_", "ghu_", "ghs_", "ghr_", "glpat-", "gldt-"];

/// A character a token may hold.
fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '=' | '+' | '/')
}

/// Whether a token's body reads as random, not words: a part (between
/// `-`, `_` or `.`) of ten characters or more that mixes letters and
/// digits, or of sixteen or more that mixes cases. `sk-learn-intro-to-
/// pipelines` is words; `sk-ant-api03-AbCd…` is not.
fn random_body(body: &str) -> bool {
    body.split(['-', '_', '.']).any(|part| {
        let (letters, digits) = (part.bytes().any(|b| b.is_ascii_alphabetic()), part.bytes().any(|b| b.is_ascii_digit()));
        let (upper, lower) = (part.bytes().any(|b| b.is_ascii_uppercase()), part.bytes().any(|b| b.is_ascii_lowercase()));
        (part.len() >= 10 && letters && digits) || (part.len() >= 16 && upper && lower)
    })
}

/// Whether what follows a GitLab prefix reads as its token: twenty
/// characters or more of base64url, whose own `-` and `_` may leave no part
/// long enough for [`random_body`] (`glpat-aB3_dE5-gH7_…`). So the whole of
/// it is weighed: an upper case letter, and two places at least within its
/// parts where the kind of character changes (upper case, lower case,
/// digit). Words and dates joined by dashes have none, a capital that begins
/// a word being no change, nor one that begins a word joined to the last
/// ([`joined_words`]: `glpat-GitLab-token-rotation`), and a version or a
/// quarter has one (`glpat-Rotation-2026-12-23`,
/// `glpat-expiry-runbook-2026-Q4`). Two such with a capital among them
/// (`glpat-EXPIRY-RUNBOOK-Q4-2026-V2`), or a part that is not words alone
/// (`glpat-K8s-rotation-runbook`), are taken for a token: better that than a
/// token kept. Of random bodies of twenty characters, some 4 in 100,000 read
/// as words.
fn gitlab_body(body: &str) -> bool {
    let kind = |b: u8| (b.is_ascii_digit(), b.is_ascii_uppercase());
    let body = body.as_bytes();
    let body = &body[..body.iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))).unwrap_or(body.len())];
    let changes = |part: &[u8]| {
        if joined_words(part) {
            return 0;
        }
        let capital = part.len() > 1 && part[0].is_ascii_uppercase() && part[1].is_ascii_lowercase();
        part.windows(2).skip(usize::from(capital)).filter(|two| kind(two[0]) != kind(two[1])).count()
    };
    body.len() >= 20 && body.iter().any(u8::is_ascii_uppercase) && body.split(|b| matches!(b, b'-' | b'_')).map(changes).sum::<usize>() >= 2
}

/// Whether a part is words joined by their capitals alone, each a capital
/// and two lower case letters or more (`GitLab`, `TypeScript`, `Rotation`).
fn joined_words(part: &[u8]) -> bool {
    let mut rest = part;
    while let [first, after @ ..] = rest {
        let small = after.iter().take_while(|b| b.is_ascii_lowercase()).count();
        if !first.is_ascii_uppercase() || small < 2 {
            return false;
        }
        rest = &after[small..];
    }
    !part.is_empty()
}

/// Whether a run of token characters is a token.
fn is_token(run: &str) -> bool {
    for (prefix, least) in TOKEN_PREFIXES {
        if run.starts_with(prefix) && run.len() >= *least {
            // AKIA ids are upper case letters and digits alone.
            if *prefix == "AKIA" {
                return run.len() == 20 && run.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
            }
            let body = &run[prefix.len()..];
            return random_body(body) || (matches!(*prefix, "glpat-" | "gldt-") && gitlab_body(body));
        }
    }
    is_jwt(run)
}

/// Three base64url parts joined by dots, the first a JSON object's start.
fn is_jwt(run: &str) -> bool {
    // Every word of a text is asked: most are told apart by their start.
    if !run.starts_with("eyJ") {
        return false;
    }
    let parts: Vec<&str> = run.split('.').collect();
    parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts.iter().all(|p| p.len() >= 8 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'='))
}

/// What follows `Bearer`: a token only where it reads as one (random, or
/// a JSON web token), never a word or a path.
fn bearer_token(run: &str) -> bool {
    // A path starts with `/` or names a scheme; an opaque token may hold
    // `/`, `+` and `=` (base64).
    let path = run.starts_with('/') || run.contains("://");
    run.len() >= 16 && !path && (is_jwt(run) || random_body(run) || (run.bytes().any(|b| b.is_ascii_digit()) && run.bytes().any(|b| b.is_ascii_alphabetic())))
}

fn tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut bearer_next = false;
    let mut last = 0usize;
    let mut skip_to = 0usize;
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if start < skip_to || !token_char(c) {
            continue;
        }
        let mut end = start + c.len_utf8();
        while let Some(&(at, next)) = chars.peek() {
            if !token_char(next) {
                break;
            }
            end = at + next.len_utf8();
            chars.next();
        }
        // A sentence's full stop is no part of a token.
        let run = text[start..end].trim_end_matches('.');
        let run_end = start + run.len();
        let starts_clean = start == 0 || !text[..start].ends_with(|p: char| p.is_ascii_alphanumeric());
        // A bot token: its id's digits, `:`, then its secret.
        if starts_clean && (8..=10).contains(&run.len()) && run.bytes().all(|b| b.is_ascii_digit()) && text[run_end..].starts_with(':') {
            let secret: String = text[run_end + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).collect();
            if secret.len() >= 30 {
                out.push_str(&text[last..start]);
                out.push_str(TOKEN);
                last = run_end + 1 + secret.len();
                skip_to = last;
                bearer_next = false;
                continue;
            }
        }
        // The whole run, or a part of it after `=` or `/` (`key=AIza…`,
        // `GH_PAT=ghp_…`, `session=eyJ…`).
        let parts = run.bytes().enumerate().filter(|&(n, b)| matches!(b, b'=' | b'/') && n + 1 < run.len()).map(|(n, _)| n + 1);
        let found = starts_clean.then_some(0).into_iter().chain(parts).find(|&from| is_token(&run[from..]) || (from == 0 && bearer_next && bearer_token(run)));
        if let Some(from) = found {
            out.push_str(&text[last..start + from]);
            out.push_str(TOKEN);
            last = run_end;
        }
        bearer_next = run.eq_ignore_ascii_case("bearer");
    }
    out.push_str(&text[last..]);
    out
}

// ----------------------------------------------------------- assignments

/// Words that name a secret, as the end of a name (`DB_PASSWORD`,
/// `client_secret`, `apiKey`), lower case.
const LONG_NAMES: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "secret_key",
    "private_key",
    "access_token",
    "auth_token",
    "refresh_token",
    "client_secret",
    "credentials",
    "credential",
];

/// Short words that name a secret only as the whole name, or after `_` or
/// `-` (`GH_PAT`, `session`, never `monkey`).
const SHORT_NAMES: &[&str] = &["secret", "token", "key", "pat", "jwt", "session", "pwd", "cookie"];

/// Whether a name names a secret: `Some(true)` by one of [`LONG_NAMES`]
/// (a password, a key: its value is always redacted), `Some(false)` by
/// one of [`SHORT_NAMES`] alone (`Token: the budget` may be prose).
fn names_secret(name: &str) -> Option<bool> {
    if LONG_NAMES.iter().any(|long| name.ends_with(long)) {
        return Some(true);
    }
    // The name itself, or its last part after `_` or `-`. Nothing is
    // allocated for a name that is none of them.
    SHORT_NAMES.iter().any(|short| name.strip_suffix(short).is_some_and(|before| before.is_empty() || before.ends_with(['_', '-']))).then_some(false)
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether an unquoted value after `name: ` reads as prose, not a secret:
/// a plain word (`Token: the budget`, `Secret: use the vault`) or a path
/// (`pwd: /home/…`).
fn prose(value: &str) -> bool {
    if value.starts_with(['/', '~', '.']) {
        return true;
    }
    let mut chars = value.chars();
    let first = chars.next();
    value.len() <= 12 && value.chars().all(|c| c.is_ascii_alphabetic()) && first.is_some() && chars.all(|c| c.is_ascii_lowercase())
}

/// The most bytes of a quoted value read to its closing quote.
const QUOTED_MOST: usize = 256;
/// What every mark left for a secret starts with ([`VALUE`], [`TOKEN`],
/// [`PRIVATE_KEY`]).
const REDACTED: &str = "[redacted";

/// Whether a quote may open a value by what is right after it, and not only
/// close one: no space, and nothing that goes on after a value in quotes.
fn opens(next: Option<&u8>) -> bool {
    next.is_some_and(|b| !b.is_ascii_whitespace() && !b",;.:)]}>+".contains(b))
}

fn assignments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    // Where the last value ends that it read: a label in it is read no more.
    let mut past = 0usize;
    // Where the last one in quotes does.
    let mut closed = 0usize;
    let mut at = 0usize;
    // Where the quotes end that it reads on in, past a mark at their start:
    // the single and the double ones, since either may hold the other.
    let mut shut = [usize::MAX; 2];
    let bytes = text.as_bytes();
    // Puts a mark for what is from `from` to `to`, or lets the last one stand
    // for it as well where that goes as far.
    let hide = |out: &mut String, last: &mut usize, from: usize, to: usize| {
        if from >= *last {
            out.push_str(&text[*last..from]);
            out.push_str(VALUE);
        }
        *last = to.max(*last);
    };
    while at < bytes.len() {
        let c = bytes[at] as char;
        if !name_char(c) || (at > 0 && name_char(bytes[at - 1] as char)) {
            at += 1;
            continue;
        }
        let mut end = at;
        while end < bytes.len() && name_char(bytes[end] as char) {
            end += 1;
        }
        // Then `:` or `=`, with spaces and a quote around it: looked for
        // before the name is, since most words are followed by neither.
        let mut p = end;
        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t' | b'"' | b'\'') {
            p += 1;
        }
        if p >= bytes.len() || !matches!(bytes[p], b':' | b'=') {
            at = end;
            continue;
        }
        let Some(long) = names_secret(&text[at..end].to_ascii_lowercase()) else {
            at = end;
            continue;
        };
        let colon = bytes[p] == b':';
        p += 1;
        let spaced = p < bytes.len() && matches!(bytes[p], b' ' | b'\t');
        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t') {
            p += 1;
        }
        // Within a value redacted already: only what is given past it is left,
        // and past one in quotes, only right at their end.
        if p < past || (at < closed && p != closed) {
            at = end;
            continue;
        }
        // Redacted already: read on right after the mark, since the next
        // label may follow it with no space (`[redacted]</td><td>Token: …`,
        // `[redacted].password = …`).
        if text[p..].starts_with(REDACTED) {
            at = p + REDACTED.len();
            continue;
        }
        // A quoted value: to its closing quote on the same line, or to the
        // end of the quotes it is in. Theirs opens nothing (`…?key=" + key`),
        // unless what may be a value is right after it.
        if p < bytes.len() && (!shut.contains(&p) || opens(bytes.get(p + 1))) && matches!(bytes[p], b'"' | b'\'') {
            let quote = bytes[p];
            let from = p + 1;
            let limit = text.len().min(from + QUOTED_MOST);
            let ends = (from..limit).find(|n| bytes[*n] == b'\n' || bytes[*n] == quote || shut.contains(n));
            let close = ends.filter(|n| bytes[*n] != b'\n');
            // The quote that closed the last value, or those around a mark, may
            // open this one instead, where the one before it was an end
            // (`"…?key=", session = "…"`). What it would hold goes too, and is
            // read on in as where it opens nothing: this only ever hides more.
            if p == closed || shut.contains(&p) {
                if let Some(close) = close.filter(|close| *close > from && !text[from..].starts_with(REDACTED)) {
                    hide(&mut out, &mut last, from, close);
                }
                at = from;
                continue;
            }
            if let Some(close) = close {
                // Redacted already, or its start is: the next label may be in
                // the same quotes (`"[redacted token]; session=…"`).
                if text[from..close].starts_with(REDACTED) {
                    shut[usize::from(quote == b'"')] = close;
                    at = from + REDACTED.len();
                    continue;
                }
                if close > from {
                    hide(&mut out, &mut last, from, close);
                    (past, closed) = (close, close);
                }
                // For a label at its very end.
                at = from;
                continue;
            }
        }
        let value_start = p;
        while p < bytes.len() && !matches!(bytes[p], b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b',' | b';' | b'`' | b'&') {
            p += 1;
        }
        while p > value_start && !text.is_char_boundary(p) {
            p -= 1;
        }
        let value = text[value_start..p].trim_end_matches('.');
        // Prose only after a short name (`Token: the budget`), never after
        // a password's or a key's (`password: changeme`).
        let words = !long && colon && spaced && prose(value);
        // Nor what closes around the name: `**_Password:_** …`.
        let closes = !spaced && bytes.get(p).is_some_and(u8::is_ascii_whitespace) && logins::closes_label(value);
        if value.chars().count() >= 3 && !words && !closes && !variable(value) {
            past = value_start + value.len();
            hide(&mut out, &mut last, value_start, past);
        }
        // The value may end in the next label (`Token: …</td><td>Secret: …`,
        // `token: cfg.secret = …`): what that one gives is read as well. Never
        // where a plain word is all of it: a type's name (`key: Key = …`).
        at = if words && value.bytes().all(|b| b.is_ascii_alphabetic()) { p } else { value_start };
    }
    out.push_str(&text[last..]);
    out
}

/// Whether a value only names where a secret is kept: `${DB_PASSWORD}`.
fn variable(value: &str) -> bool {
    value.strip_prefix("${").and_then(|rest| rest.strip_suffix('}')).is_some_and(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

// ----------------------------------------------------------------- cards

/// Whether `digits` pass the Luhn check.
fn luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (n, d) in digits.iter().rev().enumerate() {
        let mut v = u32::from(*d);
        if n % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum.is_multiple_of(10)
}

/// Card numbers, in groups (one space or dash between) or not: of the
/// groups that follow one another, the longest run of whole groups that
/// starts as a card does (2 to 6), holds 13 to 19 digits and passes Luhn,
/// tried from each group in turn, so a quantity before it (`qty 2 4111…`)
/// or an expiry or code after it (`… 1111 12/28`, `… 1111 123`) never
/// hides it.
fn cards(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut at = 0usize;
    while at < bytes.len() {
        if !bytes[at].is_ascii_digit() || (at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')) {
            at += 1;
            continue;
        }
        // Groups of digits, one space or dash between.
        let mut groups: Vec<(usize, usize)> = Vec::new();
        let mut p = at;
        loop {
            let from = p;
            while p < bytes.len() && bytes[p].is_ascii_digit() {
                p += 1;
            }
            groups.push((from, p));
            if groups.len() < 12 && p + 1 < bytes.len() && matches!(bytes[p], b' ' | b'-') && bytes[p + 1].is_ascii_digit() {
                p += 1;
                continue;
            }
            break;
        }
        let run_end = groups.last().map_or(at, |g| g.1);
        // A date (`2026-12-10`) is never part of a card.
        let mut dated = vec![false; groups.len()];
        for k in 0..groups.len().saturating_sub(2) {
            let lens = (groups[k].1 - groups[k].0, groups[k + 1].1 - groups[k + 1].0, groups[k + 2].1 - groups[k + 2].0);
            if lens == (4, 2, 2) && bytes[groups[k].1] == b'-' && bytes[groups[k + 1].1] == b'-' {
                dated[k] = true;
                dated[k + 1] = true;
                dated[k + 2] = true;
            }
        }
        let mut gi = 0usize;
        while gi < groups.len() {
            let first = bytes[groups[gi].0] - b'0';
            let mut found: Option<usize> = None;
            if (2..=6).contains(&first) {
                let mut digits: Vec<u8> = Vec::new();
                for (gj, &(from, to)) in groups.iter().enumerate().skip(gi) {
                    if dated[gj] {
                        break;
                    }
                    digits.extend(bytes[from..to].iter().map(|b| b - b'0'));
                    if digits.len() > 19 {
                        break;
                    }
                    let clean = to >= bytes.len() || !(bytes[to].is_ascii_alphanumeric() || bytes[to] == b'_');
                    if (13..=19).contains(&digits.len()) && clean && luhn(&digits) {
                        found = Some(gj);
                    }
                }
            }
            match found {
                Some(gj) => {
                    let (from, to) = (groups[gi].0, groups[gj].1);
                    let tail: String = text[from..to].chars().filter(char::is_ascii_digit).collect::<String>();
                    out.push_str(&text[last..from]);
                    out.push_str("****");
                    out.push_str(&tail[tail.len() - 4..]);
                    last = to;
                    gi = gj + 1;
                }
                None => gi += 1,
            }
        }
        at = run_end.max(at + 1);
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any word secrets are told by added, taken out, moved to another
    /// table or read from another length is told by the fingerprint.
    #[test]
    fn the_fingerprint_tells_any_change_to_the_words_secrets_are_told_by() {
        let (prefixes, long, short): (&[(&str, usize)], &[&str], &[&str]) = (&[("sk-", 20), ("hf_", 30)], &["password", "apikey"], &["token", "key"]);
        let others = [
            fingerprint_of(&[("sk-", 20), ("hf_", 30), ("npm_", 30)], &[long, short]),
            fingerprint_of(&[("sk-", 20)], &[long, short]),
            fingerprint_of(&[("sk-", 21), ("hf_", 30)], &[long, short]),
            fingerprint_of(prefixes, &[&["password"], short]),
            fingerprint_of(prefixes, &[&["password", "api", "key"], short]),
            fingerprint_of(prefixes, &[&["password"], &["apikey", "token", "key"]]),
            fingerprint_of(prefixes, &[long, &["token", "key", "pat"]]),
            fingerprint_of(prefixes, &[long, short, &[]]),
            fingerprint_of(prefixes, &[long, short, &["root"]]),
            fingerprint_of(prefixes, &[long, short]),
        ];
        assert_eq!(others.iter().collect::<std::collections::BTreeSet<_>>().len(), others.len(), "{others:x?}");
        assert_eq!(fingerprint(), fingerprint(), "the same each time");
        // The words a login is told by are among them, each table.
        let mut tables: Vec<&[&str]> = [LONG_NAMES, SHORT_NAMES].iter().chain(logins::WORDS).copied().collect();
        assert_eq!(fingerprint(), fingerprint_of(TOKEN_PREFIXES, &tables));
        for at in 0..tables.len() {
            let whole = std::mem::take(&mut tables[at]);
            assert_ne!(fingerprint(), fingerprint_of(TOKEN_PREFIXES, &tables), "without {whole:?}");
            tables[at] = whole;
        }
    }

    /// The code of the rules, at the version that says so: Memory's index is
    /// redacted again only where [`RULES_VERSION`] moves, so a rule changed
    /// without it would leave what is indexed already as it was. Where this
    /// fails, the code of `redact.rs` or `redact/logins.rs` changed: raise
    /// [`RULES_VERSION`] (of a table of words alone [`fingerprint`] tells
    /// already), then put here the version and the hash it gives now.
    /// Comments, blank lines, indents and tests are not in the hash.
    #[test]
    fn the_rules_change_only_with_their_version() {
        const MADE_AT: (u32, &str) = (8, "be16670aa1f7bac39bea26786f7ea38400a400516e32ff9400c6b3e674b882fd");
        let files = [include_str!("redact.rs"), include_str!("redact/logins.rs")];
        let code = |file: &'static str| {
            let rules = file.lines().map(str::trim).take_while(|line| *line != "mod tests {");
            rules.filter(|line| !line.is_empty() && !line.starts_with("//")).collect::<Vec<_>>()
        };
        let modules: Vec<&str> = files.into_iter().flat_map(code).filter(|line| line.ends_with(';') && line.split(' ').any(|word| word == "mod")).collect();
        assert_eq!(modules, ["mod logins;"], "a file of rules of its own is hashed here as well");
        let mut hash = <sha2::Sha256 as sha2::Digest>::new();
        for line in files.into_iter().flat_map(|file| code(file).into_iter().chain([""])) {
            sha2::Digest::update(&mut hash, format!("{line}\n"));
        }
        let hash: String = sha2::Digest::finalize(hash).iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!((RULES_VERSION, hash.as_str()), MADE_AT, "what is redacted may have changed: raise RULES_VERSION with it, then put its hash here");
    }

    #[test]
    fn plain_text_is_borrowed_untouched() {
        let text = "The kestrel survey moved to 2026-12-10; ask the owner before 9am. Build 1796929117736 ran.";
        assert!(matches!(secrets(text), Cow::Borrowed(_)));
        for prose in [
            "Token budgets and secret santa",
            "Token: the budget is fine",
            "Secret: use the vault",
            "pwd: /home/user/work",
            "read sk-learn-intro-to-pipelines-v2 first",
            "bearer authentication/oauth flows",
            "the monkey: banana",
            "rotate the password tomorrow",
        ] {
            assert_eq!(secrets(prose), prose, "{prose}");
        }
    }

    #[test]
    fn card_numbers_keep_their_last_four() {
        assert_eq!(secrets("pay with 4111 1111 1111 1111 today"), "pay with ****1111 today");
        assert_eq!(secrets("card 4242-4242-4242-4242."), "card ****4242.");
        assert_eq!(secrets("amex 378282246310005"), "amex ****0005");
        // An expiry or a code after it, a quantity before it.
        assert_eq!(secrets("4111 1111 1111 1111 12/28"), "****1111 12/28");
        assert_eq!(secrets("card 4111 1111 1111 1111 123 ok"), "card ****1111 123 ok");
        let qty = secrets("qty 2 4111 1111 1111 1111");
        assert!(qty.contains("****1111") && !qty.contains("4111 1111 1111"), "{qty}");
        // Fails Luhn, or starts as no card does, or sits inside a word: kept.
        assert_eq!(secrets("order 4111 1111 1111 1112"), "order 4111 1111 1111 1112");
        assert_eq!(secrets("at 1796929117736 ms"), "at 1796929117736 ms");
        assert_eq!(secrets("id x4111111111111111"), "id x4111111111111111");
    }

    #[test]
    fn tokens_and_bearers_are_redacted() {
        let said = "use sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv and ghp_0123456789abcdefghijABCDEFGHIJ now";
        assert_eq!(secrets(said), format!("use {TOKEN} and {TOKEN} now"));
        assert_eq!(secrets("slack xoxb-123456789012-1234567890123-AbCdEfGhIjKlMnOpQrStUvWx."), format!("slack {TOKEN}."));
        assert_eq!(secrets("Authorization: Bearer abcdefghijklmnopqrstuvwxyz012345"), format!("Authorization: Bearer {TOKEN}"));
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        assert_eq!(secrets(&format!("jwt {jwt}")), format!("jwt {TOKEN}"));
        assert_eq!(secrets("key AKIAIOSFODNN7EXAMPLE here"), format!("key {TOKEN} here"));
        for (given, kept) in [
            ("https://maps.example.com/api?key=AIzaSyA1b2C3d4E5f6G7h8I9j0KlMnOpQrStUvW", "https://maps.example.com/api?key="),
            ("GH_PAT=ghp_0123456789abcdefghijABCDEFGHIJ", "GH_PAT="),
            (&format!("cookie session={jwt}"), "cookie session="),
            ("stripe sk_live_51HabcDEFghiJKLmnoPQRstu12345678", "stripe "),
            ("pplx-a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8", ""),
            ("hf_AbCdEfGhIjKlMnOpQrStUvWxYz12345678", ""),
            ("bot 1234567890:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw1 here", "bot "),
        ] {
            let out = secrets(given);
            assert!(out.starts_with(kept) && out.contains(TOKEN), "{given} -> {out}");
        }
        assert!(secrets("bot 1234567890:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw1 here").ends_with(" here"));
        // Short or ordinary words are kept.
        assert_eq!(secrets("sk-short and task-list"), "sk-short and task-list");
    }

    /// GitLab's tokens are base64url: a `-` or `_` may fall anywhere in one.
    #[test]
    fn gitlab_tokens_are_redacted_wherever_their_dashes_fall() {
        for token in [
            "glpat-a1B2c3D4e5F6g7H8i9J0",
            "gldt-a1B2c3D4e5F6g7H8i9J0",
            // No part of ten characters.
            "glpat-aB3_dE5-gH7_jK9-mN1p",
            "glpat-aB3dE5gH7_jK9mN1pQ-s",
            "glpat--_aB3dE5g-H7_jK9mN1-",
            "gldt-aB3_dE5-gH7_jK9-mN1p",
            // Nor a lower case letter.
            "glpat-A1B2C3_D4E5-F6G7H8_I9J0",
            "gldt-A1B2C3_D4E5-F6G7H8_I9J0",
            // A routable one, its parts after `.`.
            "glpat-aB3_dE5-gH7_jK9-mN1pQ3s.01.0a1b2c3d4",
            // One part that reads as words hides none of the rest.
            "glpat-GitLab_dE5-gH7_jK9-m",
            "gldt-Token-aB3_dE5-gH7_jK",
            // Capitals that begin no word of three letters.
            "glpat-GiTlAb-ToKeNs-RoTaTe",
        ] {
            assert_eq!(secrets(token), TOKEN, "{token}");
            assert_eq!(secrets(&format!("use {token} now")), format!("use {TOKEN} now"));
            assert_eq!(secrets(&format!("GITLAB={token}")), format!("GITLAB={TOKEN}"));
        }
        for words in [
            "glpat-rotation-and-expiry-policy-v2",
            "gldt-rotation-and-expiry-policy",
            "the glpat- and gldt- prefixes",
            "glpat-short_1A2",
            // Dated and versioned, in either case.
            "docs/glpat-expiry-runbook-2026-q4.md",
            "docs/glpat-expiry-runbook-2026-Q4.md",
            "glpat-rotation-2026-12-23-notes",
            "glpat-Rotation-2026-12-23-Notes",
            "glpat-ROTATION-2026-12-23-NOTES",
            "gldt-deploy-token-guide-v1-2-3",
            "gldt-DEPLOY_TOKEN_GUIDE_V1_2_3",
            "glpat-rotation-k8s-e2e-v2-q4",
            // Words joined by their capitals.
            "glpat-GitLab-token-rotation",
            "glpat-GitHub-migration-notes",
            "gldt-TypeScript-client-guide",
            "docs/glpat-GitLab-runbook-2026-Q4.md",
        ] {
            assert_eq!(secrets(words), words);
        }
    }

    /// The hub hides the tokens of every forge known here, and no others.
    #[test]
    fn every_forges_prefix_is_a_tokens_and_none_is_left_out() {
        let forges: Vec<&str> = TOKEN_PREFIXES.iter().map(|(prefix, _)| *prefix).filter(|prefix| ["gh", "github", "gl"].iter().any(|forge| prefix.starts_with(forge))).collect();
        let (mut known, mut shared) = (forges, FORGE_TOKEN_PREFIXES.to_vec());
        known.sort_unstable();
        shared.sort_unstable();
        assert_eq!(known, shared);
    }

    #[test]
    fn assignments_keep_their_name_and_lose_their_value() {
        assert_eq!(secrets("password: hunter22"), format!("password: {VALUE}"));
        assert_eq!(secrets("DB_PASSWORD=s3cr3t-value; next"), format!("DB_PASSWORD={VALUE}; next"));
        assert_eq!(secrets("api_key = \"abc123xyz\""), format!("api_key = \"{VALUE}\""));
        assert_eq!(secrets("the client_secret:'q9q9q9'"), format!("the client_secret:'{VALUE}'"));
        // A quoted value goes whole, however many words.
        assert_eq!(secrets("password: 'my secret pass phrase' ok"), format!("password: '{VALUE}' ok"));
        assert_eq!(secrets("passphrase: \"correct horse battery staple\""), format!("passphrase: \"{VALUE}\""));
    }

    /// A login's password goes however people write it down, and only it:
    /// each text with its password, `{}` where that is.
    #[test]
    fn a_logins_password_is_redacted_however_it_is_written() {
        for (text, password) in [
            // `pass` and `pw`.
            ("pass: Kestrel77", "Kestrel77"),
            ("pass=dragonfly", "dragonfly"),
            ("DB_PASS=kestrel", "kestrel"),
            ("PW: K3strel!x", "K3strel!x"),
            ("pass: \"dragonfly\"", "dragonfly"),
            // Markdown around the label, the mark or the value.
            ("**Password**: kestrel", "kestrel"),
            ("**Password:** kestrel", "kestrel"),
            ("- **Password:** `kestrel`", "kestrel"),
            ("__Password:__ kestrel", "kestrel"),
            ("*Password*: **kestrel77**", "kestrel77"),
            ("`password`: kestrel", "kestrel"),
            ("password: `kestrel heron`", "kestrel heron"),
            ("**Pass:** Kestrel77", "Kestrel77"),
            ("**Token**: a1b2c3d4e5f6g7", "a1b2c3d4e5f6g7"),
            ("| Password | Kestrel77 |", "Kestrel77"),
            ("Password (root): kestrel", "kestrel"),
            ("Password:\nKestrel77\nnext", "Kestrel77"),
            // JSON inside JSON, and typographic quotes.
            ("{\\\"password\\\":\\\"kestrel\\\"}", "kestrel"),
            ("password: “kestrel heron”", "“kestrel heron”"),
            // Marks inside a password, past its first few characters.
            ("Password: K,3;st&rel", "K,3;st&rel"),
            // Sentences.
            ("the password is Kestrel77", "Kestrel77"),
            ("the password is Kestrel77.", "Kestrel77"),
            ("password is now `Kestrel77`, thanks", "Kestrel77"),
            ("The password for the gateway is Kestrel77", "Kestrel77"),
            ("password for root: Kestrel77", "Kestrel77"),
            ("Password - Kestrel77", "Kestrel77"),
            ("my password was 48151623", "48151623"),
            // A user name and its password.
            ("username root password Kestrel77", "Kestrel77"),
            ("user: root, pass: dragonfly", "dragonfly"),
            ("username: ops password: dragonfly", "dragonfly"),
            ("login: root / Kestrel77!", "Kestrel77!"),
            ("creds: root / kestrel", "kestrel"),
            ("creds root:Kestrel77", "Kestrel77"),
            ("username: ops Kestrel77", "Kestrel77"),
            ("Proxmox https://192.0.2.10:8006 root Kestrel77!", "Kestrel77!"),
            ("Proxmox https://pve.example.com:8006 root@pam Kestrel77", "Kestrel77"),
            ("set up 192.0.2.10 root:K3strel-Heron please", "K3strel-Heron"),
            ("192.0.2.10 | root | Kestrel77 | rack 4", "Kestrel77"),
            // Addresses.
            ("https://ops:kestrel@pve.example.com:8006/x", "kestrel"),
            ("postgres://app:K3s@trel@db.example.com/app", "K3s@trel"),
            ("clone https://ops:kes/trel@git.example.com/a.git", "kes/trel"),
            ("redis://:kestrel@localhost:6379", "kestrel"),
            ("https://a1b2c3d4e5f6a7@git.example.com/a.git", "a1b2c3d4e5f6a7"),
            ("root:Kestrel77@192.0.2.10", "Kestrel77"),
            // Marks that open a call, a tag, a path or a list in code.
            ("Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: aB3(xY9!z - set up", "aB3(xY9!z"),
            ("user: root, pass: (kestrel", "(kestrel"),
            ("user: root, pass: [Kes<trel>77", "[Kes<trel>77"),
            ("user: root, pass: ~/Kes`trel", "~/Kes`trel"),
            ("pass: \"Kes(trel77\"", "Kes(trel77"),
            ("{\"user\":\"root\",\"pass\":\"Kes(trel77\"}", "Kes(trel77"),
            ("login: root / Kes(trel)77!", "Kes(trel)77!"),
            ("https://192.0.2.10:8006 root Kes(trel)77!", "Kes(trel)77!"),
            ("https://192.0.2.10:8006 root ~Kes(trel)77!", "~Kes(trel)77!"),
            ("root password is Kes(trel77!", "Kes(trel77!"),
            ("user=root pass=Kes;tr&el,77 next", "Kes;tr&el,77"),
            ("pass: 'Kes'trel77! ok", "'Kes'trel77!"),
            // Accounts beside a host with no scheme.
            ("host: 192.0.2.10 pi Kestrel77", "Kestrel77"),
            ("server: localhost sa K3strel!", "K3strel!"),
            ("ip: 192.0.2.10 pi raspberry99", "raspberry99"),
            ("192.0.2.10 | pi | Kestrel77", "Kestrel77"),
            ("pve.example.com root Kestrel77!", "Kestrel77!"),
            ("pve.example.com pi Kestrel77!", "Kestrel77!"),
            // Labels joined to a name, or right after an account.
            ("ssh root@192.0.2.10 pass Kestrel77!", "Kestrel77!"),
            ("root pass Kestrel77!", "Kestrel77!"),
            ("pass is Kestrel77!", "Kestrel77!"),
            ("rootpass: Kestrel77!", "Kestrel77!"),
            ("dbpass=Kestrel77!", "Kestrel77!"),
            ("(root:Kestrel77@192.0.2.10)", "Kestrel77"),
            // A marked label after a user name, on its line: the label is no
            // password, and what follows it is.
            ("**URL:** https://192.0.2.10:8006 **User:** root@pam **Password:** Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 root@pam **Password:** Kestrel77!", "Kestrel77!"),
            ("user: root **password: Kestrel77**", "Kestrel77"),
            ("user: root *api_key: Kestrel77a1*", "Kestrel77a1"),
            ("user: root #password: Kestrel77!", "Kestrel77!"),
            ("user: root ~password: Kestrel77!", "Kestrel77!"),
            ("user: root &password: Kestrel77!", "Kestrel77!"),
            ("login: root / *password: Kestrel77*", "Kestrel77"),
            ("login: root / **password** = Kestrel77!", "Kestrel77!"),
            ("**User:** root - **Password:** Kestrel77!", "Kestrel77!"),
            ("**User:** root, **Password**: `Kestrel77!`", "Kestrel77!"),
            ("user: root **password** is Kestrel77!", "Kestrel77!"),
            ("**User:** root | **Pass:** dragonfly", "dragonfly"),
            // A label at the end of what is after the name.
            ("https://192.0.2.10 root db2/password: Kestrel77!", "Kestrel77!"),
            ("user: root **db/password:** Kestrel77!", "Kestrel77!"),
            // A password joined to the next label.
            ("login: root / Kestrel77!,host: 192.0.2.10", "Kestrel77!"),
            ("https://192.0.2.10 root Kestrel77!,user: ops", "Kestrel77!"),
            ("https://192.0.2.10 root Kestrel77!;**host:** a", "Kestrel77!"),
            ("192.0.2.10|root|Kestrel77!|user: ops", "Kestrel77!"),
            // Emphasis that closes after the mark.
            ("_Password:_ kestrel", "kestrel"),
            ("_User:_ root _Password:_ Kestrel;77", "Kestrel;77"),
            // Emphasis of two kinds, nested either way, the mark in or out.
            ("**_Password:_** kestrel", "kestrel"),
            ("_**Password:**_ kestrel", "kestrel"),
            ("***Password:*** kestrel", "kestrel"),
            ("__*Password:*__ kestrel", "kestrel"),
            ("___Password:___ kestrel", "kestrel"),
            ("**_Password_**: kestrel", "kestrel"),
            ("_**Password**_: kestrel", "kestrel"),
            ("**_Password:_** **kestrel**", "kestrel"),
            ("**_Pass:_** Kestrel77", "Kestrel77"),
            ("**_Token:_** a1b2c3d4e5f6g7", "a1b2c3d4e5f6g7"),
            ("**_Password:_**\nKestrel77", "Kestrel77"),
            ("user: root _**Password:**_ kestrel", "kestrel"),
            ("user: root _**Pass:**_ dragonfly", "dragonfly"),
            ("**_User:_** root **_Password:_** kestrel", "kestrel"),
            // Struck through, in HTML, or in brackets.
            ("~~Password:~~ kestrel", "kestrel"),
            ("~~Password~~: kestrel", "kestrel"),
            ("<b>Password:</b> kestrel", "kestrel"),
            ("<B>Password:</B> kestrel", "kestrel"),
            ("<b>Password:</b>\nKestrel77", "Kestrel77"),
            ("<li><strong>Password</strong>: kestrel</li>", "kestrel"),
            ("<b>User:</b> root <b>Password:</b> kestrel", "kestrel"),
            ("[Password]: kestrel", "kestrel"),
            ("[Password:] kestrel", "kestrel"),
            ("**[Password]:** kestrel", "kestrel"),
            ("[**Password**]: Kes/trel77", "Kes/trel77"),
            ("(Password): kestrel", "kestrel"),
            ("(Password:) kestrel", "kestrel"),
            ("user: root [Pass]: dragonfly", "dragonfly"),
            // Over lines.
            ("host: 192.0.2.10\nuser: root\nKestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006\nroot / Kestrel77!", "Kestrel77!"),
            ("192.0.2.10\r\nroot\r\nKestrel77!\r\nrack 4", "Kestrel77!"),
            ("Username\nroot\nPassword\nKestrel77!", "Kestrel77!"),
            ("user: root@pam\npass: dragonfly", "dragonfly"),
            // Below its user name or label, the next label after it.
            ("root\nKestrel77!,host: 192.0.2.10", "Kestrel77!"),
            ("root\nKestrel77!, host: 192.0.2.10", "Kestrel77!"),
            ("https://192.0.2.10\nroot\nKestrel77! | **host:** a | user: ops", "Kestrel77!"),
            ("user: root\nKestrel77!;host: 192.0.2.10", "Kestrel77!"),
            ("Password:\nKestrel77, host: rack4", "Kestrel77"),
            ("| User | Password |\n| root | Kestrel77! |", "Kestrel77!"),
            ("| Host | Root password | Rack |\n|---|:---:|---|\n| pve | `Kestrel77!` | r4 |", "Kestrel77!"),
            // A label in emphasis, a tag or brackets, then an account or the
            // next label: neither is the password, what follows it is.
            ("https://pve.example.com:8006 <strong>Username / Password</strong>: admin / Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 <b>User / password:</b> root / Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 ~~user/password~~: root / Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 [password]: root / Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 **_User / password:_** root / Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 _**Password**_: root / Kestrel77!", "Kestrel77!"),
            ("[Password]: password: Kestrel77!", "Kestrel77!"),
            ("<b>Password</b>: pass: Kestrel77!", "Kestrel77!"),
            ("<b>Login/password</b>: root / Kestrel77!", "Kestrel77!"),
            ("[Password]: password is Kestrel77!", "Kestrel77!"),
            ("192.0.2.10\n[password]:\nroot\nKestrel77!", "Kestrel77!"),
            ("_**Creds:**_ Kestrel77!", "Kestrel77!"),
            // A tag right after a user name opens the next field.
            ("<b>User:</b> root <b>password= Kestrel77!</b>", "Kestrel77!"),
            ("<strong>User:</strong> root <strong>password= Kestrel77!</strong>", "Kestrel77!"),
            ("<b>User:</b> root <b>api_key= Kestrel77!</b>", "Kestrel77!"),
            ("<b>User:</b> root <b>secret= Kestrel77!</b>", "Kestrel77!"),
            ("<b>User:</b> root <b>db_password= Kestrel77!</b>", "Kestrel77!"),
            ("<b>User:</b> root <b>password=</b> Kestrel77!", "Kestrel77!"),
            ("<b>User:</b> root <b>Password</b> is Kestrel77!", "Kestrel77!"),
            ("<h3>Password:</h3> Kestrel77!", "Kestrel77!"),
            ("https://192.0.2.10:8006 <b>User:</b> [**pass=Kestrel77!**] rack4b", "Kestrel77!"),
            // In a tag of its own, whatever comes after the tag.
            ("https://192.0.2.10 root / <code>Kestrel77!</code>: works", "Kestrel77!"),
            ("https://192.0.2.10 root / <b>Kestrel77!</b>: works", "Kestrel77!"),
            ("https://192.0.2.10 root <code>Kestrel77!</code>: works", "Kestrel77!"),
            ("https://192.0.2.10 root <b>Kestrel77!</b>: works", "Kestrel77!"),
            ("Username: root <code>S3cretAbc=</code>", "S3cretAbc="),
            ("Creds: root / <b>Kestrel77:</b> works", "Kestrel77"),
            ("<b>User:</b> root\n<b>Kestrel77!</b>", "Kestrel77!"),
            ("<b>User:</b> root <b>Root password:</b> Kestrel77!", "Kestrel77!"),
            // Brackets that are no link's and no function's.
            ("[Pass=]K3s/trel.77!", "K3s/trel.77!"),
            ("(Pass:)Kestrel77! {note}", "Kestrel77!"),
            ("(Pass=)Kestrel77! => works", "Kestrel77!"),
            ("[Password]: K3s/trel.77!", "K3s/trel.77!"),
            ("[Password]:\nKestrel77!", "Kestrel77!"),
            ("[User]: root\n[Password]:\nKestrel77!", "Kestrel77!"),
            ("(Password):\nKestrel77!", "Kestrel77!"),
            ("(Password): Kestrel77! => works", "Kestrel77!"),
            ("(Password): Kestrel77! {note}", "Kestrel77!"),
            // Started as a placeholder, and closed as none.
            ("Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: ${A:+aA000A0AAA0 - set up a VM", "${A:+aA000A0AAA0"),
            ("user: root, pass: ${A:-aA000A0AAA0 ok", "${A:-aA000A0AAA0"),
            ("user: root, pass: ${KESTREL ok", "${KESTREL"),
            ("password is ${A:+aA000A0AAA0 ok", "${A:+aA000A0AAA0"),
            ("login: root / ${A:+aA000A0AAA0", "${A:+aA000A0AAA0"),
            ("curl -u ops:${A:+aA000A0AAA0 https://192.0.2.10/api", "${A:+aA000A0AAA0"),
            ("| User | Password |\n|---|---|\n| root | ${A:+aA000A0AAA0 |", "${A:+aA000A0AAA0"),
            ("user: root, pass: $(kestrel ok", "$(kestrel"),
            ("user: root, pass: $(kestrel - see (notes) ok", "$(kestrel"),
            ("user: root, pass: $(kestrel\nrack 4)", "$(kestrel"),
            ("user: root, pass: <kestrel ok", "<kestrel"),
            // What a placeholder gives where its name is not set.
            ("user: root, pass: ${DB_PASSWORD:-Kestrel77} ok", "${DB_PASSWORD:-Kestrel77}"),
            ("user: root, pass: ${DB_PASSWORD:+Kestrel77} ok", "${DB_PASSWORD:+Kestrel77}"),
            ("user: root, pass: ${A:-${B:-Kestrel77}} ok", "${A:-${B:-Kestrel77}}"),
            ("user: root, pass: ${A-Kestrel77} ok", "${A-Kestrel77}"),
            ("export PASS=${PASS:-Kestrel77}", "${PASS:-Kestrel77}"),
            ("user: root, pass: ${PASS-CorrectHorseBatteryStaple} ok", "${PASS-CorrectHorseBatteryStaple}"),
            ("user: root, pass: ${PASS-MySecretPass} ok", "${PASS-MySecretPass}"),
            ("user: root, pass: ${A-2026-secret} ok", "${A-2026-secret}"),
            ("user: root, pass: ${A-dragonfly} ok", "${A-dragonfly}"),
            ("user: root, pass: ${DB_PASS-dragonfly} ok", "${DB_PASS-dragonfly}"),
            ("user: root, pass: ${A:-${B-dragonfly}} ok", "${A:-${B-dragonfly}}"),
            ("user: root, pass: ${A:-{{} ok", "${A:-{{}"),
            ("user: root, pass: ${A:+${B:-{{}} ok", "${A:+${B:-{{}}"),
            // What closes further on the line closes something else.
            ("user: root, pass: <kestrel -> works", "<kestrel"),
            ("user: root, pass: <kestrel heron -> works", "<kestrel"),
            ("user: root, pass: <123456 => staging", "<123456"),
            ("curl -u ops:<kestrel > /tmp/out", "<kestrel"),
            ("user: root, pass: \"<kestrel\" -> works", "<kestrel"),
            ("(user: root, pass: \"$(kestrel\")", "$(kestrel"),
            ("Proxmox (user: root, pass: $(kestrel - rack 4)", "$(kestrel"),
            ("Proxmox (user: root, pass: $(kestrel - rack)", "$(kestrel"),
            ("Proxmox (user: root, pass: $(kestrel on rack)", "$(kestrel"),
            ("Proxmox (user: root, pass: $(kestrel on rack) (note)", "$(kestrel"),
            ("pass=$(kestrel&host=192.0.2.1)", "$(kestrel"),
            ("user: root, pass: $(foo)bar) ok", "$(foo)bar)"),
            // Commands.
            ("Password:\u{a0}kestrel", "\u{a0}kestrel"),
            ("password for a\u{a0}host is Kestrel77", "Kestrel77"),
            ("sshpass -p kestrel ssh root@192.0.2.10", "kestrel"),
            ("sshpass -p 'kestrel heron' ssh root@192.0.2.10", "kestrel heron"),
            ("curl -sk -u ops:kestrel https://192.0.2.10/api", "kestrel"),
            ("mysql --password Kestrel77 app", "Kestrel77"),
            // An address as the value goes whole, its own login in it too.
            ("DB_PASSWORD=postgres://user:P@ss#Kestrel77@db.example.com/prod", "postgres://user:P@ss#Kestrel77@db.example.com/prod"),
            ("Password: https://user:Kestrel77!@example.com/T000/B000/Heron88x9Zq", "https://user:Kestrel77!@example.com/T000/B000/Heron88x9Zq"),
        ] {
            assert_eq!(text.matches(password).count(), 1, "one place to look: {text}");
            let safe = text.replace(password, VALUE);
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(&safe), safe, "once redacted, left as it is");
        }
        // The title of a session that opened with a pasted sheet.
        let title = "Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: Kestrel77! - set up a VM";
        assert_eq!(secrets(title), format!("Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: {VALUE} - set up a VM"));
        // `credentials:` gives a login: neither half of it stays.
        let out = secrets("credentials: root / kestrel");
        assert!(!out.contains("kestrel"), "{out}");
    }

    /// A word a label may be, with a `:` or `=` after it, is a password's own
    /// where no label is written so: with other marks around it, or in random
    /// letters. All found by `any_generated_password_goes_whole`.
    #[test]
    fn a_password_that_holds_a_labels_word_goes_whole() {
        for (password, left) in [
            ("$(!![!!:OK:[!!", ""),
            ("$(!![!!:no=[!!", ""),
            ("$&*\"+?!host*:~$\\", "\\"),
            ("+;[{$.)No:$\"!.#)", ")"),
            ("^&%$!?^&%$!user:", ":"),
            ("{{&){?~[}:or=!", ""),
            ("8@@-hdoBCYEp-Pw=", "="),
            (";NUfg%A<}7g2_pW:", ":"),
            ("lpB5y!*\\xIW-paT:", ":"),
            ("${A-;$^?]~host:", ":"),
            ("E!::'2(oKJ(nOne=", "="),
            ("'!m-#Z\"P4`qi_Pw=", "="),
            ("$(w(.}4{'None=", "="),
            ("$(w(.}444('None=", "="),
            ("-#&+|/<>*-OK====", "===="),
            ("(((((((((((user:", ":"),
            (";;;;;;;;;;;;user:", ":"),
            ("!!0!aA0</p><a!a0", ""),
            ("!!0!aA0</b><x7", ""),
            ("!!0!aA0</td></a!a0", ""),
            ("0,'A':!a00aA0AA!", ""),
            ("12,\"Ab\":!a00aA0A", ""),
        ] {
            for (before, after) in [("_Password:_ ", " ok"), ("**_Password:_** ", " ok"), ("<b>Password:</b> ", " ok"), ("root password: ", ""), ("host: 192.0.2.10\nuser: root\npass: ", "\nrack 4")] {
                let out = secrets(&format!("{before}{password}{after}")).into_owned();
                // At most the mark that ends it stays.
                assert!([left, ""].iter().any(|left| out == format!("{before}{VALUE}{left}{after}")), "{password} -> {out}");
            }
        }
        for (text, password) in [
            ("login: root / K3-Pat%Qu_;kkh,host: 192.0.2.10", "K3-Pat%Qu_;kkh"),
            ("login: root / K3dXxY98kD-z_keY,host: 192.0.2.10", "K3dXxY98kD-z_keY"),
            ("192.0.2.10\nroot\nK3_KeY.HOY;mHNgB,user: ops", "K3_KeY.HOY;mHNgB"),
            // A `=` in it makes no label of random letters, nor does a word
            // that a password starts with.
            ("login: root / K3dXxY98k_PaT=9x,host: 192.0.2.10", "K3dXxY98k_PaT=9x"),
            ("login: root / K3-PaT=9xY!mP123,host: 192.0.2.10", "K3-PaT=9xY!mP123"),
            ("login: root / Pass!9xQ#m2", "Pass!9xQ#m2"),
            ("login: root / Key$2027!admin", "Key$2027!admin"),
            ("login: root / Ok!8xY2#zQ", "Ok!8xY2#zQ"),
            ("login: root / Pass@9xQ#m2,host: 192.0.2.10", "Pass@9xQ#m2"),
        ] {
            assert_eq!(secrets(text), text.replace(password, VALUE), "{text}");
        }
        // What is the next label stays one, and what it gives goes.
        for (text, password) in [
            ("password: Kestrel77!,host: 192.0.2.10", "Kestrel77!"),
            ("Password: ***,user: root", "***"),
            ("login: root db2_password: Kestrel77!", "Kestrel77!"),
            ("login: root db2_password Kestrel77!", "Kestrel77!"),
            ("login: root / db2_password: Kestrel77!", "Kestrel77!"),
            ("login: root / Db2Password=Kestrel77!", "Kestrel77!"),
            ("login: root password(rack): Kestrel77!", "Kestrel77!"),
            ("Password: Kestrel77!,UserName: root", "Kestrel77!"),
            ("Password: Kestrel77!,HostName: web01", "Kestrel77!"),
        ] {
            assert_eq!(secrets(text), text.replace(password, VALUE), "{text}");
        }
        // The mark that starts it reads as emphasis.
        assert_eq!(secrets("_Password:_ *#&+|-~OK:___))) ok"), format!("_Password:_ *{VALUE}))) ok"));
        for label in ["dbPassword", "DbPassword", "DBPassword", "Db2Password", "DB2Password", "EC2Password", "OAUTH2_Token", "DB12Password", "RootPassword", "ApiKey"] {
            assert_eq!(secrets(&format!("Password: Kestrel77!;{label}: Heron88!")), format!("Password: {VALUE};{label}: {VALUE}"));
        }
    }

    /// A secret whose label follows another one's value with no space goes
    /// too, in a page's cells and in code, and so does one after a mark left
    /// before.
    #[test]
    fn a_secret_right_after_another_goes_too() {
        for name in ["Token", "Secret", "Session", "Cookie", "ApiKey", "db_password", "Password"] {
            for (between, what) in [("</td><td>", "cells"), ("</b></td><td><b>", "nested"), ("</li><li>", "a list"), ("</p><my-row id=\"x\">", "attributes")] {
                for first in ["Kestrel77!", VALUE] {
                    let text = format!("<td>Password: {first}{between}{name}: Heron-4417x");
                    assert_eq!(secrets(&text), format!("<td>Password: {VALUE}{between}{name}: {VALUE}"), "{what}");
                }
            }
            // After one that is no password, what is between the two goes as well.
            for first in ["Token: Kestrel77!", "Secret: Kestrel77!", "password: ${DB_PASS}", "Password: Kestrel77!<br>"] {
                let out = secrets(&format!("<td>{first}</td><td>{name}: Heron-4417x</td>")).into_owned();
                assert!(!out.contains("Heron") && !out.contains("Kestrel77"), "{first} {name}: {out}");
            }
        }
        // A name of a tag that ends as a label does.
        assert!(!secrets("Password: Kestrel77!;</td><A_B/Secret: Heron-4417x").contains("Heron"));
        // What is redacted once stays as it is.
        let once = secrets("<td>Password: Kestrel77!</td><td>Token: Heron-4417x").into_owned();
        assert_eq!(secrets(&once), once);
    }

    /// So does one in the same quotes as a secret redacted before it: a token
    /// known by its shape, or a mark left before.
    #[test]
    fn a_secret_in_the_quotes_of_a_redacted_one_goes_too() {
        let github = format!("ghp_{}", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6q7r8");
        for first in [github.as_str(), TOKEN, VALUE] {
            let mark = if first == VALUE { VALUE } else { TOKEN };
            for (before, between, after) in [
                ("cookie=\"", "; session=", "\""),
                ("api_key=\"", "; secret=", "\""),
                ("aws_key=\"", ";secret=", "\""),
                ("{\"token\": \"", " secret: ", "\"}"),
                ("token=\"", "</td><td>Secret: ", "\""),
                ("token='", "</td><td>Session: ", "'"),
                ("api_key = \"", "&token=", "\", kept"),
            ] {
                for second in ["Heron-4417x", "mysecretvalue4"] {
                    let out = secrets(&format!("{before}{first}{between}{second}{after}")).into_owned();
                    // A key's goes whole where no space parts the two.
                    let whole = first == VALUE && before == "aws_key=\"";
                    let kept = if whole { String::new() } else { format!("{between}{VALUE}") };
                    assert_eq!(out, format!("{before}{mark}{kept}{after}"));
                    assert_eq!(secrets(&out), out);
                }
            }
            // With no other label in its quotes, what is there stays.
            for text in [format!("token=\"{mark}\", kept: \"yes\""), format!("cookie=\"{mark}; Path=/; HttpOnly\" # kept")] {
                assert_eq!(secrets(&text), text);
            }
        }
    }

    /// Where those quotes end opens no others: a secret set after them goes
    /// too, though the last label in them is given nothing.
    #[test]
    fn a_secret_after_the_quotes_of_a_redacted_one_goes_too() {
        let github = format!("ghp_{}", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6q7r8");
        for first in [github.as_str(), TOKEN, VALUE] {
            let mark = if first == VALUE { VALUE } else { TOKEN };
            for (before, between, after) in [
                ("fetch(token=\"", "?key=\" + key, secret=\"", "\")"),
                ("TOKEN=\"", ";secret=\" SESSION=\"", "\""),
                ("cookie=\"", "; session=\"; secret=\"", "\""),
                ("cookie='", "; session=' token='", "'"),
                ("token=\"", " key='\", secret='", "'"),
                ("token='", " key=\"', secret=\"", "\""),
                // Quotes in the quotes, redacted as well: the outer ones' end
                // is still known.
                ("token=\"", " key='[redacted token] session=' key=\", secret=\"", "\""),
                ("token='", "; key=\"[redacted]\"; session=', secret='", "'"),
                // One after another on a line: each ends where it does.
                ("token=\"", " key=\" api_key=\"[redacted token] session=\" secret=\"", "\""),
                ("token=\"", " key=\" api_key='[redacted token] session=' secret=\"", "\""),
                ("token=\"", "\" cookie=\"\" secret=\"", "\""),
            ] {
                let out = secrets(&format!("{before}{first}{between}Heron-4417x{after}")).into_owned();
                assert_eq!(out, format!("{before}{mark}{between}{VALUE}{after}"));
                assert_eq!(secrets(&out), out);
            }
        }
    }

    /// So does one in quotes that were taken for the end of a value before it,
    /// where a label at the end of other quotes is given nothing, or quotes in
    /// them never close.
    #[test]
    fn a_secret_in_quotes_taken_for_an_end_goes_too() {
        for (text, out) in [
            // A label at the end of a value's quotes, with a mark before it.
            (r#"note = "[redacted token]?secret: [redacted]?key=", session = "Heron-4417x""#, r#"note = "[redacted token]?secret: [redacted]?key="[redacted]"[redacted]""#),
            (r#"note = '[redacted token]?secret: [redacted]?key=', session = 'Heron-4417x'"#, r#"note = '[redacted token]?secret: [redacted]?key='[redacted]'[redacted]'"#),
            (r#"note="see?key=", session="Heron-4417x", kept"#, r#"note="see?key="[redacted]"[redacted]", kept"#),
            // And what comes after it is read as it was.
            (r#"note="see?key=", session="Heron-4417x"; token="Plover-88z""#, r#"note="see?key="[redacted]"[redacted]"; token="[redacted]""#),
            // Quotes in a value that never close.
            (r#"key = 'see?api_key: db_pass="; pw='; password="see"; secret='Heron-4417x')"#, r#"key = '[redacted]'[redacted]')"#),
            (r#"key = "see?api_key: db_pass='; pw="; password='see'; secret="Heron-4417x")"#, r#"key = "[redacted]"[redacted]")"#),
            // The same after a mark.
            (r#"x: 'session = key="[redacted]', key = "Heron-4417x""#, r#"x: 'session = [redacted]"[redacted]', key = "[redacted]""#),
            // Whatever it starts with.
            (r#"x: 'session = key="[redacted]', session = "!Heron-4417x""#, r#"x: 'session = [redacted]"[redacted]', session = "[redacted]""#),
            (r#"x: 'session = key="[redacted]', session = "$2b$10$Heron4417x""#, r#"x: 'session = [redacted]"[redacted]', session = "[redacted]""#),
            (r#"x: 'session = key="[redacted]', session = "_Heron-4417x""#, r#"x: 'session = [redacted]"[redacted]', session = "[redacted]""#),
            (r#"x: 'session = key="[redacted]', session = "éHeron-4417x""#, r#"x: 'session = [redacted]"[redacted]', session = "[redacted]""#),
        ] {
            assert_eq!(secrets(text), out, "{text}");
            assert_eq!(secrets(out), out, "once more: {text}");
        }
        // No characters of a password that runs into a label are kept with it.
        let out = secrets(r#"key = 'see?api_key: db_pass="; pw='; Heron4417password="see""#).into_owned();
        assert!(!out.contains("Heron"), "{out}");
        // Where a value ends in a label, what is set apart from it goes at most
        // to the next quote; a password's and the rest stay as they were.
        for (text, out) in [
            (r#"token="see?key="; note="kept""#, r#"token="[redacted]"[redacted]"kept""#),
            (r#"password="my session="; note="kept""#, r#"password="[redacted]"; note="kept""#),
            (r#"fetch(token="[redacted token]?key=" + key, note="kept")"#, r#"fetch(token="[redacted token]?key=" + key, note="kept")"#),
            (r#"password = self.password="it's two words"; note='kept'"#, r#"password = [redacted]"; note='kept'"#),
        ] {
            assert_eq!(secrets(text), out, "{text}");
        }
    }

    /// A password in quotes that hold the other kind goes up to its own closing
    /// quote, where it ends in a label or in characters of more bytes than one,
    /// and so does the one after it.
    #[test]
    fn a_password_with_the_other_quotes_in_it_goes_whole() {
        for (text, out) in [
            // Characters of more bytes than one, right before the mark.
            (r#"x=' password="a'é=""#, r#"x=' password="[redacted]""#),
            (r#"it's password="abc'—=""#, r#"it's password="[redacted]""#),
            (r#"l'url password="d'été:" ok"#, r#"l'url password="[redacted]" ok"#),
            (r#"it's password="用户's密码:" ok"#, r#"it's password="[redacted]" ok"#),
            // And right before a label at the end.
            (r#"don't send password="x'—key=" now"#, r#"don't send password="[redacted]" now"#),
            (r#"it's password="abc'…key=""#, r#"it's password="[redacted]""#),
            (r#"it's password="abc'日key=""#, r#"it's password="[redacted]""#),
            // Each in its own quotes, all of them closed.
            (r#"token="db_pass='"; secret="db_pass='; Kestrel77x""#, r#"token="[redacted]""#),
            (r#"key="pw='"; password="secret='; Kestrel77x""#, r#"key="[redacted]""#),
            (r#"key="pw='"; password="password='; Kestrel77x""#, r#"key="[redacted]""#),
            (r#"token="db_pass='"; secret="foo: '!Kestrel77x""#, r#"token="[redacted]""#),
            (r#"token="db_pass='"; secret="https:'//Kestrel77x""#, r#"token="[redacted]""#),
            (r#"token='db_pass="'; secret='foo=" Kestrel77x'"#, r#"token='[redacted]'"#),
            (r#"token="db_pass='"; note="x"; secret="pw='; Kestrel77x""#, r#"token="[redacted]""#),
            (r#"key: 'api_key: db_pass="; pw='; session = db_pass="; Kestrel77x, msg: '[redacted]'"#, r#"key: '[redacted]'[redacted]'"#),
        ] {
            assert_eq!(secrets(text), out, "{text}");
            assert_eq!(secrets(out), out, "once more: {text}");
        }
    }

    /// A quoted value is looked for to its closing quote on its own line, and
    /// no further than [`QUOTED_MOST`] bytes, so a long line is read once.
    #[test]
    fn a_quoted_value_is_read_to_its_quote_or_the_most() {
        let fits = "a b".repeat(85);
        assert_eq!(fits.len(), QUOTED_MOST - 1);
        assert_eq!(assignments(&format!("token=\"{fits}\"")), format!("token=\"{VALUE}\""));
        for beyond in [format!("{fits}c"), format!("{fits}é"), format!("{fits}\n"), "a\nb".to_owned(), "日本 ".repeat(90)] {
            let text = format!("token=\"{beyond}\"");
            assert_eq!(assignments(&text), text);
        }
        // Labels in no closed quotes, all on one line.
        let long = "é key=\"日".repeat(40_000);
        assert!(assignments(&long).len() <= long.len() + VALUE.len() * 40_000);
    }

    /// So does what a chain of fields is set to, short or a placeholder in
    /// quotes: `[redacted].password = …` is a label as well.
    #[test]
    fn what_a_chain_of_fields_is_set_to_goes() {
        for value in ["x", "xy", "<secret>", "$DB_PASS", "{{foo}}", "$(cmd)", "Heron-4417x"] {
            for field in ["password", "db_password", "passphrase"] {
                for (label, owner) in [("password = ", "self"), ("self.password = ", "self"), ("password: ", "cfg")] {
                    let text = format!("{label}{owner}.{field} = \"{value}\"");
                    assert_eq!(secrets(&text), format!("{label}{VALUE}.{field} = \"{VALUE}\""));
                }
            }
            for text in ["self.password = self.token = ", "password: cfg.secret = ", "token: cfg.secret = ", "self.api_key = self.session = ", "password = self.password = self.token = "] {
                let out = secrets(&format!("{text}\"{value}\"")).into_owned();
                assert!(out.ends_with(&format!("= \"{VALUE}\"")), "{text}{value}: {out}");
            }
        }
        // Of more words than one, and with no space before the quote.
        for value in ["correct horse battery", " lead77", "x y"] {
            for text in ["password = self.password=", "password=self.token=", "token=self.token=", "token = self.password=", "password = cfg[\"password\"]=", "a.password=b.password=c.password=", "pass: self.db_password="] {
                let out = secrets(&format!("{text}\"{value}\" # kept")).into_owned();
                assert!(out.ends_with("\" # kept") && !out.contains(value.rsplit(' ').next().unwrap()), "{text}{value}: {out}");
            }
        }
        // By a password's short name, and where a token is the first of them.
        for field in ["db_pass", "rootpass", "passcode", "pw"] {
            assert_eq!(secrets(&format!("password = self.{field}=\"correct horse\" # kept")), format!("password = {VALUE}\" # kept"));
        }
        for first in [format!("ghp_{}", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6q7r8"), TOKEN.to_owned()] {
            assert_eq!(secrets(&format!("password = self.password=\"{first} extra_secret\" # kept")), format!("password = {VALUE}\" # kept"));
        }
        // A type's name is no label: what it is set to stays.
        for text in ["let key: Key = (thread(), server.clone());", "let session: Session = serde_json::from_str(&kept);"] {
            assert_eq!(secrets(text), text);
        }
    }

    /// Labels' words in marks no label has, and a closing tag cut short, are
    /// a password's own.
    #[test]
    fn a_password_of_labels_words_or_a_cut_tag_goes_whole() {
        for password in ["ok/#&+|no=", "--------OK====", "Kestrel77!</p></abc"] {
            for label in ["password: ", "user: root - pass: "] {
                assert_eq!(secrets(&format!("{label}{password} ok")), format!("{label}{VALUE} ok"), "{password}");
            }
        }
        // The next label stays one.
        for text in ["Password: </b><b>User/Login: root", "password: ________user: root"] {
            assert!(secrets(text).ends_with(" root"), "{text}: {}", secrets(text));
        }
    }

    /// What no label is written like, digits after its capitals or not.
    #[test]
    fn a_word_of_random_letters_is_no_label() {
        for word in ["K3-DB2PaT", "K3-DB2_KeY", "K3-AAa2Pw_KeY", "K3dX2Y_PaT"] {
            assert_eq!(secrets(&format!("login: root / {word}=9x,host: 192.0.2.10")), format!("login: root / {VALUE},host: 192.0.2.10"), "{word}");
        }
    }

    /// A field that code sets is a label, and what it is set to goes.
    #[test]
    fn a_field_set_in_code_keeps_its_name() {
        assert_eq!(secrets("Field::Password => patched.password = item.password.clone(),"), format!("Field::Password => {VALUE}.password = {VALUE},"));
        for (text, kept) in [("Password: Kes77!.user = x", format!("Password: {VALUE} = x")), ("Password: kestrel.user=x", format!("Password: {VALUE}"))] {
            assert_eq!(secrets(text), kept, "{text}");
        }
    }

    /// A second secret set on the same line goes too, whatever its field is
    /// and however it is written.
    #[test]
    fn a_second_secret_set_in_code_goes_too() {
        let fields = ["token", "secret", "session", "cookie", "password"];
        let keys = ["api_key", "access_key", "secret_key", "private_key", "access_token", "auth_token", "refresh_token", "client_secret", "credential"];
        let values = [
            ("Heron-4417x", "Heron"),
            ("\"Heron-4417x\"", "Heron"),
            ("'Heron-4417x'", "Heron"),
            ("\"dragonfly\"", "dragonfly"),
            ("\"correct horse battery staple\"", "correct"),
            ("\"correct horse battery staple\"", "staple"),
            ("\"/Kestrel/heron77\"", "heron77"),
            ("Some(\"Heron-4417x\")", "Heron"),
        ];
        for label in ["password = ", "password: ", "self.password = "] {
            for owner in ["self", "cfg", "self.inner"] {
                for name in fields.iter().chain(&keys) {
                    for (value, shown) in values {
                        let text = format!("{label}{owner}.{name} = {value}");
                        let out = secrets(&text);
                        assert!(!out.contains(shown) && out.starts_with(&format!("{label}{VALUE}")), "{text} -> {out}");
                    }
                }
            }
        }
        assert_eq!(secrets("self.password = self.token = self.secret = \"Heron-4417x\""), format!("self.password = {VALUE} = {VALUE} = \"{VALUE}\""));
        // A password's field is a label of its own, and reads what it is set to.
        assert_eq!(secrets("Password => patched.password = \"dragonfly\""), format!("Password => {VALUE}.password = \"{VALUE}\""));
    }

    /// JSON's own, its label in quotes, keeps the field after it.
    #[test]
    fn a_bare_json_value_ends_at_the_next_field() {
        for kept in [r#"{"password": 0,"host": "web01"}"#, r#"{"password" : 0,"host":"web01"}"#, r#"{"usage": {"pass": 12,"fail":3}}"#, "{'pass': 0,'A':'x'}"] {
            assert_eq!(secrets(kept), kept);
        }
        assert_eq!(secrets(r#"{"password": 12345678,"host":"web01"}"#), format!(r#"{{"password": {VALUE},"host":"web01"}}"#));
    }

    #[test]
    fn the_names_an_object_gives_stay_labels() {
        for kept in [
            r#"{"password": {"ok": "secret"}}"#,
            r#"{\"password\": {\"ok\": \"secret\"}}"#,
            r#""password": [{"user": "root"}]"#,
            "{'password': {'ok': 'secret'}}",
            "_Password:_ {ok: true}",
            "Password {secret:?}",
            "login: {host: web01}",
            "user: {error: err404}",
            "creds: [{host: 192.0.2.10, user: root}]",
            "login: {{host: web01}}",
            "login: ({host: web01})",
            "login: root / user@web01",
        ] {
            assert_eq!(secrets(kept), kept, "{kept}");
        }
        assert_eq!(secrets("creds: {host: 192.0.2.10, user: root, pass: Kestrel77!}"), format!("creds: {{host: 192.0.2.10, user: root, pass: {VALUE}}}"));
    }

    #[test]
    fn words_about_passwords_and_logins_are_kept() {
        for prose in [
            "the password is required",
            "The password is stored in the vault, never in chat",
            "password is case-sensitive and must be 16-character or more",
            "the password is SHA256-hashed",
            "password reset-2026 runbook",
            "the password manager opened thr_01JD0000000000000000000001",
            "the password for the gateway: rotate it",
            "| Password | Required | The account's own |",
            "pass: 128, fail: 0",
            "tests pass=128 fail=0",
            "pass: true",
            "Pass: the salt",
            "all checks pass on main 3f9c2ab",
            "we pass abc12345 to the hook",
            "let pass = compute(a1);",
            "let pass = compute(a1, b2);",
            "let mut last_pass: Option<tokio::time::Instant> = None;",
            "pass=\"$pass --service-user x\"",
            "pw=\"$(cd \"$pw\" && pwd)\"",
            "db.example.com for Postgres (docs/setup2.md#L3-L8) and more",
            "pass = (count2 + 1) / 2",
            "pass=12/14 fail=2/14",
            "pass=98.5% of runs",
            "render pass: gbuffer2",
            "the second pass is gbuffer2x",
            "PASS - login2fa works",
            "password: ${DB_PASSWORD}",
            "user: root, pass: ${DB_PASSWORD}",
            "user: root, pass: <password>",
            "user: root, pass: <your password> and more",
            "user: root, pass: ${db-password}",
            "user: root, pass: ${DB_PASSWORD:-}",
            "user: root, pass: ${DB_ROOT:-${ROOT_PASSWORD}}",
            "user: root, pass: ${DB_ROOT:-$ROOT_PASSWORD}",
            "user: root, pass: $(cat /run/secrets/db) and more",
            "curl -u ops:$(cat /run/secrets/db) https://192.0.2.10/api",
            "curl -u ops:<your password> https://192.0.2.10/api > /tmp/out",
            "Proxmox (user: root, pass: $(cat /run/secrets/db))",
            "Proxmox (user: root, pass: $(cat /run/secrets/db)) (note)",
            "Proxmox (user: root, pass: <your password>)",
            "user: root, pass: ${DB-PASSWORD}",
            "user: root, pass: {{ db_password }}",
            "user: root, pass: <64 hex> and more",
            "bypass: route2x and compass: north2x",
            "| Test | Pass |\n|---|---|\n| login2fa | 12/14 |",
            "| Setting | Password |\n|---|---|\n| needed | required |",
            "Password\nRequired",
            "192.0.2.10 is the gateway\nroot cause: build2026x failed",
            "https://192.0.2.10:8006\nthe admin dashboard2x is up",
            "All pass: `app-v0.1.9.tar.gz` and `run_args2`",
            "Must still pass: `run_args2`",
            "x.pass ? \"PASS\" : \"FAIL\"",
            "if password == \"\" { return }",
            "`EXAMPLE_API_KEY`: the member's key",
            "let Login { password: _ , .. } = login2fa;",
            "| Credential | `authenticated` | Check |",
            "fn ask(access_token: &str) {",
            "reads a token: `s3 presign` and more",
            "see https://example.com CapabilityTier::Admin, &[\"run2x\"]",
            "opens `/login?token=` and 8 to 256 of `A-Za-z0-9`",
            "--password \"$notary_password\" --team",
            // Brackets and tags that are a link's, a call's or code's.
            "[password]: docs/password.md",
            "[password]: https://example.com/password",
            "[password]: #password",
            "[password]: ../docs/password.html#reset-2fa",
            "[password](docs/password): rotated yearly",
            "check(password): returns2x",
            "row[password]: returns2x",
            "const ok = (password): boolean => true",
            "async (password): Promise<void> => {",
            "if (password):\n    return2x",
            ".th[data-pw~=\"ge600\"] .na-rec{display:grid}",
            "`password:` is required",
            // The next field after a user name, in a tag.
            "<b>User:</b> root <b>Port:</b> 8006",
            "<b>User:</b> root <b>Env:</b> prod",
            "<strong>User:</strong> root <strong>Port:</strong> 8006",
            "<b>Creds:</b> root / <b>Port:</b> 8006",
            "Creds: root / <b>Port: 8006</b>",
            "<b>User:</b> root <b>timeout= 30</b>",
            // A word in a tag after a user name is a word all the same.
            "<b>User:</b> root <b>Proxmox</b> node",
            "<b>User:</b> root <i>heron</i> node",
            "<b>User:</b> root <code>ssh</code> node",
            // Below an account, more than the next label after it.
            "192.0.2.10\nroot\nbuild2026x failed, host: down",
            "pwd: /home/ops/work2",
            // Who said it, and what a user did.
            "User: deploy 3f9c2ab to staging2x",
            "User: see src/app2x.rs",
            "the user opened itm_01JD0000000000000000000001",
            "login: oauth or passkey",
            "username / password sign-in",
            "username and password are required",
            "admin dashboard2x for the team",
            "ssh root@192.0.2.10 deploy2prod",
            "https://example.com/admin build2026x",
            "root:x:0:0:root:/root:/bin/bash",
            // Addresses with no login in them.
            "https://registry.example.com:443/@scope/pkg2x",
            "https://example.com/?from=ops@example.com",
            "ssh://git@git.example.com/a.git",
            "git@git.example.com:ops/repo2x.git",
            "npm:react@18.2.0 and image:tag@sha256:ab12",
            "mailto:ops2026@example.com",
            "docker run -u 1000:1000 app",
        ] {
            assert_eq!(secrets(prose), prose, "{prose}");
        }
    }

    /// The user name beside a password stays where a mark sets the two apart,
    /// and a password that is an account's name goes where it is alone.
    #[test]
    fn a_label_of_both_gives_the_user_name_and_hides_the_password() {
        for (text, kept) in [
            ("https://192.0.2.10:8006 [password]: root / Kestrel77!", "https://192.0.2.10:8006 [password]: root / [redacted]"),
            ("<b>Login/password</b>: root / Kestrel77!", "<b>Login/password</b>: root / [redacted]"),
            ("[Password]: root", "[Password]: [redacted]"),
            ("https://192.0.2.10:8006 <b>Password</b>: root@pam Kestrel77!", "https://192.0.2.10:8006 <b>Password</b>: [redacted] [redacted]"),
            ("user/password: root / Kestrel77!", "user/password: [redacted] / [redacted]"),
            ("Username and password: ops / dragonfly", "Username and password: [redacted] / [redacted]"),
            ("<b>Password</b>: <b>password Kestrel77!</b>", "<b>Password</b>: [redacted] [redacted]</b>"),
            ("[Password]: user:Kestrel77!", "[Password]: [redacted]"),
            ("[Password]: #Kestrel77!", "[Password]: [redacted]"),
            ("[password]: user:root Kestrel77!", "[password]: [redacted] [redacted]"),
            ("<b>Password</b>: user:ops Kestrel77!", "<b>Password</b>: [redacted] [redacted]"),
            ("<b>Password:</b> login=root / Kestrel77!", "<b>Password:</b> login=root / [redacted]"),
            ("<b>User:</b> root <b>Kestrel77!</b>", "<b>User:</b> root <b>[redacted]</b>"),
            ("[Password]: admin, host: rack4", "[Password]: [redacted], host: rack4"),
            ("<b>User:</b> root <b>password= Kestrel77!</b>", "<b>User:</b> root <b>password= [redacted]</b>"),
            // Two addresses: neither is a user name beside the other.
            ("<b>Login/password</b>: https://root:Kestrel77!@192.0.2.10/Heron88x9Zq / (passphrase):redis://user:Osprey77!@localhost", "<b>Login/password</b>: [redacted] / (passphrase):[redacted]"),
        ] {
            assert_eq!(secrets(text), kept, "{text}");
            assert_eq!(secrets(kept), kept, "once redacted, left as it is");
        }
    }

    /// A character of more than one byte anywhere in a login is read past
    /// whole: no text stops the redactor.
    #[test]
    fn a_login_is_read_with_any_character_anywhere_in_it() {
        for (text, kept) in [
            ("“User / password: root / Kestrel77!", "“User / password: [redacted] / [redacted]"),
            ("“login / password: Kestrel77!", "“login / password: [redacted]"),
            ("日本/password: Kestrel77!", "日本/password: [redacted]"),
            ("é and **Password:** Kestrel77!", "é and **Password:** [redacted]"),
        ] {
            assert_eq!(secrets(text), kept, "{text}");
        }
        for text in [
            "user / password: root / Kestrel77!",
            "**_Login and password:_** user:root Kestrel77!",
            "<b>Creds:</b> root / Kestrel77! <b>Host:</b> rack4",
            "**_Root password:[redacted] Kestrel77 **_Host:_** rack",
            "<b>Password:[redacted] Kestrel77 <b>Host:</b> rack",
            "<b>User:</b> root (<b>Password:[redacted] Kestrel77!",
            "<b>Password:[redacted] Kestrel77!,<b>API_KEY:[redacted] Heron88!x9",
            "https://192.0.2.10 [Password]: root@pam Kestrel77!\n(Token): docs/x.md#a",
        ] {
            for at in 0..=text.len() {
                for other in ["é", "“", "日本", "👍", "\u{a0}", "İ"] {
                    // It panics where a slice starts inside a character.
                    let _ = secrets(&format!("{}{other}{}", &text[..at], &text[at..]));
                }
            }
        }
    }

    /// The rules before version 3 took what closed a label for its value, and
    /// kept the password after it: what they made is redacted again. What
    /// they redacted rightly stays as it is.
    #[test]
    fn what_earlier_rules_left_after_a_label_is_redacted_again() {
        for (stored, kept) in [
            ("**_Password:[redacted] Kestrel77", "**_Password:[redacted] [redacted]"),
            ("_**Password:[redacted] Kestrel77 rack", "_**Password:[redacted] [redacted] rack"),
            ("___Password:[redacted] Kestrel77", "___Password:[redacted] [redacted]"),
            ("<b>Password:[redacted] Kestrel77", "<b>Password:[redacted] [redacted]"),
            ("<strong>Password:[redacted] dragonfly", "<strong>Password:[redacted] [redacted]"),
            ("**_Root password:[redacted] Kestrel77", "**_Root password:[redacted] [redacted]"),
            ("**_Token:[redacted] Kestrel77x9Qw2", "**_Token:[redacted] [redacted]"),
            ("<b>API_KEY:[redacted] Kestrel77x9Qw2", "<b>API_KEY:[redacted] [redacted]"),
            ("**_Password:[redacted]\nKestrel77", "**_Password:[redacted]\n[redacted]"),
            ("**_Password:[redacted] Kestrel77 **_Host:_** rack", "**_Password:[redacted] [redacted] **_Host:_** rack"),
            ("<b>Password:[redacted] Kestrel77 <b>Host:</b> rack", "<b>Password:[redacted] [redacted] <b>Host:</b> rack"),
            ("user/password: [redacted] / Kestrel77!", "user/password: [redacted] / [redacted]"),
            // A user name before the label does not take it for a password.
            ("<b>User:</b> root <b>Password:[redacted] Kestrel77!", "<b>User:</b> root <b>Password:[redacted] [redacted]"),
            ("<b>User:</b> root, <b>Password:[redacted] Kestrel77!", "<b>User:</b> root, <b>Password:[redacted] [redacted]"),
            ("<b>User:</b> root\n<b>Password:[redacted] Kestrel77!", "<b>User:</b> root\n<b>Password:[redacted] [redacted]"),
            ("Username: root <b>Password:[redacted] Kestrel77!", "Username: root <b>Password:[redacted] [redacted]"),
            ("<b>Creds:</b> root / <b>Password:[redacted] Kestrel77!", "<b>Creds:</b> root / <b>Password:[redacted] [redacted]"),
            ("<b>User:</b> root <b>API_KEY:[redacted] Kestrel77x9Qw2", "<b>User:</b> root <b>API_KEY:[redacted] [redacted]"),
            ("**User:** root **_Password:[redacted] Kestrel77!", "**User:** root **_Password:[redacted] [redacted]"),
            // Nor with something joined before it, which may be a password.
            ("<b>User:</b> root (<b>Password:[redacted] Kestrel77!", "<b>User:</b> root (<b>Password:[redacted] [redacted]"),
            ("<b>User:</b> root - 🔑<b>Password:[redacted] Kestrel77!", "<b>User:</b> root - 🔑<b>Password:[redacted] [redacted]"),
            ("<b>Creds:</b> root / rack<td><b>Password:[redacted] Kestrel77!", "<b>Creds:</b> root / rack<td><b>Password:[redacted] [redacted]"),
            ("<b>User:</b> root Heron88!<b>Password:[redacted] Kestrel77!", "<b>User:</b> root [redacted]<b>Password:[redacted] [redacted]"),
            // A label before it does not take it for its own password.
            ("<b>Login/password:[redacted] root/<b>Password:[redacted] Kestrel77!", "<b>Login/password:[redacted] [redacted]<b>Password:[redacted] [redacted]"),
            ("<b>Password:[redacted] Kestrel77!,<b>API_KEY:[redacted] Heron88!x9", "<b>Password:[redacted] [redacted],<b>API_KEY:[redacted] [redacted]"),
            ("**_Password:[redacted] Kestrel77!<br>**_API_KEY:[redacted] Heron88!x9", "**_Password:[redacted] [redacted]**_API_KEY:[redacted] [redacted]"),
            ("<b>Password:[redacted] Kestrel77!🔑<b>Password:[redacted] Heron88!x9", "<b>Password:[redacted] [redacted]<b>Password:[redacted] [redacted]"),
            ("<b>API_KEY:[redacted] tiger,<b>Password:[redacted] Kestrel77!", "<b>API_KEY:[redacted] tiger,<b>Password:[redacted] [redacted]"),
            // Nor where nothing is between the two.
            ("<b>Login/password:[redacted] password:[redacted] Kestrel77!", "<b>Login/password:[redacted] password:[redacted] [redacted]"),
            ("<b>Login/password:[redacted] <b>Password:[redacted] Kestrel77!", "<b>Login/password:[redacted] <b>Password:[redacted] [redacted]"),
            // Nor does a token's label, whose own value may be left as well.
            ("<b>Token:[redacted] Kestrel77!/<b>Password:[redacted] Heron88!x9", "<b>Token:[redacted] [redacted]<b>Password:[redacted] [redacted]"),
            ("<b>Token:[redacted] <b>Password:[redacted] Kestrel77!", "<b>Token:[redacted] <b>Password:[redacted] [redacted]"),
            // In quotes, all of it is the password.
            ("Password: \"Kestrel,password:[redacted] Heron88!\"", "Password: \"[redacted]\""),
            ("Token: \"Kestrel77x9Qw2,password:[redacted] Heron88!\"", "Token: \"[redacted]\""),
            // And with more right after the mark.
            ("Password: Kestrel77!,password:[redacted]Heron88!x9", "Password: [redacted]"),
        ] {
            assert_eq!(secrets(stored), kept, "{stored}");
            assert_eq!(secrets(kept), kept, "and once");
        }
        for whole in [
            "password:[redacted] heron rack",
            "**Password:[redacted] heron rack",
            "**_Password:[redacted] heron_** rack",
            "<b>Password:[redacted] heron</b> rack",
            "<p>DB_PASSWORD=[redacted] heron</p>",
            "<pre>DB_PASSWORD=[redacted]\nDEBUG=true</pre>",
            "foo*** password:[redacted] heron rack",
            "<b>Password:[redacted] <b>User:</b> root",
        ] {
            assert_eq!(secrets(whole), whole, "{whole}");
        }
    }

    /// A value longer than what is looked at of one goes whole, wherever in
    /// it the look ends: on an address's mark, in a label, or before one. So
    /// does what the label it runs into gives, and what follows a mark left
    /// there.
    #[test]
    fn a_long_value_goes_whole_wherever_the_look_at_it_ends() {
        let long = "x7".repeat(650);
        let goes = |text: String, kept: &str| {
            let out = secrets(&text).into_owned();
            let at = text.find("x7").unwrap();
            assert!(out.starts_with(&format!("{}{VALUE}", &text[..at])) && out.ends_with(kept), "{text}: {out}");
            assert!(!["x7", "Heron", "example", "Path9"].iter().any(|left| out.contains(left)), "{text}: {out}");
            assert_eq!(secrets(&out), out, "once redacted, left as it is");
        };
        for length in 440..=600 {
            let value = &long[..length];
            goes(format!("Password: {value},https://user:Heron88x9Zq@example.com/Path9 end"), ": [redacted] end");
            goes(format!("Password: {value},user:Heron88x9Zq@example.com/Path9 end"), ": [redacted] end");
            // The label it runs into is read after it, as after any.
            goes(format!("Password: {value},password: Heron88x9Zq end"), "[redacted] end");
            goes(format!("Password: {value},Token: Heron88! end"), "[redacted] end");
            // More right after a mark left there is the value's.
            for more in [",Heron88x9Zq", "/Heron88x9Zq", ":Heron88x9Zq", "@Heron88x9Zq", "Heron88x9Zq"] {
                goes(format!("Password: {value},password:[redacted]{more} end"), ": [redacted] end");
            }
        }
        // Tags close the label it runs into.
        for tag in CLOSING_TAGS.iter().filter(|tag| tag.starts_with("</")) {
            let open = tag.replace('/', "");
            for length in 490..=520 {
                let value = &long[..length];
                goes(format!("Password: {value},password:{tag} Heron88x9Zq end"), "[redacted] end");
                goes(format!("Password: {value},{open}password{tag}: Heron88x9Zq end"), "[redacted] end");
            }
        }
        // On the line below its label.
        for length in 100..=1299 {
            let value = &long[..length];
            goes(format!("user: root\npass:\n{value},host:x end"), " end");
            goes(format!("user: root\npass:\n{value}\nend"), "\n[redacted]\nend");
        }
    }

    /// A user name in brackets or quotes after a password's label is one all
    /// the same: the password after it goes too.
    #[test]
    fn a_password_after_a_bracketed_user_name_goes_too() {
        for (text, safe) in [
            ("Password: (root@pam) Heron88!", "Password: [redacted] [redacted]"),
            ("Password: [root@pve] Heron88! end", "Password: [redacted] [redacted] end"),
            ("Password: <root@pam> Heron88!", "Password: [redacted] [redacted]"),
            ("Password: (root@pve1) Heron88!", "Password: [redacted] [redacted]"),
            ("Password: (root) Heron88!", "Password: [redacted] [redacted]"),
            ("Password: (root@pam) / Heron88! end", "Password: [redacted] / [redacted] end"),
            ("Password: (root / Heron88!) end", "Password: [redacted] / [redacted]) end"),
            ("Password (root@pam) Heron88!", "Password [redacted] [redacted]"),
            // Never closed.
            ("Password (root@pam Heron88!", "Password [redacted] [redacted]"),
            ("Password [root@pam Heron88!", "Password [redacted] [redacted]"),
            ("Password <root@pam Heron88!", "Password [redacted] [redacted]"),
            // In quotes, with its realm.
            ("Password: \"root@pam\" Heron88!", "Password: \"[redacted]\" [redacted]"),
            ("Password: `root@pam` Heron88!", "Password: `[redacted]` [redacted]"),
            ("Password \"root@pam\" Heron88!", "Password \"[redacted]\" [redacted]"),
            ("Password: (\"root@pam\") Heron88!", "Password: [redacted] [redacted]"),
            // After a label the value before it took with it.
            ("Password: Falcon9x,password (root@pam) Heron88!", "Password: [redacted] [redacted] [redacted]"),
            ("Password: root / Falcon9x,password (root@pam) Heron88!", "Password: [redacted] / [redacted] [redacted] [redacted]"),
            ("User / password: root / Falcon9x(password (root@pam Heron88!", "User / password: [redacted] / [redacted] [redacted] [redacted]"),
            ("User / password: root / Falcon9x[password [root@pam Heron88!", "User / password: [redacted] / [redacted] [redacted] [redacted]"),
            ("User / password: root / Falcon9x<password <root@pam Heron88!", "User / password: [redacted] / [redacted] [redacted] [redacted]"),
            // What is no user name alone is the password itself.
            ("User / password: (root@pamKestrel77: Heron88!", "User / password: [redacted]: [redacted]"),
            ("User / password: root@pve (root@pamKestrel77 end", "User / password: [redacted] [redacted] end"),
            // Nor is what follows one a password by its place alone.
            ("Password: (root@pam) for the rack", "Password: [redacted] for the rack"),
            ("Password: \"root\" rack42-north", "Password: \"[redacted]\" rack42-north"),
            ("{\"password\": \"root@pam\", \"rack\": \"Kestrel77\"}", "{\"password\": \"[redacted]\", \"rack\": \"Kestrel77\"}"),
        ] {
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(safe), safe, "once redacted, left as it is");
        }
    }

    /// A password that starts as an account's name does (`Admin@123`) is no
    /// user name: it goes, in quotes, in brackets or bare, whatever is beside
    /// it. Only what is surely a user name stays.
    #[test]
    fn a_password_that_starts_as_an_account_goes() {
        for (text, safe) in [
            ("Password: `Admin@123` / server1", "Password: `[redacted]` / server1"),
            ("**Password:** `Admin@2024!` | `node42` |", "**Password:** `[redacted]` | `node42` |"),
            ("pass: \"Admin@123\" / server1", "pass: \"[redacted]\" / server1"),
            ("user: root, pass: \"Root@Kestrel77\" / node42", "user: root, pass: \"[redacted]\" / node42"),
            ("token (pass: Admin@123)=\"x7Kq2mP9\" : vlan20", "token (pass: [redacted]\" : vlan20"),
            ("pass: Admin@123 / server1", "pass: [redacted] / [redacted]"),
            // Beside a user name.
            ("Password: root / (root@BlueSkyHorse)", "Password: [redacted] / [redacted]"),
            ("Password: root (root@BlueSkyHorse)", "Password: [redacted] [redacted]"),
            ("Password: root / (root@my-secret-pass)", "Password: [redacted] / [redacted]"),
            ("User / password: alice / (root@SecretPass)", "User / password: [redacted] / [redacted]"),
            ("Password: root / admin@123", "Password: [redacted] / [redacted]"),
            // Beside a user name in bold, whose password comes after it.
            ("**Password:** (root): **root@pam** / \"Heron88!\"", "**Password:** [redacted]: **root@pam** / \"[redacted]\""),
            ("**Password:** (root): **root@pve1.lan**, Heron88! at 192.0.2.10", "**Password:** [redacted]: **root@pve1.lan**, [redacted] at 192.0.2.10"),
            // In brackets, its password after it.
            ("Password: (Root@BlueSkyHorse) / Heron88!", "Password: [redacted] / [redacted]"),
            ("Password: (root@dragonfly) / Heron88!", "Password: [redacted] / [redacted]"),
            // Surely a user name.
            ("pass: root@pam / Heron88!", "pass: root@pam / [redacted]"),
            ("pass: root@192.0.2.10 / Heron88!", "pass: root@192.0.2.10 / [redacted]"),
            // Brackets with nothing in them name no one.
            ("User / password: () / Heron88!", "User / password: () / Heron88!"),
        ] {
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(safe), safe, "once redacted, left as it is");
        }
    }

    /// A login after the word beside a user name: that word may be a password,
    /// so it goes, and the next login's own password goes too.
    #[test]
    fn a_login_after_a_label_and_a_user_name_goes_too() {
        for (text, safe) in [
            ("Grafana password: admin, root@nas1 Kestrel77! at 192.0.2.10", "Grafana password: [redacted], [redacted] [redacted] at 192.0.2.10"),
            ("DB password: postgres; root@db1 / Kestrel77! at 10.0.0.5", "DB password: [redacted]; [redacted] / [redacted] at 10.0.0.5"),
            ("Password: admin / root@nas Kestrel77! (192.0.2.10)", "Password: [redacted] / [redacted] [redacted] (192.0.2.10)"),
            ("Password: root | root@pve1 | Kestrel77! | 192.0.2.10", "Password: [redacted] | [redacted] | [redacted] | 192.0.2.10"),
            ("User / password: root / root@pve1 Kestrel77!", "User / password: [redacted] / [redacted] [redacted]"),
            // Three of them.
            ("Password: admin, root@nas1, admin@db-1 / Kestrel77! at 192.0.2.10", "Password: [redacted], [redacted], [redacted] / [redacted] at 192.0.2.10"),
            // Further on in what the label gives; at an address, as a login.
            ("password \"admin\"/[root@192.0.2.10] | Kestrel77!", "password \"admin\"/[root@192.0.2.10] | [redacted]"),
            ("password \"admin\"/<root@192.0.2.10> | \"Kestrel77!\"", "password \"admin\"/<root@192.0.2.10> | \"[redacted]\""),
            ("password \"admin\"/[root@nas1] | Kestrel77! at 192.0.2.10", "password \"[redacted] | [redacted] at 192.0.2.10"),
            // Surely a user name: it stays.
            ("Password: root / root@pam Heron88! at 192.0.2.10", "Password: [redacted] / root@pam [redacted] at 192.0.2.10"),
        ] {
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(safe), safe, "once redacted, left as it is");
        }
    }

    /// Only an address in digits, or a host's name in lower case, tells a user
    /// name from a password that has an `@` in it. In quotes, nothing does.
    #[test]
    fn a_password_that_looks_like_a_host_goes() {
        for (text, safe) in [
            ("Password: root / (root@S3cr3t.com)", "Password: [redacted] / [redacted]"),
            ("Password: root / (root@MyPass.dev)", "Password: [redacted] / [redacted]"),
            ("Password: root / (root@1a2.3b4.5c6.7d8)", "Password: [redacted] / [redacted]"),
            ("Password: root / (root@a.b.c.d)", "Password: [redacted] / [redacted]"),
            ("**Password:** (root@1a2.3b4.5c6.7d8) | node42", "**Password:** [redacted] | [redacted]"),
            ("password (user: root): (root@S3cr3t.com) : node42", "password (user: root): [redacted] : [redacted]"),
            ("Password: root / **(root@S3cr3t.com)**", "Password: [redacted] / [redacted]**"),
            ("Password: root / \"(root@S3cr3t.com)\"", "Password: [redacted] / \"[redacted]\""),
            ("pass: Admin@S3cr3t!.com / server1", "pass: [redacted] / [redacted]"),
            ("pass: Admin@A!1.B!2.C!3.D!4 / server1", "pass: [redacted] / [redacted]"),
            ("pass: (Admin@P@ssw0rd.me) / server1", "pass: [redacted] / [redacted]"),
            // In brackets in quotes.
            ("Password: root / \"(root@pam)\"", "Password: [redacted] / \"[redacted]\""),
            ("Password: root / `(root@pam)`", "Password: [redacted] / `[redacted]`"),
            // A user name still.
            ("Password: root / (root@pam)", "Password: [redacted] / (root@pam)"),
        ] {
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(safe), safe, "once redacted, left as it is");
        }
    }

    /// A host tells of a password near it, or before its `@`, however it is
    /// written: in part, as a range, in capitals or with a bracket after it.
    #[test]
    fn a_host_in_part_or_in_brackets_tells_of_a_password() {
        for text in [
            // Near it.
            "root / Kestrel77! on 192.168.1.x",
            "root Kestrel77! on 192.168.1.x",
            "root@nas1 Kestrel77! (192.168.1.x)",
            "root / Kestrel77! at 10.0.0.5-9",
            "root / Kestrel77! on DB.LAN",
            "root Kestrel77! on Nas.local",
            "root@nas1 Kestrel77! (Server.com)",
            // Before its `@`.
            "[root:Kestrel77!@192.0.2.10]",
            "{root:Kestrel77!@192.0.2.10}",
            "deploy:Kestrel77!@10.0.0.5]",
            "root:Kestrel77!@192.0.2.1**",
            "deploy:Kestrel77!@10.0.0.x",
            "root:Kestrel77!@192.168.1.x",
            "root:Kestrel77!@Server.com",
        ] {
            let safe = text.replace("Kestrel77!", "[redacted]");
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(&safe), safe, "once redacted, left as it is");
        }
    }

    /// Brackets between a label and its mark may hold a label of their own:
    /// what that gives goes, and what comes after the mark.
    #[test]
    fn a_password_in_brackets_before_a_labels_mark_goes_too() {
        for (text, safe) in [
            ("User / password: root / password (pass: Heron88!): Kestrel77 end", "User / password: [redacted] / password (pass: [redacted]): [redacted] end"),
            ("password (rack42, pass: Heron88!): Kestrel77", "password (rack42, pass: [redacted]): [redacted]"),
            ("password (rack42, pass: Heron88!) is Kestrel77", "password (rack42, pass: [redacted]) is [redacted]"),
            ("password (password: Heron88!): Kestrel77", "password (password: [redacted]): [redacted]"),
            ("**Password** (pass: Heron88!) | Kestrel77 |", "**Password** (pass: [redacted]) | [redacted] |"),
            ("token (pass: Heron88!): x7Kq2mP9vR4tY8wZ1aB3cD5e", "token (pass: [redacted]): [redacted]"),
            ("User (pass: Heron88!): root / Kestrel77! at 192.0.2.10", "User (pass: [redacted]): root / [redacted] at 192.0.2.10"),
            // Only a note.
            ("password (rack42): Kestrel77", "password (rack42): [redacted]"),
            ("password (user: root): Kestrel77", "password (user: root): [redacted]"),
            // Told by a host named after it, and by a note in the note.
            ("password (root Heron88!): Kestrel77 at 192.0.2.10", "password (root [redacted]): [redacted] at 192.0.2.10"),
            ("password (pass (pass: Heron88!): Kestrel77", "password (pass (pass: [redacted]): [redacted]"),
            // A label in it whose value would be past its end.
            ("password (a: x1y2z3 password for b)| Kes77x ", "password (a: x1y2z3 password for b)| [redacted] "),
        ] {
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(safe), safe, "once redacted, left as it is");
        }
    }

    /// What a value takes with it may be the next label: what that gives goes
    /// too, after a label's own value and after the password beside a user name,
    /// at any length.
    #[test]
    fn what_a_label_taken_with_a_value_gives_goes_too() {
        let is = |text: &str, safe: &str| {
            assert_eq!(secrets(text), safe, "{text}");
            assert_eq!(secrets(safe), safe, "once redacted, left as it is");
        };
        for (text, safe) in [
            // The password beside a user name ends in a label.
            ("User / password: root / <password is Kestrel77", "User / password: [redacted] / [redacted] is [redacted]"),
            ("User / password: root / <password is Kestrel77>", "User / password: [redacted] / [redacted] is [redacted]"),
            ("User / password: root / $(password is Kestrel77", "User / password: [redacted] / [redacted] is [redacted]"),
            ("User / password: root / ${password is Kestrel77", "User / password: [redacted] / [redacted] is [redacted]"),
            ("Password: root $(password is Kestrel77", "Password: [redacted] [redacted] is [redacted]"),
            ("user: root, pass: root / ${A:-password is Kestrel77", "user: root, pass: root / [redacted] is [redacted]"),
            // Three letters, which a value keeps.
            ("Password: Kestrel77,pat: Heron88! end", "Password: [redacted]: [redacted] end"),
            ("Password: Kestrel77,jwt: Heron88! end", "Password: [redacted]: [redacted] end"),
            ("Password: Kestrel77,pat: \"Kestrel\" end", "Password: [redacted]: \"[redacted]\" end"),
            ("Password: Kestrel77,pat: the budget", "Password: [redacted]: the budget"),
            ("Password: Kestrel77,pat: root@pam Heron88! end", "Password: [redacted]: [redacted] [redacted] end"),
            ("Password: Kestrel77,pat: kestrel</b> end", "Password: [redacted]: [redacted]</b> end"),
            ("Password: Kestrel77,pat: kestrelauth-token: Heron88! end", "Password: [redacted]: [redacted]: [redacted] end"),
            ("Password: <b><i>password: Kestrel77 end", "Password: [redacted] [redacted] end"),
            // Brackets before that label's mark: what is in them goes, and
            // what comes after is no value of it, as with no value before.
            ("Password: Kestrel77,pat (pass: Heron88!): Kestrel77 end", "Password: [redacted] (pass: [redacted]): Kestrel77 end"),
            ("192.0.2.10 Password: Kestrel77,pat (root Heron88!): Kestrel77 end", "192.0.2.10 Password: [redacted] (root [redacted]): Kestrel77 end"),
            ("Password: Kestrel77,pat (user: root / Heron88!): Kestrel77 end", "Password: [redacted] (user: root / [redacted]): Kestrel77 end"),
            ("Password: Heron77x,pat (pass: Kestrel77): Heron88! end", "Password: [redacted] (pass: [redacted]): Heron88! end"),
            ("Password: Kestrel77,pat (note): the budget", "Password: [redacted] (note): the budget"),
            // The first value is a label itself, before a password beside it.
            ("User / password: password (rack42): Kestrel77 end", "User / password: [redacted] [redacted]: [redacted] end"),
            ("**Login / password:** token (prod-2026x): Kestrel77! end", "**Login / password:** [redacted] [redacted]: [redacted] end"),
            ("https://192.0.2.10 User / password: login / Falcon9x,root Kestrel77 end", "https://192.0.2.10 User / password: [redacted] / [redacted] [redacted] end"),
        ] {
            is(text, safe);
        }
        let long = "x7".repeat(300);
        for length in 500..=600 {
            let value = &long[..length];
            // Cut where the look at it ends, its label stays or goes with it.
            let gone = |text: String| {
                let out = secrets(&text).into_owned();
                assert!(!["x7", "Heron", "Kestrel"].iter().any(|left| out.contains(left)) && out.ends_with(" end"), "{text}: {out}");
                assert_eq!(secrets(&out), out, "once redacted, left as it is");
            };
            for login in ["User / password: root / ", "Password: root@pam "] {
                for next in ["password: Heron88x9Zq", "Token: Heron88!", "session: Heron88!"] {
                    gone(format!("{login}{value},{next} end"));
                }
            }
            for next in ["auth-token: Heron88!", "session: Heron88!", "cookie: Heron88!", "pat: Heron88!", "jwt: Heron88!", "api_key: Kestrel", "client_secret: Kestrel", "Token: \"Kestrel\"", "Token= Kestrel", "Token=Kestrel"] {
                gone(format!("Password: {value},{next} end"));
            }
            let out = secrets(&format!("Password: {value},token (pass: Heron88!): Kestrel77 end")).into_owned();
            assert!(!out.contains("x7") && out.ends_with(" (pass: [redacted]): Kestrel77 end"), "{out}");
            // Words, as after any such label.
            let out = secrets(&format!("Password: {value},Token: the budget")).into_owned();
            assert!(out.ends_with(" the budget"), "{out}");
        }
    }

    /// Four times the text takes some four times as long, never sixteen.
    #[test]
    fn many_logins_read_the_text_once() {
        let [three, four] = interleaved();
        let took = |text: &str| {
            let started = std::time::Instant::now();
            let _ = secrets(text);
            started.elapsed()
        };
        let long = "x7".repeat(300);
        for piece in [
            "root ", "root@pam ", "password for a ", "password (", "pass `", "://", "://a:b", "a@", "user: \"", "curl -u ", "é password ", "user:a(", "root:(", "key:(", "pass: “a ", "pw: “a ", "pw: ‘a ", "pw: \"a ", "pw: 'a ",
            "pw: \\\"a ", "password for a: “x ", "pass:\r", "pass=;a", "user:a|", "| pass ", "| pass |\n", "user: root\n",
            "root K3a,host:", "root K3a,host: ", "user: a;key=",
            "pass:_*", "pass:</b>", "pass</b>*</b>*", "[pass](", "[**pass**]: a ", "(pass:)", "root\nK3a4bc,host: ", "root\nK3a4bc, host: ", "user: a _**pass**_: ",
            "pass: root / ", "[pass]: pass: ", "<b>pass</b>: <b>pass ", "<b>pass:[redacted] ", "**_pass:[redacted] ", "<b>user:</b> root <b>", "user: root (<b>pass:[redacted] ", "<b>pass:[redacted] a,", "user/pass: [redacted] / ", "pass: a/pass= ", "pass: root / <pass ", "pass: root / a,pat: ",
            // With no space, so that each value goes on past what is looked at.
            "pass:", "pass=", "[pass]:", "user:a/pass=", "pass/", "a,<b>pass:[redacted]", "a,<b>token:[redacted]", "<b>token:[redacted] a,",
            // Brackets before a label's mark, and around a user name.
            "password (pass: ", "password (pass:", "pass (pass (pass: x1y2z3)): ", "password for pass: a1b2c3 is ", "pass: (root@pam) ", "pass: (root@pam", "pass: \"root@pam\" ",
            // Accounts beside one another, each read again from its name on.
            "root@pam/(", "_key</b>(root@pam)", "pass: admin, root@nas1 ", "pass: admin, root@nas1, ", "admin, root@nas1 / ", "root@nas1/[", "pass \"admin\"/[root@nas1] | ", "[root@nas1]",
            // Each value longer than is looked at, ended by its own mark.
            &format!("pass={long},"), &format!("pass={long}&"), &format!("pass={long}\""), &format!("pass:{long};"), &format!("user=root,pass={long},"), &format!("token={long},"),
            &format!("pass={},", "é".repeat(300)),
            // The same where a mark or a tag is before it.
            &format!("\"password\":*{},", "7".repeat(600)), &format!("<b>password:</b>{},", "7".repeat(600)), &format!("\"password\":*{},\"", "7".repeat(600)),
            // A label in a note whose own value is past its end, and quotes that
            // each close past the next label.
            "password (a: x1y2z3 password for b)| Kes77x ", "password (pass: x1y2z3 password for b)| Kes77x ", &three, &four,
        ] {
            let text = |bytes: usize| format!("https://192.0.2.10 {}", piece.repeat(bytes / piece.len()));
            let (small, large) = (text(8 << 10), text(32 << 10));
            // The best of a few: another process may take the machine.
            let best = |text: &str| (0..3).map(|_| took(text)).min().unwrap();
            let (one, four) = (best(&small), best(&large));
            assert!(four < one * 9 + std::time::Duration::from_millis(30), "{piece:?}: {one:?}, then {four:?} for four times the text");
        }
    }

    /// Blocks of `password (login:"root)|a1b2 …" / …`, with three and with four
    /// kinds of quotes in turn: each login goes on past the next one's label.
    fn interleaved() -> [String; 2] {
        let blocks = |quotes: &[&str]| -> String {
            let opens = |n: usize| quotes[n % quotes.len()];
            // What block `n` opens, the one two after it closes.
            (0..quotes.len()).map(|n| format!("password (login:{}root)|a1b2 {} / Kestrel77 ", opens(n), opens(n + quotes.len() - 2))).collect()
        };
        [blocks(&["\"", "'", "`"]), blocks(&["\"", "'", "`", "\\\""])]
    }

    /// However many labels hold one another, a text takes no more stack.
    #[test]
    fn many_logins_take_no_more_stack() {
        let [three, four] = interleaved();
        let pieces = ["password (a: x1y2z3 password for b)| Kes77x ", "password (pass: x1y2z3 password for b)| Kes77x ", "password (pass: ", "pw(", &three, &four].map(str::to_owned);
        let read = move || pieces.iter().map(|piece| secrets(&piece.repeat((256 << 10) / piece.len())).len()).sum::<usize>();
        let thread = std::thread::Builder::new().stack_size(2 << 20).spawn(read).unwrap();
        assert!(thread.join().unwrap() > 0);
    }

    /// A table of very many password columns is read once too.
    #[test]
    fn a_very_wide_table_is_read_once() {
        let table = |columns: usize| format!("{}|\n{}|\n{}|\n", "| pass ".repeat(columns), "|---".repeat(columns), "| Heron77 ".repeat(columns));
        let took = |text: &str| (0..3).map(|_| { let started = std::time::Instant::now(); let _ = logins::logins(text); started.elapsed() }).min().unwrap();
        let (one, four) = (took(&table(10_000)), took(&table(40_000)));
        assert!(four < one * 8 + std::time::Duration::from_millis(30), "{one:?}, then {four:?} for four times the columns");
        assert!(!secrets(&table(50)).contains("Heron77"));
    }

    /// A value longer than is looked at to tell what it is goes whole.
    #[test]
    fn a_very_long_password_leaves_no_tail() {
        let long = "Kestrel77".repeat(200);
        for before in ["password: ", "password=", "user: root, pass: ", "pass=", "https://192.0.2.10 root "] {
            assert_eq!(secrets(&format!("{before}{long} next")), format!("{before}{VALUE} next"), "{before}");
        }
    }

    #[test]
    fn review_two_probes_are_redacted_and_dates_are_not_cards() {
        // A key escaped onto one line, as JSON and a `.env` hold it.
        let json = "{\"private_key\": \"-----BEGIN PRIVATE KEY-----\\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\\n-----END PRIVATE KEY-----\\n\", \"client\": \"x\"}";
        let out = secrets(json);
        assert!(out.contains(PRIVATE_KEY) && !out.contains("MIIEvQ") && out.contains("\"client\": \"x\""), "{out}");
        let dotenv = "PRIVATE_KEY=\"-----BEGIN RSA PRIVATE KEY-----\\nMIIEpAIBAAKCAQEAabc\\n-----END RSA PRIVATE KEY-----\"\nNEXT=1";
        let out = secrets(dotenv);
        assert!(!out.contains("MIIEpA") && out.ends_with("NEXT=1"), "{out}");
        // CRLF lines, and a Markdown quote.
        let crlf = "-----BEGIN PRIVATE KEY-----\r\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\r\n-----END PRIVATE KEY-----\r\nafter";
        assert_eq!(secrets(crlf), format!("{PRIVATE_KEY}\r\nafter"));
        let quoted = "> -----BEGIN PRIVATE KEY-----\n> MIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n> -----END PRIVATE KEY-----\n\nafter";
        let out = secrets(quoted);
        assert!(!out.contains("MIIEvQ") && out.ends_with("after"), "{out}");
        // Plain-word passwords and keys: always the value.
        for (given, kept) in [("password: changeme", "password: "), ("wifi password: dragonfly", "wifi password: "), ("password: Sunshine", "password: "), ("api_key: abcdefghijkl", "api_key: ")] {
            assert_eq!(secrets(given), format!("{kept}{VALUE}"), "{given}");
        }
        // An opaque bearer token holding `/`, `+` and `=`.
        let bearer = "Authorization: Bearer EwBwA8l6BAAU/kq3Xd+9TzQ1pR7sYvB2mN0cF4h=";
        assert_eq!(secrets(bearer), format!("Authorization: Bearer {TOKEN}"));
        assert_eq!(secrets("bearer https://example.com/oauth/authorize"), "bearer https://example.com/oauth/authorize");
        // Dates side by side are never a card.
        for dates in ["between 2026-12-10 2026-11-09 and", "2026-01-15 2025-12-31", "on 2026-12-10 4111 1111 1111 1111"] {
            let out = secrets(dates);
            assert!(out.contains("2026-"), "{dates} -> {out}");
        }
        assert_eq!(secrets("on 2026-12-10 4111 1111 1111 1111"), "on 2026-12-10 ****1111");
    }

    #[test]
    fn private_key_blocks_go_whole_and_no_further() {
        let text = "before\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----\nafter";
        assert_eq!(secrets(text), format!("before\n{PRIVATE_KEY}\nafter"));
        let public = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
        assert_eq!(secrets(public), public, "a certificate is no secret");
        assert_eq!(secrets("x -----BEGIN RSA PRIVATE KEY-----\nMIIE"), format!("x {PRIVATE_KEY}"));
        // Named in prose, or with no END: what follows the key is kept.
        let runbook = "Paste the -----BEGIN PRIVATE KEY----- block here.\n## Next\nRestart the gateway.";
        assert_eq!(secrets(runbook), format!("Paste the {PRIVATE_KEY} block here.\n## Next\nRestart the gateway."));
        let cut = "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\nAbCdEf0123456789\n## Rotation\nEvery 90 days.";
        assert_eq!(secrets(cut), format!("{PRIVATE_KEY}\n## Rotation\nEvery 90 days."));
    }

    #[test]
    fn a_key_escaped_onto_one_line_with_no_end_loses_its_body() {
        // Cut off: a snippet, or a read stopped partway through the key.
        let cut = "{\"private_key\": \"-----BEGIN PRIVATE KEY-----\\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\\nAbCdEf0123456789AbCd";
        assert_eq!(pem_blocks(cut), format!("{{\"private_key\": \"{PRIVATE_KEY}"));
        // Its END out of reach: the body goes, to the quote closing it.
        let closed = "PRIVATE_KEY=\"-----BEGIN RSA PRIVATE KEY-----\\nMIIEpAIBAAKCAQEAabc\\nXyZ12\", \"next\": 1";
        assert_eq!(pem_blocks(closed), format!("PRIVATE_KEY=\"{PRIVATE_KEY}\", \"next\": 1"));
        // An encrypted key's headers and blank line, CRLF and doubly escaped.
        let encrypted = "-----BEGIN RSA PRIVATE KEY-----\\r\\nProc-Type: 4,ENCRYPTED\\r\\nDEK-Info: AES-128-CBC,0A1B2C3D\\r\\n\\r\\nMIIEpAIBAAKCAQEAabcdef0123";
        assert_eq!(pem_blocks(encrypted), PRIVATE_KEY);
        let doubled = "-----BEGIN PRIVATE KEY-----\\\\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\\\\nAbCd";
        assert_eq!(pem_blocks(doubled), PRIVATE_KEY);
        // An escaped line end before prose: the prose and its line end stay.
        let prose = "see -----BEGIN PRIVATE KEY-----\\nnot a key here";
        assert_eq!(pem_blocks(prose), format!("see {PRIVATE_KEY}\\nnot a key here"));
        // And whole, every later pass too.
        for text in [cut, closed, encrypted, doubled] {
            let out = secrets(text);
            assert!(!out.contains("MIIE") && !out.contains("AbCd") && !out.contains("XyZ12"), "{out}");
        }
        // Real CRLF lines with no END: the body goes, what follows stays.
        let crlf = "-----BEGIN PRIVATE KEY-----\r\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\r\nAbCdEf0123456789\r\n## Next";
        let out = secrets(crlf);
        assert!(!out.contains("MIIEvQ") && !out.contains("AbCdEf") && out.ends_with("\n## Next"), "{out}");
    }

    #[test]
    fn a_header_broken_over_a_line_never_hides_the_key_behind_it() {
        let text = "-----BEGIN notes\n-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END RSA PRIVATE KEY-----\nafter";
        let out = secrets(text);
        assert!(!out.contains("MIIEpA") && out.contains(PRIVATE_KEY) && out.ends_with("\nafter"), "{out}");
    }

    #[test]
    fn a_header_that_is_no_keys_on_the_same_line_never_hides_the_key_behind_it() {
        for text in [
            // Escaped onto one line, as JSON holds it.
            "{\"a\": \"-----BEGIN notes\\n-----BEGIN RSA PRIVATE KEY-----\\nMIIEpAIBAAKCAQEAabc\\n-----END RSA PRIVATE KEY-----\\n\"}",
            // Another field's text before the key's.
            "{\"hint\": \"-----BEGIN ...\", \"pem\": \"-----BEGIN RSA PRIVATE KEY-----\\nMIIEpAIBAAKCAQEAabc\\n-----END RSA PRIVATE KEY-----\"}",
            // On real lines.
            "-----BEGIN notes -----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAabc\n-----END RSA PRIVATE KEY-----\nafter",
        ] {
            let out = secrets(text);
            assert!(!out.contains("MIIEpA") && out.contains(PRIVATE_KEY), "{text} -> {out}");
        }
        assert!(secrets("-----BEGIN notes -----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAabc\n-----END RSA PRIVATE KEY-----\nafter").ends_with("\nafter"));
        // One key's END with the next key's header straight after it.
        let abutting = "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAfirst\n-----END RSA PRIVATE KEY-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAsecond\n-----END RSA PRIVATE KEY-----\nafter";
        assert_eq!(secrets(abutting), format!("{PRIVATE_KEY}{PRIVATE_KEY}\nafter"));
        // And where the END is found line by line, not within reach.
        let header = "-----BEGIN RSA PRIVATE KEY-----";
        let second = abutting.find("-----BEGIN RSA PRIVATE KEY-----\nMIIEow").unwrap();
        assert_eq!(line_body_end(abutting, header.len()), second);
    }

    #[test]
    fn a_key_header_with_no_dashes_of_its_own_never_hides_the_key_behind_it() {
        let lines = "MIIEpAIBAAKCAQEAabcdef0123456789\nAbCdEfGhIjKlMnOpQrStUvWxYz012345\nXyZ9876543210ZyXwVuTsRqPoNmLkJiH";
        let leaks = |out: &str| ["MIIEpA", "AbCdEfGh", "XyZ98765"].iter().any(|line| out.contains(line));
        for text in [
            // A note's header, then a key's with no dashes, then the key's own: no END.
            format!("-----BEGIN notes -----BEGIN RSA PRIVATE KEY -----BEGIN RSA PRIVATE KEY-----\n{lines}"),
            // A hint naming the header with no dashes, then the key itself: no END.
            format!("{{\"hint\": \"-----BEGIN RSA PRIVATE KEY\", \"pem\": \"-----BEGIN RSA PRIVATE KEY-----\n{lines}"),
            // The same, escaped onto one line as JSON holds it.
            format!("{{\"hint\": \"-----BEGIN RSA PRIVATE KEY\", \"pem\": \"-----BEGIN RSA PRIVATE KEY-----\\n{}", lines.replace('\n', "\\n")),
            // Two key headers back to back, no END.
            format!("-----BEGIN RSA PRIVATE KEY-----BEGIN RSA PRIVATE KEY-----\n{lines}"),
            format!("-----BEGIN RSA PRIVATE KEY -----BEGIN RSA PRIVATE KEY-----\n{lines}"),
        ] {
            let out = secrets(&text);
            assert!(!leaks(&out) && out.contains(PRIVATE_KEY), "{text} -> {out}");
            assert!(!out.contains("BEGIN RSA PRIVATE KEY-----"), "the real header is marked: {out}");
        }
        // What follows the key stays.
        let after = format!("-----BEGIN RSA PRIVATE KEY-----BEGIN RSA PRIVATE KEY-----\n{lines}\n## Rotation\nEvery 90 days.");
        assert_eq!(secrets(&after), format!("{PRIVATE_KEY}{PRIVATE_KEY}\n## Rotation\nEvery 90 days."));
        // And with its END, both go as one block or two, the END too.
        let ended = format!("-----BEGIN RSA PRIVATE KEY -----BEGIN RSA PRIVATE KEY-----\n{lines}\n-----END RSA PRIVATE KEY-----\nafter");
        let out = secrets(&ended);
        assert!(!leaks(&out) && !out.contains("-----END") && out.ends_with("\nafter"), "{out}");
    }

    #[test]
    fn a_key_on_its_own_lines_cut_off_loses_its_last_line_too() {
        let ellipsis = "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAabcdef\nAbCdEf0123456789XyZ…";
        assert_eq!(secrets(ellipsis), format!("{PRIVATE_KEY}…"));
        let quoted = "{\"pem\": \"-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\nXyZ12\"}";
        assert_eq!(secrets(quoted), format!("{{\"pem\": \"{PRIVATE_KEY}\"}}"));
        // A short word after the body is prose, and stays.
        let prose = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\nHello there.";
        assert_eq!(secrets(prose), format!("{PRIVATE_KEY}\nHello there."));
    }

    #[test]
    fn an_escaped_slash_is_part_of_an_escaped_keys_body() {
        let php = "{\"k\": \"-----BEGIN PRIVATE KEY-----\\nMIIEvQIBADANBgkq\\/hkiG9w0BAQEFAASC\\nAbCd\\/Ef0123456789AbCd";
        assert_eq!(pem_blocks(php), format!("{{\"k\": \"{PRIVATE_KEY}"));
        let out = secrets(php);
        assert!(!out.contains("hkiG9w0") && !out.contains("Ef0123"), "{out}");
    }

    #[test]
    fn many_headers_read_the_text_once() {
        // About half a MiB of headers, with no END, an END out of reach
        // after them, or on lines of their own: each was a 16 KiB rescan.
        let spaced = "-----BEGIN PRIVATE KEY----- ".repeat(20_000);
        let lined = "-----BEGIN PRIVATE KEY-----\n".repeat(20_000);
        let ended = format!("{spaced}-----END CERTIFICATE-----");
        for text in [&spaced, &lined, &ended] {
            let started = std::time::Instant::now();
            let out = pem_blocks(text);
            assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
            assert!(!out.contains("-----BEGIN"), "every header is marked");
        }
    }

    /// The word scanners as they were before they stopped allocating for
    /// every word (each start of a hub scans every curated document), kept
    /// here to hold the ones above to the very same words: what version 7
    /// reads on after is changed in both.
    mod as_it_was {
        use super::super::{gitlab_body, name_char, opens, prose, random_body, token_char, LONG_NAMES, QUOTED_MOST, REDACTED, SHORT_NAMES, TOKEN, TOKEN_PREFIXES, VALUE};

        fn is_token(run: &str) -> bool {
            for (prefix, least) in TOKEN_PREFIXES {
                if run.starts_with(prefix) && run.len() >= *least {
                    // AKIA ids are upper case letters and digits alone.
                    if *prefix == "AKIA" {
                        return run.len() == 20 && run.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
                    }
                    // GitLab's own shape came after: the same in both.
                    let body = &run[prefix.len()..];
                    return random_body(body) || (matches!(*prefix, "glpat-" | "gldt-") && gitlab_body(body));
                }
            }
            is_jwt(run)
        }
        fn is_jwt(run: &str) -> bool {
            let parts: Vec<&str> = run.split('.').collect();
            parts.len() == 3
                && parts[0].starts_with("eyJ")
                && parts.iter().all(|p| p.len() >= 8 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'='))
        }
        fn bearer_token(run: &str) -> bool {
            // A path starts with `/` or names a scheme; an opaque token may hold
            // `/`, `+` and `=` (base64).
            let path = run.starts_with('/') || run.contains("://");
            run.len() >= 16 && !path && (is_jwt(run) || random_body(run) || (run.bytes().any(|b| b.is_ascii_digit()) && run.bytes().any(|b| b.is_ascii_alphabetic())))
        }
        pub(super) fn tokens(text: &str) -> String {
            let mut out = String::with_capacity(text.len());
            let mut bearer_next = false;
            let mut last = 0usize;
            let mut skip_to = 0usize;
            let mut chars = text.char_indices().peekable();
            while let Some((start, c)) = chars.next() {
                if start < skip_to || !token_char(c) {
                    continue;
                }
                let mut end = start + c.len_utf8();
                while let Some(&(at, next)) = chars.peek() {
                    if !token_char(next) {
                        break;
                    }
                    end = at + next.len_utf8();
                    chars.next();
                }
                // A sentence's full stop is no part of a token.
                let run = text[start..end].trim_end_matches('.');
                let run_end = start + run.len();
                let starts_clean = start == 0 || !text[..start].ends_with(|p: char| p.is_ascii_alphanumeric());
                // A bot token: its id's digits, `:`, then its secret.
                if starts_clean && (8..=10).contains(&run.len()) && run.bytes().all(|b| b.is_ascii_digit()) && text[run_end..].starts_with(':') {
                    let secret: String = text[run_end + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).collect();
                    if secret.len() >= 30 {
                        out.push_str(&text[last..start]);
                        out.push_str(TOKEN);
                        last = run_end + 1 + secret.len();
                        skip_to = last;
                        bearer_next = false;
                        continue;
                    }
                }
                // The whole run, or a part of it after `=` or `/` (`key=AIza…`,
                // `GH_PAT=ghp_…`, `session=eyJ…`).
                let mut starts: Vec<usize> = Vec::new();
                if starts_clean {
                    starts.push(0);
                }
                for (n, b) in run.bytes().enumerate() {
                    if matches!(b, b'=' | b'/') && n + 1 < run.len() {
                        starts.push(n + 1);
                    }
                }
                let found = starts.into_iter().find(|&from| is_token(&run[from..]) || (from == 0 && bearer_next && bearer_token(run)));
                if let Some(from) = found {
                    out.push_str(&text[last..start + from]);
                    out.push_str(TOKEN);
                    last = run_end;
                }
                bearer_next = run.eq_ignore_ascii_case("bearer");
            }
            out.push_str(&text[last..]);
            out
        }
        pub(super) fn names_secret(name: &str) -> Option<bool> {
            if LONG_NAMES.iter().any(|long| name.ends_with(long)) {
                return Some(true);
            }
            SHORT_NAMES.iter().any(|short| name == *short || name.ends_with(&format!("_{short}")) || name.ends_with(&format!("-{short}"))).then_some(false)
        }
        pub(super) fn assignments(text: &str) -> String {
            let mut out = String::with_capacity(text.len());
            let mut last = 0usize;
            let mut past = 0usize;
            let mut closed = 0usize;
            let mut at = 0usize;
            let mut shut = [usize::MAX; 2];
            let bytes = text.as_bytes();
            let hide = |out: &mut String, last: &mut usize, from: usize, to: usize| {
                if from >= *last {
                    out.push_str(&text[*last..from]);
                    out.push_str(VALUE);
                }
                *last = to.max(*last);
            };
            while at < bytes.len() {
                let c = bytes[at] as char;
                if !name_char(c) || (at > 0 && name_char(bytes[at - 1] as char)) {
                    at += 1;
                    continue;
                }
                let mut end = at;
                while end < bytes.len() && name_char(bytes[end] as char) {
                    end += 1;
                }
                let name = text[at..end].to_ascii_lowercase();
                let Some(long) = names_secret(&name) else {
                    at = end;
                    continue;
                };
                // Then `:` or `=`, with spaces and a quote around it.
                let mut p = end;
                while p < bytes.len() && matches!(bytes[p], b' ' | b'\t' | b'"' | b'\'') {
                    p += 1;
                }
                if p >= bytes.len() || !matches!(bytes[p], b':' | b'=') {
                    at = end;
                    continue;
                }
                let colon = bytes[p] == b':';
                p += 1;
                let spaced = p < bytes.len() && matches!(bytes[p], b' ' | b'\t');
                while p < bytes.len() && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
                if p < past || (at < closed && p != closed) {
                    at = end;
                    continue;
                }
                if text[p..].starts_with(REDACTED) {
                    at = p + REDACTED.len();
                    continue;
                }
                // A quoted value: to its closing quote on the same line.
                if p < bytes.len() && (!shut.contains(&p) || opens(bytes.get(p + 1))) && matches!(bytes[p], b'"' | b'\'') {
                    let quote = bytes[p];
                    let from = p + 1;
                    let limit = text.len().min(from + QUOTED_MOST);
                    let ends = (from..limit).find(|n| bytes[*n] == b'\n' || bytes[*n] == quote || shut.contains(n));
                    let close = ends.filter(|n| bytes[*n] != b'\n');
                    if p == closed || shut.contains(&p) {
                        if let Some(close) = close.filter(|close| *close > from && !text[from..].starts_with(REDACTED)) {
                            hide(&mut out, &mut last, from, close);
                        }
                        at = from;
                        continue;
                    }
                    if let Some(close) = close {
                        if text[from..close].starts_with(REDACTED) {
                            shut[usize::from(quote == b'"')] = close;
                            at = from + REDACTED.len();
                            continue;
                        }
                        if close > from {
                            hide(&mut out, &mut last, from, close);
                            (past, closed) = (close, close);
                        }
                        at = from;
                        continue;
                    }
                }
                let value_start = p;
                while p < bytes.len() && !matches!(bytes[p], b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b',' | b';' | b'`' | b'&') {
                    p += 1;
                }
                while p > value_start && !text.is_char_boundary(p) {
                    p -= 1;
                }
                let value = text[value_start..p].trim_end_matches('.');
                // Prose only after a short name (`Token: the budget`), never after
                // a password's or a key's (`password: changeme`).
                let words = !long && colon && spaced && prose(value);
                if value.chars().count() >= 3 && !words {
                    past = value_start + value.len();
                    hide(&mut out, &mut last, value_start, past);
                }
                at = if words && value.bytes().all(|b| b.is_ascii_alphabetic()) { p } else { value_start };
            }
            out.push_str(&text[last..]);
            out
        }
    }

    use proptest::prelude::*;

    /// Texts thick with what the scanners look for: names of secrets whole,
    /// in part and joined, every mark a value is given by, tokens' and JSON
    /// web tokens' starts, quotes, paths, digits and letters of more than
    /// one byte.
    fn secretish() -> impl Strategy<Value = String> {
        let named = prop::sample::select(LONG_NAMES.iter().chain(SHORT_NAMES).copied().collect::<Vec<_>>());
        let prefix = prop::sample::select(TOKEN_PREFIXES.iter().map(|(prefix, _)| *prefix).chain(["eyJ", "eyj", "Bearer ", "bearer "]).collect::<Vec<_>>());
        let piece = prop_oneof![
            4 => named.clone().prop_map(str::to_owned),
            2 => named.prop_map(str::to_uppercase),
            4 => prefix.prop_map(str::to_owned),
            6 => prop::sample::select(vec!["_", "-", ".", ":", "=", " ", ": ", " = ", "\"", "'", "\n", "\t", "/", "//", ",", ";", "`", "&", "+", "[redacted]", "é", "日本", "~", "\\n"]).prop_map(str::to_owned),
            4 => "[A-Za-z0-9]{1,14}",
            3 => "[A-Za-z0-9_-]{16,40}",
            1 => "[0-9]{8,10}:[A-Za-z0-9_-]{28,36}",
        ];
        prop::collection::vec(piece, 0..24).prop_map(|pieces| pieces.concat())
    }

    /// Texts thick with what logins are written with.
    fn loginish() -> impl Strategy<Value = String> {
        let word = prop::sample::select(vec![
            "password", "Password", "pass", "pw", "token", "user", "username", "login", "creds", "credentials", "root", "admin", "root@pam", "is", "was", "for", "now", "sshpass", "-p", "curl", "-u", "https://", "192.0.2.10", "localhost",
            "@", "example.com", "Kestrel77!", "kestrel", "[redacted]", "é", "日本", "“", "”",
        ]);
        let mark = prop::sample::select(vec![" ", " ", ": ", ":", "=", " = ", " / ", "/", " | ", "|", "**", "*", "__", "`", "\"", "'", "\\\"", "(", ")", " - ", "->", "\n", "\t", ", ", ";", ".", "<", "\u{a0}"]);
        prop::collection::vec((word, mark), 0..12).prop_map(|pieces| pieces.into_iter().flat_map(|(word, mark)| [word, mark]).collect())
    }

    /// The HTML tags a value ends before.
    const CLOSING_TAGS: &[&str] = &[
        "</td>", "</th>", "</tr>", "</li>", "</p>", "</b>", "</i>", "</em>", "</strong>", "</code>", "</pre>", "</span>", "</div>", "</a>", "</u>", "</s>", "</del>", "</mark>", "</label>", "</dt>", "<br>", "<br/>",
    ];

    /// The password before a closing tag goes, and only the tag stays.
    #[test]
    fn a_password_before_a_closing_tag_goes_whole() {
        for tag in CLOSING_TAGS {
            for after in [" - set up a VM", "</td></tr>", "<br/>", "<td>web01</td>", "<a href='x'>", "<h2 id='x'>", "<my-row>", "<svg:rect>", "<o:p>", "</w:p>", "<Foo.Bar>", "<Foo.Bar/>", "<my_tag>", "<my-row id=\"x\">", "<svg:rect x='1'>", "<!-- x -->", "."] {
                assert_eq!(secrets(&format!("user: root@pam - pass: a00aA!Aa!A0!{tag}{after}")), format!("user: root@pam - pass: {VALUE}{tag}{after}"));
            }
        }
    }

    /// Tags with a namespace, a dot or a `_` in their name are the page's, and
    /// a secret in one goes as well.
    #[test]
    fn a_tag_of_any_name_ends_a_password() {
        for tag in ["svg:rect", "o:p", "w:p", "Foo.Bar", "my_tag", "my-row"] {
            assert_eq!(secrets(&format!("<p>Password: Kestrel77!</p><{tag}>x</{tag}>")), format!("<p>Password: {VALUE}</p><{tag}>x</{tag}>"));
            for name in ["Secret", "Token"] {
                assert_eq!(secrets(&format!("Password: Kestrel77!;</b><{tag}>{name}: Heron-4417x")), format!("Password: {VALUE};</b><{tag}>{name}: {VALUE}"));
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 4096, ..ProptestConfig::default() })]

        /// Every text reads word for word as it did before.
        #[test]
        fn the_scanners_redact_what_they_always_did(text in secretish()) {
            prop_assert_eq!(tokens(&text), as_it_was::tokens(&text));
            prop_assert_eq!(assignments(&text), as_it_was::assignments(&text));
        }

        /// A secret goes whatever is right before its label: another one, what
        /// is left of one, or what stands for one, and what joins the two.
        #[test]
        fn a_secret_goes_whatever_its_label_follows(
            first in prop::sample::select(vec!["Password: ", "Token: ", "secret=", "api_key = ", "pass: ", "pwd: ", "password: cfg."]),
            value in prop_oneof!["[A-Za-z0-9!.]{1,14}", prop::sample::select(vec!["[redacted]", "[redacted token]", "\"[redacted]\"", "${DB_PASS}", "<secret>"]).prop_map(str::to_owned)],
            between in prop::sample::select(vec!["</td><td>", "</p></td><td><b>", "</b><my-row>", "<br>", "|", "/", ";", ",", ")(", "->", ".", "•"]),
            label in prop::sample::select(vec!["Password: ", "Token: ", "token = ", "Secret=", "Session: ", "cookie=", "ApiKey: ", "db_password = "]),
            quote in prop::sample::select(vec!["", "\"", "'"]),
        ) {
            let text = format!("<td>{first}{value}{between}{label}{quote}Heron-4417x{quote}");
            let out = secrets(&text);
            prop_assert!(!out.contains("Heron-4417x"), "{} -> {}", text, out);
        }

        /// A password on its own line goes, whatever is written around it.
        #[test]
        fn a_labelled_password_goes_whatever_is_around_it(before in loginish(), after in loginish(), label in prop::sample::select(vec!["Password: ", "**Password:** ", "pass=", "root password is ", "`password`: "])) {
            let out = secrets(&format!("{before}\n{label}Heron-4417x\n{after}")).into_owned();
            prop_assert!(!out.contains("Heron-4417x"), "{}", out);
        }

        /// Any password of printable ASCII goes whole in the title of a
        /// session opened with a pasted login, and in the ways like it: at
        /// most the marks around it stay. One that starts with a quote and
        /// holds it again may read as a quoted value, and is left out; so is
        /// one that is a whole placeholder (`${Kestrel77}`, `${db-password}`,
        /// never `${A-Kestrel77}`). One that only starts as a placeholder is
        /// no rarer here than one in five.
        #[test]
        fn any_generated_password_goes_whole(password in prop_oneof![4 => "[!-~]{16}", 1 => r"(\$\{|\$\{A:\+|\$\{A:-|\$\{A-|\$\(|\{\{|<)([!-~]{12}|[a-z]{12})"], way in 0usize..22) {
            // With no label it must itself read as one: a letter and a digit,
            // and no mail address, link or label (`pw`).
            let password = if matches!(way, 12 | 13 | 21) { format!("K3{}", password[2..].replace(['@', ':', 'w', 'W'], "x")) } else { password };
            let bare = password.trim_start_matches(['*', '_']);
            let quoted = ["\"", "'", "`", "\\\"", "\\'"].iter().any(|quote| bare.strip_prefix(quote).is_some_and(|rest| rest.contains(quote)));
            let whole = |open: &str, close: &str| bare.strip_prefix(open)?.split_once(close).filter(|(_, after)| !after.contains(char::is_alphanumeric)).map(|(name, _)| name);
            let one_case = |name: &str| !name.contains(|c: char| c.is_ascii_digit()) && (name.to_ascii_lowercase() == name || name.to_ascii_uppercase() == name);
            let placeholder = whole("${", "}").is_some_and(|name| name.chars().all(name_char) && (!name.contains('-') || one_case(name))) || whole("{{", "}}").is_some_and(|name| name.chars().all(|c| name_char(c) || c == '.'));
            prop_assume!(!quoted && !placeholder);
            let (before, after) = [
                ("Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: ", " - set up a VM"),
                ("Proxmox https://192.0.2.10:8006 user: root@pam pass: ", " heron rack"),
                ("host: 192.0.2.10\nuser: root\npass: ", "\nrack 4"),
                ("root password: ", " ok"),
                ("**Password:** ", ""),
                ("**URL:** https://192.0.2.10:8006 **User:** root@pam **Password:** ", " heron rack"),
                ("user: root **password: ", " **"),
                ("user: root #password: ", ""),
                ("user: root ~password: ", ""),
                ("login: root / *password: ", " *"),
                ("**User:** root - **Password:** ", ""),
                ("https://192.0.2.10 root db2/password: ", " ok"),
                ("login: root / ", ",host: 192.0.2.10"),
                ("https://192.0.2.10 root ", ",user: ops"),
                ("_Password:_ ", " ok"),
                ("**_Password:_** ", " ok"),
                ("_**Password:**_ ", ""),
                ("_**Password**_: ", " ok"),
                ("~~Password:~~ ", " ok"),
                ("<b>Password:</b> ", " ok"),
                ("(Password): ", " ok"),
                ("192.0.2.10\nroot\n", ",user: ops"),
            ][way];
            let out = secrets(&format!("{before}{password}{after}")).into_owned();
            // One that ends as a label with its mark does (`…"pAT=`) hides the
            // word after it too, as that label's own.
            let taken = after.strip_prefix(' ').filter(|_| password.ends_with([':', '='])).map(|rest| format!(" {VALUE}{}", &rest[rest.find(' ').unwrap_or(rest.len())..]));
            let ends = |rest| str::strip_suffix(rest, after).or_else(|| rest.strip_suffix(taken.as_deref()?));
            let (from, left) = out.strip_prefix(before).and_then(ends).and_then(|rest| rest.split_once(VALUE)).unwrap_or(("", &out));
            // A closing tag after what is redacted, marks alone around it, is
            // the page's, and stays (`…!</a>`).
            let marks = |text: &str| !text.contains(char::is_alphanumeric);
            let tag = CLOSING_TAGS.iter().any(|tag| left.split_once(tag).is_some_and(|(before, after)| marks(before) && marks(after)));
            prop_assert!(marks(from) && (marks(left) || tag), "{} -> {}", password, out);
        }

        /// So is every name told apart as it was.
        #[test]
        fn a_name_is_a_secrets_as_it_always_was(before in "[a-z0-9_-]{0,6}", short in prop::sample::select(LONG_NAMES.iter().chain(SHORT_NAMES).copied().collect::<Vec<_>>()), after in "[a-z_-]{0,2}") {
            let name = format!("{before}{short}{after}");
            prop_assert_eq!(names_secret(&name), as_it_was::names_secret(&name), "{}", name);
        }
    }
}
