//! `wip/<slug>` branches, as `pill/scripts/wip-common.sh` names them: what
//! a slug may be ([`wip_slug`]). A branch a cloud sandbox's thread pushes
//! through the hub (`branch_push`) is named exactly as `wip-push.sh` names
//! a Mac's, so `wip-fetch.sh <slug> <sha>` fetches either the same way.
//!
//! What may go up to a repository whose project set `no_ai_attribution`
//! (any branch, or a tag) is held to the same rules as `wip-push.sh`'s: no
//! commit of its own carries an AI commit trailer ([`ai_trailer`], the
//! script's `WIP_AI_TRAILER_RE`) or an AI author or committer
//! ([`ai_identity`], its `WIP_AI_IDENTITY_RE`). Its own are those not on
//! origin's `main`; where origin has none, those not on its default branch,
//! or for a wip branch not on any of its non-wip branches. The hub checks
//! it before it pushes ([`Git::no_ai_attribution`]) and changes no commit
//! itself. The tests run the script's own patterns beside these
//! (`tests/wip_parity.rs`).

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use crate::Git;

/// The longest slug.
pub const WIP_SLUG_MOST: usize = 100;

/// A wip branch, named both ways.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WipBranch {
    pub slug: String,
}

impl WipBranch {
    /// `wip/<slug>`.
    pub fn branch(&self) -> String {
        format!("wip/{}", self.slug)
    }

    /// `refs/heads/wip/<slug>`.
    pub fn remote_ref(&self) -> String {
        format!("refs/heads/wip/{}", self.slug)
    }
}

/// The slug of `name` (`<slug>`, `wip/<slug>` or `refs/heads/wip/<slug>`),
/// or why not, as `wip-common.sh`'s `wip_slug` says it. A slug is one path
/// segment of lowercase letters, digits, `.`, `_` and `-`, starting with a
/// letter or digit, at most 100 characters; never a name that reads as
/// main, master, HEAD or a release, and never a tag or another ref.
pub fn wip_slug(name: &str) -> Result<WipBranch, String> {
    let slug = if name.starts_with("refs/tags/") || name.starts_with("tags/") {
        return Err(format!("{name} is a tag; only wip/<slug> branches"));
    } else if let Some(slug) = name.strip_prefix("refs/heads/wip/") {
        slug
    } else if name.starts_with("refs/") {
        return Err(format!("{name} is not a wip/<slug> branch"));
    } else if name.starts_with("origin/") {
        return Err(format!("{name}: name the branch (wip/<slug>), not a remote-tracking ref"));
    } else if let Some(slug) = name.strip_prefix("wip/") {
        slug
    } else {
        name
    };
    if slug.is_empty() {
        return Err(format!("no slug in '{name}'"));
    }
    if protected(slug) {
        return Err(format!("'{slug}' is refused as a wip slug: it reads as a protected branch, a release or a tag"));
    }
    // `${#slug}` counts characters, as here.
    if slug.chars().count() > WIP_SLUG_MOST {
        return Err(format!("slug '{slug}' is over {WIP_SLUG_MOST} characters"));
    }
    let mut chars = slug.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !first_ok || !slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')) {
        return Err(format!("slug '{slug}' must be lowercase letters, digits, '.', '_' or '-' in one segment (no '/')"));
    }
    if slug.contains("..") || slug.ends_with(".lock") || slug.ends_with('.') {
        return Err(format!("slug '{slug}' is not a valid branch name"));
    }
    Ok(WipBranch { slug: slug.to_owned() })
}

/// Whether `branch` (`<name>` or `refs/heads/<name>`) is a protected
/// branch on origin: never replaced (`force_with_lease`) or deleted
/// through Pill, whoever asks, and only fast-forwarded by the Hive. One is
/// origin's default branch (`default_branch`, as origin's `HEAD` names it,
/// compared without case), or reads as one whatever the repository says:
/// `main`, `master`, `trunk`, `develop`, `gh-pages`, `head`, `release`, or
/// `release/…`, `release-…`, `release.…`, `release_…` (all without case).
/// A caller that rewrites or deletes asks origin for its default branch
/// first and refuses when it cannot ([`Git::remote_default_branch`]): never
/// a guess that `main` is the only one.
pub fn is_protected_branch(branch: &str, default_branch: Option<&str>) -> bool {
    let short = branch.trim();
    let short = short.strip_prefix("refs/heads/").unwrap_or(short);
    let lower = short.to_ascii_lowercase();
    if let Some(default) = default_branch.map(str::trim).filter(|default| !default.is_empty()) {
        let default = default.strip_prefix("refs/heads/").unwrap_or(default);
        if default.eq_ignore_ascii_case(short) {
            return true;
        }
    }
    matches!(lower.as_str(), "main" | "master" | "trunk" | "develop" | "gh-pages" | "head" | "release") || ["release/", "release-", "release.", "release_"].iter().any(|prefix| lower.starts_with(prefix))
}

/// Whether `tag` (`<name>` or `refs/tags/<name>`) is a release tag: never
/// pushed or deleted through Pill, whoever asks, the Hive too. One is
/// `v` or `V` and an ASCII digit, then anything (`v1.4.0`, `V2`), as
/// [`protected`] reads a slug and `.github/workflows/release.yml` runs the
/// stable release on `v*.*.*`; except a Redpill build's tag
/// (`*-redpill.*`, which that workflow leaves alone). A stable release tag
/// is signed by a maintainer, which no tag Pill makes is, and one deleted
/// cannot be made again from Pill.
pub fn is_protected_tag(tag: &str) -> bool {
    let short = tag.trim();
    let short = short.strip_prefix("refs/tags/").unwrap_or(short);
    let mut chars = short.chars();
    matches!(chars.next(), Some('v' | 'V')) && chars.next().is_some_and(|c| c.is_ascii_digit()) && !short.contains("-redpill.")
}

/// `main | master | head | trunk | develop | gh-pages | release |
/// release[-._][0-9]* | release[-._]v[0-9]* | v[0-9]*`, as the script's
/// `case` matches them: a versioned release (`release-1.2`, `release_v3`)
/// is refused; a slug that merely starts with `release` and a separator,
/// with no version after it (`release-notes`, `release-v`), is an ordinary
/// wip slug.
fn protected(slug: &str) -> bool {
    let digit_first = |rest: &str| rest.chars().next().is_some_and(|c| c.is_ascii_digit());
    matches!(slug, "main" | "master" | "head" | "trunk" | "develop" | "gh-pages" | "release")
        || slug
            .strip_prefix("release")
            .and_then(|rest| rest.strip_prefix(['-', '.', '_']))
            .is_some_and(|rest| digit_first(rest) || rest.strip_prefix('v').is_some_and(digit_first))
        || slug.strip_prefix('v').is_some_and(digit_first)
}

// ------------------------------------------------------- commit hygiene

/// `[[:space:]]`, as awk has it in the C locale.
fn awk_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C')
}

/// `[a-z0-9]` (on a lowercased line).
fn alnum(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

/// `([^a-z]|$)`: `rest` (what follows a word) does not go on with a letter.
fn ends_word(rest: &str) -> bool {
    !rest.starts_with(|c: char| c.is_ascii_lowercase())
}

/// What follows each `needle` in `hay`, with where it starts.
fn after<'a>(hay: &'a str, needle: &'a str) -> impl Iterator<Item = (usize, &'a str)> + 'a {
    hay.match_indices(needle).map(move |(at, _)| (at, &hay[at + needle.len()..]))
}

/// A display name: what comes before the first `<` (all of it when none).
fn display_name(text: &str) -> &str {
    text.split('<').next().unwrap_or(text)
}

/// What each `<` in `text` opens, up to the next `>`.
fn bracketed(text: &str) -> impl Iterator<Item = &str> + '_ {
    text.match_indices('<').filter_map(move |(at, _)| text[at + 1..].split_once('>').map(|(inner, _)| inner))
}

const TRAILER_KEYS: [&str; 7] = ["co-authored-by", "co-developed-by", "generated-by", "assisted-by", "ai-assisted-by", "signed-off-by", "helped-by"];
/// A tool's or vendor's own name, the whole value's first word(s).
const TRAILER_NAMES: [&str; 15] = ["anthropic", "openai", "chatgpt", "codex", "gemini", "copilot", "antigravity", "windsurf", "codeium", "tabnine", "amazon q", "opencode", "ampcode", "sourcegraph", "factory-droid"];
/// What may come before a [`TRAILER_NAMES`] name: `GitHub Copilot`.
const TRAILER_VENDORS: [&str; 2] = ["google", "github"];
const FOOTER_TOOLS: [&str; 9] = ["claude", "codex", "chatgpt", "gemini", "copilot", "cursor", "aider", "antigravity", "opencode"];

/// Whether a line of a commit message is an AI commit trailer, as
/// `wip-common.sh`'s `WIP_AI_TRAILER_RE` matches it on the lowercased line:
/// a `Co-authored-by` (or `Co-developed-by`, `Generated-by`, ...) whose
/// value is an AI tool (named as an AI author is, [`ai_identity`]; a
/// tool's or vendor's own name; `GPT-5`; `Jane (aider)`) or carries a
/// vendor's own or a tool's bot address, or a "Generated with <tool>"
/// footer that starts its line. Narrow on purpose: a person called Claude
/// co-authoring is not one, nor a person at a vendor under an address of
/// their own, nor prose naming a tool.
pub fn ai_trailer(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    trailer_names_a_tool(&line) || footer_names_a_tool(&line)
}

/// `^[[:space:]]*(co-authored-by|...)[[:space:]]*:(...)`.
fn trailer_names_a_tool(line: &str) -> bool {
    let rest = line.trim_start_matches(awk_space);
    let Some(rest) = TRAILER_KEYS.iter().find_map(|key| rest.strip_prefix(key)) else {
        return false;
    };
    let Some(value) = rest.trim_start_matches(awk_space).strip_prefix(':') else {
        return false;
    };
    let first = value.trim_start_matches(awk_space);
    let vendored = TRAILER_VENDORS.iter().filter_map(|vendor| first.strip_prefix(vendor)).filter(|rest| rest.starts_with(awk_space)).map(|rest| rest.trim_start_matches(awk_space));
    // [[:space:]]*(<ai name>|((google|github)[[:space:]]+)?(anthropic|...)([^a-z]|$))
    ai_name(display_name(first))
        || std::iter::once(first).chain(vendored).any(|at| TRAILER_NAMES.iter().any(|name| at.strip_prefix(name).is_some_and(ends_word)))
        // (.*[^a-z0-9])?gpt-?[0-9]
        || after(value, "gpt").any(|(at, rest)| (at == 0 || !alnum(char::from(value.as_bytes()[at - 1]))) && rest.strip_prefix('-').unwrap_or(rest).starts_with(|c: char| c.is_ascii_digit()))
        // [^<]*[(]aider[)][[:space:]]*(<|$)
        || aider(value)
        // .*<vendor address>, .*<bot address>
        || bracketed(value).any(|inner| vendor_address(inner) || github_bot(inner))
}

/// `^[^a-z0-9]*generated (with|by) [^a-z0-9]*(claude|...|amp([^a-z]|$))`.
fn footer_names_a_tool(line: &str) -> bool {
    let Some(rest) = line.trim_start_matches(|c| !alnum(c)).strip_prefix("generated ") else {
        return false;
    };
    let Some(rest) = rest.strip_prefix("with ").or_else(|| rest.strip_prefix("by ")) else {
        return false;
    };
    let tool = rest.trim_start_matches(|c| !alnum(c));
    FOOTER_TOOLS.iter().any(|name| tool.starts_with(name)) || tool.strip_prefix("amp").is_some_and(ends_word)
}

const IDENTITY_TOOLS: [&str; 16] = ["claude", "codex", "chatgpt", "gemini", "copilot", "cursor", "devin", "aider", "antigravity", "opencode", "amp", "jules", "windsurf", "tabnine", "codeium", "factory-droid"];
const IDENTITY_QUALIFIERS: [&str; 10] = ["code", "opus", "sonnet", "haiku", "fable", "agent", "cli", "bot", "assist", "cowork"];
const VENDOR_LOCALS: [&str; 11] = ["noreply", "no-reply", "claude", "codex", "chatgpt", "cursoragent", "amp", "opencode", "devin", "agent", "bot"];
const VENDOR_DOMAINS: [&str; 10] = ["anthropic.com", "openai.com", "cursor.com", "ampcode.com", "opencode.ai", "cognition.ai", "aider.chat", "windsurf.com", "codeium.com", "tabnine.com"];
const GITHUB_BOTS: [&str; 11] = ["claude", "copilot", "codex", "chatgpt", "devin", "cursor", "gemini", "jules", "aider", "opencode", "factory-droid"];
const GITHUB_NOREPLY: &str = "@users.noreply.github.com";

/// Whether a commit's author or committer (`name`, `email`) is an AI tool,
/// as `wip-common.sh`'s `WIP_AI_IDENTITY_RE` matches the lowercased
/// `name <email>` (Git keeps no `<` or `>` in either):
///
/// - a name that is a tool's with a qualifier after it, the qualifier
///   ending there: `Claude (workhorse)` (the parenthetical ending the
///   name), `Claude Opus 5.5`, `claude-code`, `Codex CLI`, `Gemini Code
///   Assist`, `devin-ai-integration`, `cursoragent`, `copilot[bot]`,
///   `Claude:claude-opus-5-5`;
/// - aider's own: `Jane Doe (aider)`;
/// - a vendor's own address: `noreply@anthropic.com`, `codex@openai.com`,
///   `cursoragent@cursor.com`, ...;
/// - a tool's GitHub bot account: `claude[bot]`, `copilot-swe-agent[bot]`,
///   `google-labs-jules[bot]`, `factory-droid[bot]`
///   (`<id>+<login>@users.noreply.github.com`), or `claude@` /
///   `copilot@users.noreply.github.com`.
///
/// Narrow on purpose, as the trailers are: a person called Claude (a name
/// alone, `Claude Dupont`, `Claude Coderre`, `Claude (Jay) Dupont`) at an
/// address of their own is not one, nor is a person at a vendor under an
/// address of their own.
pub fn ai_identity(name: &str, email: &str) -> bool {
    let (name, email) = (name.to_ascii_lowercase(), email.to_ascii_lowercase());
    ai_name(&name) || aider(&name) || vendor_address(&email) || github_bot(&email)
}

/// `^(claude|...)([[:space:]]*[(][^()<>]*[)][[:space:]]*(<|$)|[[:space:]-]+((code|...)([^a-z]|$)|[0-9])|-ai([^a-z]|$)|agent([^a-z]|$)|[[]bot[]]|:[a-z0-9])`
/// on a display name (what comes before its `<`).
fn ai_name(name: &str) -> bool {
    let Some(rest) = IDENTITY_TOOLS.iter().find_map(|tool| name.strip_prefix(tool)) else {
        return false;
    };
    let spaced = rest.trim_start_matches(|c| awk_space(c) || c == '-');
    ends_the_name(rest.trim_start_matches(awk_space))
        || (spaced.len() < rest.len() && (IDENTITY_QUALIFIERS.iter().any(|word| spaced.strip_prefix(word).is_some_and(ends_word)) || spaced.starts_with(|c: char| c.is_ascii_digit())))
        || rest.strip_prefix("-ai").is_some_and(ends_word)
        || rest.strip_prefix("agent").is_some_and(ends_word)
        || rest.starts_with("[bot]")
        || rest.strip_prefix(':').is_some_and(|rest| rest.starts_with(alnum))
}

/// `[(][^()<>]*[)][[:space:]]*(<|$)` at the start of `rest`, the rest of a
/// display name: a parenthetical that ends it.
fn ends_the_name(rest: &str) -> bool {
    let Some(inside) = rest.strip_prefix('(') else {
        return false;
    };
    let Some((within, after)) = inside.split_once(')') else {
        return false;
    };
    !within.contains(['(', '<', '>']) && after.trim_start_matches(awk_space).is_empty()
}

/// `[^<]*[(]aider[)][[:space:]]*(<|$)`: a display name that ends `(aider)`.
fn aider(text: &str) -> bool {
    display_name(text).trim_end_matches(awk_space).ends_with("(aider)")
}

/// `<(noreply|...)@(anthropic[.]com|...)>$`.
fn vendor_address(email: &str) -> bool {
    email.split_once('@').is_some_and(|(local, domain)| VENDOR_LOCALS.contains(&local) && VENDOR_DOMAINS.contains(&domain))
}

/// `<([0-9]+[+])?(claude|copilot|[a-z0-9-]*(claude|...)[a-z0-9-]*[[]bot[]])@users[.]noreply[.]github[.]com>$`.
fn github_bot(email: &str) -> bool {
    let Some(local) = email.strip_suffix(GITHUB_NOREPLY) else {
        return false;
    };
    let login = match local.split_once('+') {
        Some((id, login)) if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) => login,
        _ => local,
    };
    if login == "claude" || login == "copilot" {
        return true;
    }
    login.strip_suffix("[bot]").is_some_and(|bot| bot.chars().all(|c| alnum(c) || c == '-') && GITHUB_BOTS.iter().any(|tool| bot.contains(tool)))
}

/// A commit of a branch's own that may not go up to a repository with
/// `no_ai_attribution` set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unclean {
    /// Its full id.
    pub commit: String,
    /// `trailer`, `author` or `committer`.
    pub what: &'static str,
    /// The trailer's line, or the `name <email>`.
    pub said: String,
}

/// The most findings an error names in full.
const UNCLEAN_SHOWN: usize = 10;
/// The most findings past those an error names by commit and kind alone:
/// only the commits it names are marked in the rewrite it advises.
const UNCLEAN_LISTED: usize = 100;

/// Where a refusal says to keep the head a rebase starts from: a ref of the
/// worktree's own, so two rewriting at once never take each other's.
const PRE_REBASE: &str = "refs/worktree/pre-rebase";
/// The most characters of one finding an error says.
const SAID_MOST: usize = 200;

/// `said`, cut to [`SAID_MOST`] characters (on a character's edge).
fn cut(said: &str) -> String {
    match said.char_indices().nth(SAID_MOST) {
        Some((at, _)) => format!("{}…", &said[..at]),
        None => said.to_owned(),
    }
}

/// What a branch's own commits are measured from, when origin has it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Base {
    /// `origin/main`.
    Main,
    /// Origin's default branch, whatever it is called.
    Default,
    /// Origin's own branch of this name, the one pushed to.
    Target(String),
    /// Every branch of origin's but the wip ones.
    NonWip,
}

impl Base {
    /// What a rewrite replays onto when no commit of the base is in the
    /// branch's history.
    fn onto(&self) -> String {
        match self {
            Base::Main => "origin/main".into(),
            Base::Target(branch) => format!("origin/{branch}"),
            Base::Default | Base::NonWip => "origin/<its default branch>".into(),
        }
    }

    /// The branch to fetch before that.
    fn to_fetch(&self) -> String {
        match self {
            Base::Target(branch) => format!("`{branch}`"),
            Base::Main | Base::Default | Base::NonWip => "default branch".into(),
        }
    }
}

/// As a refusal names it.
impl std::fmt::Display for Base {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Base::Main => f.write_str("origin/main"),
            Base::Default => f.write_str("origin's default branch"),
            Base::Target(branch) => write!(f, "origin/{branch}"),
            Base::NonWip => f.write_str("origin's non-wip branches"),
        }
    }
}

/// Where a commit held to `no_ai_attribution` is to go on origin.
#[derive(Clone, Copy, Debug)]
enum Going<'a> {
    /// Onto a branch, as a fast-forward: what is there is up already.
    Onto(&'a str),
    /// Over a branch, in place of what is there (`force_with_lease`).
    Over(&'a str),
    /// At a new tag.
    Tag(&'a str),
}

impl<'a> Going<'a> {
    /// The branch it goes to, unless it is a tag.
    fn branch(self) -> Option<&'a str> {
        match self {
            Going::Onto(branch) | Going::Over(branch) => Some(branch),
            Going::Tag(_) => None,
        }
    }
}

/// As a refusal names it.
impl std::fmt::Display for Going<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Going::Onto(branch) | Going::Over(branch) => f.write_str(branch),
            Going::Tag(tag) => write!(f, "tag {tag}"),
        }
    }
}

/// Where a rewrite of merged history starts ([`Git::rewrite_start`]).
struct Start {
    /// A commit of the branch's own history, with no named commit in its own.
    at: String,
    /// What of origin's the branch left there, as a refusal names it.
    left: String,
}

impl Git {
    /// Every AI trailer, author and committer on the commits of `commit`
    /// that are not on any of `bases` (each a full commit id; all of its
    /// history when there is none), children before their parents
    /// (`--topo-order`), so the last is the oldest.
    pub fn unclean_commits(&self, dir: &Path, commit: &str, bases: &[String]) -> Result<Vec<Unclean>, String> {
        pill_proto::wire::check_commit_sha(commit)?;
        // A base goes to git after `--not`: only a commit id, never an option.
        for base in bases {
            pill_proto::wire::check_commit_sha(base)?;
        }
        let mut args: Vec<&str> = vec!["log", "-z", "--topo-order", "--no-color", "--no-show-signature", "--format=%H%n%an%n%ae%n%cn%n%ce%n%B", commit];
        if !bases.is_empty() {
            args.push("--not");
            args.extend(bases.iter().map(String::as_str));
        }
        args.push("--");
        let ran = self.hub_git(dir, &args)?;
        if !ran.ok {
            return Err(format!("git log failed: {}", crate::said(&ran.stderr)));
        }
        let text = ran.text();
        let mut found = Vec::new();
        for record in text.split('\0').filter(|record| !record.is_empty()) {
            let mut lines = record.split('\n');
            let (Some(sha), Some(an), Some(ae), Some(cn), Some(ce)) = (lines.next(), lines.next(), lines.next(), lines.next(), lines.next()) else {
                return Err("git log said a commit it could not be read from".into());
            };
            for (what, name, email) in [("author", an, ae), ("committer", cn, ce)] {
                if ai_identity(name, email) {
                    found.push(Unclean { commit: sha.to_owned(), what, said: format!("{name} <{email}>") });
                }
            }
            for line in lines.filter(|line| ai_trailer(line)) {
                found.push(Unclean { commit: sha.to_owned(), what: "trailer", said: line.trim().to_owned() });
            }
        }
        Ok(found)
    }

    /// Whether a merge commit is in `commit`'s history above `parent`
    /// (`parent..commit`; all of it when `parent` is none): for `parent`
    /// the oldest named commit's first parent, that commit and every one
    /// from it up.
    fn merges_since(&self, cache: &Path, commit: &str, parent: Option<&str>) -> Result<bool, String> {
        pill_proto::wire::check_commit_sha(commit)?;
        let not = parent.map(|p| format!("^{p}"));
        let mut args = vec!["rev-list", "--merges", "-n", "1", commit];
        if let Some(not) = not.as_deref() {
            args.push(not);
        }
        args.push("--");
        let ran = self.hub_git(cache, &args)?;
        if !ran.ok {
            return Err(format!("git rev-list failed: {}", crate::said(&ran.stderr)));
        }
        Ok(!ran.text().trim().is_empty())
    }

    /// Of `commits` (each in `commit`'s history and on none of `bases`),
    /// those with no other of them in their own history: told by one walk of
    /// `commit` less `bases`, parents first. Whatever holds any of `commits`
    /// holds one of these.
    fn first_of(&self, cache: &Path, commit: &str, bases: &[String], commits: &BTreeSet<&str>) -> Result<Vec<String>, String> {
        pill_proto::wire::check_commit_sha(commit)?;
        for base in bases {
            pill_proto::wire::check_commit_sha(base)?;
        }
        if commits.len() == 1 {
            return Ok(commits.iter().map(|sha| (*sha).to_owned()).collect());
        }
        let mut args = vec!["rev-list", "--topo-order", "--reverse", "--parents", commit];
        if !bases.is_empty() {
            args.push("--not");
            args.extend(bases.iter().map(String::as_str));
        }
        args.push("--");
        let ran = self.hub_git(cache, &args)?;
        if !ran.ok {
            return Err(format!("git rev-list failed: {}", crate::said(&ran.stderr)));
        }
        let text = ran.text();
        // Each commit that is one of them or has one in its history.
        let mut holding: HashSet<&str> = HashSet::new();
        let mut first = Vec::new();
        for line in text.lines() {
            let mut shas = line.split_whitespace();
            let Some(sha) = shas.next() else { continue };
            let under = shas.any(|parent| holding.contains(parent));
            let named = commits.contains(sha);
            if named && !under {
                first.push(sha.to_owned());
            }
            if named || under {
                holding.insert(sha);
            }
        }
        Ok(first)
    }

    /// Origin's branches but the wip ones, as the cache holds them, each with
    /// its commit (`origin/<branch>`), that `git for-each-ref` lists with
    /// `filter`. Never `origin/HEAD`: it is another name for one of origin's
    /// branches, which may be a wip one.
    fn non_wip_branches(&self, cache: &Path, filter: &[&str]) -> Result<Vec<(String, String)>, String> {
        let mut args = vec!["for-each-ref", "--format=%(objectname) %(refname)"];
        args.extend_from_slice(filter);
        args.push("refs/remotes/origin/");
        let ran = self.hub_git(cache, &args)?;
        if !ran.ok {
            return Err(format!("git for-each-ref failed: {}", crate::said(&ran.stderr)));
        }
        Ok(ran
            .text()
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter_map(|(sha, name)| Some((sha, name.strip_prefix("refs/remotes/")?)))
            .filter(|(sha, name)| *name != "origin/HEAD" && !name.starts_with("origin/wip/") && pill_proto::wire::check_commit_sha(sha).is_ok())
            .map(|(sha, name)| (sha.to_owned(), name.to_owned()))
            .collect())
    }

    /// Where a rewrite of `commit`'s merged history starts: where it left
    /// the nearest of origin's non-wip branches and its base (at `bases`,
    /// left at `lefts`) that holds none of the named commits (`first`: those
    /// with no other named one under them). Not the base alone: the commits
    /// of a branch it was cut from (`develop`) are other people's, and no
    /// part of the rewrite; nor merely the nearest, which may hold a named
    /// commit, left unwritten. Where it left several (cut from `develop`,
    /// `main` merged in since), the one fewest commits are listed from: the
    /// other's among them stay as they are under `--rebase-merges`. None
    /// when it left none.
    fn rewrite_start(&self, cache: &Path, commit: &str, base: Option<&Base>, bases: &[String], lefts: &[String], first: &[String]) -> Result<Option<Start>, String> {
        let mut without: Vec<&str> = Vec::new();
        for sha in first {
            pill_proto::wire::check_commit_sha(sha)?;
            without.extend(["--no-contains", sha.as_str()]);
        }
        let branches = self.non_wip_branches(cache, &without)?;
        let tips: BTreeSet<&str> = bases.iter().map(String::as_str).chain(branches.iter().map(|(sha, _)| sha.as_str())).collect();
        if tips.is_empty() {
            return Ok(None);
        }
        let shas: Vec<&str> = std::iter::once(commit).chain(tips).collect();
        let met = self.merge_bases(cache, &shas, false)?;
        let several = met.len() > 1;
        let mut nearest: Option<((u64, bool), String)> = None;
        for at in met {
            let replayed = if several { self.count_since(cache, commit, &at)? } else { 0 };
            let rank = (replayed, !lefts.contains(&at));
            if nearest.as_ref().is_none_or(|(least, _)| rank < *least) {
                nearest = Some((rank, at));
            }
        }
        let Some((_, at)) = nearest else { return Ok(None) };
        let left = match base.filter(|_| lefts.contains(&at)) {
            Some(base) => base.to_string(),
            None => {
                let holding: Vec<&str> = without.into_iter().chain(["--contains", at.as_str()]).collect();
                self.non_wip_branches(cache, &holding)?.into_iter().next().map_or_else(|| "origin".to_owned(), |(_, name)| name)
            }
        };
        Ok(Some(Start { at, left }))
    }

    /// How many commits of `commit`'s history are not in `since`'s.
    fn count_since(&self, cache: &Path, commit: &str, since: &str) -> Result<u64, String> {
        pill_proto::wire::check_commit_sha(commit)?;
        pill_proto::wire::check_commit_sha(since)?;
        let ran = self.hub_git(cache, &["rev-list", "--count", commit, &format!("^{since}"), "--"])?;
        if !ran.ok {
            return Err(format!("git rev-list failed: {}", crate::said(&ran.stderr)));
        }
        ran.line().parse().map_err(|_| "git rev-list said no count".to_owned())
    }

    /// What the own commits of a push are measured from, and the commits it
    /// is at: origin's `main`. With no `main`, for a wip branch every branch
    /// of origin's but the wip ones; for any other branch or a tag, origin's
    /// default branch as the cache last heard it, so a commit is not passed
    /// for being on some other branch (`develop`, `review/…`); with that not
    /// known, the branch pushed to itself, unless it is being replaced, else
    /// the non-wip branches but it. None when origin has none of these.
    fn attribution_base(&self, cache: &Path, going: Going<'_>) -> Result<(Option<Base>, Vec<String>), String> {
        if let Some(main) = self.resolve(cache, "refs/remotes/origin/main") {
            return Ok((Some(Base::Main), vec![main]));
        }
        if !going.branch().is_some_and(|branch| branch.starts_with("wip/")) {
            // Its commit, not its name: a repository joined to the cache
            // (`Git::join`) holds `origin/HEAD` as a plain ref.
            if let Some(default) = self.resolve(cache, "refs/remotes/origin/HEAD") {
                return Ok((Some(Base::Default), vec![default]));
            }
            if let Going::Onto(branch) = going {
                let target = format!("refs/remotes/origin/{branch}");
                if pill_proto::wire::check_git_ref_name(&target).is_ok() {
                    if let Some(at) = self.resolve(cache, &target) {
                        return Ok((Some(Base::Target(branch.to_owned())), vec![at]));
                    }
                }
            }
        }
        let target = going.branch().map(|branch| format!("origin/{branch}"));
        let bases: Vec<String> = self.non_wip_branches(cache, &[])?.into_iter().filter(|(_, name)| Some(name) != target.as_ref()).map(|(sha, _)| sha).collect();
        Ok(((!bases.is_empty()).then_some(Base::NonWip), bases))
    }

    /// Refuses `commit` for `branch` (any branch on origin) when a commit
    /// of its own carries an AI trailer, author or committer: for a
    /// repository whose project set `no_ai_attribution`. Its own: in the
    /// hub's cache, not on origin's `main` as last fetched (or, when origin
    /// has no `main`, on what [`Git::attribution_base`] takes for it), nor
    /// on origin's `branch` itself, which is already up; with neither, all
    /// of the branch's history. Says which, and how to rewrite them, them
    /// alone, in one pass (`git rebase -i --rebase-merges`, each marked
    /// `edit`): from the oldest on a straight run, so the push can stay a
    /// fast-forward; with a merge in it, from where the branch left its
    /// base, or a nearer branch of origin's that holds none of them
    /// ([`Git::rewrite_start`], by its id), or its root; always from a real
    /// revision in the branch's own history. Either way the head is kept
    /// first and the files checked against it after. A branch that shares no
    /// history with its base is told so, and to replay its own changes onto
    /// it instead.
    /// Nothing is changed: the caller rewrites and pushes again.
    pub fn no_ai_attribution(&self, cache: &Path, commit: &str, branch: &str) -> Result<(), String> {
        self.no_ai_attribution_with(cache, commit, branch, true)
    }

    /// [`Git::no_ai_attribution`]; `exclude_branch_tip` false for a push
    /// that replaces origin's `branch` (`force_with_lease`): what is there
    /// already is not taken as up, so every commit not on the base is
    /// checked and a rewrite of the top commit alone cannot carry an older
    /// commit at fault up with it.
    pub fn no_ai_attribution_with(&self, cache: &Path, commit: &str, branch: &str, exclude_branch_tip: bool) -> Result<(), String> {
        self.held_to_no_ai_attribution(cache, commit, if exclude_branch_tip { Going::Onto(branch) } else { Going::Over(branch) })
    }

    /// [`Git::no_ai_attribution`], for a new tag at `commit`: its own
    /// commits are measured as a push to a branch that is no wip one is.
    /// Origin's default branch should be read just before
    /// ([`Git::ls_remote`]), so what a tag is held to is not the cache's to
    /// change.
    pub fn no_ai_attribution_tag(&self, cache: &Path, commit: &str, tag: &str) -> Result<(), String> {
        self.held_to_no_ai_attribution(cache, commit, Going::Tag(tag))
    }

    fn held_to_no_ai_attribution(&self, cache: &Path, commit: &str, going: Going<'_>) -> Result<(), String> {
        let (base, mut bases) = self.attribution_base(cache, going)?;
        let own_bases = bases.len();
        let landed = if let Going::Onto(branch) = going { pill_proto::wire::check_git_ref_name(branch).ok().and_then(|()| self.resolve(cache, &format!("refs/remotes/origin/{branch}"))) } else { None };
        let on_landed = landed.is_some();
        if let Some(landed) = landed.filter(|landed| !bases.contains(landed)) {
            bases.push(landed);
        }
        let found = self.unclean_commits(cache, commit, &bases)?;
        let Some(oldest) = found.last().map(|u| u.commit.clone()) else {
            return Ok(());
        };
        let short = |sha: &str| sha.get(..12).unwrap_or(sha).to_owned();
        let mut shown: Vec<String> = found.iter().take(UNCLEAN_SHOWN).map(|u| format!("  {} {}: {}", short(&u.commit), u.what, cut(&u.said))).collect();
        if found.len() > UNCLEAN_SHOWN {
            let rest = &found[UNCLEAN_SHOWN..];
            let listed: Vec<String> = rest.iter().take(UNCLEAN_LISTED).map(|u| format!("{} {}", short(&u.commit), u.what)).collect();
            let unlisted = if rest.len() > UNCLEAN_LISTED { ", and others the next push names" } else { "" };
            shown.push(format!("  (and {} more: {}{unlisted})", rest.len(), listed.join(", ")));
        }
        let commits: BTreeSet<&str> = found.iter().map(|u| u.commit.as_str()).collect();
        // Where the branch left its base: a real commit, the nearest it
        // shares with any of them (several when merges crossed). The base's
        // own commits alone: what was added for origin's `branch` being up
        // already is not among them (unless `branch` is the base). A git
        // that fails is said, never read as no history shared.
        let lefts = if own_bases == 0 {
            Vec::new()
        } else {
            let shas: Vec<&str> = std::iter::once(commit).chain(bases[..own_bases].iter().map(String::as_str)).collect();
            self.merge_bases(cache, &shas, false)?
        };
        let measured = match (&base, on_landed) {
            (Some(base), _) => format!("not on {base}"),
            (None, true) => format!("not on origin's {going} (origin has no non-wip branch to measure from, so the rest of the branch's history counts)"),
            (None, false) => "in the branch's history (origin has no non-wip branch to measure from, so all of it counts)".to_owned(),
        };
        let refused = format!(
            "refused: {} commit(s) for {going} {measured} carry AI attribution, and this repository has `no_ai_attribution` enabled in its project repository settings; nothing was pushed and no commit was changed:\n{}",
            commits.len(),
            shown.join("\n"),
        );
        // On no history of its base's (one origin has since replaced, say),
        // all of it counts and most of it may not be the caller's: nothing
        // of it is to be rewritten where it is.
        if let Some(base) = base.as_ref().filter(|_| lefts.is_empty()) {
            let (onto, to_fetch) = (base.onto(), base.to_fetch());
            return Err(format!(
                "{refused}\n\
                 The branch shares no common history with {base}, so do not rewrite it where it is: fetch origin's {to_fetch} with `git_fetch`, then replay your own changes alone onto it (`git rebase --onto {onto} <old-base>`, or `git cherry-pick` each), under your own (a person's) identity and with no AI trailer.\n  \
                 {}",
                match going {
                    Going::Onto(_) | Going::Over(_) => "Then publish the branch again and push it.",
                    Going::Tag(_) => "Then publish the branch again and push the tag at it (`git_tag` with its `handoff_id`).",
                }
            ));
        }
        // Rewritten from the oldest named commit's parent, the commits before
        // it are kept as they are (the push can stay a fast-forward); from
        // the root when it has none. Only on a straight run: where a named
        // commit is not under the oldest, or a merge sits from the oldest up
        // (a merged main), from where the branch left origin's branches: a
        // commit in its own history, never `origin/main` by name (stale or
        // missing in the follower's checkout, as in a sandbox, it would list
        // main's commits or fail); from the root when it left none. Never
        // from a name that is not a revision. Merges are kept either way
        // (`--rebase-merges`): flattened, a merged-in commit is copied under
        // a new id, which is on origin no more, and one with AI attribution
        // is then refused as the branch's own. On a straight run too: the
        // branch may have merged main since, and on one that has not it
        // comes to the same commits as without.
        let first = self.first_of(cache, commit, &bases, &commits)?;
        let parent = self.resolve(cache, &format!("{oldest}^"));
        let straight = first == [oldest.as_str()] && !self.merges_since(cache, commit, parent.as_deref())?;
        let start = if straight { None } else { self.rewrite_start(cache, commit, base.as_ref(), &bases[..own_bases], &lefts, &first)? };
        let (from, whence) = match start {
            Some(Start { at, left }) => (short(&at), format!("from {}, where the branch left {left}", short(&at))),
            None if straight => (
                if parent.is_some() { format!("{}^", short(&oldest)) } else { "--root".to_owned() },
                format!("from the oldest of them, {}, keeping the commits before it as they are", short(&oldest)),
            ),
            None => ("--root".to_owned(), "from the branch's root commit".to_owned()),
        };
        // One pass, one stop for each named commit, whatever is at fault on
        // it: a second pass would name commits by the ids the first changed.
        // Any other commit keeps its author, being only replayed. An amend
        // alone makes the committer the caller; the author, `--reset-author`,
        // for an AI's and no one else's.
        let authored: BTreeSet<&str> = found.iter().filter(|u| u.what == "author").map(|u| u.commit.as_str()).collect();
        let trailers = found.iter().any(|u| u.what == "trailer");
        let mut amend = "git commit --amend".to_owned();
        if !trailers {
            amend.push_str(" --no-edit");
        }
        if authored == commits {
            amend.push_str(" --reset-author");
        }
        let mut stop = format!("at each stop run `{amend}`");
        if !authored.is_empty() && authored != commits {
            stop.push_str(" (adding `--reset-author` where an AI author is named)");
        }
        if trailers {
            stop.push_str(", deleting its AI trailer lines (Co-authored-by: <AI tool>, \"Generated with ...\")");
        }
        stop.push_str(", then `git rebase --continue`");
        // Only messages and people change, so the files must not: a merge
        // above a rewritten commit is made again, and what was edited by hand
        // in one that had no conflict is gone with no stop to say so. Checked
        // against the head the rebase starts from, not `commit`: the branch
        // may have gone on since, and putting `commit`'s files back would
        // undo that. A ref of the worktree's own (`refs/worktree/`), not a
        // shell variable: one lost between two shells leaves `git diff HEAD`,
        // which is empty whatever was lost.
        let steps = [
            "set your own (a person's) identity (git config user.name / user.email), not an AI tool's".to_owned(),
            format!("keep the branch's head from before the rebase: `git update-ref {PRE_REBASE} HEAD`"),
            format!("`git rebase -i --rebase-merges {from}` and mark each named commit `edit` (for a merge, add a `break` line after its `merge` line), them alone: every other commit keeps its author, and commits merged in from origin stay as they are"),
            stop,
            format!("before you publish, check that `git diff {PRE_REBASE} HEAD` is empty: the rebase makes the merges above a rewritten commit again, dropping without a stop any edit made by hand in one. If it is not, put the files back with `git restore --source={PRE_REBASE} --staged --worktree :/` and commit that"),
        ];
        let steps: Vec<String> = steps.iter().enumerate().map(|(n, step)| format!("  {}. {step}", n + 1)).collect();
        let then = match going {
            Going::Onto(branch) | Going::Over(branch) => format!("Then publish the branch again and push it. branch_push only fast-forwards unless told to replace: if origin's {branch} already holds a commit you rewrote, pass `force_with_lease` (origin's commit there; never a protected or default branch), or push the rewritten commits to a new wip/<slug> branch instead."),
            Going::Tag(_) => "Then publish the branch again and push the tag at it (`git_tag` with its `handoff_id`), or tag a commit with none of them in its history instead.".to_owned(),
        };
        Err(format!("{refused}\nTo fix, rewrite them {whence}:\n{}\n  {then}", steps.join("\n")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_held_as_the_script_holds_them() {
        for (name, slug) in [
            ("feat-x", "feat-x"),
            ("wip/feat-x", "feat-x"),
            ("refs/heads/wip/a.b_c-1", "a.b_c-1"),
            ("0day", "0day"),
            ("releasenotes", "releasenotes"),
            ("version", "version"),
            ("v", "v"),
            ("mainline", "mainline"),
            // Only starts with a release: an ordinary slug.
            ("release_x", "release_x"),
            ("release-timing-guards", "release-timing-guards"),
            ("wip/release-timing-guards", "release-timing-guards"),
            ("refs/heads/wip/release-timing-guards", "release-timing-guards"),
            ("release-notes", "release-notes"),
            ("release-verify", "release-verify"),
            ("release-v", "release-v"),
            ("release.notes", "release.notes"),
            ("release_notes", "release_notes"),
        ] {
            assert_eq!(wip_slug(name).map(|w| w.slug), Ok(slug.to_owned()), "{name}");
        }
        for name in [
            "", "wip/", "main", "wip/master", "head", "trunk", "develop", "gh-pages", "release", "release-1", "release.2", "release_1", "release-v1", "release-v1.2.3", "release.v2", "release_v3", "wip/release-v2.0", "release/1.2", "release-V1", "v1", "v2.0", "refs/tags/v1", "tags/v1", "refs/heads/main", "refs/heads/feat", "refs/remotes/origin/x", "origin/feat",
            "Feat", "-x", ".x", "_x", "a/b", "wip/a/b", "a..b", "a.lock", "a.", "a b", "+wip/foo", "wip/+foo", "ä",
        ] {
            assert!(wip_slug(name).is_err(), "{name:?}");
        }
        assert!(wip_slug(&"a".repeat(100)).is_ok());
        assert!(wip_slug(&"a".repeat(101)).is_err());
        let w = wip_slug("refs/heads/wip/feat-x").unwrap();
        assert_eq!((w.branch(), w.remote_ref()), ("wip/feat-x".to_owned(), "refs/heads/wip/feat-x".to_owned()));
    }

    #[test]
    fn protected_branches_are_the_default_and_every_name_that_reads_as_one() {
        for name in [
            "main", "MAIN", "refs/heads/main", "master", "trunk", "develop", "gh-pages", "head", "HEAD", "release", "Release", "release/1.0", "release-1", "release.2", "release_x", "RELEASE/x", "refs/heads/release/2",
        ] {
            assert!(is_protected_branch(name, None), "{name}");
        }
        for name in ["wip/feat-x", "feat/x", "fix/y", "chore/z", "docs/a", "mainline", "releasenotes", "released", "develop-x", "my/main", "refs/heads/feat/x", "v1"] {
            assert!(!is_protected_branch(name, None), "{name}");
        }
        // Origin's own default branch, whatever it is called, without case.
        assert!(is_protected_branch("dev", Some("dev")));
        assert!(is_protected_branch("refs/heads/Dev", Some("refs/heads/dev")));
        assert!(is_protected_branch("stable/next", Some("Stable/Next")));
        assert!(!is_protected_branch("dev", Some("stable")));
        assert!(!is_protected_branch("dev", Some("  ")));
        // Never unprotected by another default.
        assert!(is_protected_branch("main", Some("dev")));
    }

    #[test]
    fn release_tags_are_protected_and_redpill_builds_and_other_tags_are_not() {
        for tag in ["v1.4.0", "V2.0.0", "v1", "v0.9.1-rc.1", "refs/tags/v1.4.0", " v3.1.4 ", "v1.4.0-REDPILL.1"] {
            assert!(is_protected_tag(tag), "{tag}");
        }
        for tag in ["v1.4.0-redpill.1", "refs/tags/v2.0.0-redpill.3", "v", "version", "vx1", "1.4.0", "release-notes", "snapshot", "x/v1", "nightly-2026-12-20"] {
            assert!(!is_protected_tag(tag), "{tag}");
        }
    }

    #[test]
    fn ai_trailers_are_found_and_prose_is_not() {
        for line in [
            "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>",
            "  co-authored-by : Claude 4 <x@example.com>",
            "Co-authored-by: Codex <codex@openai.com>",
            "Co-authored-by: claude[bot] <209825114+claude[bot]@users.noreply.github.com>",
            "Generated-by: Gemini",
            "Assisted-by: GPT-5",
            "Helped-by: gpt4 <x@example.com>",
            "🤖 Generated with [Claude Code](https://claude.com/claude-code)",
            "> generated with Cursor",
            "Generated with Amp",
            "Generated by amp.",
            "Generated with opencode",
            "🤖 Generated with [opencode](https://opencode.ai)",
            "Co-authored-by: Jane Doe (aider) <jane@example.com>",
            "Assisted-by: Claude:claude-opus-5-5",
            "Co-developed-by: Claude Opus 5.5 <noreply@anthropic.com>",
            "Co-authored-by: factory-droid[bot] <138933559+factory-droid[bot]@users.noreply.github.com>",
            "Co-authored-by: GitHub Copilot <x@example.com>",
        ] {
            assert!(ai_trailer(line), "{line:?}");
        }
        for line in [
            "Co-authored-by: Claude Dupont <claude.dupont@example.com>",
            "Co-authored-by: Haider Ali <haider@example.com>",
            "Generated by amplify.sh, not by hand.",
            "Drop duplicate items generated by Codex app-server.",
            "Regenerated with Claude Code by hand",
            "fix: lint the files generated with claude-gen",
            "Reviewed-by: Claude Code",
            "Co-authored-by Claude Code",
            "Co-authored-by: Jane Doe <jane@anthropic.com>",
            "Signed-off-by: Sam Altman <sam@openai.com>",
            "Co-authored-by: Mara Gemini <mara@example.com>",
            "Co-authored-by: Claude Coderre <cc@example.com>",
            "Co-authored-by: Mara <mara@codexsoftware.com>",
            "Co-authored-by: Claude (Jay) Dupont <c@example.com>",
            "",
        ] {
            assert!(!ai_trailer(line), "{line:?}");
        }
    }

    #[test]
    fn ai_identities_are_found_and_people_are_not() {
        for (name, email) in [
            ("Claude (workhorse)", "abdullah@example.com"),
            ("Claude(reviewer)", "x@example.com"),
            ("Claude Opus 5.5", "x@example.com"),
            ("claude-code", "x@example.com"),
            ("Codex CLI", "x@example.com"),
            ("Gemini Code Assist", "x@example.com"),
            ("cursoragent", "x@example.com"),
            ("copilot[bot]", "x@example.com"),
            ("devin-ai-integration", "x@example.com"),
            ("Jane", "noreply@anthropic.com"),
            ("Codex", "codex@openai.com"),
            ("x", "209825114+claude[bot]@users.noreply.github.com"),
            ("x", "198982749+Copilot@users.noreply.github.com"),
            ("x", "161369871+google-labs-jules[bot]@users.noreply.github.com"),
            ("x", "claude@users.noreply.github.com"),
            ("Jane Doe (aider)", "jane@example.com"),
            ("factory-droid[bot]", "x@example.com"),
            ("Claude:claude-opus-5-5", "x@example.com"),
        ] {
            assert!(ai_identity(name, email), "{name} <{email}>");
        }
        for (name, email) in [
            ("Abdullah1738", "12951142+Abdullah1738@users.noreply.github.com"),
            ("Claude", "claude@example.com"),
            ("Claude Dupont", "claude.dupont@example.com"),
            ("Amparo Ruiz", "amparo@example.com"),
            ("Cursor Smith", "cs@example.com"),
            ("Jane", "jane@anthropic.com"),
            ("Devin Botha", "d@example.com"),
            ("Claude Clifford", "c@example.com"),
            ("Jules Clinton", "j@example.com"),
            ("Devin Cline", "d@example.com"),
            ("Claude Coderre", "c@example.com"),
            ("Claude Botelho", "c@example.com"),
            ("Claude-Aimé Dupont", "c@example.com"),
            ("Jules-Aimé Martin", "j@example.com"),
            ("Claude (Jay) Dupont", "c@example.com"),
            ("x", "12+octo[bot]@users.noreply.github.com"),
            ("x", "abc+claude[bot]@users.noreply.github.com"),
            ("", ""),
        ] {
            assert!(!ai_identity(name, email), "{name} <{email}>");
        }
    }
}
