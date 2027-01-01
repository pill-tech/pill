//! Logins as people write them down, which `name: value` alone does not
//! find ([`super::assignments`]): a label in Markdown (`**Password:** …`,
//! `` `password`: … ``, a table's `| Password | … |`), `pass:` and `pw:`,
//! a sentence (`the password for root is …`), a user name and its password
//! side by side (`creds root / …`, `https://host:8006 root@pam …`), and a
//! password in an address (`https://user:…@host`).
//!
//! Only the password goes: the label, the user name and the host stay.
//! What is only a word about passwords (`the password is required`,
//! `pass: 128, fail: 0`) stays too: the looser the way a value is given,
//! the more it must itself read as a password ([`loose`], [`strict`]). A
//! call, a path or a placeholder (`compute(a1)`, `/etc/x2`, `${NAME}`) is
//! none, except where a login's own words say it is: a password may hold
//! any mark.
//!
//! Kept on purpose, since each reads as prose: a plain word with no label
//! (`root dragonfly`), or after `pass:` with no user, host or quote
//! (`pass: dragonfly`, as `pass: the salt`); a word that reads as a whole
//! call after a label alone (`pass: Kes(trel77)`); a value set in columns
//! with no `|` (CSV, tabs); a password that starts the line after its user
//! name with anything but the next label after it (`root⏎Kestrel77! and
//! more`); one after a label in backticks with its mark (`` `password:` …
//! ``, as docs name a field); and after a label in brackets, what reads as
//! a link's address or a function's type (`[password]: docs/x.md`,
//! `(password): boolean => …`); and one that is a whole placeholder by its
//! looks (`${Kestrel77}`), never one that only starts as one (`${A:+x7…`).
//!
//! Text redacted already is looked at again as it was left
//! ([`Scan::mark_closed`]), so in a text with an opening mark or tag that
//! nothing closes, the word after a `[redacted]` may go too. What cannot be
//! told again keeps its password: the rules before version 3 could take the
//! label itself for one (`Username: root [redacted] Kestrel77!`, once
//! `Username: root <b>Password:</b> …`), or what opened a label of more
//! words (`root [redacted] password:[redacted] Kestrel77!`); and those
//! before version 4 took a user name in brackets or quotes for the password
//! (`Password: [redacted] Kestrel77!`, once `Password: (root@pam) …`).
//!
//! Every look ahead is bounded or ends where the text is read on from, and
//! no part is read again but a note in brackets before a label's mark
//! ([`Scan::note`]), at most [`PAREN_MOST`] bytes and alone: so a text takes
//! time as it is long, and no more stack.

use super::names_secret;

/// The most bytes looked through for a quote's or a parenthesis's end, for
/// `is` after `password for …`, and for a host around an account.
const QUOTED_MOST: usize = 256;
const PAREN_MOST: usize = 40;
const FOR_MOST: usize = 60;
const HOST_WITHIN: usize = 200;
/// The most bytes of an address's login.
const USERINFO_MOST: usize = 512;
/// The most bytes of a value looked at to tell what it is. One that goes
/// on past them goes whole all the same ([`Scan::whole`]).
const TOKEN_MOST: usize = 512;
/// The most bytes of a value with no space before it that holds a `,`, `;`
/// or `&` of its own: longer, it is code with no spaces.
const JOINED_MOST: usize = 64;
/// The most bytes a call's `)` is looked for in, after its first word.
const CALL_MOST: usize = 80;
/// How many lines before an account its host may be on.
const HOST_LINES: usize = 3;
/// The most marks around the next label where a value was to be: with more
/// (`-#&+|/<>*-OK====`) it is a password.
const AROUND_MOST: usize = 8;

/// Accounts a password is written beside with no label.
const ACCOUNTS: &[&str] = &["root", "admin", "administrator", "ubuntu", "postgres", "sa", "pi"];
/// What an account signs in to, after its `@`, where that is no host: these
/// alone, since any other word may be a password's (`Root@BlueSkyHorse`).
const REALMS: &[&str] = &["pam", "pve", "pbs", "pmg", "ad", "ldap", "local", "localhost"];
/// Words that name who signs in.
const USERS: &[&str] = &["user", "username", "login", "creds", "credentials"];
/// Words after a label that are another label or no value at all.
const NO_VALUE: &[&str] = &["and", "or", "user", "username", "login", "host", "hostname", "password", "passwd", "pass", "true", "false", "yes", "no", "none", "null", "nil", "ok", "fail", "failed", "passed", "skip", "skipped", "error"];
/// Words before `pass:` that make it a verb (`all pass: …`, `must still
/// pass: …`).
const PASSES: &[&str] = &["all", "still", "must", "should", "to", "not", "can", "will", "may", "now", "both", "they", "it", "tests", "checks", "that", "which"];
/// Words before `pass` that make it a turn at something, not a password.
const TURNS: &[&str] = &[
    "render", "depth", "shadow", "lighting", "geometry", "compute", "compiler", "optimization", "optimizer", "analysis", "lint", "codegen", "lowering", "polish", "review", "first", "second", "third", "next", "last", "final",
    "single", "each", "every", "this", "one", "two", "per", "boarding", "bus", "ski", "hall",
];
/// What is joined before `pass`, `pw` or `pwd` to name whose it is
/// (`rootpass`), never a word of its own (`bypass`, `compass`).
const WHOSE: &[&str] = &[
    "root", "admin", "user", "db", "sql", "mysql", "pg", "postgres", "redis", "mongo", "ssh", "sudo", "su", "ftp", "sftp", "smtp", "imap", "mail", "email", "ldap", "vpn", "wifi", "login", "app", "api", "web", "http", "proxy",
    "my", "key", "store", "keystore", "vnc", "rdp", "ipmi", "bmc", "pve", "proxmox",
];
/// The last part of a host's name with no scheme before it: common ones
/// alone, since a file's name has the same shape (`main.rs`, `notes.md`).
const HOST_ENDS: &[&str] = &["com", "net", "org", "io", "dev", "local", "lan", "internal", "home", "intranet", "corp", "cloud", "app", "me", "co", "ai", "tech", "xyz", "info", "biz", "arpa", "eu", "uk", "de", "fr", "nl", "ee", "ae", "us"];
/// Names of ciphers, encodings and the like, which mix letters and digits
/// as a password does.
const TECH: &[&str] = &[
    "sha1", "sha256", "sha512", "md5", "base64", "base32", "utf8", "argon2", "argon2id", "argon2i", "oauth2", "x509", "pbkdf2", "1password", "ipv4", "ipv6", "ed25519", "aes128", "aes256", "http2", "k8s", "e2e", "s3",
    "ec2",
];
/// What stands before `:x@host` that is no user name.
const NO_USER: &[&str] = &["mailto", "cc", "bcc", "to", "from", "email", "mail", "by", "http", "https"];

/// Every table of words a login is told by, for [`super::fingerprint`]: a
/// table added above goes here too.
pub(super) const WORDS: &[&[&str]] = &[ACCOUNTS, REALMS, USERS, NO_VALUE, PASSES, TURNS, WHOSE, HOST_ENDS, TECH, NO_USER];

/// Whether `lower` (a text in lower case) may hold a login.
pub(super) fn could_hold(lower: &str) -> bool {
    // An account of two letters only as a word of its own (`pi`, in `api`).
    ["pass", "pw", "token", "secret", "key", "creds", "login", "user", "://", "root", "admin", "ubuntu", "postgres", "curl"].iter().any(|word| lower.contains(word))
        || lower.contains('@')
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| ACCOUNTS.contains(&word))
}

/// `text` with the passwords of the logins it holds redacted.
pub(super) fn logins(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    if !could_hold(&lower) {
        return text.to_owned();
    }
    let addresses = Scan::of_all(text, &lower).addresses();
    let text = with_values(text, addresses);
    let text = with_values(&text, tables(&text));
    let lower = text.to_ascii_lowercase();
    let labelled = Scan::of_all(&text, &lower).labels();
    with_values(&text, labelled)
}

/// `text` with each of `spans` (in order, none inside another) redacted.
fn with_values(text: &str, spans: Vec<(usize, usize)>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for (from, to) in spans {
        out.push_str(&text[last..from]);
        out.push_str(super::VALUE);
        last = to;
    }
    out.push_str(&text[last..]);
    out
}

/// How a value is given after its label.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// `:` or `=`; whether space follows it.
    Mark { spaced: bool },
    /// `is` or `was`.
    Is,
    /// A dash, an arrow, a table's `|`, or a line's end after a mark.
    Said,
    /// Only space.
    Space,
}

/// A value: where it is, whether it was in quotes, and whether it goes on
/// past what was looked at ([`TOKEN_MOST`]).
#[derive(Clone, Copy)]
struct Value {
    from: usize,
    to: usize,
    quoted: bool,
    cut: bool,
}

/// The word right after a user name.
struct Beside {
    /// No space between.
    tight: bool,
    /// A `/`, `:` or `|` between.
    slashed: bool,
    /// Alone on the line after.
    below: bool,
    value: Value,
}

/// A label's value that may be a user name.
struct SignsIn {
    /// An account's, or no password by its looks.
    surely: bool,
    /// After a label of a user name and a password both, or its own.
    both: bool,
    /// An account's with its realm (`root@pam`), and surely that ([`plain`]).
    realm: bool,
    /// Nothing else is in it, and no quotes around it ([`plain`]): one that
    /// may be a password (``Password: `Admin@123` / …``) never stays.
    plain: bool,
}

struct Scan<'a> {
    text: &'a str,
    lower: &'a str,
    /// All of the text in lower case, also where only a part is read
    /// ([`Scan::note`]): a host may be named after it.
    around: &'a str,
    spans: Vec<(usize, usize)>,
}

impl<'a> Scan<'a> {
    fn of_all(text: &'a str, lower: &'a str) -> Self {
        Scan { text, lower, around: lower, spans: Vec::new() }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.text.as_bytes().get(at).copied()
    }

    /// Past the white space from `at`, on its line (a page's no-break
    /// spaces too).
    fn blanks(&self, at: usize) -> usize {
        self.text[at..].find(|c: char| !blank(c)).map_or(self.text.len(), |n| at + n)
    }

    /// `at` and `most` bytes on, back to where a character starts.
    fn within(&self, at: usize, most: usize) -> usize {
        let mut to = at.saturating_add(most).min(self.text.len());
        while !self.text.is_char_boundary(to) {
            to -= 1;
        }
        to
    }

    /// Past the token at `at`: up to white space, to one of `stops`, or
    /// [`TOKEN_MOST`] bytes on.
    fn token(&self, at: usize, stops: &[char]) -> usize {
        let to = self.within(at, TOKEN_MOST);
        self.text[at..to].find(|c: char| c.is_whitespace() || stops.contains(&c)).map_or(to, |n| at + n)
    }

    /// Past the value at `at`, at most `most` bytes on: up to white space
    /// or, in JSON, to the next field; and where nothing but its mark is
    /// before it (`tight`), to what ends it there.
    fn run(&self, at: usize, tight: bool, most: usize) -> usize {
        let end = self.within(at, most);
        let rest = &self.text[at..end];
        if !tight {
            // Only what JSON writes with no quotes has a field after it, and
            // only where its label is in quotes too (never `pass: 0,'A':!a0`):
            // told at the first `,`, before the rest is looked through.
            let first = rest.find(|c: char| c.is_whitespace() || c == ',').unwrap_or(rest.len());
            let bare = matches!(&rest[..first], "null" | "true" | "false") || (first > 0 && rest[..first].bytes().all(|b| b.is_ascii_digit()));
            let keyed = self.text[..at].trim_end().strip_suffix(':').is_some_and(|label| label.trim_end().ends_with(['"', '\'']));
            if bare && keyed && (rest[first..].starts_with(",\"") || rest[first..].starts_with(",'")) && self.field(at + first + 2, true) {
                return at + first;
            }
            return at + rest[first..].find(char::is_whitespace).map_or(rest.len(), |n| first + n);
        }
        // Looked at to its first mark and [`JOINED_MOST`] bytes, never to its
        // end: a text with no spaces is one run from each of its labels on.
        let mark = |c: char| matches!(c, '`' | '"' | '\'' | ',' | ';' | '&');
        let hard = rest.find(|c: char| c.is_whitespace() || mark(c)).unwrap_or(rest.len());
        let near = &rest[..self.within(at, JOINED_MOST + 4).min(end) - at];
        let near = &near[..near.find(char::is_whitespace).unwrap_or(near.len())];
        // Its own marks: what follows them neither closes the value nor
        // gives the next one.
        let ends = |n: usize, c: char| {
            let rest = &self.text[at + n + 1..];
            match c {
                '`' | '"' | '\'' => rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ')' | ']' | '}' | '>')),
                _ => rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '&') || self.field(at + n + 1, false),
            }
        };
        let own = near.char_indices().find(|&(n, c)| mark(c) && ends(n, c)).map_or(near.len(), |(n, _)| n);
        at + if own <= JOINED_MOST { own } else { hard }
    }

    /// Whether a field's name and its `:` or `=` are at `at`; in JSON
    /// (`json`), its closing quote and its `:`.
    fn field(&self, at: usize, json: bool) -> bool {
        let rest = &self.lower.as_bytes()[at..];
        let name = rest.iter().take(PAREN_MOST).take_while(|&&b| super::name_char(b as char)).count();
        let quoted = matches!(rest.get(name), Some(b'"' | b'\''));
        name > 0 && if json { quoted && rest.get(name + 1) == Some(&b':') } else { matches!(rest.get(name + usize::from(quoted)), Some(b'=' | b':')) }
    }

    /// `value` to its end, where it goes on past what was looked at: to the
    /// HTML tags that close it, as [`Scan::value`] ends one.
    fn whole(&self, value: Value, tight: bool) -> Value {
        if value.cut {
            let end = self.run(value.from, tight, usize::MAX);
            // One that ends in a mark with a space in it is past its run.
            let to = if end < value.to { value.to } else { value.from + before_tags(&self.text[value.from..end]).len() };
            Value { to, cut: false, ..value }
        } else {
            value
        }
    }

    /// Whether nothing but its label's mark is before a value.
    fn tight(&self, value: &Value) -> bool {
        matches!(self.byte(value.from - 1), Some(b'=' | b':'))
    }

    /// The word (letters, digits, `_`, `-`) at `at`, in lower case.
    fn word(&self, at: usize) -> &'a str {
        let to = self.lower[at..].bytes().position(|b| !super::name_char(b as char)).map_or(self.lower.len(), |n| at + n);
        &self.lower[at..to]
    }

    // ------------------------------------------------------- addresses

    /// The passwords in addresses: `scheme://user:…@host`, a random token
    /// alone before the `@`, and `user:…@host` with no scheme.
    fn addresses(mut self) -> Vec<(usize, usize)> {
        let mut at = 0usize;
        while at < self.text.len() {
            let from = at + self.text[at..].find(|c: char| !apart(c)).unwrap_or(self.text.len() - at);
            let to = from + self.text[from..].find(apart).unwrap_or(self.text.len() - from);
            if self.text[from..to].contains('@') {
                self.address(from, to);
            }
            at = to.max(at + 1);
            while !self.text.is_char_boundary(at) {
                at += 1;
            }
        }
        self.spans
    }

    /// The passwords of the addresses in one run with no white space.
    fn address(&mut self, from: usize, to: usize) {
        let from = to - self.text[from..to].trim_start_matches(['(', '[', '{']).len();
        let mut at = from;
        let mut schemes = false;
        while let Some(login) = self.text[at..to].find("://").map(|n| at + n + 3) {
            schemes = true;
            at = login;
            let next = self.text[login..to].find("://").map_or(to, |n| login + n);
            let mut most = next.min(login + USERINFO_MOST);
            while !self.text.is_char_boundary(most) {
                most -= 1;
            }
            let rest = &self.text[login..most];
            let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
            let colon = authority.find(':');
            let end = match (authority.rfind('@'), colon) {
                (Some(end), _) => Some(end),
                // A password with a `/`, `?` or `#` of its own; never a
                // port and then a path (`https://host:443/@scope/x`).
                (None, Some(colon)) if colon > 0 && !authority[colon + 1..].bytes().all(|b| b.is_ascii_digit()) => rest.rfind('@'),
                _ => None,
            };
            let Some(end) = end else { continue };
            match colon.filter(|&colon| colon < end) {
                Some(colon) if end > colon + 1 => self.spans.push((login + colon + 1, login + end)),
                None if super::random_body(&rest[..end]) => self.spans.push((login, login + end)),
                _ => {}
            }
            at = login + end;
        }
        if schemes {
            return;
        }
        // `root:…@host`, as `ssh` and `scp` helpers are given it.
        let run = &self.text[from..to];
        let (Some(colon), Some(end)) = (run.find(':'), run.rfind('@')) else { return };
        let user = &run[..colon];
        let host = &run[end + 1..];
        if end < colon + 4 || user.is_empty() || !user.bytes().all(|b| super::name_char(b as char) || b == b'.') {
            return;
        }
        let user = user.to_ascii_lowercase();
        let password = &run[colon + 1..end];
        if !NO_USER.contains(&user.as_str()) && host_like(host) && (strict(password) || ACCOUNTS.contains(&user.as_str())) {
            self.spans.push((from + colon + 1, from + end));
        }
    }

    // ---------------------------------------------------------- labels

    /// The values given to a label, and those beside a user name.
    fn labels(mut self) -> Vec<(usize, usize)> {
        self.read(0);
        // Nearly in order as they are found: one read on from the first of
        // two labels may come before the last.
        self.spans.sort_unstable();
        let mut spans: Vec<(usize, usize)> = Vec::with_capacity(self.spans.len());
        for (from, to) in self.spans {
            match spans.last_mut() {
                Some((_, last)) if *last > from => *last = to.max(*last),
                _ => spans.push((from, to)),
            }
        }
        spans
    }

    /// Finds the values of the labels and user names from `at` on.
    fn read(&mut self, at: usize) {
        let bytes = self.lower.as_bytes();
        let mut at = at;
        // Where the last user name given ends: a password's label right
        // after it is part of the same login, whatever its value reads as.
        let mut user_end: Option<usize> = None;
        while at < bytes.len() {
            if !super::name_char(bytes[at] as char) || (at > 0 && super::name_char(bytes[at - 1] as char)) {
                at += 1;
                continue;
            }
            let raw = self.word(at);
            let end = at + raw.len();
            let name = raw.trim_matches(['_', '-']);
            let paired = user_end.is_some_and(|to| to <= at && at - to <= 8 && self.text[to..at].chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | ',' | ';' | '/' | '|' | '-' | '*' | '_' | '~' | '[' | '(' | '`' | '"' | '\'' | '\\')));
            let mut label = false;
            // Whether the value is the word beside a user name.
            let mut beside = false;
            let value = if name == "sshpass" {
                self.flag(end, "-p")
            } else if let Some(named) = names_password(name) {
                let before = self.word_before(at);
                let paired = paired || ACCOUNTS.contains(&before);
                let verb = name == "pass" && !paired && (PASSES.contains(&before) || TURNS.contains(&before));
                label = true;
                (!verb).then(|| self.password(at, end, named, paired)).flatten()
            } else if matches!(name, "token" | "secret" | "key") || name.ends_with("_token") || name.ends_with("_key") || name.ends_with("_secret") {
                // Only as `assignments` cannot read it, and only random. Nor
                // does it take a label left after it, as in `password`.
                let given = self.given(at, end).filter(|(by, _)| *by != By::Space);
                let given = given.map(|(by, value)| (by, self.left_after(value).unwrap_or(value)));
                given.map(|(_, value)| value).filter(|value| self.random(value))
            } else if raw == "-u" || raw == "--user" {
                self.curl_user(at, end)
            } else {
                None
            };
            label &= value.is_some();
            let value = value.or_else(|| {
                if USERS.contains(&name) {
                    let (user, password) = self.user(name, at, end)?;
                    user_end = Some(user);
                    beside = password.is_some();
                    return password;
                }
                beside = true;
                (ACCOUNTS.contains(&name) && self.starts_clean(at)).then(|| self.account(at, end)).flatten()
            });
            let Some(value) = value else {
                // A label the last value took with it: `assignments`, after,
                // finds it no more, so what it gives is hidden here, and read
                // on from as there (`session: root@pam …`).
                let taken = self.spans.last().map(|&(_, to)| to).filter(|&to| at < to);
                if let Some(value) = taken.and_then(|to| self.assigned(name, at, end).filter(|value| value.from >= to)) {
                    let value = self.whole(value, self.tight(&value));
                    self.spans.push((value.from, value.to));
                }
                at = end;
                continue;
            };
            // What a label gives may be a login itself: its password goes
            // too, and the user name stays where a mark sets the two apart.
            let login = label.then(|| self.login(at, &value)).flatten();
            let user = login.as_ref().is_some_and(|(_, user)| *user);
            // The word beside a user name may be the next one (`admin,
            // root@nas1 …`), or end in it: it goes, as it may be a password,
            // and is read again from that name on, for what comes after it. So
            // is a label's own value, from a name further on in it
            // (`password "admin"/[root@nas1] | …`).
            let named = match &login {
                Some((password, _)) => self.account_in(password, password.from),
                None if beside => self.account_in(&value, value.from),
                None => self.account_in(&value, value.from + self.word(value.from).len()),
            };
            // One that ends in the next label (`<b>password …`) hides what that
            // label gives: it is read as well, from the first such label on
            // (`User / password: password (rack): …`). One that goes on past
            // what was looked at is told by its own end, where the text is read
            // on from.
            let value = if user { value } else { self.whole(value, self.tight(&value)) };
            let mut next = self.last_label(&value);
            // So is a note between a label and its mark (`password (rack,
            // pass: …): …`): all there is for who reads it, so nothing is
            // found past its end, and a note in it is shorter still.
            if let Some((open, close, _)) = self.note(self.wrapping(end)).filter(|&(_, close, _)| close < value.from) {
                let mut note = Scan { text: &self.text[..=close], lower: &self.lower[..=close], around: self.around, spans: std::mem::take(&mut self.spans) };
                note.read(open);
                self.spans = note.spans;
            }
            at = end;
            for value in (!user).then_some(value).into_iter().chain(login.map(|(password, _)| password)) {
                let value = self.whole(value, self.tight(&value));
                next = next.or_else(|| self.last_label(&value));
                match self.spans.last_mut() {
                    Some((from, to)) if *from <= value.from && *to > value.from => *to = value.to.max(*to),
                    _ => self.spans.push((value.from, value.to)),
                }
                at = at.max(value.to);
            }
            at = named.into_iter().chain(next).min().map_or(at, |from| from.max(end));
        }
    }

    /// Where the first account from `from` on is in a value, at a host or a
    /// realm or as its last word (`root@nas1`, `x7/[root@nas1]`, `Root`), as
    /// [`Scan::read`] finds one. Never in one that goes on past what was
    /// looked at: a long run is read once.
    fn account_in(&self, value: &Value, from: usize) -> Option<usize> {
        let mut at = from;
        while !value.cut && at < value.to {
            let end = at + self.word(at).len();
            if (self.byte(end) == Some(b'@') || end == value.to) && ACCOUNTS.contains(&&self.lower[at..end]) && self.starts_clean(at) {
                return Some(at);
            }
            at = end + self.text[end..].chars().next().map_or(1, char::len_utf8);
        }
        None
    }

    /// The value `assignments` would take of the label `name` from `at` to
    /// `end`, as it tells one.
    fn assigned(&self, name: &str, at: usize, end: usize) -> Option<Value> {
        let long = super::names_secret(name)?;
        // Never past brackets (`pat (pass: …): …`), as there: what is in them
        // is read after this, and a value is hidden only in its order.
        if !self.marked(end) {
            return None;
        }
        let (By::Mark { spaced }, value) = self.given(at, end)? else { return None };
        let value = self.left_after(value).unwrap_or(value);
        let said = self.of(&value);
        if said.trim_start_matches(['"', '\'', '`']).starts_with("[redacted") {
            return None;
        }
        // A word with a tag on it is none, as there.
        let run = &self.text[value.from..self.token(value.from, &['"', '\'', ',', ';', '`', '&'])];
        let words = !long && spaced && self.byte(self.mark(end)) == Some(b':') && super::prose(run.trim_end_matches('.'));
        (value.quoted || (said.chars().count() >= 3 && !words && !super::variable(said))).then_some(value)
    }

    /// Whether a value is one random word, no id and no code.
    fn random(&self, value: &Value) -> bool {
        let said = self.of(value);
        super::random_body(said) && !identifier(said) && !said.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
    }

    /// The word right before the one at `at`, spaces alone between.
    fn word_before(&self, at: usize) -> &'a str {
        let before = self.lower[..at].trim_end_matches([' ', '\t']);
        let from = before.bytes().rposition(|b| !super::name_char(b as char)).map_or(0, |n| n + 1);
        &before[from..]
    }

    fn of(&self, value: &Value) -> &str {
        &self.text[value.from..value.to]
    }

    /// Whether the word at `at` stands by itself: no part of a path, a
    /// host or an address.
    fn starts_clean(&self, at: usize) -> bool {
        !self.text[..at].ends_with(|c: char| matches!(c, '/' | '.' | '@' | '\\' | '#' | '$') || c.is_alphanumeric())
    }

    /// Whether nothing but a list's or a quote's mark is before `at` on its
    /// line.
    fn begins(&self, at: usize) -> bool {
        let before = self.text[..at].trim_end_matches(|c: char| blank(c) || matches!(c, '*' | '`' | '#' | '>' | '-' | '"'));
        before.is_empty() || before.ends_with(['\n', '\r'])
    }

    /// The value after a label from `at` to `end`, and how it is given.
    fn given(&self, at: usize, end: usize) -> Option<(By, Value)> {
        // What may stand between a label and its mark: Markdown, quotes
        // (escaped or not), `(root)`.
        let mut p = self.wrapping(end);
        if matches!(self.byte(p), Some(b'\n' | b'\r')) {
            // A form copied from a page: a label alone, its value below.
            return self.begins(at).then(|| self.next_line(p)).flatten().map(|value| (By::Space, value));
        }
        if let Some((_, _, after)) = self.note(p) {
            p = after;
        }
        // What closes around the label before its mark: `_**Password**_:`,
        // `<b>Password</b>:`, `[Password]:`.
        let bracket = self.bracket(at);
        let shut = self.closing(p, bracket);
        if shut > p && self.text[shut..].starts_with([':', '=']) && !self.text[shut..].starts_with("::") {
            p = shut;
        } else if shut > p && matches!(self.word(self.blanks(shut)), "is" | "was") {
            p = self.blanks(shut);
        }
        let rest = &self.text[p..];
        // `(password):` and `[password]:`, as code and links have them too.
        let shut = bracket.filter(|&close| rest.starts_with(':') && self.text[..p].ends_with(close));
        let (by, mut from) = if rest.starts_with([':', '=']) {
            if rest.starts_with("==") {
                // A comparison in code gives nothing.
                return None;
            }
            let mut after = p + 1;
            while matches!(self.byte(after), Some(b'=' | b'>')) && after == p + 1 {
                after += 1;
            }
            // Or after it: `_Password:_ …`, `**_Password:_** …`,
            // `<b>Password:</b> …`, `[Password:] …`.
            after = self.closing(after, bracket);
            if self.text[after..].starts_with(super::VALUE) && self.mark_closed(at, after) {
                after += super::VALUE.len();
            }
            let bare = self.text[after..].trim_start_matches('*').len();
            let bare = self.text.len() - bare;
            (By::Mark { spaced: self.text[bare..].starts_with(char::is_whitespace) }, after)
        } else if rest.starts_with('|') {
            (By::Said, p + 1)
        } else if let Some(dash) = ["->", "=>", "→", "– ", "— ", "- "].iter().find(|dash| rest.starts_with(**dash)).filter(|_| p > end) {
            (By::Said, p + dash.len())
        } else if p > end && matches!(self.word(p), "is" | "was") {
            let mut after = p + self.word(p).len();
            loop {
                let next = self.blanks(after);
                let word = self.word(next);
                if !matches!(word, "now" | "still" | "just" | "currently") {
                    break;
                }
                after = next + word.len();
            }
            if self.byte(self.blanks(after)) == Some(b':') {
                after = self.blanks(after) + 1;
            }
            (By::Is, after)
        } else if p > end && matches!(self.word(p), "for" | "of" | "on") {
            return self.given_for(p);
        } else if p > end {
            (By::Space, p)
        } else {
            return None;
        };
        // Emphasis closing over the mark (`**Password:** …`) or around the
        // value.
        loop {
            from = self.blanks(from);
            match &self.text[from..] {
                rest if rest.starts_with("__") => from += 2,
                rest if rest.starts_with('*') => from += 1,
                _ => break,
            }
        }
        if matches!(by, By::Mark { .. }) && matches!(self.byte(from), Some(b'\n' | b'\r')) {
            // `if (password):` opens a block; `(Password):` alone does not.
            let block = shut == Some(')') && !self.begins(self.text[..at].rfind('(').unwrap_or(at));
            return (!block).then(|| self.next_line(from)).flatten().map(|value| (By::Said, value));
        }
        let value = self.value(from, by)?;
        (!shut.is_some_and(|close| self.bracketed_code(close, &value))).then_some((by, value))
    }

    /// The note in brackets at `at`, after a label and before its mark
    /// (`(root)`): where it opens and closes, and where the mark is. None
    /// where no mark follows: then the bracket is the value's own.
    fn note(&self, at: usize) -> Option<(usize, usize, usize)> {
        if self.byte(at) != Some(b'(') {
            return None;
        }
        let most = (at + PAREN_MOST).min(self.text.len());
        let close = self.text.as_bytes()[at..most].iter().position(|&b| b == b')' || b == b'\n').map(|n| at + n)?;
        if self.byte(close) != Some(b')') {
            return None;
        }
        let after = self.wrapping(close + 1);
        (matches!(self.byte(after), Some(b':' | b'=' | b'|' | b'-')) || matches!(self.word(after), "is" | "was")).then_some((at, close, after))
    }

    /// The bracket that closes the one a label at `at` is alone in
    /// (`[Password]`, `(**Password**)`); none for a call's or an index's
    /// (`check(password)`, `row[password]`) or a link's address.
    fn bracket(&self, at: usize) -> Option<char> {
        let before = self.text[..at].trim_end_matches(['*', '_', '~', '`']);
        let (before, close) = before.strip_suffix('[').map(|before| (before, ']')).or_else(|| before.strip_suffix('(').map(|before| (before, ')')))?;
        (!before.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | ']' | ')' | '>' | '!' | '$'))).then_some(close)
    }

    /// Past what closes around a label at `at`, no space between: emphasis
    /// of any kinds nested (`_**`), HTML tags, and its `bracket`. Emphasis
    /// right before a word opens there instead, and stays.
    fn closing(&self, at: usize, bracket: Option<char>) -> usize {
        let mut at = at;
        loop {
            let rest = &self.text[at..];
            let after = rest.trim_start_matches(['*', '_', '~']);
            let run = &rest[..rest.len() - after.len()];
            let shuts = |rest: &str| bracket.is_some_and(|close| rest.starts_with(close)) || end_tag(rest).is_some();
            // One `~` alone is an operator's (`[data-pw~="x"]`).
            let emphasis = !run.is_empty() && (!run.contains('~') || run.contains("~~"));
            if emphasis && (after.is_empty() || after.starts_with(|c: char| c.is_whitespace() || matches!(c, ':' | '=')) || shuts(after)) {
                at += run.len();
            } else if let Some(tag) = end_tag(rest) {
                at += tag.len();
            } else if shuts(rest) {
                at += 1;
            } else {
                return at;
            }
        }
    }

    /// Whether what follows `[password]:` or `(password):` is no value: a
    /// Markdown link's address (`docs/password.md`, `#password`), or the
    /// type a function gives (`boolean => …`). Never what has a password's
    /// mark in it.
    fn bracketed_code(&self, close: char, value: &Value) -> bool {
        let said = self.of(value);
        if said.contains("://") {
            return close == ']';
        }
        if close == ']' {
            let (path, anchor) = said.split_once('#').map_or((said, None), |(path, anchor)| (path, Some(anchor)));
            let marks = |text: &str| text.bytes().any(symbol);
            let file = |path: &str| path.rsplit_once('/').and_then(|(_, file)| file.rsplit_once('.')).is_some_and(|(_, end)| end.len() <= 5 && end.starts_with(|c: char| c.is_ascii_lowercase()));
            let named = !marks(path) && !path.split('/').any(strict) && (path_like(path) || file(path));
            return !anchor.is_some_and(marks) && (named || (path.is_empty() && anchor.is_some_and(|anchor| !strict(anchor))));
        }
        let after = &self.text[self.blanks(value.to)..];
        let opens = after.strip_prefix('{').is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
        (after.starts_with("=>") || opens) && said.bytes().all(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'.' | b'<' | b'>' | b'[' | b']'))
    }

    /// Whether the `[redacted]` at `mark`, right after a label's `:` or `=`,
    /// stands for what closed the label, not for its value. The rules before
    /// version 3 took `_**` and `</b>` for the value (`**_Password:[redacted]
    /// …`), and only what they made is kept: so where the label is opened
    /// that way and nothing after closes it, its value is still to come.
    fn mark_closed(&self, at: usize, mark: usize) -> bool {
        let to = mark + super::VALUE.len();
        if !self.text[to..].is_empty() && !self.text[to..].starts_with(char::is_whitespace) {
            return false;
        }
        // What opens it is before its first word (`**_Root password`).
        let label = at + self.word(at).bytes().take_while(|&b| b == b'_').count();
        let before = &self.lower[self.back(at, PAREN_MOST)..label];
        let before = before.trim_end_matches(|c: char| c.is_alphanumeric() || blank(c) || matches!(c, '/' | '-' | '&'));
        if self.text[self.back(at, PAREN_MOST) + before.len()..].starts_with(blank) {
            return false;
        }
        let near = &self.lower[to..self.within(to, HOST_WITHIN)];
        let (opens, closes) = if let Some(tag) = before.strip_suffix('>').and_then(|before| before.rsplit_once('<')).map(|(_, tag)| tag) {
            let name = &tag[..tag.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(tag.len())];
            if name.is_empty() {
                return false;
            }
            (near.find(&format!("<{name}")), near.find(&format!("</{name}>")))
        } else {
            let opening = &before[before.trim_end_matches(['*', '_', '~', '[', '(']).len()..];
            if opening.len() < 3 {
                // Too short to have been taken for a value.
                return false;
            }
            let closing: String = opening.chars().rev().map(|c| if c == '[' { ']' } else if c == '(' { ')' } else { c }).collect();
            let after_space = |n: usize| near[..n].ends_with(char::is_whitespace);
            (near.match_indices(opening).map(|(n, _)| n).find(|&n| after_space(n)), near.match_indices(&closing).map(|(n, _)| n).find(|&n| !after_space(n)))
        };
        // One that closes after another opens closes that one.
        closes.is_none_or(|closes| opens.is_some_and(|opens| opens < closes))
    }

    /// `at` and `most` bytes back, on to where a character starts.
    fn back(&self, at: usize, most: usize) -> usize {
        let mut from = at.saturating_sub(most);
        while !self.text.is_char_boundary(from) {
            from += 1;
        }
        from
    }

    /// Past what wraps a label: spaces, emphasis, quotes and backticks.
    fn wrapping(&self, at: usize) -> usize {
        let mut at = self.blanks(at);
        while matches!(self.byte(at), Some(b'*' | b'`' | b'"' | b'\'')) || (self.byte(at) == Some(b'\\') && matches!(self.byte(at + 1), Some(b'"' | b'\''))) {
            at = self.blanks(at + 1);
        }
        at
    }

    /// `password for the gateway is …`: to its `is` or `:` within the
    /// sentence.
    fn given_for(&self, from: usize) -> Option<(By, Value)> {
        let mut p = from;
        while p < self.text.len() && p - from < FOR_MOST {
            let next = self.blanks(self.token(p, &[]));
            if next == p {
                // The line's end.
                return None;
            }
            p = next;
            let word = self.word(p);
            let mark = self.text[..p].trim_end().ends_with(':');
            if mark || matches!(word, "is" | "was") {
                let after = if mark { p } else { self.blanks(p + word.len()) };
                return self.value(after, By::Is).map(|value| (By::Is, value));
            }
            if self.text[..p].trim_end().ends_with(['.', ',', ';', '?', '!']) || matches!(self.byte(p), Some(b'\n' | b'\r')) {
                return None;
            }
        }
        None
    }

    /// A value on the line after its label's: alone there, or with only the
    /// next label after it (`…,host: …`, `… | user: …`).
    fn next_line(&self, at: usize) -> Option<Value> {
        let rest = &self.text[at..];
        let from = at + if rest.starts_with("\r\n") { 2 } else { rest.starts_with('\n').then_some(1)? };
        let value = self.value(self.blanks(from), By::Mark { spaced: true })?;
        let to = self.wrapping(value.to);
        let rest = self.blanks(self.token(to, &[]));
        if matches!(self.byte(rest), None | Some(b'\n' | b'\r')) {
            return Some(value);
        }
        // One that goes on past what was looked at is no word of a sentence.
        let cut = self.before_label(value);
        if value.cut || cut.to < value.to {
            return Some(cut);
        }
        if !matches!(self.byte(to), Some(b',' | b';' | b'|')) {
            return None;
        }
        let next = self.wrapping(to + 1);
        self.label(next).is_some_and(|end| self.marked(end)).then_some(value)
    }

    /// The value at `from`: to its closing quote, or a token without the
    /// marks that end a sentence, a list or a tag after it.
    fn value(&self, from: usize, by: By) -> Option<Value> {
        let rest = &self.text[from..];
        for (open, close) in [("\\\"", "\\\""), ("\\'", "\\'"), ("\"", "\""), ("'", "'"), ("`", "`"), ("“", "”"), ("‘", "’")] {
            let Some(inside) = rest.strip_prefix(open) else { continue };
            if inside.starts_with(char::is_whitespace) {
                // It closes what was before (`` `token=` and … ``).
                return None;
            }
            let from = from + open.len();
            let line = &self.text[from..self.within(from, QUOTED_MOST + close.len())];
            let line = &line[..line.find('\n').unwrap_or(line.len())];
            // Its closing quote, unless the word goes on past it: then the
            // quotes are the value's own.
            if let Some(len) = line.find(close).filter(|len| !line[len + close.len()..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '^' | '%' | '#' | '@' | '~'))) {
                // Typographic quotes go with it: `assignments`, after, knows
                // no such mark and would take them for the value.
                let (from, to) = if open.starts_with(['“', '‘']) { (from - open.len(), from + len + close.len()) } else { (from, from + len) };
                return (len > 0).then_some(Value { from, to, quoted: true, cut: false });
            }
        }
        // As a sheet has it, up to the space: a password holds `;`, `,` and
        // `&` too.
        let tight = by == By::Mark { spaced: false };
        let to = self.run(from, tight, TOKEN_MOST);
        let cut = to == self.within(from, TOKEN_MOST) && to < self.text.len();
        let mut token = &self.text[from..to];
        // An HTML tag after it.
        if let Some(tag) = token.match_indices('<').map(|(n, _)| n).find(|&n| closes_tag(&token[n..], &self.text[to..])) {
            token = &token[..tag];
        }
        // `self.password="correct horse"`: all that the field is set to, a mark
        // at its start or not.
        if let Some(close) = self.field_set(from, from + token.len()) {
            return Some(Value { from, to: close, quoted: false, cut: false });
        }
        if let Some(open) = token.rfind("[redacted").filter(|&open| open > 0 && !token[open..].contains(']')) {
            // A mark with a space in it (`[redacted token]`) goes whole.
            let mark = &self.text[from + open..self.within(from + open, PAREN_MOST)];
            let to = from + open + mark.find(']').map_or(token.len() - open, |n| n + 1);
            return Some(Value { from, to, quoted: false, cut });
        }
        let token = trimmed(token);
        (!token.is_empty()).then_some(Value { from, to: from + token.len(), quoted: false, cut })
    }

    /// Where the quote closes that a secret's field (`self.password="`), the
    /// word from `from` to `to`, is set to, where it goes on past that word.
    fn field_set(&self, from: usize, to: usize) -> Option<usize> {
        let quoted = |at: usize| self.text[at..].chars().next().filter(|c| matches!(c, '"' | '\'' | '`'));
        let open = self.text[from..to].match_indices('=').map(|(n, _)| from + n + 1).find(|&at| quoted(at).is_some())?;
        let quote = quoted(open)?;
        let field = &self.lower[from..open - 1];
        // Set in a chain as well (`a.password=b.password="…"`).
        if !field.chars().all(|c| super::name_char(c) || matches!(c, '.' | '[' | ']' | '"' | '\'' | '=')) {
            return None;
        }
        let name = field.trim_end_matches(['"', '\'', ']']);
        let name = &name[name.rfind(|c: char| !super::name_char(c)).map_or(0, |n| n + 1)..];
        if super::names_secret(name).is_none() && names_password(name).is_none() {
            return None;
        }
        let line = &self.text[open + 1..self.within(open + 1, QUOTED_MOST)];
        let close = open + 1 + line[..line.find('\n').unwrap_or(line.len())].find(quote)?;
        (close >= to).then_some(close)
    }

    /// The value of a password's label from `at` to `end`: always where a
    /// mark gives it to a name that is a password's alone, else only where
    /// it reads as one.
    fn password(&self, at: usize, end: usize, named: Named, paired: bool) -> Option<Value> {
        let (by, value) = self.given(at, end)?;
        // `Password: root/password: …`: the label it runs into is read after.
        let cut = self.before_label(value);
        let value = if self.runs_into(&value, &cut) { cut } else { value };
        // Nor does it take one that holds `[redacted]` already.
        let left = self.left_after(value);
        if self.of(&value) == super::VALUE || left.as_ref().is_some_and(|left| left.to == left.from) {
            // `User / password: [redacted] / …`, as the rules before version
            // 3 left it, the user name taken for the password.
            return self.login(at, &value).map(|(password, _)| password);
        }
        let value = left.unwrap_or(value);
        let said = self.of(&value);
        if self.next_label(&value) || self.login_redacted(at, &value) || said.starts_with("[redacted") || said.chars().count() < 3 || self.stands_in(&value) {
            return None;
        }
        if named == Named::Password && matches!(by, By::Mark { .. }) {
            return Some(value);
        }
        if NO_VALUE.contains(&said.to_ascii_lowercase().as_str()) {
            return None;
        }
        // `user root, pass dragonfly`.
        if paired && matches!(by, By::Mark { .. }) {
            return Some(value);
        }
        let word = value.quoted && !said.contains(char::is_whitespace);
        // `pass="--data <folder>"`, `pass="$pass --user x"`: a command's words.
        let command = value.quoted && !word && (said.starts_with(['-', '$']) || said.contains(" --"));
        // Said to be a login's by the words around it.
        let login = paired || self.near_host(at, value.from, if self.begins(at) { HOST_LINES } else { 0 });
        if !login && !word && (command || self.call(&value) || path_like(said) || said.contains("?.") || count(said)) {
            return None;
        }
        let taken = match (by, named) {
            (By::Mark { .. }, Named::Key) => !said.starts_with('&') && loose(said),
            (By::Mark { spaced }, _) => word || !spaced || loose(said),
            (By::Is | By::Said, Named::Password) => (word && !super::prose(said)) || loose(said),
            (By::Is, Named::Maybe) => if login { loose(said) } else { strict(said) },
            (By::Is | By::Said, _) => paired && loose(said),
            (By::Space, Named::Password) => strict(said),
            (By::Space, _) => login && strict(said),
        };
        taken.then_some(value)
    }

    /// Whether a value stands for one to fill in ([`placeholder`]), also one
    /// cut at a space that closes further on its line: `$(cat /run/x)`,
    /// `<your password>`. All of it must read so, to what closes it: in
    /// `<kestrel -> works` and `<kestrel > out` nothing does.
    fn stands_in(&self, value: &Value) -> bool {
        let said = self.of(value);
        if placeholder(said) {
            return true;
        }
        let (open, close, reads): (_, _, fn(&str) -> bool) = if said.starts_with("$(") { ("$(", ')', command) } else { ("<", '>', to_fill) };
        let line = self.text[value.to..self.within(value.to, CALL_MOST)].split('\n').next().unwrap_or_default();
        if value.quoted || value.cut || !said.starts_with(open) || !line.starts_with(blank) {
            return false;
        }
        let Some(end) = line.find(close) else { return false };
        let inside = &self.text[value.from + open.len()..value.to + end];
        // `(pass: $(kestrel ok)`: it closes the bracket around them.
        let around = || {
            let before = self.text[self.back(value.from, HOST_WITHIN)..value.from].rsplit('\n').next().unwrap_or_default();
            let after = &line[end + 1..];
            before.matches('(').count() > before.matches(')').count() && after.matches(')').count() <= after.matches('(').count()
        };
        // Each word by itself: `<64 hex>`.
        inside.split(' ').all(|word| reads(word) && word.contains(|c: char| c.is_ascii_alphanumeric())) && (close == '>' || !around())
    }

    /// Whether what follows a label is the next label and no value, a mark or
    /// `is` after it: `password:`, `<b>pass:</b>`, `**[User]**:`,
    /// `Login/password =`. Only what a label is wrapped in and joined by may
    /// be around it, and nothing but what closes it after its mark: with any
    /// other, or more of them than a label has ([`AROUND_MOST`], `*#&+|-~OK:`), its
    /// word is a password's own (`$(!![!!:OK:[!!`, `&%^no:`, `((((((((((user:`). A
    /// name in code is as a label: an object's ([`opens_object`]), and one a
    /// format gives (`{secret:?}`); and so it is after the mark of a list
    /// (`***,user:`, the mask read as emphasis).
    fn next_label(&self, value: &Value) -> bool {
        let Some(end) = self.label_alone(value) else { return false };
        let said = self.of(value);
        if said.strip_prefix('{').and_then(|said| said.strip_suffix(":?}")).is_some_and(|name| name.bytes().all(|b| super::name_char(b as char))) {
            return true;
        }
        let from = self.past_tags(value);
        let from = from + opens_object(&self.text[from..]).unwrap_or_else(|| usize::from(self.text[from..].starts_with([',', ';'])));
        let around = self.text[from..end].chars().all(|c| !c.is_ascii_punctuation() || "*_~`[(<>/&+|-#\"'".contains(c));
        // A `_` or `-` is the word's, or a blank's to fill in (`________user:`).
        let marks = self.text[from..value.to].chars().filter(|&c| c.is_ascii_punctuation() && !super::name_char(c)).count();
        // One kind of mark joins it to what is before (`/user:`, `||user:`),
        // and each of its words to the next (`ok/#&+|no=` is a password).
        let joins = |between: &str| ['/', '&', '+', '|', '#'].into_iter().filter(|&c| between.contains(c)).count();
        let joined = self.text[from..end].split(|c: char| c.is_ascii_alphanumeric()).all(|between| joins(between) <= 1);
        // Nor does a label have a row of `=` after it (`--------OK====`).
        let barred = self.text[end..value.to].contains("===");
        if !around || marks > AROUND_MOST || !joined || barred {
            return false;
        }
        let bracket = self.text[value.from..end].rfind(['[', '(']).and_then(|n| self.bracket(value.from + n + 1));
        let after = self.wrapping(self.closing(self.wrapping(end), bracket));
        if matches!(self.byte(after), Some(b':' | b'=')) {
            return after >= value.to || closes_label(trimmed(self.text[after + 1..value.to].trim_end_matches('=')));
        }
        after > end && matches!(self.word(after), "is" | "was")
    }

    /// Whether a value that runs into a label ends before it, at `cut`. Not
    /// where the word may as well be the password's own: one of two or three
    /// letters, one no name is written like (`;NUfg%A<}7g2_pW:`), or one after
    /// marks alone (`^&%$user:`), but for a mask (`***,user:`), or in a
    /// placeholder that closes nowhere before it (`${A-;user:`), or after a
    /// mark that joins or opens none (`4{'None=`, `x7!user:`), or in a bracket
    /// and no name of a login's (`4('None=`). A password's field that code
    /// sets is a label (`Password => patched.password = …`); one of a key or
    /// another secret is not (`self.password = self.api_key = …`), as what it
    /// is set to may be read by nothing here.
    fn runs_into(&self, value: &Value, cut: &Value) -> bool {
        let Some((from, to)) = self.last_word(value).filter(|&(from, to)| from >= value.from && to - from > 3) else { return false };
        let before = self.text[value.from..from].trim_end_matches([',', ';', '/', '|']);
        let mask = |c: char| matches!(c, '*' | '.' | '#' | '-' | '_' | '?') || !c.is_ascii();
        let masked = match before.chars().next() {
            Some(first) => before.len() > 1 && mask(first) && before.chars().all(|c| c == first),
            // Right after the label's mark, or what sets two fields apart.
            None => from - value.from <= 3,
        };
        let open = before.starts_with("${") && !before.contains('}');
        let joined = self.text[value.from..from].trim_end_matches(['"', '\'', '`', '\\']);
        let name = self.lower[from..to].trim_matches(['_', '-']);
        let names = USERS.contains(&name) || matches!(name, "host" | "hostname") || names_secret(name).is_some() || names_password(name).is_some();
        let field = joined.ends_with('.') && joined.bytes().all(|b| b.is_ascii_lowercase() || matches!(b, b'_' | b'.')) && self.text[to..].starts_with(" = ");
        let joined = joined.is_empty() || joined.ends_with([',', ';', '/', '|', '&', '+', '>', '*', '~']) || (names && joined.ends_with(['(', '['])) || (field && matches!(names_password(name), Some(Named::Password))) || joined.ends_with(|c: char| !c.is_ascii());
        written(&self.text[from..to]) && joined && !open && (masked || self.of(cut).contains(char::is_alphanumeric))
    }

    /// Where the last word of a value ends that is made of labels alone, any
    /// tags and marks around them (`<b>password`, `Login/password=`).
    fn label_alone(&self, value: &Value) -> Option<usize> {
        let (from, end) = self.last_word(value).filter(|_| !value.quoted && !value.cut)?;
        // One with a digit may be a password (`Kes77-key:`).
        let named = |word: &str| !word.bytes().any(|b| b.is_ascii_digit());
        let mut at = self.past_tags(value);
        while at < from {
            at = if super::name_char(self.text.as_bytes()[at] as char) {
                let word = self.word(at);
                if word.contains(|c: char| c.is_ascii_alphanumeric()) {
                    self.label(at).filter(|_| named(word))?;
                }
                at + word.len()
            } else if self.text[at..].starts_with(char::is_alphanumeric) {
                return None;
            } else {
                at + self.text[at..].chars().next().map_or(1, char::len_utf8)
            };
        }
        self.label(from).filter(|_| named(self.word(from))).map(|_| end)
    }

    /// The last word of a value, whatever marks are after it.
    fn last_word(&self, value: &Value) -> Option<(usize, usize)> {
        let said = self.of(value);
        let end = said.rfind(char::is_alphanumeric).filter(|&n| said.as_bytes()[n].is_ascii())? + 1;
        let end = value.from + end;
        let from = self.lower.as_bytes()[..end].iter().rposition(|&b| !super::name_char(b as char)).map_or(0, |n| n + 1);
        Some((from, end))
    }

    /// Where the next label starts, if a value ends in one.
    fn last_label(&self, value: &Value) -> Option<usize> {
        self.last_word(value).map(|(from, _)| from).filter(|&from| self.label(from).is_some())
    }

    /// Where a value starts once the HTML tags that open it are left out
    /// (`<b>password=`).
    fn past_tags(&self, value: &Value) -> usize {
        let mut from = value.from;
        while let Some(tag) = open_tag(&self.text[from..value.to]) {
            from += tag;
        }
        from
    }

    /// Whether the value of a password's label at `at` may be a user name:
    /// an account's, or any after a label of both (`User / password`) or a
    /// label of its own (`Password: user:root …`); in brackets or not
    /// (`Password: (root@pam) …`). One in quotes is the password, but for an
    /// account with its realm (`"root@pam"`).
    fn may_sign_in(&self, at: usize, value: &Value) -> Option<SignsIn> {
        let who = unwrapped(&self.text[self.past_tags(value)..value.to]);
        let one_of = |words: &[&str], name: &str| words.iter().any(|word| word.eq_ignore_ascii_case(name));
        let own = who.split_once([':', '=']).filter(|(label, who)| one_of(USERS, label.trim_matches(['*', '_', '~', '`', '[', '('])) && !who.is_empty());
        let who = own.map_or(who, |(_, who)| who);
        let account = !who.contains(['/', ':', ',', ';', '|']) && one_of(ACCOUNTS, who.split('@').next().unwrap_or(who));
        let before = self.lower[self.back(at, PAREN_MOST)..at].trim_end_matches(blank);
        let both = ["/", "&", "+", "|", " and", " or"].iter().find_map(|join| before.strip_suffix(join)).is_some_and(|before| {
            before.trim_end_matches(blank).rsplit(|c| !super::name_char(c)).next().is_some_and(|word| USERS.contains(&word))
        });
        let both = both || own.is_some();
        let realm = account && who.contains('@') && plain(who);
        ((!value.quoted || realm) && !value.cut && (account || both)).then(|| SignsIn { surely: account || !loose(&who.to_ascii_lowercase()), both, realm, plain: !value.quoted && plain(who) })
    }

    /// Whether a label's value is a user name whose password is redacted
    /// already: `User / password: root / [redacted]`.
    fn login_redacted(&self, at: usize, value: &Value) -> bool {
        let mark = self.blanks(value.to);
        matches!(self.byte(mark), Some(b'/' | b':' | b'|')) && self.text[self.blanks(mark + 1)..].starts_with("[redacted") && self.may_sign_in(at, value).is_some_and(|who| who.surely)
    }

    /// The password right after the value of a password's label at `at`,
    /// where that value may be a user name (`User / password: root / …`,
    /// `Password: root@pam …`), and whether it surely is one, a mark setting
    /// the two apart.
    fn login(&self, at: usize, value: &Value) -> Option<(Value, bool)> {
        let who = self.may_sign_in(at, value)?;
        // Past its closing quotes; never to the next field of a list
        // (`{"password": "root@pam", "id": …`).
        let shut = self.text[value.to..].trim_start_matches(['\\', '"', '\'', '`']);
        let to = self.text.len() - shut.len();
        if to > value.to && !(who.realm && (shut.starts_with(blank) || shut.starts_with(['/', ':', '|']))) {
            return None;
        }
        let beside = self.beside(to)?;
        let said = self.of(&beside.value);
        // In bold too (`Password: (root): **root@pam** / …`); never what is
        // left of one cut at a label after its `@` (`root@my-pass: …`).
        // In brackets in quotes (`"(root@pam)"`) it may be a password too.
        let bare = said.trim_matches(['*', '_', '~']);
        let other = if beside.value.quoted { bare } else { unwrapped(bare) };
        if ACCOUNTS.contains(&other.split('@').next().unwrap_or(other)) && plain(other) && self.byte(beside.value.to) != Some(b'@') {
            return None;
        }
        let password = if beside.below {
            self.begins(value.from) && strict(said)
        } else if beside.slashed {
            who.both || loose(said)
        } else {
            who.surely && strict(said)
        };
        password.then_some((beside.value, who.surely && who.plain && to == value.to && beside.slashed && !beside.below))
    }

    /// Whether a value is a call, or in brackets of its own: `compute(a1)`,
    /// `compute(a1` where its `)` comes soon after on the line. A password
    /// that only holds a bracket is neither (`Kes(trel77`, `Kes(trel)77`).
    fn call(&self, value: &Value) -> bool {
        let said = self.of(value).trim_end_matches('?');
        let Some(open) = said.find('(') else { return false };
        let mut name = said[..open].trim_start_matches(['&', '*', '!']).chars();
        if !name.next().is_none_or(|c| c.is_ascii_alphabetic() || c == '_') || !name.all(|c| super::name_char(c) || matches!(c, '.' | ':')) {
            return false;
        }
        let mut depth = 0i32;
        let near = &self.text[value.from + open..self.within(value.to, CALL_MOST)];
        for (n, c) in near.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                '\n' => return false,
                _ => {}
            }
            if depth == 0 {
                // What comes right after a call: nothing, or a method.
                let to = value.from + open + n + 1;
                return !self.text[to..].starts_with(|c: char| c.is_alphanumeric() || symbol_char(c));
            }
        }
        false
    }

    /// Who signs in, after a label from `at` to `end`: where the name ends,
    /// and the password right after it, if it is one.
    fn user(&self, label: &str, at: usize, end: usize) -> Option<(usize, Option<Value>)> {
        let (by, user) = self.given(at, end)?;
        let creds = matches!(label, "creds" | "credentials");
        let marked = matches!(by, By::Mark { .. }) || (creds && by == By::Said && self.text[end..user.from].contains('\n'));
        if (matches!(by, By::Is | By::Said) && !marked) || self.next_label(&user) {
            return None;
        }
        // Cut before its password: `root:…`, `root/…`.
        let to = user.from + self.of(&user).find([':', '/', ',', ';', '|']).unwrap_or(user.to - user.from);
        let who = &self.lower[user.from..to];
        // `User: <b>pass=…</b>`: the next field, read after.
        let field = who.find('=').and_then(|eq| self.last_word(&Value { to: user.from + eq, ..user })).is_some_and(|(from, _)| self.label(from).is_some());
        if field || who.is_empty() || who.starts_with("[redacted") || names_password(who).is_some() || NO_VALUE.contains(&who) {
            return None;
        }
        let account = ACCOUNTS.contains(&who.split('@').next().unwrap_or(who));
        let named = marked || account;
        let after = if user.quoted { self.wrapping(user.to) } else { to };
        let password = self.beside(after).filter(|beside| {
            let said = self.of(&beside.value);
            if beside.below {
                return strict(said) && !self.call(&beside.value) && (account || (marked && self.near_host(at, to, HOST_LINES)));
            }
            match (beside.tight, beside.slashed) {
                // `creds: root/…` gives a login and nothing else.
                (_, true) if creds && marked => !path_like(said),
                // `user: src/x2y.rs` and `user:a:b` are no logins.
                (true, slashed) => (account || !slashed) && strict(said),
                (false, true) => named && loose(said),
                // `User: deploy 3f9c…` is someone speaking.
                (false, false) => (account || (marked && label != "user")) && strict(said) && !self.call(&beside.value),
            }
        });
        // `creds: Kestrel77!`: no user name, the password alone.
        let alone = || (creds && marked && to == user.to && strict(who) && !code(who) && !self.call(&user)).then_some(user);
        Some((to, password.map(|beside| beside.value).or_else(alone))).filter(|(_, password)| named || password.is_some())
    }

    /// The word right after a user name that ends at `end`, on its line or
    /// alone on the next.
    fn beside(&self, end: usize) -> Option<Beside> {
        let mut p = self.blanks(end);
        let below = matches!(self.byte(p), Some(b'\n' | b'\r'));
        let mut slashed = false;
        if matches!(self.byte(p), Some(b':' | b'/' | b'|' | b',' | b';')) {
            slashed = matches!(self.byte(p), Some(b':' | b'/' | b'|'));
            p += 1;
        } else if let Some(dash) = ["- ", "– ", "— "].iter().find(|dash| p > end && self.text[p..].starts_with(**dash)) {
            p += dash.len();
        }
        let tight = p == end + 1 && slashed && !self.text[p..].starts_with(blank);
        let from = self.blanks(p);
        let given = matches!(self.byte(from), Some(b':' | b'=')) && self.text[from + 1..].starts_with(|c: char| c.is_whitespace() || matches!(c, '=' | '>'));
        if (from == end && !below) || given {
            return None;
        }
        let value = self.before_label(if below { self.next_line(from)? } else { self.value(from, By::Space)? });
        // `<b>password= …`, `<b>Port:</b> …` and `[User] …` are the next field.
        let inside = Value { from: self.past_tags(&value), ..value };
        let wrapped = inside.from > value.from || self.of(&value).starts_with(['[', '(']);
        if wrapped && self.label_alone(&inside).is_some() {
            return None;
        }
        // A tag is none of the word it is around: with it on, any word would
        // have a password's marks.
        let tagged = inside.from > value.from;
        let value = match self.left(inside) {
            // Left before that label: a password, or no value at all.
            Some(before) => Some(before).filter(|before| strict(self.of(before)))?,
            None => inside,
        };
        let said = self.of(&value);
        // `<b>Port:</b> …`, `<b>timeout= 30</b>`: its mark in the tag with it,
        // a word is the next field's name.
        let name = said.trim_end_matches('=');
        let given = if name.len() < said.len() { self.text[value.to..].starts_with(blank) } else { self.byte(value.to) == Some(b':') };
        if tagged && given && !loose(name) {
            return None;
        }
        if self.labelled(&value) || said.starts_with("[redacted") || said.chars().count() < 3 || said.contains(char::is_whitespace) || self.stands_in(&value) || code(said) || identifier(said) {
            return None;
        }
        Some(Beside { tight, slashed, below, value })
    }

    /// What is before a label that a value runs into, where that label holds
    /// `[redacted]` already (`(<b>Password:[redacted] …`): the label is read
    /// after, for what may be left behind it. None where it runs into none.
    fn left(&self, value: Value) -> Option<Value> {
        let said = self.of(&value);
        let mark = said.rfind(super::VALUE)?;
        let name = said[..mark].trim_end_matches([':', '=']).len();
        if !said[name..].starts_with([':', '=']) {
            return None;
        }
        let (label, _) = self.last_word(&Value { to: value.from + name, ..value })?;
        if label < value.from {
            return None;
        }
        self.label(label)?;
        let mut before = &self.text[value.from..label];
        while let Some(tag) = before.rfind('<').filter(|&tag| open_tag(&before[tag..]) == Some(before.len() - tag)) {
            before = &before[..tag];
        }
        Some(Value { to: value.from + trimmed(before).len(), cut: false, ..value })
    }

    /// The same of a label's own value, where that `[redacted]` ends it. With
    /// more right after, it goes whole: an address whose password is redacted
    /// just now (`://user:[redacted]@host/…`) is no label left before, also
    /// where what was looked at ends right on its mark. So does what quotes hold.
    fn left_after(&self, value: Value) -> Option<Value> {
        let ends = self.of(&value).ends_with(super::VALUE) && (!value.cut || self.ended(value.to));
        (!value.quoted && ends).then(|| self.left(value)).flatten()
    }

    /// Whether the word after a user name is the next label, not a password:
    /// `password`; or one with a mark before it that a `:` or `=` follows, or
    /// only its emphasis closes (`**Password:**`, `#password =`,
    /// `**password** is`). One with a digit is a password where it is in
    /// random letters, a mark of a label's after it or not
    /// (`K3dXxY98k_PaT=9x`), or goes on with no such mark (`K3-Pat%Qu_;kkh`);
    /// so is one that goes on past a [`symbol`] and has a digit there
    /// (`Pass!9xQ#m2`).
    fn labelled(&self, value: &Value) -> bool {
        let said = self.of(value);
        let first = said.find(|c: char| c.is_ascii_alphanumeric()).unwrap_or(0);
        let Some(end) = self.label(value.from + first) else { return false };
        let emphasis = |text: &str| text.bytes().all(|b| matches!(b, b'*' | b'_' | b'~' | b'`'));
        let digit = |text: &str| text.contains(|c: char| c.is_ascii_digit());
        let name = &self.text[value.from + first..end];
        if digit(name) && !written(name) {
            return false;
        }
        if first == 0 {
            let rest = &self.text[end.min(value.to)..value.to];
            // `user@web01` is an account.
            let on = rest.starts_with(['!', '#', '$', '%', '^', '?']) || (rest.starts_with('@') && names_password(&self.lower[value.from..end]).is_some());
            let own = (digit(name) && !rest.is_empty()) || (on && digit(rest));
            return !own || self.marked(end);
        }
        self.marked(end) || (end <= value.to && emphasis(&said[..first]) && emphasis(&self.text[end..value.to]))
    }

    /// `value` without the next label, where it runs into one with no space
    /// (`…,host:`, `db2/password:`): what is before it may be a password, and
    /// what the label gives is read after. Never at a label in the middle of
    /// one that goes on past what was looked at (`…,user:x@host`).
    fn before_label(&self, value: Value) -> Value {
        let said = self.of(&value);
        let said = if self.last_word(&value).is_some_and(|(from, to)| to - from > 3) { said.trim_end_matches('=') } else { said };
        let Some((cut, mark)) = said.char_indices().rev().find(|&(_, c)| !super::name_char(c)) else { return value };
        let next = value.from + cut + mark.len_utf8();
        // Opening tags alone are before it (`<b><i>password`): no value.
        let opens = self.past_tags(&value) == next;
        if cut == 0 || opens || value.quoted || !self.label(next).is_some_and(|end| self.marked(end) && (!value.cut || self.ends_run(end))) {
            return value;
        }
        Value { to: value.from + trimmed(&said[..cut]).len(), cut: false, ..value }
    }

    /// Where the word at `at` ends, if it names a user, a password or a host.
    fn label(&self, at: usize) -> Option<usize> {
        let word = self.word(at);
        let name = word.trim_matches(['_', '-']);
        (names_secret(name).is_some() || names_password(name).is_some() || USERS.contains(&name) || NO_VALUE.contains(&name)).then_some(at + word.len())
    }

    /// Whether a `:` or `=` follows what wraps a label that ends at `end`.
    fn marked(&self, end: usize) -> bool {
        matches!(self.byte(self.mark(end)), Some(b':' | b'='))
    }

    /// Past what wraps a label that ends at `end`, where its mark may be.
    fn mark(&self, end: usize) -> usize {
        self.wrapping(self.closing(self.wrapping(end), None))
    }

    /// Whether the run a marked label that ends at `end` is in ends with it:
    /// white space before its mark, or nothing but closing marks after it.
    fn ends_run(&self, end: usize) -> bool {
        let mark = self.mark(end);
        self.text[end..mark].contains(char::is_whitespace) || self.ended(mark + 1)
    }

    /// Whether the run that `at` is in has nothing more from there: closing
    /// marks and tags alone, up to white space.
    fn ended(&self, at: usize) -> bool {
        closes_label(trimmed(self.text[at..self.token(at, &[])].trim_end_matches('=')))
    }

    /// The password right after an account's name (`root …`, `root@pam …`)
    /// where a host is named: on its line, or on one before where the
    /// account begins its own or a mark sets the two apart.
    fn account(&self, at: usize, end: usize) -> Option<Value> {
        let mut to = end;
        if self.byte(to) == Some(b'@') {
            to = self.token(to, &[':', '/', ',', ';', '|', '"', '\'', '`']);
        }
        let Beside { slashed, below, value, .. } = self.beside(to)?;
        // `Postgres (docs/setup2.md, …`: an aside.
        let aside = self.of(&value).strip_prefix('(').is_some_and(|said| said.contains('/') && said.chars().all(|c| c.is_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '#' | ')')));
        if !strict(self.of(&value)) || aside {
            return None;
        }
        // `ssh root@host deploy2prod`: a command.
        if !slashed && self.lower[..at].trim_end_matches(blank).ends_with("ssh") {
            return None;
        }
        let begins = self.begins(at);
        if below && !begins {
            return None;
        }
        self.near_host(at, value.from, if begins || slashed { HOST_LINES } else { 0 }).then_some(value)
    }

    /// Whether an address, an IP, a host's name or a labelled host is close
    /// to `from..to`: on the same line, or on one of the `lines` before it
    /// or, with any, the line after.
    fn near_host(&self, from: usize, to: usize, lines: usize) -> bool {
        let bytes = self.around.as_bytes();
        let first = from.saturating_sub(HOST_WITHIN);
        let start = (first..from).rev().filter(|&n| bytes[n] == b'\n').nth(lines).map_or(first, |n| n + 1);
        let most = (to + HOST_WITHIN).min(bytes.len());
        let stop = (to..most).filter(|&n| bytes[n] == b'\n').nth(lines.min(1)).unwrap_or(most);
        // Cut anywhere: only ASCII is looked for.
        let near = &bytes[start..stop];
        let holds = |what: &str| near.windows(what.len()).any(|w| w == what.as_bytes());
        near.split(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))).any(|run| ipv4(run) || host_name(run)) || ["://", "@pam", "@pve", "localhost", "host:", "ip:", "server:"].into_iter().any(holds)
    }

    /// The value of a command's flag right after its name: `sshpass -p …`.
    fn flag(&self, end: usize, flag: &str) -> Option<Value> {
        let at = self.blanks(end);
        let from = at + self.text[at..].strip_prefix(flag).map(|_| flag.len())?;
        let value = self.value(self.blanks(from), By::Space)?;
        (!self.of(&value).starts_with("[redacted")).then_some(value)
    }

    /// `curl … -u user:…`.
    fn curl_user(&self, at: usize, end: usize) -> Option<Value> {
        let mut from = at.saturating_sub(HOST_WITHIN);
        while !self.lower.is_char_boundary(from) {
            from += 1;
        }
        let line = self.lower[from..at].rfind('\n').map_or(from, |n| from + n + 1);
        if !self.lower[line..at].contains("curl") {
            return None;
        }
        let login = self.value(self.blanks(if self.byte(end) == Some(b'=') { end + 1 } else { end }), By::Space)?;
        let from = login.from + self.of(&login).find(':')? + 1;
        let value = Value { from, ..login };
        (from < login.to && !self.text[from..].starts_with("[redacted") && !self.stands_in(&value)).then_some(value)
    }
}

/// The passwords in Markdown tables that have a column of them: a header
/// row that names one beside a user or a host, or with a `|---|` row under
/// it, then the rows after, until a line that is no row.
fn tables(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut columns: Vec<usize> = Vec::new();
    // Whether the rows read are a table's for certain.
    let mut sure = false;
    let mut from = 0usize;
    for line in text.split_inclusive('\n') {
        let start = from;
        from += line.len();
        if !line.trim_start().starts_with('|') {
            columns.clear();
            continue;
        }
        let cells = || {
            line.match_indices('|').map(|(n, _)| n + 1).map(|at| {
                let cell = &line[at..];
                let cell = &cell[..cell.find('|').unwrap_or(cell.len())];
                let wrap = |c: char| c.is_whitespace() || matches!(c, '`' | '*');
                let inside = cell.trim_start_matches(wrap);
                (start + at + cell.len() - inside.len(), inside.trim_end_matches(wrap))
            })
        };
        if columns.is_empty() {
            let last = |cell: &str| cell.rsplit(char::is_whitespace).next().unwrap_or_default().to_ascii_lowercase();
            columns = cells().enumerate().filter(|(_, (_, cell))| matches!(names_password(&last(cell)), Some(Named::Password | Named::Maybe))).map(|(n, _)| n).collect();
            sure = cells().any(|(_, cell)| USERS.contains(&last(cell).as_str()) || matches!(last(cell).as_str(), "host" | "server" | "address" | "account" | "ip"));
            continue;
        }
        if line.trim().bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ')) {
            sure = true;
            continue;
        }
        if !sure {
            columns.clear();
            continue;
        }
        for (n, (at, cell)) in cells().enumerate() {
            // In order, as they were read.
            if columns.binary_search(&n).is_ok() && !cell.starts_with("[redacted") && !cell.contains(char::is_whitespace) && !placeholder(cell) && !count(cell) && loose(cell) {
                spans.push((at, at + cell.len()));
            }
        }
    }
    spans
}

/// The HTML tags that close what is written before them.
const END_TAGS: &[&str] = &["</td>", "</th>", "</tr>", "</li>", "</p>", "</b>", "</i>", "</em>", "</strong>", "</code>", "</pre>", "</span>", "</div>", "</a>", "</u>", "</s>", "</del>", "</mark>", "</label>", "</dt>"];
/// More that close a label alone: a value takes them with it.
const LABEL_TAGS: &[&str] = &["</dd>", "</font>", "</small>", "</h1>", "</h2>", "</h3>", "</h4>", "</h5>", "</h6>"];

/// The closing tag `text` starts with, in either case.
fn end_tag(text: &str) -> Option<&'static str> {
    END_TAGS.iter().chain(LABEL_TAGS).find(|tag| super::starts_with_ci(text, tag)).copied()
}

/// How long the opening tag `text` starts with is, in either case: one of
/// those [`end_tag`] closes, with nothing but its name.
fn open_tag(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('<')?;
    END_TAGS.iter().chain(LABEL_TAGS).map(|tag| &tag[2..]).chain(["br>", "br/>"]).find(|name| super::starts_with_ci(inside, name)).map(|name| name.len() + 1)
}

/// Whether all of `value`, right after a label's mark, closes the label and
/// gives nothing: `_**`, `</b>`, `]**`.
pub(super) fn closes_label(value: &str) -> bool {
    let mut rest = value;
    while !rest.is_empty() {
        rest = match end_tag(rest) {
            Some(tag) => &rest[tag.len()..],
            None => match rest.strip_prefix(['*', '_', '~', ']', ')']) {
                Some(rest) => rest,
                None => return false,
            },
        };
    }
    true
}

/// Whether `text`, the end of a word, starts with an HTML tag that closes
/// what is before it, and another tag follows, marks alone or nothing.
/// `after` is the text after that word.
fn closes_tag(text: &str, after: &str) -> bool {
    END_TAGS.iter().chain(&["<br>", "<br/>"]).filter_map(|tag| text.strip_prefix(tag)).any(|rest| starts_tag(rest, after) || rest.bytes().all(|b| b.is_ascii_punctuation() && b != b'<'))
}

/// Whether `text` starts with a tag of any name, XML's too, or a comment:
/// `<td>`, `</tr>`, `<br/>`, `<o:p>`, `<Foo.Bar>`, `<!--`; or with an opening
/// one where the word ends before its attributes: `<a` and `<h2`, and any
/// other (`<my-row`, `<svg:rect`) only where one is surely what `after`, the
/// text after the word, starts with. Never with a `<` and letters alone
/// (`<a!a0`, `<x7`), nor a closing one cut short (`</abc`): those may be a
/// password's.
fn starts_tag(text: &str, after: &str) -> bool {
    let Some(inside) = text.strip_prefix('<') else { return false };
    let opening = !inside.starts_with('/');
    let inside = inside.strip_prefix('/').unwrap_or(inside);
    let name = &inside[..inside.find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | ':' | '_' | '.')).unwrap_or(inside.len())];
    let rest = &inside[name.len()..];
    let plain = name.bytes().all(|b| b.is_ascii_alphabetic()) || matches!(name.as_bytes(), [b'h' | b'H', b'1'..=b'6']);
    let ends = rest.starts_with('>') || (opening && (rest.starts_with("/>") || (rest.is_empty() && (plain || attribute(after)))));
    text.starts_with("<!--") || (name.starts_with(|c: char| c.is_ascii_alphabetic()) && ends)
}

/// Whether `text` starts with a tag's attribute, white space before it:
/// ` id="x"`.
fn attribute(text: &str) -> bool {
    let inside = text.trim_start_matches(blank);
    let name = inside.bytes().take(PAREN_MOST).take_while(|&b| super::name_char(b as char) || matches!(b, b':' | b'.' | b'@')).count();
    name > 0 && inside.len() < text.len() && (inside[name..].starts_with("=\"") || inside[name..].starts_with("='"))
}

/// A run without the closing HTML tags at its end, and the marks after them
/// (`…</b>:`). Only tags: what else is in it (`…</b><x7`) may be a password's.
fn before_tags(run: &str) -> &str {
    let mut before = run;
    loop {
        let marked = before.trim_end_matches(|c: char| c.is_ascii_punctuation() && !matches!(c, '<' | '>'));
        let closes = |tag: &&&str| marked.len().checked_sub(tag.len()).is_some_and(|from| marked.as_bytes()[from..].eq_ignore_ascii_case(tag.as_bytes()));
        let Some(tag) = END_TAGS.iter().chain(LABEL_TAGS).chain(&["<br>", "<br/>"]).find(closes) else { return before };
        before = &marked[..marked.len() - tag.len()];
    }
}

/// How long what opens an object in code is where its first name follows, in
/// quotes, escaped or not, or in none: `{"ok": …`, `{\"ok\": …`, `{ok: …`,
/// also in a list, a call or a template (`[{"ok": …`, `({ok: …`, `{{ok: …`).
/// Never a `{` before any other mark (`{{&){?~[}:or=!`).
fn opens_object(text: &str) -> Option<usize> {
    let inside = text.trim_start_matches(['[', '(', '&', '{']);
    let name = ["\\\"", "\\'", "\"", "'"].iter().find_map(|quote| inside.strip_prefix(quote)).unwrap_or(inside);
    let opened = text[..text.len() - inside.len()].ends_with('{');
    (opened && name.starts_with(|c: char| c.is_ascii_alphabetic())).then(|| text.len() - name.len())
}

/// Whether a label's word is written as names are: each part in one case or
/// with a capital first (`DB_PASS`, `Root-Password`), or in camel case
/// (`dbPassword`, `DbPassword`, `DBPassword`). Never one of random letters
/// (`xIW-paT`, `nOne`).
fn written(word: &str) -> bool {
    let plain = |part: &str| part.bytes().skip(1).all(|b| !b.is_ascii_uppercase()) || part.bytes().all(|b| !b.is_ascii_lowercase());
    word.split(['_', '-']).all(|part| plain(part) || camel(part))
}

/// Whether a word is in camel case: two letters or more, then three or more
/// from each capital on. Its first may be all capitals (`APIKey`), digits
/// after them (`DB2Password`).
fn camel(part: &str) -> bool {
    let capitals = part.bytes().take_while(u8::is_ascii_uppercase).count();
    let digits = part.bytes().skip(capitals).take_while(u8::is_ascii_digit).count();
    let numbered = digits > 0 && part.as_bytes().get(capitals + digits).is_some_and(u8::is_ascii_uppercase);
    // With no digits after them, the last of them starts the word after.
    let first = if capitals > 1 && numbered { capitals + digits } else if capitals > 1 { capitals - 1 } else { part.bytes().skip(1).take_while(|b| !b.is_ascii_uppercase()).count() + 1 };
    let Some(rest) = part.get(first..) else { return false };
    first >= 2 && rest.split(|c: char| c.is_ascii_uppercase()).skip(1).all(|word| word.len() >= 2)
}

/// A value without the marks that end a sentence, a list or a quote after
/// it: a closing bracket only where the value opens none.
fn trimmed(mut value: &str) -> &str {
    while let Some(last) = value.chars().next_back() {
        let open = match last {
            '.' | ',' | ';' | ':' | '"' | '\'' | '`' | '\\' | '*' | '|' => None,
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => break,
        };
        if open.is_some_and(|open| value.contains(open)) {
            break;
        }
        value = &value[..value.len() - last.len_utf8()];
    }
    value
}

/// A user name without the bracket and quotes around it, closed or not
/// (`(root@pam)`, `<root`); as it is where anything else is in it.
fn unwrapped(who: &str) -> &str {
    let Some(inside) = who.strip_prefix(['(', '[', '<']) else { return who };
    let inside = inside.trim_end_matches([')', ']', '>']).trim_matches(['"', '\'', '`']);
    if !inside.is_empty() && inside.chars().all(|c| super::name_char(c) || matches!(c, '.' | '@')) { inside } else { who }
}

/// Whether an account's name is surely that alone: what is after its `@` is
/// one of [`REALMS`], an address in digits or a host's name in lower case. In
/// `root@pamKestrel77`, `Admin@123` and `(root@S3cr3t.com)` it may be a
/// password's. Stricter than [`ipv4`] and [`host_name`] are: those tell that a
/// password is near, and there `192.168.1.x` and `[…@192.0.2.10]` count.
fn plain(who: &str) -> bool {
    who.split_once('@').is_none_or(|(_, realm)| {
        let run = realm.as_bytes();
        let only = |more: fn(&u8) -> bool| run.iter().all(|b| b.is_ascii_digit() || *b == b'.' || more(b));
        REALMS.contains(&realm) || (only(|_| false) && ipv4(run)) || (only(|b| b.is_ascii_lowercase() || *b == b'-') && host_name(run))
    })
}

/// White space on a line.
fn blank(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\n' | '\r')
}

/// What an address never holds: white space, quotes and brackets around it.
fn apart(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>')
}

/// What a name is a password's for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    /// A password's alone (`password`, `db_passwd`).
    Password,
    /// A key's or a token's (`api_key`): what `assignments` does not read
    /// of it is as often what the key is for.
    Key,
    /// Maybe another word's (`pass`: a test's; `pwd`: a folder's).
    Maybe,
}

/// Whether a name is a password's or a key's, and how surely.
fn names_password(name: &str) -> Option<Named> {
    if ["password", "passwd", "passphrase", "passcode"].iter().any(|word| name.ends_with(word)) {
        return Some(Named::Password);
    }
    if names_secret(name) == Some(true) {
        // What follows `credentials` is a login, never a password alone:
        // `user` reads those, `assignments` what is left.
        return (!name.ends_with("credentials")).then_some(Named::Key);
    }
    let before = ["pass", "pw", "pwd"].iter().find_map(|short| name.strip_suffix(short))?;
    let whose = before.trim_end_matches(['_', '-']).rsplit(['_', '-']).next().unwrap_or_default();
    if WHOSE.contains(&whose) {
        return Some(Named::Password);
    }
    if TURNS.contains(&whose) {
        return None;
    }
    (before.is_empty() || before.ends_with(['_', '-'])).then_some(Named::Maybe)
}

/// Four numbers of a host's address.
fn ipv4(run: &[u8]) -> bool {
    let run = run.strip_suffix(b".").unwrap_or(run);
    let mut parts = 0;
    run.split(|&b| b == b'.').all(|part| {
        parts += 1;
        (1..=3).contains(&part.len())
    }) && parts == 4
}

/// Whether a run of letters, digits, `.` and `-` (lower case) is a host's
/// name with a domain ([`HOST_ENDS`]).
fn host_name(run: &[u8]) -> bool {
    let run = run.strip_suffix(b".").unwrap_or(run);
    let Some(dot) = run.iter().rposition(|&b| b == b'.') else { return false };
    dot > 0 && HOST_ENDS.iter().any(|end| end.as_bytes() == &run[dot + 1..])
}

/// Whether what follows an `@` is a host: an address, a name with a
/// domain, `localhost`; never a version (`react@18.2.0`).
fn host_like(host: &str) -> bool {
    let name = &host[..host.find([':', '/', ',', ';', ')']).unwrap_or(host.len())];
    let name = name.trim_end_matches('.');
    name == "localhost" || ipv4(name.as_bytes()) || name.rsplit_once('.').is_some_and(|(before, top)| !before.is_empty() && top.len() >= 2 && top.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// Whether a value stands for one to fill in: `${NAME}`, `$NAME`,
/// `$(cat /run/x)`, `{{ name }}`, `<password>`. A bracket it opens it closes
/// (`${A:+x7…` is a password), and what `${NAME:-…}` gives where the name is
/// not set stands for one too: else that is the password.
fn placeholder(whole: &str) -> bool {
    let mut value = whole;
    let name = |text: &str| !text.is_empty() && text.bytes().all(|b| super::name_char(b as char) || b == b'.');
    while let Some(rest) = value.strip_prefix("${") {
        let Some(inside) = rest.strip_suffix('}') else { return false };
        let end = inside.find(|c: char| !super::name_char(c)).unwrap_or(inside.len());
        let (named, given) = inside.split_at(end);
        // `${NAME-…}` gives a password; a name with a `-` of its own is in
        // one case, with no digits: `${db-password}`.
        let own = |c: fn(&u8) -> bool| named.bytes().all(|b| c(&b) || matches!(b, b'-' | b'_'));
        let given_one = named.split_once('-').is_some_and(|(_, given)| loose(given) || !(own(u8::is_ascii_lowercase) || own(u8::is_ascii_uppercase)));
        if named.is_empty() || given_one {
            return false;
        }
        match given.strip_prefix(":-").or_else(|| given.strip_prefix(":+")) {
            Some("") => return true,
            Some(given) => value = given,
            None => return given.is_empty(),
        }
    }
    if let Some(inside) = value.strip_prefix("$(") {
        return inside.strip_suffix(')').is_some_and(command);
    }
    if let Some(name) = value.strip_prefix('$') {
        let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_');
        let (upper, lower) = (name.bytes().any(|b| b.is_ascii_uppercase()), name.bytes().any(|b| b.is_ascii_lowercase()));
        // `$DB_PASS`, `$db_pass`, `$dbPassword`; never `$oowflaTub_x`.
        return plain && (!lower || (!upper && name.contains('_')) || names_password(&name.to_ascii_lowercase()).is_some());
    }
    if let Some(rest) = value.strip_prefix("{{") {
        // `{{` alone is one cut at its space (`{{ name }}`), never what
        // `${NAME:-…}` gives.
        return (rest.is_empty() && value.len() == whole.len()) || rest.strip_suffix("}}").is_some_and(name);
    }
    if let Some(rest) = value.strip_prefix('<') {
        return rest.strip_suffix('>').is_some_and(to_fill);
    }
    false
}

/// Whether what `$(` opens reads as a command: `cat /run/x`.
fn command(inside: &str) -> bool {
    inside.bytes().all(|b| b.is_ascii_lowercase() || matches!(b, b' ' | b'/' | b'.' | b'_' | b'-'))
}

/// Whether what `<` opens reads as what to put there: `your password`, `1`.
fn to_fill(inside: &str) -> bool {
    !inside.is_empty() && (inside.bytes().all(|b| b.is_ascii_lowercase() || matches!(b, b'-' | b'_' | b' ')) || inside.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a value starts as code or a command's flag does: `&[…`, `["…`,
/// `&&`, `-p2222`.
fn code(value: &str) -> bool {
    let flag = value.strip_prefix('-').is_some_and(|rest| rest.starts_with(|c: char| c == '-' || c.is_ascii_alphabetic()) && !rest.bytes().any(symbol));
    flag || ["&[", "&&", "&{", "&\"", "||", "[\"", "['", "[[", "[{", "{\"", "{'"].iter().any(|start| value.starts_with(start)) || (value.starts_with('[') && value.ends_with(']')) || (value.starts_with('<') && value.ends_with('>'))
}

/// Whether a value counts something: `12/14`, `98.5%`, `128`.
fn count(value: &str) -> bool {
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    let counted = value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'/' | b'.' | b'%' | b','));
    counted && digits > 0 && (digits < value.len() || value.len() <= 5)
}

/// Whether a value reads as a path or an address, never as a password.
fn path_like(value: &str) -> bool {
    let path = ["/", "~/", "./", "../"].iter().any(|start| value.starts_with(start)) || value == "~";
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '~' | '+' | '@' | ':' | ',' | '%' | '*');
    (path && value.chars().all(plain)) || value.contains("://")
}

/// Whether a value is an id or a commit, which people write beside names:
/// `thr_01J…`, `3f9c2ab`.
fn identifier(value: &str) -> bool {
    let ulid = |body: &str| body.len() == 26 && body.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
    let hex = value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    value.split_once('_').is_some_and(|(kind, body)| kind.len() <= 6 && ulid(body)) || (hex && (matches!(value.len(), 7..=12 | 40 | 64)))
}

/// Whether a value is the name of a cipher or an encoding, alone or with
/// words joined to it (`sha256-hashed`).
fn technical(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let first = lower.split(['-', '_', '/', '.', '\'']).next().unwrap_or_default();
    TECH.contains(&first) && !lower[first.len()..].bytes().any(|b| b.is_ascii_digit())
}

/// A mark people put in a password and seldom inside a word.
fn symbol(b: u8) -> bool {
    matches!(b, b'!' | b'@' | b'#' | b'$' | b'%' | b'^' | b'&' | b'*' | b'+' | b'=' | b'?' | b'~' | b'|')
}

/// The same, and the brackets one may hold.
fn symbol_char(c: char) -> bool {
    u8::try_from(c).is_ok_and(symbol) || matches!(c, '(' | '[' | '{' | '<')
}

/// Whether a value has a mark a word has not: a [`symbol`], or a bracket
/// between two of its letters or digits (`Kes(trel`, never `(optional`).
fn marked(value: &str) -> bool {
    let bytes = value.as_bytes();
    let inside = bytes.windows(3).any(|w| matches!(w[1], b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>' | b'\\') && w[0].is_ascii_alphanumeric() && w[2].is_ascii_alphanumeric());
    inside || bytes.iter().copied().any(symbol)
}

/// Whether a value after `password is` and the like reads as a password:
/// letters with digits or symbols among them, or four digits or more;
/// never a word (`required`, `case-sensitive`), a length (`16-character`),
/// a cipher or a path.
fn loose(value: &str) -> bool {
    let value = value.trim_end_matches(['!', '?']);
    if value.len() < 4 || placeholder(value) || path_like(value) || technical(value) {
        return false;
    }
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    if digits == value.len() {
        return true;
    }
    let counted = value.split_once('-').is_some_and(|(count, unit)| count.bytes().all(|b| b.is_ascii_digit()) && unit.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'));
    let letters = value.chars().any(char::is_alphabetic);
    !counted && letters && (digits > 0 || marked(value) || (super::random_body(value) && !super::joined_words(value.as_bytes())))
}

/// Whether a value with no mark before it reads as a password: six
/// characters or more, with letters and digits in one part of it, or a
/// symbol inside. Words and numbers joined (`reset-2026`) are none.
fn strict(value: &str) -> bool {
    if value.len() < 6 || !loose(value) || identifier(value) {
        return false;
    }
    let mixed = value.split(|c: char| !c.is_alphanumeric()).any(|part| part.chars().any(char::is_alphabetic) && part.bytes().any(|b| b.is_ascii_digit()));
    let marked = marked(value.trim_end_matches(['!', '?']));
    let email = value.split_once('@').is_some_and(|(who, host)| !who.is_empty() && host_like(host));
    (mixed || marked) && !email
}
