//! `pill-dropbox-sign`: Dropbox Sign's REST API (v3) for the built-in
//! Dropbox Sign integration (`dev.pill.dropbox-sign`), on the member's own
//! API key, with no webhook anywhere.
//!
//! - **One address.** Every request goes to `https://api.hellosign.com/v3`
//!   ([`API`]). No flag and no variable moves it, so the key can be sent
//!   nowhere else, and no redirect is followed.
//! - **The key from the environment alone.** `DROPBOX_SIGN_API_KEY`, sent as
//!   HTTP Basic (`<key>:`). It is never a flag, and never printed: an answer
//!   that repeats it has it taken out.
//! - **Levels by subcommand.** Reading (`check`, `account`, `requests`,
//!   `request`, `download`, `templates`, `template`, `template-download`,
//!   `team`) changes nothing; `send`, `send-template`, `remind`, `cancel` and
//!   `update-signer` are Standard's, held by the manifest's
//!   `tier_subcommands`: a Dropbox Sign key has no read-only kind.
//! - **A send is looked at first.** `--dry-run` checks everything a send is
//!   made of and prints the request without calling Dropbox Sign;
//!   `--test-mode` sends one that is not legally binding. Nothing is tried
//!   again by itself, and a send whose answer never came says that it may
//!   have gone through.
//! - **Through the run's own proxy.** Every request goes through
//!   `HTTPS_PROXY` (`CONNECT`) when the node sets one, verified with rustls
//!   (the system's roots, else Mozilla's).
//!
//! Output is JSON on stdout; an error is one line on stderr and a non-zero
//! exit (`2` a usage error, `3` signed out, `4` rate limited, `1` else).

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

/// The variable the API key is in.
const KEY_ENV: &str = "DROPBOX_SIGN_API_KEY";
/// The one host called, and the API on it.
const HOST: &str = "api.hellosign.com";
const API: &str = "https://api.hellosign.com/v3";
/// The longest JSON answer read, and the longest document downloaded.
const ANSWER_MOST: usize = 8 << 20;
const DOWNLOAD_MOST: usize = 50 << 20;
/// The longest file a send attaches, and how many it attaches at most.
const FILE_MOST: u64 = 25 << 20;
const FILES_MOST: usize = 10;
/// How long a connection, or an answer to a small request, may take. A
/// longer body is given [`BYTES_A_SECOND`] on top.
const WAIT: Duration = Duration::from_secs(30);
const BYTES_A_SECOND: usize = 256 << 10;
/// How long a rate limit is said to last when Dropbox Sign does not say.
const LIMITED_SECS: u64 = 60;

/// Every command and how it is called: reading first, then writing.
const COMMANDS: &[(&str, &str)] = &[
    ("check", ""),
    ("account", ""),
    ("requests", "[--page N] [--page-size N] [--query TEXT] [--account-id ID|all]"),
    ("request", "<REQUEST_ID>"),
    ("download", "<REQUEST_ID> --out <NEW_FILE> [--type pdf|zip]"),
    ("templates", "[--page N] [--page-size N] [--query TEXT] [--account-id ID|all]"),
    ("template", "<TEMPLATE_ID>"),
    ("template-download", "<TEMPLATE_ID> --out <NEW_FILE> [--type pdf|zip]"),
    ("team", ""),
    (
        "send",
        "(--file <PATH>... | --file-url <HTTPS_URL>...) --signer <EMAIL>[:<NAME>[:<ORDER>]]... [--cc <EMAIL>]... [--title T] [--subject S] [--message M] [--signing-options-json JSON] [--metadata-json JSON] [--test-mode] [--dry-run]",
    ),
    (
        "send-template",
        "--template <TEMPLATE_ID>... --signer <ROLE>:<EMAIL>:<NAME>... [--cc <ROLE>:<EMAIL>]... [--custom-field <NAME>=<VALUE>]... [--custom-fields-json JSON] [--title T] [--subject S] [--message M] [--metadata-json JSON] [--test-mode] [--dry-run]",
    ),
    ("remind", "<REQUEST_ID> --email <EMAIL> [--name <NAME>]"),
    ("cancel", "<REQUEST_ID>"),
    ("update-signer", "<REQUEST_ID> --signature-id <SIGNATURE_ID> --email <EMAIL> [--name <NAME>]"),
];

fn usage() -> String {
    let mut out = String::from("usage: pill-dropbox-sign <command> [options]\n");
    for (name, takes) in COMMANDS {
        if *name == "check" {
            out.push_str("reading:\n");
        } else if *name == "send" {
            out.push_str("writing (Standard):\n");
        }
        out.push_str(format!("  {name} {takes}").trim_end());
        out.push('\n');
    }
    out.push_str("every command prints JSON; --json is accepted and changes nothing");
    out
}

// --------------------------------------------------------------- arguments

/// Which documents a download is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Request,
    Template,
}

/// A page of a list.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub page: Option<u32>,
    pub page_size: Option<u32>,
    pub query: Option<String>,
    pub account_id: Option<String>,
}

/// A request to send, checked but for its files.
#[derive(Debug, PartialEq)]
pub struct Sending {
    /// The endpoint, under [`API`].
    pub path: &'static str,
    /// The body as JSON, without its files.
    pub body: Value,
    /// Local files to attach: the body is then multipart.
    pub files: Vec<String>,
    pub dry_run: bool,
}

#[derive(Debug, PartialEq)]
pub enum Cmd {
    Check,
    Account,
    Requests(Page),
    Request { id: String },
    Download { of: Of, id: String, out: String, kind: &'static str },
    Templates(Page),
    Template { id: String },
    Team,
    Send(Sending),
    Remind { id: String, email: String, name: Option<String> },
    Cancel { id: String },
    UpdateSigner { id: String, signature: String, email: String, name: Option<String> },
}

/// An id Dropbox Sign gives (a request's, a template's, a signature's): one
/// plain path segment, whatever is typed.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Whether `text` reads as one email address: enough to catch a slip, never
/// a full grammar. Dropbox Sign has the last word.
fn email_ok(text: &str) -> bool {
    let Some((local, domain)) = text.split_once('@') else { return false };
    !local.is_empty()
        && text.len() <= 254
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && !text.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, ',' | ';' | ':' | '<' | '>' | '"' | '(' | ')'))
}

/// A person's name, or a role's: said on one line.
fn name_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.trim() == text && text.chars().count() <= 255 && !text.chars().any(char::is_control)
}

/// An address Dropbox Sign fetches a document from: `https://` to a plain
/// host, with no sign-in in it.
fn file_url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && !host.contains('@') && url.len() <= 2000 && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\')
}

/// `<EMAIL>[:<NAME>[:<ORDER>]]`. The API needs a name: left out, it is the
/// address itself, never a guess at the person's.
fn signer_of(spec: &str) -> Result<(String, String, Option<u32>), String> {
    let (email, rest) = spec.split_once(':').map_or((spec, None), |(email, rest)| (email, Some(rest)));
    if !email_ok(email) {
        return Err("--signer starts with an email address: <EMAIL>[:<NAME>[:<ORDER>]]".into());
    }
    let (name, order) = match rest {
        None => ("", None),
        Some(rest) => match rest.split_once(':') {
            None => (rest, None),
            Some((name, order)) => (name, Some(order.parse::<u32>().ok().filter(|n| *n <= 1000).ok_or("a signer's ORDER is a number from 0 to 1000: <EMAIL>:<NAME>:<ORDER>")?)),
        },
    };
    if order.is_none() && !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
        return Err("a signer's ORDER comes after the name: <EMAIL>:<NAME>:<ORDER>".into());
    }
    let name = if name.is_empty() { email } else { name };
    if !name_ok(name) {
        return Err("a signer's NAME is one line of at most 255 characters".into());
    }
    Ok((email.to_owned(), name.to_owned(), order))
}

/// `<ROLE>:<EMAIL>:<NAME>`. The order people sign in is the template's own:
/// the API takes none here, so one given is refused rather than dropped.
fn template_signer_of(spec: &str) -> Result<(String, String, String), String> {
    let parts: Vec<&str> = spec.split(':').collect();
    let (role, email, name) = match parts.as_slice() {
        [role, email, name] => (*role, *email, *name),
        [_, _, _, order] if !order.is_empty() && order.bytes().all(|b| b.is_ascii_digit()) => {
            return Err("a template keeps its own signing order, and Dropbox Sign takes none with it: leave ORDER out, or change it in the template".into());
        }
        _ => return Err("--signer is <ROLE>:<EMAIL>:<NAME>, the role as the template names it".into()),
    };
    if !name_ok(role) || !email_ok(email) || !name_ok(name) {
        return Err("--signer is <ROLE>:<EMAIL>:<NAME>, the role as the template names it".into());
    }
    Ok((role.to_owned(), email.to_owned(), name.to_owned()))
}

/// `--metadata-json`: what Dropbox Sign keeps with a request, held to its
/// documented limits.
fn metadata_of(text: &str) -> Result<Value, String> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else { return Err("--metadata-json is a JSON object".into()) };
    if map.len() > 10 {
        return Err("--metadata-json holds at most 10 keys".into());
    }
    for (key, value) in &map {
        if key.is_empty() || key.chars().count() > 40 || key.chars().any(|c| c.is_control() || matches!(c, '[' | ']' | '"' | '\\')) {
            return Err("a --metadata-json key is 1 to 40 plain characters".into());
        }
        let fits = match value {
            Value::String(text) => text.chars().count() <= 1000,
            Value::Number(_) | Value::Bool(_) => true,
            _ => false,
        };
        if !fits {
            return Err(format!("--metadata-json {key:?} is text of at most 1000 characters, a number, or true or false"));
        }
    }
    Ok(Value::Object(map))
}

/// `--signing-options-json`: the ways a signer may sign.
fn signing_options_of(text: &str) -> Result<Value, String> {
    const WAYS: [&str; 4] = ["draw", "phone", "type", "upload"];
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else { return Err("--signing-options-json is a JSON object".into()) };
    for (key, value) in &map {
        let fits = match key.as_str() {
            "default_type" => value.as_str().is_some_and(|way| WAYS.contains(&way)),
            "force_advanced_signature_details" => value.is_boolean(),
            way if WAYS.contains(&way) => value.is_boolean(),
            _ => false,
        };
        if !fits {
            return Err("--signing-options-json takes draw, phone, type, upload and force_advanced_signature_details (true or false) and default_type (draw, phone, type or upload)".into());
        }
    }
    match map.get("default_type").and_then(Value::as_str) {
        Some(way) if map.get(way) == Some(&Value::Bool(true)) => Ok(Value::Object(map)),
        _ => Err("--signing-options-json names a default_type that is itself true".into()),
    }
}

/// `--custom-fields-json`: the template's fields, as the API takes them.
fn custom_fields_of(text: &str) -> Result<Vec<Value>, String> {
    let Ok(Value::Array(fields)) = serde_json::from_str::<Value>(text) else { return Err("--custom-fields-json is a JSON array of {name, value}".into()) };
    for field in &fields {
        let fits = field.as_object().is_some_and(|map| {
            map.get("name").and_then(Value::as_str).is_some_and(name_ok)
                && map.iter().all(|(key, value)| match key.as_str() {
                    "name" | "value" | "editor" => value.is_string(),
                    "required" => value.is_boolean(),
                    _ => false,
                })
        });
        if !fits {
            return Err("each of --custom-fields-json is {name, value}, both text, with editor (text) and required (true or false) if needed".into());
        }
    }
    Ok(fields)
}

/// The first text said twice.
fn twice<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = BTreeSet::new();
    texts.into_iter().find(|text| !seen.insert(*text))
}

/// The words after the program's name, read.
pub fn parse_args(args: &[String]) -> Result<Cmd, String> {
    let Some(command) = args.first().map(String::as_str) else { return Err("name a command (--help lists them)".into()) };
    let Some((command, takes)) = COMMANDS.iter().find(|(name, _)| *name == command) else {
        return Err(format!("{command:?} is not a command (--help lists them)"));
    };
    parse_command(command, &args[1..]).map_err(|why| format!("{why} (usage: {})", format!("pill-dropbox-sign {command} {takes}").trim_end()))
}

/// What was typed after a command: its words and its options, in order.
#[derive(Default)]
struct Given<'a> {
    words: Vec<&'a str>,
    options: Vec<(&'a str, &'a str)>,
    test_mode: bool,
    dry_run: bool,
}

impl<'a> Given<'a> {
    fn read(args: &'a [String]) -> Result<Self, String> {
        let mut given = Given::default();
        let mut iter = args.iter().map(String::as_str);
        while let Some(arg) = iter.next() {
            if !arg.starts_with('-') {
                given.words.push(arg);
                continue;
            }
            let (name, inline) = arg.split_once('=').map_or((arg, None), |(name, value)| (name, Some(value)));
            match name {
                "--json" | "--test-mode" | "--dry-run" => {
                    // `--test-mode=false` must never read as a test, nor
                    // `--dry-run=false` as a rehearsal.
                    if inline.is_some() {
                        return Err(format!("{name} takes no value: leave it out to turn it off"));
                    }
                    given.test_mode |= name == "--test-mode";
                    given.dry_run |= name == "--dry-run";
                }
                "--page" | "--page-size" | "--query" | "--account-id" | "--out" | "--type" | "--file" | "--file-url" | "--signer" | "--cc" | "--title" | "--subject" | "--message" | "--signing-options-json" | "--metadata-json" | "--template" | "--custom-field" | "--custom-fields-json" | "--email" | "--name"
                | "--signature-id" => {
                    let value = match inline {
                        Some(value) => value,
                        // Never the next option taken as this one's value:
                        // `--title --test-mode` would send a live request.
                        None => iter.next().filter(|next| !next.starts_with("--")).ok_or_else(|| format!("{name} needs a value ({name}=<value> for one that starts with --)"))?,
                    };
                    if value.is_empty() {
                        return Err(format!("{name} is empty"));
                    }
                    let many = matches!(name, "--file" | "--file-url" | "--signer" | "--cc" | "--template" | "--custom-field");
                    if !many && given.options.iter().any(|(there, _)| *there == name) {
                        return Err(format!("{name} is given twice"));
                    }
                    given.options.push((name, value));
                }
                _ => return Err(format!("{name:?} is not an option")),
            }
        }
        Ok(given)
    }

    /// Only these options, and exactly `words` words.
    fn only(&self, words: usize, options: &[&str]) -> Result<(), String> {
        if let Some((name, _)) = self.options.iter().find(|(name, _)| !options.contains(name)) {
            return Err(format!("{name} is not an option of this command"));
        }
        for (on, name) in [(self.test_mode, "--test-mode"), (self.dry_run, "--dry-run")] {
            if on && !options.contains(&name) {
                return Err(format!("{name} is not an option of this command"));
            }
        }
        if self.words.len() > words {
            return Err(format!("{:?} is one word too many", self.words[words]));
        }
        Ok(())
    }

    fn one(&self, name: &str) -> Option<&'a str> {
        self.options.iter().find(|(there, _)| *there == name).map(|(_, value)| *value)
    }

    fn all(&self, name: &str) -> Vec<&'a str> {
        self.options.iter().filter(|(there, _)| *there == name).map(|(_, value)| *value).collect()
    }

    fn id(&self, what: &str) -> Result<String, String> {
        let id = self.words.first().ok_or_else(|| format!("name the {what}'s id"))?;
        if id_ok(id) { Ok((*id).to_owned()) } else { Err(format!("{id:?} is not a {what}'s id")) }
    }

    fn number(&self, name: &str, most: u32) -> Result<Option<u32>, String> {
        self.one(name).map(|text| text.parse::<u32>().ok().filter(|n| (1..=most).contains(n)).ok_or_else(|| format!("{name} is a number from 1 to {most}"))).transpose()
    }

    /// Text of at most `most` characters; a message alone may have lines.
    fn text(&self, name: &str, most: usize) -> Result<Option<String>, String> {
        let Some(text) = self.one(name) else { return Ok(None) };
        let plain = !text.chars().any(|c| c.is_control() && !(name == "--message" && matches!(c, '\n' | '\r' | '\t')));
        if text.trim().is_empty() || text.chars().count() > most || !plain {
            return Err(format!("{name} is text of at most {most} characters{}", if name == "--message" { "" } else { ", on one line" }));
        }
        Ok(Some(text.to_owned()))
    }

    fn page(&self) -> Result<Page, String> {
        self.only(0, &["--page", "--page-size", "--query", "--account-id"])?;
        let account_id = self.one("--account-id").map(str::to_owned);
        if account_id.as_deref().is_some_and(|id| !id_ok(id)) {
            return Err("--account-id is a team member's account id, or all".into());
        }
        Ok(Page { page: self.number("--page", 1_000_000)?, page_size: self.number("--page-size", 100)?, query: self.text("--query", 1000)?, account_id })
    }

    fn download(&self, of: Of) -> Result<Cmd, String> {
        self.only(1, &["--out", "--type"])?;
        let kind = match self.one("--type") {
            None | Some("pdf") => "pdf",
            Some("zip") => "zip",
            Some(_) => return Err("--type is pdf or zip".into()),
        };
        let out = self.one("--out").ok_or("name the new file to write (--out)")?.to_owned();
        Ok(Cmd::Download { of, id: self.id(if of == Of::Request { "request" } else { "template" })?, out, kind })
    }

    fn email(&self) -> Result<String, String> {
        self.one("--email").filter(|email| email_ok(email)).map(str::to_owned).ok_or_else(|| "give the signer's email address (--email)".into())
    }

    fn name(&self) -> Result<Option<String>, String> {
        match self.one("--name") {
            Some(name) if !name_ok(name) => Err("--name is one line of at most 255 characters".into()),
            name => Ok(name.map(str::to_owned)),
        }
    }

    /// What both kinds of send say: words, metadata, and whether it binds.
    fn common(&self, body: &mut Map<String, Value>) -> Result<(), String> {
        for (option, key, most) in [("--title", "title", 255), ("--subject", "subject", 255), ("--message", "message", 5000)] {
            if let Some(text) = self.text(option, most)? {
                body.insert(key.into(), text.into());
            }
        }
        if let Some(text) = self.one("--metadata-json") {
            body.insert("metadata".into(), metadata_of(text)?);
        }
        body.insert("test_mode".into(), self.test_mode.into());
        Ok(())
    }

    fn send(&self) -> Result<Cmd, String> {
        self.only(0, &["--file", "--file-url", "--signer", "--cc", "--title", "--subject", "--message", "--signing-options-json", "--metadata-json", "--test-mode", "--dry-run"])?;
        let (files, urls) = (self.all("--file"), self.all("--file-url"));
        match (files.len(), urls.len()) {
            (0, 0) => return Err("name what to sign (--file or --file-url)".into()),
            (1.., 1..) => return Err("--file and --file-url do not go together".into()),
            (files, urls) if files.max(urls) > FILES_MOST => return Err(format!("at most {FILES_MOST} documents are sent at once")),
            _ => {}
        }
        if urls.iter().any(|url| !file_url_ok(url)) {
            return Err("--file-url is an https:// address with no sign-in in it".into());
        }
        let signers = self.all("--signer").into_iter().map(signer_of).collect::<Result<Vec<_>, _>>()?;
        if signers.is_empty() {
            return Err("name who signs (--signer)".into());
        }
        // Some in order and some not would leave who signs when to a guess.
        if signers.iter().any(|(_, _, order)| order.is_some()) && signers.iter().any(|(_, _, order)| order.is_none()) {
            return Err("give every signer an ORDER, or none".into());
        }
        let cc = self.all("--cc");
        if cc.iter().any(|email| !email_ok(email)) {
            return Err("--cc is an email address".into());
        }
        let mut body = Map::new();
        if !urls.is_empty() {
            body.insert("file_urls".into(), json!(urls));
        }
        let signers: Vec<Value> = signers
            .into_iter()
            .map(|(email, name, order)| {
                let mut signer = json!({ "email_address": email, "name": name });
                if let Some(order) = order {
                    signer["order"] = order.into();
                }
                signer
            })
            .collect();
        body.insert("signers".into(), signers.into());
        if !cc.is_empty() {
            body.insert("cc_email_addresses".into(), json!(cc));
        }
        if let Some(text) = self.one("--signing-options-json") {
            body.insert("signing_options".into(), signing_options_of(text)?);
        }
        self.common(&mut body)?;
        Ok(Cmd::Send(Sending { path: "/signature_request/send", body: body.into(), files: files.into_iter().map(str::to_owned).collect(), dry_run: self.dry_run }))
    }

    fn send_template(&self) -> Result<Cmd, String> {
        self.only(0, &["--template", "--signer", "--cc", "--custom-field", "--custom-fields-json", "--title", "--subject", "--message", "--metadata-json", "--test-mode", "--dry-run"])?;
        let templates = self.all("--template");
        if templates.is_empty() {
            return Err("name the template (--template)".into());
        }
        if let Some(id) = templates.iter().find(|id| !id_ok(id)) {
            return Err(format!("{id:?} is not a template's id"));
        }
        let signers = self.all("--signer").into_iter().map(template_signer_of).collect::<Result<Vec<_>, _>>()?;
        if signers.is_empty() {
            return Err("name who signs (--signer)".into());
        }
        if let Some(role) = twice(signers.iter().map(|(role, _, _)| role.as_str())) {
            return Err(format!("the role {role:?} is given two signers"));
        }
        let mut ccs: Vec<(&str, &str)> = Vec::new();
        for spec in self.all("--cc") {
            ccs.push(spec.rsplit_once(':').filter(|(role, email)| name_ok(role) && email_ok(email)).ok_or("--cc is <ROLE>:<EMAIL>, the role as the template names it")?);
        }
        if let Some(role) = twice(ccs.iter().map(|(role, _)| *role)) {
            return Err(format!("the copy role {role:?} is given two addresses"));
        }
        let mut fields = self.one("--custom-fields-json").map(custom_fields_of).transpose()?.unwrap_or_default();
        for spec in self.all("--custom-field") {
            let (name, value) = spec.split_once('=').filter(|(name, _)| name_ok(name)).ok_or("--custom-field is <NAME>=<VALUE>")?;
            fields.push(json!({ "name": name, "value": value }));
        }
        if let Some(name) = twice(fields.iter().filter_map(|field| field["name"].as_str())) {
            return Err(format!("the field {name:?} is given twice"));
        }
        let mut body = Map::new();
        body.insert("template_ids".into(), json!(templates));
        body.insert("signers".into(), signers.iter().map(|(role, email, name)| json!({ "role": role, "email_address": email, "name": name })).collect());
        if !ccs.is_empty() {
            body.insert("ccs".into(), ccs.iter().map(|(role, email)| json!({ "role": role, "email_address": email })).collect());
        }
        if !fields.is_empty() {
            body.insert("custom_fields".into(), fields.into());
        }
        self.common(&mut body)?;
        Ok(Cmd::Send(Sending { path: "/signature_request/send_with_template", body: body.into(), files: Vec::new(), dry_run: self.dry_run }))
    }
}

fn parse_command(command: &str, args: &[String]) -> Result<Cmd, String> {
    let given = Given::read(args)?;
    Ok(match command {
        "requests" => Cmd::Requests(given.page()?),
        "templates" => Cmd::Templates(given.page()?),
        "request" => {
            given.only(1, &[])?;
            Cmd::Request { id: given.id("request")? }
        }
        "template" => {
            given.only(1, &[])?;
            Cmd::Template { id: given.id("template")? }
        }
        "cancel" => {
            given.only(1, &[])?;
            Cmd::Cancel { id: given.id("request")? }
        }
        "download" => given.download(Of::Request)?,
        "template-download" => given.download(Of::Template)?,
        "send" => given.send()?,
        "send-template" => given.send_template()?,
        "remind" => {
            given.only(1, &["--email", "--name"])?;
            Cmd::Remind { id: given.id("request")?, email: given.email()?, name: given.name()? }
        }
        "update-signer" => {
            given.only(1, &["--signature-id", "--email", "--name"])?;
            let signature = given.one("--signature-id").filter(|id| id_ok(id)).ok_or("give the signer's signature id (--signature-id): `request` lists them")?.to_owned();
            Cmd::UpdateSigner { id: given.id("request")?, signature, email: given.email()?, name: given.name()? }
        }
        _ => {
            given.only(0, &[])?;
            match command {
                "check" => Cmd::Check,
                "account" => Cmd::Account,
                "team" => Cmd::Team,
                other => return Err(format!("{other:?} is not a command")),
            }
        }
    })
}

// ------------------------------------------------------------------ bodies

/// RFC 4648 base64, padded.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(word >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Query text, percent-encoded.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A list's path with its query.
fn listing(path: &str, page: &Page) -> String {
    let mut query = Vec::new();
    if let Some(n) = page.page {
        query.push(format!("page={n}"));
    }
    if let Some(n) = page.page_size {
        query.push(format!("page_size={n}"));
    }
    if let Some(text) = &page.query {
        query.push(format!("query={}", encoded(text)));
    }
    if let Some(id) = &page.account_id {
        query.push(format!("account_id={id}"));
    }
    if query.is_empty() { path.to_owned() } else { format!("{path}?{}", query.join("&")) }
}

/// A local file to attach: its own name, never the folder it is in.
#[derive(Debug, PartialEq, Eq)]
pub struct Attached {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn attach(path: &str) -> Result<Attached, Fail> {
    let read = |path: &str| -> std::io::Result<Option<Vec<u8>>> {
        // Looked at before it is opened: a pipe would wait for a writer.
        if !std::fs::metadata(path)?.is_file() {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.take(FILE_MOST + 1).read_to_end(&mut bytes)?;
        Ok((!bytes.is_empty() && bytes.len() as u64 <= FILE_MOST).then_some(bytes))
    };
    let bytes = read(path).map_err(|err| Fail::Other(format!("{path}: {err}")))?.ok_or_else(|| Fail::Other(format!("{path} is not a file of 1 byte to {} MB", FILE_MOST >> 20)))?;
    let name = std::path::Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or("document");
    Ok(Attached { name: name.chars().map(|c| if c == '"' || c == '\\' || c.is_control() { '_' } else { c }).collect(), bytes })
}

/// A JSON body as form fields, the way the API names them:
/// `signers[0][email_address]`, `metadata[order]`, `test_mode` `1` or `0`.
pub fn form_fields(body: &Value) -> Vec<(String, String)> {
    fn walk(name: String, value: &Value, out: &mut Vec<(String, String)>) {
        let under = |key: &str| if name.is_empty() { key.to_owned() } else { format!("{name}[{key}]") };
        match value {
            Value::Object(map) => map.iter().for_each(|(key, value)| walk(under(key), value, out)),
            Value::Array(list) => list.iter().enumerate().for_each(|(i, value)| walk(under(&i.to_string()), value, out)),
            Value::Bool(on) => out.push((name, if *on { "1" } else { "0" }.into())),
            Value::String(text) => out.push((name, text.clone())),
            Value::Number(n) => out.push((name, n.to_string())),
            Value::Null => {}
        }
    }
    let mut out = Vec::new();
    walk(String::new(), body, &mut out);
    out
}

/// A multipart body: the fields, then each file under `files[<i>]`.
pub fn multipart(boundary: &str, fields: &[(String, String)], files: &[Attached]) -> Vec<u8> {
    let mut body = Vec::with_capacity(files.iter().map(|file| file.bytes.len() + 256).sum::<usize>() + 4096);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    for (i, file) in files.iter().enumerate() {
        body.extend_from_slice(format!("--{boundary}\r\ncontent-disposition: form-data; name=\"files[{i}]\"; filename=\"{}\"\r\ncontent-type: {}\r\n\r\n", file.name, mime_of(&file.name)).as_bytes());
        body.extend_from_slice(&file.bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref() {
        Some("pdf") => "application/pdf",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("txt") => "text/plain",
        _ => "application/octet-stream",
    }
}

/// A boundary nobody can write into a document beforehand: 128 bits of the
/// system's randomness (what seeds a `HashMap`).
fn boundary() -> String {
    use std::hash::{BuildHasher as _, Hasher as _};
    let word = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("pill-{:016x}{:016x}", word(), word())
}

// ------------------------------------------------------------------ HTTPS

/// What went wrong, and the exit it is.
#[derive(Debug)]
pub enum Fail {
    Usage(String),
    SignedOut(String),
    Limited(String),
    Other(String),
}

impl Fail {
    fn code(&self) -> i32 {
        match self {
            Fail::Usage(_) => 2,
            Fail::SignedOut(_) => 3,
            Fail::Limited(_) => 4,
            Fail::Other(_) => 1,
        }
    }

    fn text(&self) -> &str {
        match self {
            Fail::Usage(text) | Fail::SignedOut(text) | Fail::Limited(text) | Fail::Other(text) => text,
        }
    }
}

/// `text` with the key taken out.
fn unkeyed(text: &str, key: &str) -> String {
    if key.is_empty() { text.to_owned() } else { text.replace(key, "[key]") }
}

/// `text` on one line, with the key taken out and nothing a terminal acts on.
fn one_line(text: &str, key: &str) -> String {
    unkeyed(text, key).chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// The proxy a variable names: `http://host:port`, or `host:port`. Anything
/// else (one that is not even text) is an error, never a way round the proxy.
fn proxy_of(value: &std::ffi::OsStr) -> Result<(String, u16), String> {
    let wrong = || "the proxy set for this run is not http://host:port".to_owned();
    let value = value.to_str().ok_or_else(wrong)?;
    let rest = match value.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return Err(wrong()),
        None => value,
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, port.parse().map_err(|_| wrong())?),
        _ => (authority, 80),
    };
    let host = host.trim_matches(['[', ']']);
    if host.is_empty() { Err(wrong()) } else { Ok((host.to_owned(), port)) }
}

fn proxy() -> Result<Option<(String, u16)>, String> {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"].iter().find_map(|key| std::env::var_os(key).filter(|value| !value.is_empty())).map(|value| proxy_of(&value)).transpose()
}

/// A line to [`HOST`], through the proxy where there is one.
async fn dial(via: Option<(String, u16)>) -> Result<TcpStream, String> {
    let (to, port) = via.clone().unwrap_or_else(|| (HOST.to_owned(), 443));
    let mut stream = tokio::time::timeout(WAIT, TcpStream::connect((to.as_str(), port))).await.map_err(|_| format!("{to}:{port} timed out"))?.map_err(|err| format!("{to}:{port}: {err}"))?;
    if via.is_none() {
        return Ok(stream);
    }
    let reading = async {
        stream.write_all(format!("CONNECT {HOST}:443 HTTP/1.1\r\nhost: {HOST}:443\r\n\r\n").as_bytes()).await.map_err(|err| err.to_string())?;
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).await.map_err(|err| err.to_string())? == 0 || head.len() > 16 << 10 {
                return Err("the proxy closed the line".to_owned());
            }
            head.push(byte[0]);
        }
        Ok(head)
    };
    let head = tokio::time::timeout(WAIT, reading).await.map_err(|_| "the proxy timed out".to_owned())??;
    let first = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_owned();
    if first.split_whitespace().nth(1) != Some("200") {
        return Err(format!("the proxy refused {HOST}:443: {first}"));
    }
    Ok(stream)
}

async fn secured(stream: TcpStream) -> Result<Box<dyn Io>, String> {
    use tokio_rustls::rustls;
    let mut roots = rustls::RootCertStore::empty();
    if roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs).0 == 0 {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|err| err.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(HOST).map_err(|err| format!("TLS to {HOST}: {err}"))?;
    let tls = tokio::time::timeout(WAIT, tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, stream)).await.map_err(|_| format!("TLS to {HOST} timed out"))?.map_err(|err| format!("TLS to {HOST}: {err}"))?;
    Ok(Box::new(tls))
}

/// How [`Sign`] reaches the API. The shipped program has one way.
enum Line {
    Https,
    /// A server of the test's own, on this machine.
    #[cfg(test)]
    Local(std::net::SocketAddr),
}

impl Line {
    async fn open(&self) -> Result<Box<dyn Io>, String> {
        match self {
            Line::Https => secured(dial(proxy()?).await?).await,
            #[cfg(test)]
            Line::Local(addr) => Ok(Box::new(TcpStream::connect(addr).await.map_err(|err| err.to_string())?)),
        }
    }
}

struct Answer {
    status: u16,
    /// `Retry-After`, and `X-Ratelimit-Reset` (a Unix time).
    retry_after: Option<String>,
    reset: Option<String>,
    body: Vec<u8>,
}

struct Sign {
    key: String,
    line: Line,
}

/// How long to wait, from what a `429` says: `Retry-After` in seconds, else
/// until `X-Ratelimit-Reset`, else [`LIMITED_SECS`]; a day at most.
fn wait_secs(retry_after: Option<&str>, reset: Option<&str>, now: u64) -> u64 {
    let said = |text: Option<&str>| text.and_then(|text| text.trim().parse::<u64>().ok());
    said(retry_after).or_else(|| said(reset).and_then(|at| at.checked_sub(now))).unwrap_or(LIMITED_SECS).clamp(1, 86_400)
}

/// A failed write that may have been carried out all the same.
const UNSURE: &str = "It may have gone through: look at `pill-dropbox-sign requests` before sending it again";

impl Sign {
    /// One request, sent once. `path` is under [`API`].
    async fn call(&self, method: &str, path: &str, body: Option<(String, Vec<u8>)>, most: usize) -> Result<Answer, Fail> {
        // Nothing has been sent until here: these failures are plain ones.
        let io = self.line.open().await.map_err(Fail::Other)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake::<_, Full<Bytes>>(TokioIo::new(io)).await.map_err(|err| Fail::Other(err.to_string()))?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut builder = hyper::Request::builder().method(method).uri(format!("/v3{path}")).header("host", HOST).header("authorization", format!("Basic {}", base64(format!("{}:", self.key).as_bytes()))).header("accept", "application/json, application/pdf, application/zip").header("user-agent", "pill-dropbox-sign");
        let bytes = match body {
            Some((kind, bytes)) => {
                builder = builder.header("content-type", kind);
                bytes
            }
            None => Vec::new(),
        };
        if method != "GET" {
            builder = builder.header("content-length", bytes.len());
        }
        let long = |bytes: usize| WAIT + Duration::from_secs((bytes / BYTES_A_SECOND) as u64);
        let up = long(bytes.len());
        let request = builder.body(Full::new(Bytes::from(bytes))).map_err(|err| Fail::Other(err.to_string()))?;
        let unsure = |why: String| Fail::Other(if method == "GET" { why } else { format!("{why}. {UNSURE}") });
        let response = tokio::time::timeout(up, sender.send_request(request)).await.map_err(|_| unsure(format!("{HOST} timed out")))?.map_err(|err| unsure(format!("{HOST}: {err}")))?;
        let header = |name: &str| response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
        let (status, retry_after, reset) = (response.status().as_u16(), header("retry-after"), header("x-ratelimit-reset"));
        let body = tokio::time::timeout(long(most), Limited::new(response.into_body(), most).collect())
            .await
            .map_err(|_| unsure(format!("{HOST} timed out answering")))?
            .map_err(|err| if err.is::<LengthLimitError>() { unsure(format!("the answer is longer than {} MB", most >> 20)) } else { unsure(format!("{HOST}: {err}")) })?
            .to_bytes()
            .to_vec();
        Ok(Answer { status, retry_after, reset, body })
    }

    /// An answer's status read: its JSON, or what went wrong in words.
    fn checked(&self, method: &str, answer: &Answer) -> Result<Value, Fail> {
        let value: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
        let status = answer.status;
        let code: String = value["error"]["error_name"].as_str().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
        let code = if code.is_empty() { status.to_string() } else { code };
        let said: String = one_line(value["error"]["error_msg"].as_str().unwrap_or_default(), &self.key).chars().take(300).collect();
        let said = if said.is_empty() { String::new() } else { format!(": {said}") };
        Err(match status {
            200..=299 => return Ok(value),
            401 => Fail::SignedOut(String::from("Dropbox Sign refused the API key (401 unauthorized): paste a new one in Settings, Integrations")),
            402 => Fail::Other(format!("Dropbox Sign needs a paid API plan for this ({code}){said}. A live request (test_mode=0) needs one; --test-mode sends a test request that is not legally binding")),
            403 => Fail::Other(format!("this Dropbox Sign account may not do that ({code}){said}")),
            404 => Fail::Other(format!("Dropbox Sign has nothing there ({code}){said}")),
            409 => Fail::Other(format!("Dropbox Sign is not ready for that ({code}){said}")),
            410 => Fail::Other(format!("that request was canceled or deleted ({code}){said}")),
            429 => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                Fail::Limited(format!("Dropbox Sign is rate limiting: wait, then retry. 429 Retry-After: {}", wait_secs(answer.retry_after.as_deref(), answer.reset.as_deref(), now)))
            }
            500.. if method != "GET" => Fail::Other(format!("Dropbox Sign answered {status} ({code}){said}. {UNSURE}")),
            _ => Fail::Other(format!("Dropbox Sign answered {status} ({code}){said}")),
        })
    }

    /// [`Self::checked`], for an answer that must be a JSON object: one that
    /// cannot be read is never passed off as a success.
    fn object(&self, method: &str, answer: &Answer) -> Result<Value, Fail> {
        let value = self.checked(method, answer)?;
        if value.is_object() {
            return Ok(value);
        }
        let why = format!("Dropbox Sign answered {} with something that is not JSON", answer.status);
        Err(Fail::Other(if method == "GET" { why } else { format!("{why}. {UNSURE}") }))
    }

    async fn get(&self, path: &str) -> Result<Value, Fail> {
        self.object("GET", &self.call("GET", path, None, ANSWER_MOST).await?)
    }

    async fn post(&self, path: &str, body: Option<(String, Vec<u8>)>) -> Result<Value, Fail> {
        self.object("POST", &self.call("POST", path, body, ANSWER_MOST).await?)
    }

    async fn download(&self, of: Of, id: &str, out: &str, kind: &str) -> Result<Value, Fail> {
        // Said before anything is fetched; `create_new` holds it below.
        if std::fs::symlink_metadata(out).is_ok() {
            return Err(Fail::Other(format!("{out} is already there: name a new file")));
        }
        let what = if of == Of::Request { "signature_request" } else { "template" };
        let answer = self.call("GET", &format!("/{what}/files/{id}?file_type={kind}"), None, DOWNLOAD_MOST).await?;
        if answer.status == 409 {
            return Err(Fail::Other("Dropbox Sign is still preparing these files (409): ask again in a minute".into()));
        }
        self.checked("GET", &answer)?;
        if answer.body.is_empty() {
            return Err(Fail::Other("Dropbox Sign answered with an empty file: nothing was written".into()));
        }
        save(out, &answer.body)?;
        Ok(json!({ "id": id, "path": out, "type": kind, "bytes": answer.body.len() }))
    }
}

/// A new file, never one already there; one cut short is taken away again.
fn save(out: &str, bytes: &[u8]) -> Result<(), Fail> {
    let said = |err: std::io::Error| Fail::Other(format!("{out}: {err}"));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(out).map_err(said)?;
    file.write_all(bytes).and_then(|()| file.flush()).map_err(|err| {
        let _ = std::fs::remove_file(out);
        said(err)
    })
}

fn json_body(value: &Value) -> Option<(String, Vec<u8>)> {
    Some(("application/json".into(), value.to_string().into_bytes()))
}

/// The account `check` prints: who it is and what is left, no more.
fn account_brief(answer: &Value) -> Result<Value, Fail> {
    let account = &answer["account"];
    if !account["account_id"].is_string() {
        return Err(Fail::Other("Dropbox Sign answered with no account: the API key could not be checked".into()));
    }
    Ok(json!({
        "account_id": account["account_id"],
        "email_address": account["email_address"],
        "is_paid_hs": account["is_paid_hs"],
        "is_paid_hf": account["is_paid_hf"],
        "quotas": account["quotas"],
    }))
}

/// What `--dry-run` prints: the request as it would be sent, each file by its
/// name and size, and whether it would bind. The key is no part of it.
fn preview(sending: &Sending, files: &[Attached]) -> Value {
    let mut request = sending.body.clone();
    if !files.is_empty() {
        request["files"] = files.iter().map(|file| json!({ "name": file.name, "bytes": file.bytes.len() })).collect();
    }
    json!({
        "dry_run": true,
        "sent": false,
        "legally_binding": sending.body["test_mode"] != json!(true),
        "call": format!("POST {API}{}", sending.path),
        "content_type": if files.is_empty() { "application/json" } else { "multipart/form-data" },
        "request": request,
    })
}

async fn run(cmd: Cmd, sign: &Sign) -> Result<Value, Fail> {
    match cmd {
        Cmd::Check => account_brief(&sign.get("/account").await?),
        Cmd::Account => sign.get("/account").await,
        Cmd::Requests(page) => sign.get(&listing("/signature_request/list", &page)).await,
        Cmd::Request { id } => sign.get(&format!("/signature_request/{id}")).await,
        Cmd::Download { of, id, out, kind } => sign.download(of, &id, &out, kind).await,
        Cmd::Templates(page) => sign.get(&listing("/template/list", &page)).await,
        Cmd::Template { id } => sign.get(&format!("/template/{id}")).await,
        Cmd::Team => {
            let answer = sign.call("GET", "/team", None, ANSWER_MOST).await?;
            if answer.status == 404 {
                return Err(Fail::Other("this Dropbox Sign account is in no team (404)".into()));
            }
            sign.object("GET", &answer)
        }
        Cmd::Send(sending) => {
            let files = sending.files.iter().map(|path| attach(path)).collect::<Result<Vec<_>, _>>()?;
            if sending.dry_run {
                return Ok(preview(&sending, &files));
            }
            let body = if files.is_empty() {
                json_body(&sending.body)
            } else {
                let boundary = boundary();
                Some((format!("multipart/form-data; boundary={boundary}"), multipart(&boundary, &form_fields(&sending.body), &files)))
            };
            sign.post(sending.path, body).await
        }
        Cmd::Remind { id, email, name } => {
            let mut body = json!({ "email_address": email });
            if let Some(name) = name {
                body["name"] = name.into();
            }
            sign.post(&format!("/signature_request/remind/{id}"), json_body(&body)).await
        }
        Cmd::Cancel { id } => {
            // An empty `200`: queued, not yet canceled.
            sign.checked("POST", &sign.call("POST", &format!("/signature_request/cancel/{id}"), None, ANSWER_MOST).await?)?;
            Ok(json!({ "cancel_requested": true, "signature_request_id": id, "note": "Dropbox Sign has queued this and has not confirmed it: look at the request again in a few minutes" }))
        }
        Cmd::UpdateSigner { id, signature, email, name } => {
            let mut body = json!({ "signature_id": signature, "email_address": email });
            if let Some(name) = name {
                body["name"] = name.into();
            }
            sign.post(&format!("/signature_request/update/{id}"), json_body(&body)).await
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") || args.first().is_some_and(|arg| arg == "help") {
        println!("{}", usage());
        return;
    }
    let key = std::env::var(KEY_ENV).unwrap_or_default().trim().to_owned();
    let code = match go(&args, &key) {
        Ok(value) => {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{}", unkeyed(&serde_json::to_string_pretty(&value).unwrap_or_default(), &key));
            0
        }
        Err(fail) => {
            eprintln!("pill-dropbox-sign: {}", one_line(fail.text(), &key));
            fail.code()
        }
    };
    std::process::exit(code);
}

fn go(args: &[String], key: &str) -> Result<Value, Fail> {
    let cmd = parse_args(args).map_err(Fail::Usage)?;
    // A rehearsal calls nothing, so it needs no key.
    if !matches!(&cmd, Cmd::Send(sending) if sending.dry_run) {
        if key.is_empty() {
            return Err(Fail::SignedOut(format!("{KEY_ENV} is not set: add your Dropbox Sign API key in Settings, Integrations")));
        }
        if !key.bytes().all(|b| b.is_ascii_graphic() && b != b':') {
            return Err(Fail::SignedOut(format!("{KEY_ENV} is not an API key: paste it again in Settings, Integrations")));
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|err| Fail::Other(err.to_string()))?;
    runtime.block_on(run(cmd, &Sign { key: key.to_owned(), line: Line::Https }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tokio::net::TcpListener;

    const KEY: &str = "0123456789abcdefTESTKEY";
    const ID: &str = "fa5c8a0b0f492d768749333ad6fcc214c111e967";

    fn a(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn cmd(words: &[&str]) -> Cmd {
        parse_args(&a(words)).unwrap_or_else(|why| panic!("{words:?}: {why}"))
    }

    fn wrong(words: &[&str]) -> String {
        match parse_args(&a(words)) {
            Err(why) => why,
            Ok(cmd) => panic!("{words:?} is read as {cmd:?}"),
        }
    }

    /// `words`, then `more`.
    fn plus<'a>(words: &[&'a str], more: &[&'a str]) -> Vec<&'a str> {
        [words, more].concat()
    }

    fn sending(words: &[&str]) -> Sending {
        match cmd(words) {
            Cmd::Send(sending) => sending,
            other => panic!("{other:?}"),
        }
    }

    /// A folder of the test's own, gone after.
    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Dir {
            let dir = std::env::temp_dir().join(boundary());
            std::fs::create_dir(&dir).unwrap();
            Dir(dir)
        }

        fn at(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_owned()
        }

        fn file(&self, name: &str, bytes: &[u8]) -> String {
            std::fs::write(self.0.join(name), bytes).unwrap();
            self.at(name)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Reads one HTTP request whole: its head, then its body.
    async fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let head = String::from_utf8(head).unwrap();
        let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.unwrap();
        (head, body)
    }

    /// Runs `words` against a server that gives `answer`: what it printed,
    /// and what it asked.
    async fn asked(words: &[&str], answer: Vec<u8>) -> (Result<Value, Fail>, String, Vec<u8>) {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sign = Sign { key: KEY.into(), line: Line::Local(server.local_addr().unwrap()) };
        let serving = async {
            let (mut stream, _) = server.accept().await.unwrap();
            let asked = read_request(&mut stream).await;
            stream.write_all(&answer).await.unwrap();
            stream.shutdown().await.unwrap();
            asked
        };
        let (said, (head, body)) = tokio::join!(run(cmd(words), &sign), serving);
        (said, head, body)
    }

    fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n{headers}\r\n", body.len()).into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn error(status: &str, headers: &str, name: &str, msg: &str) -> Vec<u8> {
        http(status, headers, json!({ "error": { "error_name": name, "error_msg": msg } }).to_string().as_bytes())
    }

    #[test]
    fn base64_is_rfc_4648s() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(plain.as_bytes()), coded, "{plain:?}");
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn an_id_is_one_plain_path_segment() {
        assert!(id_ok(ID) && id_ok("a_b-C9") && id_ok("all"));
        for bad in ["", ".", "..", "../x", "a/b", "a?b", "a#b", "a%2Fb", "a.b", "a b", "a\nb", "é", &"a".repeat(201)] {
            assert!(!id_ok(bad), "{bad:?}");
            for command in ["request", "template", "cancel"] {
                assert!(parse_args(&a(&[command, bad])).is_err(), "{command} {bad:?}");
            }
        }
        assert!(wrong(&["update-signer", ID, "--signature-id", "../x", "--email", "jo@example.com"]).contains("--signature-id"));
        assert!(wrong(&["send-template", "--template", "a/b", "--signer", "Client:jo@example.com:Jo"]).contains("not a template's id"));
    }

    #[test]
    fn its_words_are_read_strictly() {
        assert_eq!(cmd(&["check", "--json"]), Cmd::Check);
        assert_eq!(cmd(&["requests"]), Cmd::Requests(Page::default()));
        assert_eq!(cmd(&["templates", "--page=2", "--page-size", "100", "--query", "title:NDA", "--account-id", "all"]), Cmd::Templates(Page { page: Some(2), page_size: Some(100), query: Some("title:NDA".into()), account_id: Some("all".into()) }));
        assert_eq!(cmd(&["download", ID, "--out", "nda.pdf"]), Cmd::Download { of: Of::Request, id: ID.into(), out: "nda.pdf".into(), kind: "pdf" });
        assert_eq!(cmd(&["template-download", ID, "--type", "zip", "--out", "t.zip"]), Cmd::Download { of: Of::Template, id: ID.into(), out: "t.zip".into(), kind: "zip" });
        assert_eq!(cmd(&["remind", ID, "--email", "jo@example.com"]), Cmd::Remind { id: ID.into(), email: "jo@example.com".into(), name: None });
        for bad in [
            &[][..],
            &["watch"],
            &["remove", ID],
            &["request"],
            &["request", ID, "extra"],
            &["request", ID, "--page", "1"],
            &["requests", "--page", "0"],
            &["requests", "--page-size", "101"],
            &["requests", "--page", "1", "--page", "2"],
            &["requests", "--account-id", "a/b"],
            &["requests", "--query"],
            &["requests", "--query="],
            &["check", "--api-key", "x"],
            &["check", "--api-url", "https://example.com"],
            &["check", "-v"],
            &["check", "--dry-run"],
            &["cancel", ID, "--test-mode"],
            &["download", ID],
            &["download", ID, "--out", "x", "--type", "docx"],
            &["remind", ID],
            &["remind", ID, "--email", "jo"],
            &["update-signer", ID, "--email", "jo@example.com"],
        ] {
            wrong(bad);
        }
        // A usage error says how that one command is called, on one line.
        let why = wrong(&["request"]);
        assert!(why.ends_with("(usage: pill-dropbox-sign request <REQUEST_ID>)") && !why.contains('\n'), "{why}");
        assert!(COMMANDS.iter().all(|(name, _)| usage().contains(&format!("  {name}"))));
    }

    #[test]
    fn a_switch_is_never_lost_or_turned_on_by_its_value() {
        let live = ["send", "--file-url", "https://example.com/a.pdf", "--signer", "jo@example.com:Jo"];
        assert_eq!(sending(&live).body["test_mode"], json!(false), "live unless asked");
        assert_eq!(sending(&plus(&live, &["--test-mode"])).body["test_mode"], json!(true));
        assert!(!sending(&live).dry_run && sending(&plus(&live, &["--dry-run"])).dry_run);
        assert!(wrong(&plus(&live, &["--test-mode=false"])).contains("takes no value"));
        assert!(wrong(&plus(&live, &["--dry-run=0"])).contains("takes no value"));
        assert!(wrong(&plus(&live, &["--title", "--test-mode"])).contains("--title needs a value"), "the switch is not eaten as a title");
        assert_eq!(sending(&plus(&live, &["--title=--draft--"])).body["title"], "--draft--");
    }

    #[test]
    fn signers_are_read_with_their_names_and_order() {
        assert_eq!(signer_of("jo@example.com"), Ok(("jo@example.com".into(), "jo@example.com".into(), None)), "the address, never a guessed name");
        assert_eq!(signer_of("jo@example.com:Jo Doe"), Ok(("jo@example.com".into(), "Jo Doe".into(), None)));
        assert_eq!(signer_of("jo@example.com:Jo Doe:0"), Ok(("jo@example.com".into(), "Jo Doe".into(), Some(0))));
        assert_eq!(signer_of("jo@example.com::2"), Ok(("jo@example.com".into(), "jo@example.com".into(), Some(2))));
        for bad in ["", "Jo", "Jo:jo@example.com", "jo@example.com:Jo:first", "jo@example.com:Jo:1:2", "jo@example.com:2", "jo@example", "jo@@example.com", "a@example.com,b@example.com", "jo@example.com:Jo\nDoe"] {
            assert!(signer_of(bad).is_err(), "{bad:?}");
        }
        let both = ["send", "--file-url", "https://example.com/a.pdf", "--signer", "a@example.com:A:0", "--signer"];
        assert_eq!(sending(&plus(&both, &["b@example.com:B:1"])).body["signers"], json!([{ "email_address": "a@example.com", "name": "A", "order": 0 }, { "email_address": "b@example.com", "name": "B", "order": 1 }]));
        assert!(wrong(&plus(&both, &["b@example.com:B"])).contains("every signer an ORDER"));

        assert_eq!(template_signer_of("Client:jo@example.com:Jo Doe"), Ok(("Client".into(), "jo@example.com".into(), "Jo Doe".into())));
        assert!(template_signer_of("Client:jo@example.com:Jo:1").unwrap_err().contains("its own signing order"), "refused, never dropped");
        for bad in ["jo@example.com:Jo", "Client:jo@example.com", "Client:Jo:jo@example.com", ":jo@example.com:Jo", "Client:jo@example.com:"] {
            assert!(template_signer_of(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_send_is_checked_before_it_is_made() {
        let signed = ["send", "--signer", "jo@example.com:Jo"];
        assert!(wrong(&plus(&signed, &[])).contains("name what to sign"));
        assert!(wrong(&plus(&signed, &["--file", "a.pdf", "--file-url", "https://example.com/a.pdf"])).contains("do not go together"));
        assert!(wrong(&["send", "--file", "a.pdf"]).contains("name who signs"));
        let many: Vec<&str> = (0..11).flat_map(|_| ["--file", "a.pdf"]).collect();
        assert!(wrong(&plus(&signed, &many)).contains("at most 10"));
        for url in ["http://example.com/a.pdf", "file:///etc/passwd", "https://", "https:///a", "https://user:pw@example.com/a", "https://example.com/a b", "ftp://example.com/a"] {
            assert!(wrong(&plus(&signed, &["--file-url", url])).contains("--file-url is an https://"), "{url}");
        }
        let ok = plus(&signed, &["--file-url", "https://example.com/a.pdf"]);
        for (option, value) in [("--cc", "nobody"), ("--title", &*"x".repeat(256)), ("--subject", "two\nlines"), ("--message", &*"x".repeat(5001)), ("--metadata-json", "[]"), ("--metadata-json", r#"{"a":{"b":1}}"#), ("--metadata-json", r#"{"a]":1}"#), ("--signing-options-json", r#"{"draw":true}"#), ("--signing-options-json", r#"{"draw":false,"default_type":"draw"}"#), ("--signing-options-json", r#"{"draw":true,"default_type":"draw","callback_url":"x"}"#)] {
            wrong(&plus(&ok, &[option, value]));
        }
        let eleven = Value::from((0..11).map(|i| (i.to_string(), json!(i))).collect::<Map<_, _>>()).to_string();
        assert!(wrong(&plus(&ok, &["--metadata-json", &eleven])).contains("at most 10 keys"));
        // Nothing takes a webhook's address.
        assert!(wrong(&plus(&ok, &["--callback-url", "https://example.com"])).contains("is not an option"));
    }

    #[test]
    fn a_template_send_is_the_api_s_json() {
        let sending = sending(&[
            "send-template", "--template", "t1", "--template", "t2", "--signer", "Client:jo@example.com:Jo", "--signer", "Witness:al@example.com:Al", "--cc", "Accounting:books@example.com", "--custom-field", "Cost=$20,000 = net", "--custom-fields-json", r#"[{"name":"Paid","value":"true","editor":"Client","required":true}]"#, "--title", "Order", "--message", "Hi,\nplease sign.", "--metadata-json", r#"{"order":12}"#,
            "--test-mode",
        ]);
        assert_eq!((sending.path, sending.files.len()), ("/signature_request/send_with_template", 0));
        assert_eq!(
            sending.body,
            json!({
                "template_ids": ["t1", "t2"],
                "signers": [{ "role": "Client", "email_address": "jo@example.com", "name": "Jo" }, { "role": "Witness", "email_address": "al@example.com", "name": "Al" }],
                "ccs": [{ "role": "Accounting", "email_address": "books@example.com" }],
                "custom_fields": [{ "name": "Paid", "value": "true", "editor": "Client", "required": true }, { "name": "Cost", "value": "$20,000 = net" }],
                "title": "Order",
                "message": "Hi,\nplease sign.",
                "metadata": { "order": 12 },
                "test_mode": true,
            })
        );
        let base = ["send-template", "--template", "t1", "--signer", "Client:jo@example.com:Jo"];
        for (more, why) in [
            (&["--signer", "Client:al@example.com:Al"][..], "two signers"),
            (&["--cc", "books@example.com"], "--cc is <ROLE>:<EMAIL>"),
            (&["--cc", "A:x@example.com", "--cc", "A:y@example.com"], "two addresses"),
            (&["--custom-field", "Cost"], "<NAME>=<VALUE>"),
            (&["--custom-field", "Cost=1", "--custom-field", "Cost=2"], "given twice"),
            (&["--custom-fields-json", r#"[{"value":"x"}]"#], "{name, value}"),
            (&["--file", "a.pdf"], "is not an option of this command"),
        ] {
            assert!(wrong(&plus(&base, more)).contains(why), "{more:?}");
        }
    }

    #[test]
    fn a_form_names_its_fields_as_the_api_does() {
        let body = json!({ "signers": [{ "email_address": "jo@example.com", "order": 0 }], "cc_email_addresses": ["al@example.com"], "metadata": { "id": 7 }, "signing_options": { "draw": true, "phone": false }, "test_mode": false });
        let mut fields = form_fields(&body);
        fields.sort();
        let want = [("cc_email_addresses[0]", "al@example.com"), ("metadata[id]", "7"), ("signers[0][email_address]", "jo@example.com"), ("signers[0][order]", "0"), ("signing_options[draw]", "1"), ("signing_options[phone]", "0"), ("test_mode", "0")];
        assert_eq!(fields, want.map(|(name, value)| (name.to_owned(), value.to_owned())));
        let form = multipart("b0", &[("title".into(), "NDA".into())], &[Attached { name: "nda.pdf".into(), bytes: b"%PDF".to_vec() }]);
        assert_eq!(String::from_utf8(form).unwrap(), "--b0\r\ncontent-disposition: form-data; name=\"title\"\r\n\r\nNDA\r\n--b0\r\ncontent-disposition: form-data; name=\"files[0]\"; filename=\"nda.pdf\"\r\ncontent-type: application/pdf\r\n\r\n%PDF\r\n--b0--\r\n");
        assert_ne!(boundary(), boundary());
    }

    #[test]
    fn a_file_is_attached_by_its_own_name_within_its_limit() {
        let dir = Dir::new();
        assert_eq!(attach(&dir.file("a \"b\".pdf", b"%PDF")).unwrap(), Attached { name: "a _b_.pdf".into(), bytes: b"%PDF".to_vec() });
        assert!(attach(&dir.at("missing.pdf")).is_err() && attach(&dir.file("empty.pdf", b"")).is_err() && attach(dir.0.to_str().unwrap()).is_err());
        let big = std::fs::File::create(dir.at("big.pdf")).unwrap();
        big.set_len(FILE_MOST + 1).unwrap();
        assert!(attach(&dir.at("big.pdf")).unwrap_err().text().contains("25 MB"));
    }

    #[test]
    fn a_dry_run_shows_the_request_and_needs_no_key() {
        let dir = Dir::new();
        let file = dir.file("nda.pdf", b"%PDF-1.7");
        let shown = go(&a(&["send", "--file", &file, "--signer", "jo@example.com:Jo", "--title", "NDA", "--dry-run"]), "").unwrap();
        assert_eq!(
            shown,
            json!({
                "dry_run": true,
                "sent": false,
                "legally_binding": true,
                "call": "POST https://api.hellosign.com/v3/signature_request/send",
                "content_type": "multipart/form-data",
                "request": { "signers": [{ "email_address": "jo@example.com", "name": "Jo" }], "title": "NDA", "test_mode": false, "files": [{ "name": "nda.pdf", "bytes": 8 }] },
            })
        );
        let shown = go(&a(&["send-template", "--template", "t1", "--signer", "Client:jo@example.com:Jo", "--test-mode", "--dry-run"]), KEY).unwrap();
        assert_eq!((&shown["legally_binding"], &shown["content_type"]), (&json!(false), &json!("application/json")));
        assert!(!shown.to_string().contains(KEY));
        // A file that cannot be sent fails the rehearsal too.
        assert!(go(&a(&["send", "--file", &dir.at("missing.pdf"), "--signer", "jo@example.com", "--dry-run"]), "").is_err());
        // Anything else is signed in first.
        for key in ["", "two words", "a:b", "line\nbreak"] {
            assert_eq!(go(&a(&["check"]), key).unwrap_err().code(), 3, "{key:?}");
        }
        assert_eq!(go(&a(&["nope"]), KEY).unwrap_err().code(), 2);
    }

    #[tokio::test]
    async fn a_check_sends_the_key_as_basic_and_prints_the_account_alone() {
        let account = json!({ "account": { "account_id": "acc1", "email_address": "jo@example.com", "is_paid_hs": true, "is_paid_hf": false, "quotas": { "api_signature_requests_left": 5 }, "callback_url": "https://example.com/hook", "role_code": "a" } });
        let (said, head, _) = asked(&["check"], http("200 OK", "", account.to_string().as_bytes())).await;
        assert_eq!(said.unwrap(), json!({ "account_id": "acc1", "email_address": "jo@example.com", "is_paid_hs": true, "is_paid_hf": false, "quotas": { "api_signature_requests_left": 5 } }));
        assert!(head.starts_with("GET /v3/account HTTP/1.1\r\n") && head.contains("host: api.hellosign.com\r\n"), "{head}");
        assert!(head.contains(&format!("authorization: Basic {}\r\n", base64(format!("{KEY}:").as_bytes()))), "{head}");
    }

    #[tokio::test]
    async fn lists_and_mutations_ask_the_documented_paths() {
        for (words, line, body) in [
            (&["requests", "--page", "2", "--page-size", "5", "--query", "title:NDA & co", "--account-id", "all"][..], "GET /v3/signature_request/list?page=2&page_size=5&query=title%3ANDA%20%26%20co&account_id=all", Value::Null),
            (&["templates"], "GET /v3/template/list", Value::Null),
            (&["request", ID], "GET /v3/signature_request/fa5c8a0b0f492d768749333ad6fcc214c111e967", Value::Null),
            (&["team"], "GET /v3/team", Value::Null),
            (&["remind", ID, "--email", "jo@example.com", "--name", "Jo"], "POST /v3/signature_request/remind/fa5c8a0b0f492d768749333ad6fcc214c111e967", json!({ "email_address": "jo@example.com", "name": "Jo" })),
            (&["update-signer", ID, "--signature-id", "s1", "--email", "jo@example.com"], "POST /v3/signature_request/update/fa5c8a0b0f492d768749333ad6fcc214c111e967", json!({ "signature_id": "s1", "email_address": "jo@example.com" })),
        ] {
            let (said, head, sent) = asked(words, http("200 OK", "", b"{\"ok\":1}")).await;
            assert_eq!(said.unwrap(), json!({ "ok": 1 }), "{words:?}");
            assert_eq!(head.lines().next().unwrap(), format!("{line} HTTP/1.1"));
            assert_eq!(serde_json::from_slice::<Value>(&sent).unwrap_or(Value::Null), body, "{words:?}");
        }
        let (said, head, sent) = asked(&["cancel", ID], http("200 OK", "", b"")).await;
        assert_eq!(said.unwrap()["cancel_requested"], true);
        assert!(head.starts_with(&format!("POST /v3/signature_request/cancel/{ID} HTTP/1.1")) && head.contains("content-length: 0") && sent.is_empty(), "{head}");
    }

    #[tokio::test]
    async fn a_send_goes_as_a_form_with_files_and_as_json_without() {
        let dir = Dir::new();
        let file = dir.file("nda.pdf", b"%PDF-1.7");
        let (said, head, body) = asked(&["send", "--file", &file, "--signer", "jo@example.com:Jo:0", "--test-mode"], http("200 OK", "", b"{\"signature_request\":{}}")).await;
        said.unwrap();
        let body = String::from_utf8(body).unwrap();
        assert!(head.starts_with("POST /v3/signature_request/send HTTP/1.1") && head.contains("content-type: multipart/form-data; boundary=pill-"), "{head}");
        for part in ["name=\"files[0]\"; filename=\"nda.pdf\"", "name=\"signers[0][order]\"\r\n\r\n0\r\n", "name=\"test_mode\"\r\n\r\n1\r\n", "%PDF-1.7"] {
            assert!(body.contains(part), "{part}: {body}");
        }
        assert!(!body.contains(dir.0.to_str().unwrap()), "the folder stays here");
        let (said, head, body) = asked(&["send", "--file-url", "https://example.com/a.pdf", "--signer", "jo@example.com:Jo"], http("200 OK", "", b"{}")).await;
        said.unwrap();
        assert!(head.contains("content-type: application/json"));
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({ "file_urls": ["https://example.com/a.pdf"], "signers": [{ "email_address": "jo@example.com", "name": "Jo" }], "test_mode": false }));
    }

    #[tokio::test]
    async fn refusals_say_what_to_do_and_never_the_key() {
        let live = ["send", "--file-url", "https://example.com/a.pdf", "--signer", "jo@example.com:Jo"];
        for (words, answer, exit, says) in [
            (&["check"][..], error("401 Unauthorized", "", "unauthorized", &format!("Unauthorized api key {KEY}")), 3, &["refused the API key", "unauthorized"][..]),
            (&live, error("402 Payment Required", "", "payment_required", "Upgrade"), 1, &["paid API plan", "test_mode=0", "--test-mode", "Upgrade"]),
            (&["request", ID], error("400 Bad Request", "", "bad_request", &format!("no\n{KEY}\u{1b}[31m")), 1, &["answered 400 (bad_request): no [key]"]),
            (&["request", ID], error("404 Not Found", "", "not_found", "Not found"), 1, &["nothing there"]),
            (&["request", ID], error("410 Gone", "", "deleted", ""), 1, &["canceled or deleted"]),
            (&["team"], error("404 Not Found", "", "not_found", ""), 1, &["in no team"]),
            (&["account"], error("429 Too Many Requests", "retry-after: 17\r\n", "exceeded_rate", ""), 4, &["429 Retry-After: 17"]),
            (&["account"], error("429 Too Many Requests", "", "exceeded_rate", ""), 4, &["429 Retry-After: 60"]),
            (&["account"], http("302 Found", "location: https://evil.example/\r\n", b""), 1, &["answered 302"]),
            (&live, error("500 Internal Server Error", "", "unknown", ""), 1, &["answered 500", "may have gone through"]),
        ] {
            let (said, _, _) = asked(words, answer).await;
            let fail = said.unwrap_err();
            assert_eq!(fail.code(), exit, "{words:?}: {}", fail.text());
            for part in says {
                assert!(fail.text().contains(part), "{words:?}: {part:?} in {}", fail.text());
            }
            assert!(!fail.text().contains(KEY) && !fail.text().contains(['\n', '\u{1b}']), "{}", fail.text());
        }
        assert_eq!(one_line("a\r\nb\u{202E}c", ""), "a b c");
    }

    #[tokio::test]
    async fn a_send_cut_off_says_it_may_have_gone_through_and_a_read_does_not() {
        let live = ["send", "--file-url", "https://example.com/a.pdf", "--signer", "jo@example.com:Jo"];
        for (words, unsure) in [(&live[..], true), (&["check"], false)] {
            let (said, _, _) = asked(words, Vec::new()).await;
            assert_eq!(said.unwrap_err().text().contains(UNSURE), unsure, "{words:?}");
        }
    }

    #[tokio::test]
    async fn an_answer_that_cannot_be_read_is_no_success() {
        let live = ["send", "--file-url", "https://example.com/a.pdf", "--signer", "jo@example.com:Jo"];
        for body in [&b"<html>ok</html>"[..], b"", b"[]", b"null"] {
            for (words, unsure) in [(&live[..], true), (&["send-template", "--template", "t1", "--signer", "Client:jo@example.com:Jo"], true), (&["remind", ID, "--email", "jo@example.com"], true), (&["check"], false), (&["team"], false)] {
                let (said, _, _) = asked(words, http("200 OK", "", body)).await;
                let fail = said.unwrap_err();
                assert_eq!((fail.code(), fail.text().contains(UNSURE)), (1, unsure), "{words:?} {body:?}: {}", fail.text());
            }
        }
        for body in [&b"{}"[..], b"{\"account\":{}}"] {
            let (said, _, _) = asked(&["check"], http("200 OK", "", body)).await;
            assert!(said.unwrap_err().text().contains("could not be checked"), "never an account of nulls");
        }
        assert_eq!(unkeyed(&format!("{{\"note\":\"{KEY}\"}}"), KEY), "{\"note\":\"[key]\"}");
    }

    #[test]
    fn a_rate_limit_is_as_long_as_it_says() {
        assert_eq!(wait_secs(Some("17"), Some("2000"), 1000), 17);
        assert_eq!(wait_secs(None, Some("1090"), 1000), 90);
        assert_eq!(wait_secs(Some("Wed, 23 Dec 2026 12:00:00 GMT"), Some("900"), 1000), LIMITED_SECS, "one already past, or unread");
        assert_eq!((wait_secs(Some("0"), None, 0), wait_secs(Some("999999"), None, 0)), (1, 86_400));
    }

    #[tokio::test]
    async fn a_download_writes_a_new_file_and_never_over_one() {
        let dir = Dir::new();
        let out = dir.at("signed.pdf");
        let (said, head, _) = asked(&["download", ID, "--out", &out], http("200 OK", "content-type: application/pdf\r\n", b"%PDF-1.7 signed")).await;
        assert_eq!(said.unwrap(), json!({ "id": ID, "path": out, "type": "pdf", "bytes": 15 }));
        assert!(head.starts_with(&format!("GET /v3/signature_request/files/{ID}?file_type=pdf HTTP/1.1")), "{head}");
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 signed");
        // There already: refused before Dropbox Sign is asked (nothing listens here).
        let nobody = Sign { key: KEY.into(), line: Line::Local("127.0.0.1:1".parse().unwrap()) };
        let fail = run(cmd(&["download", ID, "--out", &out]), &nobody).await.unwrap_err();
        assert!(fail.text().contains("already there"), "{}", fail.text());
        assert!(save(&out, b"other").is_err(), "and held by create_new");
        assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 signed");

        // Not ready, refused or empty: no file is left.
        let later = dir.at("later.zip");
        for (answer, says) in [(error("409 Conflict", "", "conflict", ""), "still preparing"), (error("404 Not Found", "", "not_found", ""), "nothing there"), (http("200 OK", "", b""), "empty file")] {
            let (said, head, _) = asked(&["template-download", ID, "--type", "zip", "--out", &later], answer).await;
            assert!(said.unwrap_err().text().contains(says), "{says}");
            assert!(head.starts_with(&format!("GET /v3/template/files/{ID}?file_type=zip ")), "{head}");
            assert!(!std::path::Path::new(&later).exists(), "{says}");
        }
        let long = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", DOWNLOAD_MOST + 1).into_bytes();
        let (said, _, _) = asked(&["download", ID, "--out", &later], long).await;
        assert!(said.is_err() && !std::path::Path::new(&later).exists());
    }

    #[test]
    fn a_proxy_is_read_or_refused_never_passed_by() {
        assert_eq!(proxy_of("http://127.0.0.1:8080".as_ref()), Ok(("127.0.0.1".into(), 8080)));
        assert_eq!(proxy_of("http://user:pw@proxy.example:3128/".as_ref()), Ok(("proxy.example".into(), 3128)));
        assert_eq!(proxy_of("proxy.example".as_ref()), Ok(("proxy.example".into(), 80)));
        assert_eq!(proxy_of("http://[::1]:8080".as_ref()), Ok(("::1".into(), 8080)));
        assert_eq!(proxy_of("http://[::1]".as_ref()), Ok(("::1".into(), 80)));
        for bad in ["https://proxy.example:443", "socks5://127.0.0.1:1080", "http://", "http://proxy.example:port"] {
            assert!(proxy_of(bad.as_ref()).is_err_and(|why| !why.contains("proxy.example")), "{bad}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            assert!(proxy_of(std::ffi::OsStr::from_bytes(b"http://proxy\xff:8080")).is_err(), "not text: refused, never skipped");
        }
    }

    #[tokio::test]
    async fn a_proxy_is_asked_for_the_one_host_and_its_refusal_is_told() {
        for (answer, ok) in [("HTTP/1.1 200 Connection established\r\n\r\n", true), ("HTTP/1.1 403 Forbidden\r\n\r\n", false)] {
            let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let via = Some(("127.0.0.1".to_owned(), server.local_addr().unwrap().port()));
            let serving = async {
                let (mut stream, _) = server.accept().await.unwrap();
                let (head, _) = read_request(&mut stream).await;
                stream.write_all(answer.as_bytes()).await.unwrap();
                head
            };
            let (line, head) = tokio::join!(dial(via), serving);
            assert_eq!(head, "CONNECT api.hellosign.com:443 HTTP/1.1\r\nhost: api.hellosign.com:443\r\n\r\n", "the key is no part of it");
            match line {
                Ok(_) => assert!(ok),
                Err(why) => assert!(!ok && why.contains("403 Forbidden"), "{why}"),
            }
        }
    }

    #[test]
    fn the_api_is_one_address() {
        assert_eq!(API, format!("https://{HOST}/v3"));
    }
}
