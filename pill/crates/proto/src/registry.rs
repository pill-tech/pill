//! The thread work registry: what each project thread and Hive thread says
//! it is doing, its title and short description over time, and where it
//! sits in the tree of threads that started it.
//!
//! The record registers a thread itself from its first message (or, for a
//! project's thread, as its first turn starts); a thread says more with
//! `thread.register` (or the registration fields of `thread.create`). The
//! record keeps the current snapshot and a history of every change of
//! title, description or paths (an automatic registration nobody has
//! touched takes the thread's new name in place), and
//! works the lineage out itself from the threads' rows, so no agent can
//! claim a parent it does not have. Other threads read it with
//! `threads.index`; Memory finds threads by any title or description they
//! ever had (`recall.search`).
//!
//! Nothing here is shown on a screen: it is for agents.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::*;
use crate::rows::{Actor, ParentAs, Reaching};

/// The most Unicode characters in a registered title.
pub const MAX_REG_TITLE_CHARS: usize = 80;
/// The most Unicode characters in a registered short description.
pub const MAX_REG_DESC_CHARS: usize = 180;

/// What a registration refused by its compare-and-set (`thread.register`'s
/// `expect_revision`) is refused with, first: it moved since it was read.
pub const REGISTRATION_MOVED: &str = "the registration moved since it was read";
/// The most focus paths a registration names.
pub const MAX_REG_PATHS: usize = 12;
/// The most Unicode characters in one focus path.
pub const MAX_REG_PATH_CHARS: usize = 120;
/// The most Unicode characters in a lineage note.
pub const MAX_REG_LINEAGE_NOTE_CHARS: usize = 120;
/// How stale a registration may get before its thread is nudged: an hour.
pub const DEFAULT_REGISTRY_NUDGE_MS: i64 = 3_600_000;
/// The shortest nudge interval a running hub takes.
pub const MIN_REGISTRY_NUDGE_MS: i64 = 60_000;
/// The most parents a lineage is walked through.
pub const MAX_LINEAGE_DEPTH: usize = 64;

/// Why a registration was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RegReason {
    // Plain comments, never doc comments: a variant's doc comment would turn
    // the tool's `reason` schema into a `oneOf` of described constants.
    // A thread's first registration.
    Initial,
    // A later revision that names no other reason.
    Update,
    // Answering an hourly check-in, or confirming it is still current.
    HourlyRefresh,
    // The thread's work is done. Persists: the first `finish` over a latest
    // revision that says otherwise is a revision of its own (same fields or
    // not); said again, it writes nothing. It stays the latest reason until
    // any who may register the thread (itself, one that started it, its
    // project's Hive, the member) registers it again under another reason
    // with changed fields or (but for `HourlyRefresh`) its focus paths given,
    // the same or not. The same title and description with the paths left out
    // only confirm it, and the hub's own summary of a Discussion keeps it.
    // Its focus paths are kept, but hold no work back until then. At rest, a
    // finished thread is told of a stale-work change on its next turn, never
    // woken for it; running, it is steered as any other.
    Finish,
}

impl RegReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            RegReason::Initial => "initial",
            RegReason::Update => "update",
            RegReason::HourlyRefresh => "hourly_refresh",
            RegReason::Finish => "finish",
        }
    }

    pub fn parse(text: &str) -> Option<RegReason> {
        match text {
            "initial" => Some(RegReason::Initial),
            "update" => Some(RegReason::Update),
            "hourly_refresh" => Some(RegReason::HourlyRefresh),
            "finish" => Some(RegReason::Finish),
            _ => None,
        }
    }
}

/// Where a thread sits among the threads that started it, as the record
/// works it out from their rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadLineage {
    /// Top-most ancestor thread (this thread's own id when it is a root).
    pub root: ThreadId,
    /// The thread that started it: its parent when it is a helper or a
    /// handoff, else the thread of its own project it was started from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ThreadId>,
    /// Set when the parent is a helper's or a handoff's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_as: Option<ParentAs>,
    /// The chain `[root, ..., parent]`; empty for a root. Cycle-guarded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ancestors: Vec<ThreadId>,
    /// 0 for a root, 1 for its direct child, and so on.
    pub depth: u16,
    /// Where the thread came from: `member`, `hub`, `channel`, `routine`,
    /// `thread` or `import`.
    pub origin_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<OutcomeId>,
    /// The agent's own words about why it was started (at most 120
    /// characters). Never takes the place of the ids above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One revision of a registration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRegRevision {
    pub seq: u32,
    pub at: Millis,
    pub title: String,
    pub short_desc: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_paths: Vec<String>,
    pub by: Actor,
    pub reason: RegReason,
}

/// A thread's registration as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRegistration {
    pub thread: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// The compartment of its project when it was last written. Isolation
    /// is never decided from this copy: always from the live rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartment: Option<CompartmentId>,
    /// The thread's state, kept in step with its row.
    pub state: String,
    pub current_title: String,
    pub current_desc: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_paths: Vec<String>,
    pub lineage: ThreadLineage,
    pub registered_at: Millis,
    pub updated_at: Millis,
    pub verified_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_nudged_at: Option<Millis>,
    pub revision_count: u32,
}

impl ThreadRegistration {
    /// When it was last known to be current.
    pub fn last_fresh_at(&self) -> Millis {
        self.verified_at.max(self.updated_at).max(self.registered_at)
    }
}

/// A title or description as the record keeps it: no whitespace at either
/// end, and each run of line breaks, tabs and the other line and page
/// separators inside (vertical tab, form feed, next line, line and
/// paragraph separator), with the spaces around it, one space.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // A break was seen: the spaces before it are dropped, and those after
    // it, and one space stands for them all.
    let mut breaking = false;
    for ch in text.trim().chars() {
        if is_break(ch) {
            breaking = true;
            continue;
        }
        if breaking {
            if ch == ' ' {
                continue;
            }
            while out.ends_with(' ') {
                out.pop();
            }
            out.push(' ');
            breaking = false;
        }
        out.push(ch);
    }
    out
}

/// `text` cut to at most `most` Unicode characters, ending in `…`, at the
/// last word boundary that keeps at least half of it; past that (one long
/// token), at a character boundary. Never mid-codepoint. `None` when it
/// already fits, so nothing was cut.
pub fn cut_at_word(text: &str, most: usize) -> Option<String> {
    if text.chars().count() <= most {
        return None;
    }
    if most == 0 {
        return Some(String::new());
    }
    // Room for the `…`.
    let keep = most - 1;
    let head: String = text.chars().take(keep).collect();
    let next_is_space = text.chars().nth(keep).is_some_and(char::is_whitespace);
    let at_word = match next_is_space {
        true => Some(head.len()),
        false => head.char_indices().rev().find(|(_, c)| c.is_whitespace()).map(|(i, _)| i),
    };
    let cut = match at_word {
        Some(at) if head[..at].chars().count() * 2 >= keep => &head[..at],
        _ => head.as_str(),
    };
    let mut out = cut.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '–' | '—')).to_owned();
    if out.is_empty() {
        out = head;
    }
    out.push('…');
    Some(out)
}

/// A character that ends a line or a page, or a tab.
fn is_break(ch: char) -> bool {
    matches!(ch, '\r' | '\n' | '\t' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// A registration's fields, checked and in the record's form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegFields {
    pub title: String,
    pub short_desc: String,
    pub focus_paths: Vec<String>,
    pub note: Option<String>,
    /// What was cut to fit, said for the caller: a title over
    /// [`MAX_REG_TITLE_CHARS`] or a short description over
    /// [`MAX_REG_DESC_CHARS`] is cut at a word, not refused.
    pub cut: Option<String>,
}

/// Checks and normalizes what a thread registers. A title over
/// [`MAX_REG_TITLE_CHARS`] or a short description over
/// [`MAX_REG_DESC_CHARS`] is cut at a word boundary (`cut` says so);
/// anything else too long is refused, the refusal saying by how much.
pub fn reg_fields(
    title: &str,
    short_desc: &str,
    focus_paths: &[String],
    note: Option<&str>,
) -> Result<RegFields, String> {
    let title = one_line(title);
    let short_desc = one_line(short_desc);
    let count = |text: &str| text.chars().count();
    if title.is_empty() {
        return Err("a registration's title cannot be empty".into());
    }
    // A title over the cap is cut at a word, as a short description is,
    // and the cut title is said back; one that fits is kept as it is.
    let mut cuts: Vec<String> = Vec::new();
    let title = match cut_at_word(&title, MAX_REG_TITLE_CHARS) {
        Some(shorter) => {
            cuts.push(format!(
                "`title` was {} characters, over {MAX_REG_TITLE_CHARS}: cut to {}, ending in `…` (\"{shorter}\")",
                count(&title),
                count(&shorter)
            ));
            shorter
        }
        None => title,
    };
    if short_desc.is_empty() {
        return Err("a registration's short description cannot be empty".into());
    }
    let short_desc = match cut_at_word(&short_desc, MAX_REG_DESC_CHARS) {
        Some(shorter) => {
            cuts.push(format!(
                "`short_desc` was {} characters, over {MAX_REG_DESC_CHARS}: cut to {}, ending in `…`",
                count(&short_desc),
                count(&shorter)
            ));
            shorter
        }
        None => short_desc,
    };
    let cut = (!cuts.is_empty()).then(|| cuts.join("; "));
    if focus_paths.len() > MAX_REG_PATHS {
        return Err(format!(
            "a registration names at most {MAX_REG_PATHS} focus paths; this one names {}",
            focus_paths.len()
        ));
    }
    let mut paths: Vec<String> = Vec::with_capacity(focus_paths.len());
    for path in focus_paths {
        let path = one_line(path);
        if path.is_empty() {
            return Err("a focus path cannot be empty".into());
        }
        if count(&path) > MAX_REG_PATH_CHARS {
            return Err(format!(
                "a focus path is at most {MAX_REG_PATH_CHARS} characters; `{}…` is {}",
                path.chars().take(24).collect::<String>(),
                count(&path)
            ));
        }
        validate_focus_path(&path)?;
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    let note = match note.map(one_line) {
        Some(note) if note.is_empty() => None,
        Some(note) if count(&note) > MAX_REG_LINEAGE_NOTE_CHARS => {
            return Err(format!(
                "a lineage note is at most {MAX_REG_LINEAGE_NOTE_CHARS} characters; this one is {}",
                count(&note)
            ))
        }
        other => other,
    };
    Ok(RegFields {
        title,
        short_desc,
        focus_paths: paths,
        note,
        cut,
    })
}

/// The fewest segments a relative folder needs to be a focus path: a
/// leaf folder (`crates/hub/src/runner`), never a repo, crate or app root.
pub const MIN_FOCUS_DIR_DEPTH: usize = 4;

/// Extensionless file names a focus path may end in (compared without
/// case): build files, wrappers, the usual top-level documents and checksum
/// manifests (`SHA256SUMS`), names no folder goes by.
const EXTENSIONLESS_FILES: &[&str] = &[
    "makefile",
    "dockerfile",
    "containerfile",
    "justfile",
    "procfile",
    "brewfile",
    "gemfile",
    "rakefile",
    "vagrantfile",
    "jenkinsfile",
    "podfile",
    "pipfile",
    "gradlew",
    "mvnw",
    "license",
    "copying",
    "notice",
    "readme",
    "codeowners",
    "authors",
    "patents",
    "sha256sums",
    "sha512sums",
    "sha384sums",
    "sha1sums",
    "md5sums",
    "b2sums",
    "blake2sums",
    "shasums",
];

/// Extensionless file names a focus path may end in only as written,
/// upper case: in lower case each is as often a folder (`build`,
/// `workspace`, `changelog`, `checksums`).
const EXACT_EXTENSIONLESS_FILES: &[&str] = &[
    "BUILD",
    "WORKSPACE",
    "VERSION",
    "OWNERS",
    "MAINTAINERS",
    "CHANGELOG",
    "CHECKSUMS",
    "MANIFEST",
    "CNAME",
    "THIRD_PARTY_NOTICES",
];

/// Extensionless file names that may carry a suffix after `-` or `.`
/// (`LICENSE-MIT`, `COPYING.LESSER`), compared without case.
const SUFFIXED_FILES: &[&str] = &["license", "copying"];

/// Version-control folders: never a focus path, alone or as its leaf
/// (compared without case).
const VCS_DIRS: &[&str] = &[".git", ".hg", ".svn"];

/// Tools' settings folders that look like dotfiles: never a focus path's
/// leaf (compared without case); a file in one (`.github/workflows/ci.yml`)
/// is.
const DOT_DIRS: &[&str] = &[".github", ".gitlab", ".cargo", ".config", ".vscode", ".idea"];

/// Folder names that, as the last of exactly [`MIN_FOCUS_DIR_DEPTH`]
/// segments, still name a whole crate or package's sources (compared
/// without case).
const SOURCE_ROOTS: &[&str] = &["src", "lib"];

/// Folders whose entries are scripts or programs, usually without an
/// extension (`bin/setup`, `scripts/boat-rust`), compared without case.
const SCRIPT_DIRS: &[&str] = &["bin", "sbin", "scripts", "script", "hooks"];

/// Whether `segment` is one of `names`, whatever its case.
fn one_of(names: &[&str], segment: &str) -> bool {
    names.iter().any(|name| segment.eq_ignore_ascii_case(name))
}

/// Whether one path segment names a specific file, by its shape: a name
/// with a non-empty stem and an ASCII letters-and-digits extension
/// (`check_in.rs`, `foo.test.mjs`), a known extensionless file (`Makefile`,
/// `LICENSE`, `LICENSE-MIT`), or a dotfile (`.gitattributes`) that is not a
/// version-control or tool settings folder.
fn is_file_leaf(segment: &str) -> bool {
    if segment.is_empty() || segment == "." || segment == ".." {
        return false;
    }
    if one_of(VCS_DIRS, segment) || one_of(DOT_DIRS, segment) {
        return false;
    }
    if one_of(EXTENSIONLESS_FILES, segment) || EXACT_EXTENSIONLESS_FILES.contains(&segment) {
        return true;
    }
    let lower = segment.to_ascii_lowercase();
    let suffixed = SUFFIXED_FILES.iter().any(|name| {
        lower.strip_prefix(name).and_then(|rest| rest.strip_prefix(['-', '.'])).is_some_and(|suffix| !suffix.is_empty())
    });
    if suffixed {
        return true;
    }
    if segment.starts_with('.') {
        return segment.len() > 1;
    }
    match segment.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()),
        None => false,
    }
}

/// Whether the last two of a path's `segments` name a script in a
/// scripts folder (`bin/setup`, `pill/scripts/boat-rust`): an
/// extensionless name, not itself a folder of that kind, a source root or
/// a dot name, right under one of [`SCRIPT_DIRS`].
fn is_script(segments: &[&str]) -> bool {
    let [.., parent, leaf] = segments else { return false };
    one_of(SCRIPT_DIRS, parent)
        && !leaf.starts_with('.')
        && !leaf.contains('.')
        && !one_of(SCRIPT_DIRS, leaf)
        && !one_of(SOURCE_ROOTS, leaf)
        && !one_of(VCS_DIRS, leaf)
}

/// Whether `path` (already with `\` read as `/`) starts at a root: `/`,
/// `//` (UNC), `~` or a Windows drive (`C:`).
fn rooted(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('~') || drive_prefix(path)
}

/// Whether `path` starts with a Windows drive letter and colon.
fn drive_prefix(path: &str) -> bool {
    let mut chars = path.chars();
    matches!((chars.next(), chars.next()), (Some(letter), Some(':')) if letter.is_ascii_alphabetic())
}

/// The advice every refused focus path ends with.
const FOCUS_PATH_ADVICE: &str = "name a specific file (`src/main.rs`, `crates/hub/src/runner/mod.rs`, `Cargo.toml`) or a leaf folder at least 4 levels deep relative to the repo (`crates/hub/src/runner`), not a 4-level one ending in `src` or `lib`, or register `focus_paths: []` for a read-only or coordinating thread";

/// What one written path names, by its shape, once the checks focus
/// and touch paths share have passed ([`path_shape`]).
enum PathShape<'a> {
    /// A specific file or a script: narrow enough wherever it sits.
    Pinned,
    /// A relative folder, by its named segments.
    Folder(Vec<&'a str>),
}

/// The checks focus and touch paths share, on a path already trimmed and
/// with `\` read as `/` (and not empty): never a root, a dot or a tilde, a
/// `..` segment, a wildcard, a version-control or tool settings folder;
/// rooted paths only as a specific file or a script at least three
/// segments down. `Err` says why it is refused.
fn path_shape(normalized: &str) -> Result<PathShape<'_>, String> {
    if matches!(normalized, "/" | "//" | "." | "./" | ".." | "../" | "~" | "~/") {
        return Err("a root, dot or home folder".into());
    }
    if drive_prefix(normalized) && normalized[2..].trim_matches('/').is_empty() {
        return Err("a drive root".into());
    }
    if normalized.contains(['*', '?']) {
        return Err("a wildcard pattern".into());
    }
    let absolute = rooted(normalized);
    // The named segments, without the root marker (`~`, `C:`) and without
    // `.` (the same folder) or empty segments (`a//b`, a trailing `/`).
    let mut segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    if segments.contains(&"..") {
        return Err("a path that climbs out with `..`".into());
    }
    if absolute && segments.first().is_some_and(|first| *first == "~" || drive_prefix(first)) {
        segments.remove(0);
    }
    let Some(&leaf) = segments.last() else {
        return Err("a root, dot or home folder".into());
    };
    if one_of(VCS_DIRS, leaf) {
        return Err("a version-control folder".into());
    }
    if one_of(DOT_DIRS, leaf) {
        return Err("a tool's settings folder".into());
    }
    let file = is_file_leaf(leaf);
    if absolute {
        if (file && segments.len() >= 2) || (is_script(&segments) && segments.len() >= 3) {
            return Ok(PathShape::Pinned);
        }
        return Err("an absolute folder (a mount, home or repo root)".into());
    }
    if file || is_script(&segments) {
        return Ok(PathShape::Pinned);
    }
    Ok(PathShape::Folder(segments))
}

/// How a folder `depth` segments deep is said: `a folder only 2 levels deep`.
fn too_shallow(depth: usize) -> String {
    format!("a folder only {depth} level{} deep", if depth == 1 { "" } else { "s" })
}

/// Checks that one focus path is narrow enough to say what a thread
/// touches, by its shape only (no repo, folder or role is named here):
///
/// - never a root, a dot or a tilde (`/`, `.`, `~`, `C:`), a `..` segment,
///   a wildcard (`*`, `?`) or a version-control folder (`.git`);
/// - absolute, `~` or drive paths only when they end in a specific file
///   (`/srv/repo/src/main.rs`) or a script under a scripts folder at least
///   three segments down (`/srv/repo/scripts/deploy`, never `/bin/sh`): a
///   mount prefix makes any folder look deep;
/// - relative paths: any specific file (`README.md`, `src/main.rs`), a
///   script right under a scripts folder (`bin/setup`,
///   `pill/scripts/boat-rust`), or a folder of at least
///   [`MIN_FOCUS_DIR_DEPTH`] segments whose last, at exactly that depth, is
///   not a bare source root (`src`, `lib`).
///
/// A file is told from a folder by its name alone (nothing is read on any
/// disk): a name with an extension, a known extensionless file
/// (`Makefile`, `LICENSE-MIT`; `BUILD`, `CHANGELOG` only in upper case, as
/// their lower case names folders as often), a dotfile, or an
/// extensionless name right under `bin`, `sbin`, `scripts`, `script` or
/// `hooks`. So a folder named like a file (`v1.2`, `bin/assets`) passes,
/// and a file named like a folder elsewhere (`docs/notes`) needs a deeper
/// path; tools' settings folders (`.github`, `.vscode`) are never taken
/// for dotfiles.
/// Names of folders are compared without case (`SRC`, `.Git`).
///
/// `\` reads as `/`. An empty list of focus paths is always fine; this
/// checks one path. Only what is written is checked: paths already kept
/// are read as they are.
pub fn validate_focus_path(path: &str) -> Result<(), String> {
    let normalized = path.trim().replace('\\', "/");
    let refuse = |why: &str| Err(format!("focus path `{path}` is {why}: {FOCUS_PATH_ADVICE}"));
    if normalized.is_empty() {
        return Err("a focus path cannot be empty".into());
    }
    let segments = match path_shape(&normalized) {
        Ok(PathShape::Pinned) => return Ok(()),
        Ok(PathShape::Folder(segments)) => segments,
        Err(why) => return refuse(&why),
    };
    if segments.len() < MIN_FOCUS_DIR_DEPTH {
        return refuse(&too_shallow(segments.len()));
    }
    if segments.len() == MIN_FOCUS_DIR_DEPTH && segments.last().is_some_and(|leaf| one_of(SOURCE_ROOTS, leaf)) {
        return refuse("a whole crate or package's source root");
    }
    Ok(())
}

/// Whether one focus path passes [`validate_focus_path`]: how a path kept
/// before the check existed is weighed (it is ignored when it would not).
pub fn is_valid_focus_path(path: &str) -> bool {
    validate_focus_path(path).is_ok()
}

/// The fewest segments a relative folder needs to be an item's `touches`
/// path: a nested leaf folder (`pill/client/app/src/asks/new-drawer`),
/// never a repo, crate, app or feature root. One deeper than
/// [`MIN_FOCUS_DIR_DEPTH`]: an item's touches block every ready item
/// that overlaps them, so a broad one stalls a whole queue.
pub const MIN_TOUCH_DIR_DEPTH: usize = 5;

/// Folders holding a whole package's sources or tests (compared without
/// case): never a `touches` folder's leaf nor its leaf's parent, at any
/// depth (`pill/crates/hub/src`, `pill/client/app/src/asks`).
const CONTAINER_ROOTS: &[&str] = &["src", "lib", "test", "tests", "__tests__", "spec", "specs", "e2e"];

/// The advice every refused `touches` path ends with.
const TOUCH_PATH_ADVICE: &str = "name the specific files the work changes (`pill/crates/hub/src/runner/mod.rs`, `pill/client/app/src/asks/AskCard.tsx`, `pill/Cargo.toml`) or a nested leaf folder at least 5 levels deep that is neither a `src`/`lib`/`test`/`tests`/`e2e` folder nor a feature folder right under one (`pill/client/app/src/asks/new-drawer`), or set `touches: []` to clear the item's scope";

/// Checks that one path an item `touches` is narrow enough to block only
/// the work that truly overlaps it, by its shape only, as
/// [`validate_focus_path`] does with the same shared checks (roots, `..`,
/// wildcards, version-control and settings folders; rooted paths only as
/// a specific file or a script), but stricter on relative folders, which
/// are refused when:
///
/// - their leaf is a sources or tests folder (`src`, `lib`, `test`,
///   `tests`, `__tests__`, `spec`, `specs`, `e2e`; without case) at any
///   depth (`pill/crates/hub/src`, `pill/client/app/e2e`);
/// - their leaf sits right under one of those, a whole
///   feature or suite (`pill/client/app/src/asks`,
///   `pill/crates/hub/src/runner`);
/// - they are under [`MIN_TOUCH_DIR_DEPTH`] segments deep (`crates/hub`,
///   `pill/client/app/styles`).
///
/// Any specific file or script passes (`README.md`,
/// `pill/scripts/boat-rust`). An empty list of touches is always fine;
/// this checks one path. Only what is written is checked: touches already
/// kept are read as they are.
pub fn validate_touch_path(path: &str) -> Result<(), String> {
    let normalized = path.trim().replace('\\', "/");
    let refuse = |why: &str| Err(format!("`touches` path `{path}` is {why}: {TOUCH_PATH_ADVICE}"));
    if normalized.is_empty() {
        return Err("a `touches` path cannot be empty".into());
    }
    let segments = match path_shape(&normalized) {
        Ok(PathShape::Pinned) => return Ok(()),
        Ok(PathShape::Folder(segments)) => segments,
        Err(why) => return refuse(&why),
    };
    let [.., leaf] = segments.as_slice() else {
        return refuse("a root, dot or home folder");
    };
    if one_of(CONTAINER_ROOTS, leaf) {
        return refuse(&format!("a whole `{leaf}` folder, every source or test under it"));
    }
    let parent = segments.len().checked_sub(2).map(|at| segments[at]);
    if let Some(parent) = parent.filter(|parent| one_of(CONTAINER_ROOTS, parent)) {
        return refuse(&format!("a whole feature or suite folder right under `{parent}`"));
    }
    if segments.len() < MIN_TOUCH_DIR_DEPTH {
        return refuse(&too_shallow(segments.len()));
    }
    Ok(())
}

/// Whether one `touches` path passes [`validate_touch_path`].
pub fn is_valid_touch_path(path: &str) -> bool {
    validate_touch_path(path).is_ok()
}

/// The sealed compartments any side of a thread's work sits in.
pub fn sealed_in(reaching: &Reaching) -> BTreeSet<CompartmentId> {
    reaching
        .sides()
        .filter(|side| side.sealed)
        .filter_map(|side| side.compartment.clone())
        .collect()
}

/// Whether any side is sealed in no known compartment: a parent that could
/// not be found, or past `ROOT_DEPTH` (`reaching_of` reads it as sealed
/// outside every project), so which wall the work is on is not known and it
/// is held as straddling. `Reaching::unknown_wall`, as a free function.
pub fn unknown_wall(reaching: &Reaching) -> bool {
    reaching.unknown_wall()
}

/// Whether work is outside every sealed compartment: no side of it is
/// sealed. Ask this, never `sealed_in(reaching).is_empty()`, for "is this
/// work open?": `sealed_in` names only known compartments, so it is empty
/// for work under a parent that could not be found or lies past
/// `ROOT_DEPTH` (sealed on an unknown wall), which is not open.
/// Agrees with `wall_of(reaching) == Wall::Open`.
pub fn is_open(reaching: &Reaching) -> bool {
    !reaching.sealed()
}

/// Whether a thread whose work is `viewer` may see a thread whose work is
/// `other` in the registry or in Memory.
///
/// A thread outside every sealed compartment sees no thread with any side
/// (itself, a parent or its root) in one. A thread with a side in a sealed
/// compartment sees sealed threads only when it is wholly inside one: every
/// side of it in a project is in that one sealed compartment. It then sees
/// only threads wholly inside that same compartment, never one outside it,
/// even when it asks for every project. A thread that straddles (an open
/// project's thread under a sealed parent, or one with sides in two sealed
/// compartments) sees no sealed thread and no open one, so it bridges
/// nothing. A sealed parent anywhere between a thread and its root counts,
/// so a chain through a sealed thread is never skipped. A side outside
/// every project (a helper outside projects, held to its root) is in no
/// compartment and decides nothing.
pub fn sees_thread(viewer: &Reaching, other: &Reaching) -> bool {
    // A side sealed in no compartment (a root that could not be found) is
    // on no wall: neither sees nor is seen.
    if unknown_wall(viewer) || unknown_wall(other) {
        return false;
    }
    let mine = sealed_in(viewer);
    let theirs = sealed_in(other);
    if mine.is_empty() {
        return theirs.is_empty();
    }
    let (Some(only), 1) = (mine.first(), mine.len()) else {
        return false;
    };
    let wholly_in = |work: &Reaching| {
        work.sides().all(|side| {
            side.project.is_none() || (side.sealed && side.compartment.as_ref() == Some(only))
        })
    };
    theirs == mine && wholly_in(viewer) && wholly_in(other)
}

/// Which side of a sealed compartment's wall work is on: outside every
/// sealed compartment, wholly inside one, or across a wall (sides in two
/// sealed compartments, or a sealed side and an open project's side).
/// Work on one wall sees (`sees_thread`) exactly the work on the same wall;
/// work that straddles sees none.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Wall {
    Open,
    Sealed(CompartmentId),
    Straddle,
}

impl Wall {
    /// The wall a row keeps as an optional compartment: none is open.
    pub fn kept(compartment: Option<&CompartmentId>) -> Wall {
        match compartment {
            Some(c) => Wall::Sealed(c.clone()),
            None => Wall::Open,
        }
    }

    /// The compartment a row on this wall keeps: none when open, and none
    /// for work across a wall, which no row is ever on.
    pub fn compartment(&self) -> Option<&CompartmentId> {
        match self {
            Wall::Sealed(c) => Some(c),
            Wall::Open | Wall::Straddle => None,
        }
    }

    /// The walls of several sides of one piece of work, taken together:
    /// their one wall when they agree, else across a wall.
    pub fn joined(walls: impl IntoIterator<Item = Wall>) -> Wall {
        let mut out: Option<Wall> = None;
        for wall in walls {
            out = match out {
                None => Some(wall),
                Some(seen) if seen == wall => Some(seen),
                Some(_) => return Wall::Straddle,
            };
        }
        out.unwrap_or(Wall::Open)
    }
}

/// The wall work whose sides are `reaching` is on, as `sees_thread` reads
/// it: open when no side is sealed; sealed in `c` when `c` is the only
/// sealed compartment and every side in a project is sealed in it; across
/// a wall otherwise.
pub fn wall_of(reaching: &Reaching) -> Wall {
    if unknown_wall(reaching) {
        return Wall::Straddle;
    }
    let sealed = sealed_in(reaching);
    if sealed.is_empty() {
        return Wall::Open;
    }
    let (Some(only), 1) = (sealed.first(), sealed.len()) else {
        return Wall::Straddle;
    };
    let wholly_in = reaching
        .sides()
        .all(|side| side.project.is_none() || (side.sealed && side.compartment.as_ref() == Some(only)));
    if wholly_in {
        Wall::Sealed(only.clone())
    } else {
        Wall::Straddle
    }
}

/// A time given to a read: epoch milliseconds, or ISO-8601 text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TimestampArg {
    Millis(Millis),
    Text(String),
}

impl TimestampArg {
    /// The time in UTC milliseconds. Text is `YYYY-MM-DD`, or that with
    /// `THH:MM[:SS[.fff]]` and `Z` or `±HH:MM` (no zone: UTC). Digits alone
    /// are milliseconds.
    pub fn millis(&self) -> Result<Millis, String> {
        match self {
            TimestampArg::Millis(ms) => Ok(*ms),
            TimestampArg::Text(text) => parse_iso8601(text.trim())
                .ok_or_else(|| format!("`{text}` is not a time: give epoch milliseconds or ISO-8601 such as 2026-11-27T09:00:00Z")),
        }
    }
}

fn digits(text: &str) -> Option<i64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_iso8601(text: &str) -> Option<Millis> {
    if let Some(ms) = digits(text) {
        return Some(ms);
    }
    let (date, rest) = match text.find(['T', 't', ' ']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let mut parts = date.split('-');
    let (y, m, d) = (digits(parts.next()?)?, digits(parts.next()?)?, digits(parts.next()?)?);
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || date.len() != 10 {
        return None;
    }
    let mut ms = days_from_civil(y, m, d) * 86_400_000;
    let Some(rest) = rest else { return Some(ms) };
    // The zone, at the end.
    let (clock, offset_min) = if let Some(clock) = rest.strip_suffix(['Z', 'z']) {
        (clock, 0)
    } else if let Some(at) = rest.rfind(['+', '-']) {
        let (clock, zone) = rest.split_at(at);
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let zone = &zone[1..];
        let (zh, zm) = match zone.split_once(':') {
            Some((h, m)) => (digits(h)?, digits(m)?),
            None if zone.len() == 4 => (digits(&zone[..2])?, digits(&zone[2..])?),
            None => (digits(zone)?, 0),
        };
        if zh > 23 || zm > 59 {
            return None;
        }
        (clock, sign * (zh * 60 + zm))
    } else {
        (rest, 0)
    };
    let (hms, frac) = match clock.split_once(['.', ',']) {
        Some((hms, frac)) => (hms, Some(frac)),
        None => (clock, None),
    };
    let mut fields = hms.split(':');
    let h = digits(fields.next()?)?;
    let mi = digits(fields.next()?)?;
    let s = match fields.next() {
        Some(s) => digits(s)?,
        None => 0,
    };
    if fields.next().is_some() || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let frac_ms = match frac {
        Some(frac) => {
            digits(frac)?;
            let mut three: String = frac.chars().take(3).collect();
            while three.len() < 3 {
                three.push('0');
            }
            digits(&three)?
        }
        None => 0,
    };
    ms += ((h * 60 + mi) * 60 + s) * 1000 + frac_ms - offset_min * 60_000;
    Some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::ReachCtx;

    #[test]
    fn a_line_has_no_breaks_and_no_outer_space() {
        assert_eq!(one_line("  Fix the\r\n\tgateway \n pick  "), "Fix the gateway pick");
        assert_eq!(one_line("a\n\n\nb"), "a b");
        assert_eq!(one_line("two  spaces kept"), "two  spaces kept");
        assert_eq!(one_line("\n\t "), "");
    }

    #[test]
    fn every_line_and_page_separator_is_one_space() {
        for sep in ['\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}'] {
            assert_eq!(one_line(&format!("a {sep} b")), "a b", "{:?}", sep);
            assert_eq!(one_line(&format!("{sep}a{sep}{sep}b{sep}")), "a b", "{:?}", sep);
        }
        assert_eq!(one_line("a\u{2028}\r\n\u{0085}\u{000C}b"), "a b");
        let fields = reg_fields("Fix\u{2029}it", "the\u{000B}gateway", &["src\u{0085}x.rs".into()], None).unwrap();
        assert_eq!((fields.title.as_str(), fields.short_desc.as_str()), ("Fix it", "the gateway"));
        assert_eq!(fields.focus_paths, ["src x.rs"]);
    }

    /// Hill-Climb 13A-2: a title over 80 characters is cut at a word, as a
    /// short description is, never refused: within 80 with its `…`, the
    /// cut (and the title kept) said in `cut`. One that fits is kept byte
    /// for byte, and a cut title passed again stays as it is.
    #[test]
    fn a_long_title_is_cut_at_a_word_and_said() {
        let count = |text: &str| text.chars().count();
        // 80: kept whole, nothing said.
        let eighty = format!("{} done", "Wave ".repeat(15));
        assert_eq!(count(&eighty), 80);
        let kept = reg_fields(&eighty, "d", &[], None).unwrap();
        assert_eq!((kept.title.as_str(), kept.cut.as_deref()), (eighty.as_str(), None));
        // 81 and 89 characters of words: cut at the last whole word.
        for extra in ["x", "ninechars"] {
            let long = format!("{} {extra}", "Wave ".repeat(15).trim_end());
            let long = format!("{long}{}", "s".repeat(81usize.saturating_sub(count(&long))));
            assert!((81..=89).contains(&count(&long)), "{}", count(&long));
            let cut = reg_fields(&long, "d", &[], None).unwrap();
            assert!(count(&cut.title) <= MAX_REG_TITLE_CHARS, "{}", cut.title);
            assert!(cut.title.ends_with("Wave…"), "{}", cut.title);
            assert!(long.starts_with(cut.title.trim_end_matches('…')), "{}", cut.title);
            let said = cut.cut.clone().expect("the cut is said");
            assert!(said.contains("`title`") && said.contains(&count(&long).to_string()) && said.contains(&cut.title), "{said}");
            // Idempotent: the cut title, registered again, stays.
            let again = reg_fields(&cut.title, "d", &[], None).unwrap();
            assert_eq!((again.title.as_str(), again.cut.as_deref()), (cut.title.as_str(), None));
        }
        // 89 characters exactly, as observed in the field.
        let observed = "Hill-Climb Wave 13A-2: board_read channel+threads assertion, title word-clip, and more";
        let observed = format!("{observed}{}", "!".repeat(89 - count(observed)));
        assert_eq!(count(&observed), 89);
        let cut = reg_fields(&observed, "d", &[], None).unwrap();
        assert!(count(&cut.title) <= MAX_REG_TITLE_CHARS && cut.title.ends_with('…'), "{}", cut.title);
        // One word of 90: cut at a character, 79 of it and the `…`.
        let word = "w".repeat(90);
        let cut = reg_fields(&word, "d", &[], None).unwrap();
        assert_eq!(cut.title, format!("{}…", "w".repeat(79)));
        assert_eq!(count(&cut.title), MAX_REG_TITLE_CHARS);
        // Multi-byte characters: never cut mid-codepoint.
        let cut = reg_fields(&"é".repeat(90), "d", &[], None).unwrap();
        assert_eq!(cut.title, format!("{}…", "é".repeat(79)));
        // Empty or blank: still refused.
        for blank in ["", "   ", "\n\t"] {
            assert!(reg_fields(blank, "d", &[], None).is_err(), "{blank:?}");
        }
        // Both cut: each said, in one note.
        let both = reg_fields(&word, &"d".repeat(200), &[], None).unwrap();
        let said = both.cut.expect("both cuts said");
        assert!(said.contains("`title`") && said.contains("`short_desc`"), "{said}");
    }

    #[test]
    fn fields_are_counted_in_characters_and_a_long_description_is_cut_at_a_word() {
        let desc = "é".repeat(MAX_REG_DESC_CHARS);
        assert!(desc.len() > MAX_REG_DESC_CHARS, "more bytes than characters");
        let ok = reg_fields("Title", &desc, &[], None).unwrap();
        assert_eq!(ok.short_desc.chars().count(), MAX_REG_DESC_CHARS);
        assert_eq!(ok.cut, None);
        // One token of 181 characters: cut at a character, never mid-codepoint.
        let over = format!("{desc}é");
        let cut = reg_fields("Title", &over, &[], None).unwrap();
        assert_eq!(cut.short_desc.chars().count(), MAX_REG_DESC_CHARS);
        assert!(cut.short_desc.ends_with("é…"), "{}", cut.short_desc);
        assert!(cut.cut.as_deref().is_some_and(|said| said.contains("181") && said.contains("cut to 180")), "{:?}", cut.cut);
        // Words: 181 characters cut at the last whole word, under the limit.
        let words = format!("{} tails", "word ".repeat(35));
        assert_eq!(words.chars().count(), 181);
        let cut = reg_fields("Title", &words, &[], None).unwrap();
        assert!(cut.short_desc.chars().count() <= MAX_REG_DESC_CHARS, "{}", cut.short_desc);
        assert!(cut.short_desc.ends_with("word…"), "{}", cut.short_desc);
        assert!(words.starts_with(cut.short_desc.trim_end_matches('…')));
        assert!(cut.cut.is_some());
        assert!(reg_fields(&"t".repeat(80), "d", &[], None).is_ok());
        assert!(reg_fields(" \n", "d", &[], None).is_err());
        assert!(reg_fields("t", "", &[], None).is_err());
        let paths: Vec<String> = vec!["a.rs".into(), " a.rs ".into(), "b.rs".into()];
        assert_eq!(reg_fields("t", "d", &paths, None).unwrap().focus_paths, ["a.rs", "b.rs"]);
        assert!(reg_fields("t", "d", &[" ".into()], None).is_err());
        let many: Vec<String> = (0..13).map(|n| n.to_string()).collect();
        assert!(reg_fields("t", "d", &many, None).is_err());
        assert!(reg_fields("t", "d", &["p".repeat(121)], None).is_err());
        assert!(reg_fields("t", "d", &[], Some(&"n".repeat(121))).is_err());
        assert_eq!(reg_fields("t", "d", &[], Some("  ")).unwrap().note, None);
    }

    /// An item's `touches` name specific files, scripts or nested leaf
    /// folders: never a crate, app, `src`/`tests` root nor a feature folder
    /// right under one, at any depth, each refusal saying what would do.
    #[test]
    fn a_touch_path_names_a_file_or_a_nested_leaf_folder() {
        for ok in [
            // Specific files and scripts, at any depth.
            "README.md",
            "Cargo.toml",
            "Makefile",
            ".gitattributes",
            "src/main.rs",
            "pill/crates/hub/src/runner/mod.rs",
            "pill/crates/record/src/check_in.rs",
            "pill/client/app/src/asks/AskCard.tsx",
            "pill/client/app/test/asks.test.ts",
            "pill/client/app/e2e/asks.spec.ts",
            ".github/workflows/ci.yml",
            "bin/setup",
            "pill/scripts/boat-rust",
            "./src/main.rs",
            "src\\main.rs",
            // Nested leaf folders, five segments and deeper, neither a
            // container nor right under one.
            "pill/client/app/src/asks/new-drawer",
            "pill/client/app/src/design/tokens",
            "pill/client/app/src/design/tokens/",
            "pill/crates/hub/src/runner/tools",
            "a/b/c/d/e",
            "pkg/a/b/src/x/y",
            // Rooted paths ending in a file or a deep script.
            "/srv/repo/src/main.rs",
            "~/code/app/main.rs",
            "C:\\work\\repo\\main.rs",
            "/srv/repo/scripts/deploy",
        ] {
            assert!(is_valid_touch_path(ok), "{ok} should pass: {:?}", validate_touch_path(ok));
        }
        // Each refused, with the reason it was.
        for (broad, why) in [
            // The incident's blockers.
            ("client/app/src/asks/", "right under `src`"),
            ("client/app/src/attach/", "right under `src`"),
            ("pill/client/app/src/design", "right under `src`"),
            ("pill/client/app/src/asks", "right under `src`"),
            ("pill/client/app/src/search", "right under `src`"),
            ("pill/client/app/src/shell", "right under `src`"),
            ("pill/client/app/src/deliverables", "right under `src`"),
            ("pill/crates/hub/src/runner", "right under `src`"),
            ("pill/crates/hub/src", "a whole `src` folder"),
            ("pill/client/app/test", "a whole `test` folder"),
            ("pill/crates/record/tests", "a whole `tests` folder"),
            ("pill/client/app/e2e", "a whole `e2e` folder"),
            ("pill", "1 level deep"),
            ("crates/hub", "2 levels deep"),
            ("pill/crates/record", "3 levels deep"),
            ("assets/press-kit", "2 levels deep"),
            ("pill/client/app/styles", "4 levels deep"),
            // Containers at any depth and case.
            ("a/b/c/d/e/f/SRC", "a whole `SRC` folder"),
            ("a/b/c/d/e/Lib", "a whole `Lib` folder"),
            ("a/b/c/d/__tests__", "a whole `__tests__` folder"),
            ("a/b/c/d/specs", "a whole `specs` folder"),
            ("a/b/c/d/e/spec/unit", "right under `spec`"),
            ("a/b/c/d/e/tests/integration", "right under `tests`"),
            ("x/y/z/lib/feature", "right under `lib`"),
            // What focus paths refuse too.
            ("/", "a root, dot or home folder"),
            ("~/", "a root, dot or home folder"),
            ("C:\\", "a drive root"),
            ("crates/hub/**", "a wildcard pattern"),
            ("a/b/../c/d/e/f", "climbs out"),
            ("a/b/c/d/.git", "version-control"),
            ("a/b/c/d/.github", "settings folder"),
            ("/Volumes/ExternalSSD/pill/pill/crates/hub/src/runner/tools", "an absolute folder"),
        ] {
            let said = validate_touch_path(broad).expect_err(broad);
            assert!(!is_valid_touch_path(broad));
            assert!(said.contains(why), "{broad}: {said}");
            assert!(said.contains(&format!("`{broad}`")), "names the path: {said}");
            assert!(said.contains("touches: []") && said.contains("pill/client/app/src/asks/new-drawer") && said.contains(".rs`"), "actionable: {said}");
        }
        assert!(validate_touch_path("").is_err() && validate_touch_path("  ").is_err());
        // Focus paths keep their own, looser bar.
        for focus_only in ["pill/crates/hub/src/runner", "pill/client/app/src/asks", "pkg/a/b/src/lib"] {
            assert!(is_valid_focus_path(focus_only) && !is_valid_touch_path(focus_only), "{focus_only}");
        }
        assert_eq!(MIN_FOCUS_DIR_DEPTH, 4);
        assert_eq!(MIN_TOUCH_DIR_DEPTH, 5);
    }

    #[test]
    fn a_focus_path_names_a_file_or_a_leaf_folder() {
        for ok in [
            // Specific files, at any depth.
            "README.md",
            "Cargo.toml",
            "Makefile",
            "dockerfile",
            "LICENSE",
            ".gitattributes",
            ".editorconfig",
            "src/main.rs",
            "web/app.test.mjs",
            "crates/record/src/check_in.rs",
            "pill/crates/record/src/check_in.rs",
            "./src/main.rs",
            "src\\main.rs",
            // Leaf folders, four segments and deeper.
            "crates/hub/src/runner",
            "pill/crates/hub/src/runner",
            "pill/client/app/src/asks",
            "a/b/c/d",
            "a/b/c/d/",
            "pkg/a/b/src/lib",
            // Absolute, `~` and drive paths ending in a file.
            "/srv/repo/src/main.rs",
            "/Volumes/External/pill/pill/crates/record/src/check_in.rs",
            "~/code/app/main.rs",
            "C:\\work\\repo\\main.rs",
            "//server/share/notes.md",
        ] {
            assert!(is_valid_focus_path(ok), "{ok} should pass: {:?}", validate_focus_path(ok));
        }
        for broad in [
            "",
            " ",
            "/",
            ".",
            "./",
            "..",
            "~",
            "~/",
            "C:",
            "C:/",
            "C:\\",
            ".git",
            "repo/.git",
            ".hg",
            ".svn",
            // Traversal and wildcards.
            "../other/src/main.rs",
            "a/b/../c/d/e",
            "crates/hub/**",
            "src/*.rs",
            "src/ma?n.rs",
            // Shallow relative folders and source roots.
            "pill",
            "docs",
            "billing",
            "pill/crates",
            "crates/hub",
            "pill/crates/record",
            "pill/crates/hub/src",
            "pill/crates/hub/lib",
            "./a/b/c",
            // Absolute, `~` and drive folders, however deep.
            "/Volumes/External/pill",
            "/Users/alice/work/repo",
            "/srv/launch/gateway",
            "/a/b/c/d/e/f",
            "~/code/app",
            "C:/work/repo/src/runner",
            // A root file: one segment under a root says nothing narrow.
            "/main.rs",
            "~/notes.md",
            // Not a file: no stem, no extension, or a non-alphanumeric one.
            "a/b/c.",
            "a/b/c.r-s",
        ] {
            let refused = validate_focus_path(broad);
            assert!(refused.is_err(), "{broad:?} should be refused");
            if !broad.trim().is_empty() {
                let said = refused.unwrap_err();
                assert!(said.contains("focus_paths: []") && said.contains("crates/hub/src/runner"), "actionable: {said}");
            }
        }
        // Too shallow, or a source root at just the least depth: each
        // refusal says the whole rule, so a caller obeying the first never
        // meets the second.
        for (broad, why) in [
            ("campaigns/spring-launch/video", "only 3 levels deep"),
            ("campaigns/spring-launch/video/src", "source root"),
            ("campaigns/spring-launch/video/lib", "source root"),
        ] {
            let said = validate_focus_path(broad).expect_err(broad);
            assert!(said.contains(why), "{broad}: {said}");
            assert!(said.contains("at least 4 levels deep") && said.contains("not a 4-level one ending in `src` or `lib`"), "{broad}: {said}");
        }
    }

    /// Checksum manifests are files in any case; names that in lower case
    /// are as often folders are files only in upper case. Focus and touch
    /// paths agree on both.
    #[test]
    fn checksum_and_release_manifests_are_files() {
        for ok in [
            "campaigns/run-cloud-live-stream/SHA256SUMS",
            "SHA256SUMS",
            "sha256sums",
            "release/SHA512SUMS",
            "release/SHA384SUMS",
            "release/SHA1SUMS",
            "release/MD5SUMS",
            "release/B2SUMS",
            "release/BLAKE2SUMS",
            "release/SHASUMS",
            "release/CHECKSUMS",
            "pkg/MANIFEST",
            "docs/CNAME",
            "THIRD_PARTY_NOTICES",
        ] {
            assert!(is_valid_focus_path(ok), "{ok} should pass: {:?}", validate_focus_path(ok));
            assert!(is_valid_touch_path(ok), "{ok} should pass: {:?}", validate_touch_path(ok));
        }
        for folder in ["campaigns/run-cloud-live-stream/checksums", "release/checksums", "pkg/manifest", "docs/cname", "pkg/third_party_notices"] {
            for refused in [validate_focus_path(folder), validate_touch_path(folder)] {
                let said = refused.expect_err(folder);
                assert!(said.contains("levels deep: "), "{folder}: {said}");
            }
        }
    }

    #[test]
    fn scripts_wrappers_and_suffixed_licenses_are_files() {
        for ok in [
            "pill/scripts/boat-rust",
            "bin/setup",
            "scripts/release",
            "repo/sbin/daemon",
            ".git-hooks/hooks/pre-commit",
            "LICENSE-MIT",
            "COPYING-GPL",
            "COPYING.LESSER",
            "Podfile",
            "Pipfile",
            "BUILD",
            "pill/BUILD",
            "WORKSPACE",
            "gradlew",
            "mvnw",
            "VERSION",
            "OWNERS",
            "MAINTAINERS",
            "CHANGELOG",
            "Makefile",
            "/Volumes/External/pill/pill/scripts/pill-deploy",
            "~/code/app/bin/setup",
            ".github/workflows/ci.yml",
        ] {
            assert!(is_valid_focus_path(ok), "{ok} should pass: {:?}", validate_focus_path(ok));
        }
        for broad in [
            "pill/scripts",
            "scripts",
            "bin",
            "tools/scripts",
            "bin/src",
            "bin/lib",
            "LICENSE-",
            "pill/bin/../x",
            "tools/gen-schema",
            "/home/user/workspace",
            "/Users/alice/workspace",
            "/srv/build",
            "C:\\work\\build",
            "build",
            "pill/build",
            "rules",
            "debian/rules",
            ".cursor/rules",
            "pill/changelog",
            "/Volumes/External/pill/pill/scripts",
            "/bin/sh",
            "~/bin/run",
        ] {
            assert!(validate_focus_path(broad).is_err(), "{broad:?} should be refused");
        }
    }

    #[test]
    fn folder_names_are_compared_without_case_and_settings_folders_are_not_dotfiles() {
        for broad in ["pill/crates/hub/SRC", "pill/crates/hub/Lib", ".GIT", "repo/.Git", ".HG", ".github", ".GitLab", "repo/.cargo", ".config", ".vscode", "app/.idea"] {
            let refused = validate_focus_path(broad);
            assert!(refused.is_err(), "{broad:?} should be refused");
        }
        assert!(validate_focus_path(".github").unwrap_err().contains("settings folder"));
        assert!(validate_focus_path("repo/.Git").unwrap_err().contains("version-control"));
        assert!(is_valid_focus_path(".github/workflows/ci.yml"));
        assert!(is_valid_focus_path(".cargo/config.toml"));
    }

    #[test]
    fn registering_a_broad_focus_path_is_refused_and_says_what_would_do() {
        let said = reg_fields("t", "d", &["/Volumes/External/pill".into()], None).unwrap_err();
        assert!(said.contains("/Volumes/External/pill") && said.contains("absolute folder"), "{said}");
        let said = reg_fields("t", "d", &["src/main.rs".into(), "pill/crates/hub".into()], None).unwrap_err();
        assert!(said.contains("pill/crates/hub") && said.contains("3 levels"), "{said}");
        assert_eq!(reg_fields("t", "d", &[], None).unwrap().focus_paths, Vec::<String>::new());
        let fine: Vec<String> = vec!["pill/crates/hub/src/runner".into(), "pill/Cargo.toml".into()];
        assert_eq!(reg_fields("t", "d", &fine, None).unwrap().focus_paths, fine);
    }

    #[test]
    fn a_cut_ends_at_a_word_and_fits() {
        assert_eq!(cut_at_word("short enough", 12), None);
        assert_eq!(cut_at_word("one two three", 12).as_deref(), Some("one two…"));
        assert_eq!(cut_at_word("one two, three", 13).as_deref(), Some("one two…"));
        // The word ends just at the limit: kept whole.
        assert_eq!(cut_at_word("abcdefghij klm", 11).as_deref(), Some("abcdefghij…"));
        // One long token, or a boundary too early: cut at a character.
        assert_eq!(cut_at_word("abcdefghijklmnop", 6).as_deref(), Some("abcde…"));
        assert_eq!(cut_at_word("a bcdefghijklmnop", 8).as_deref(), Some("a bcdef…"));
        assert_eq!(cut_at_word("日本語のテキスト", 4).as_deref(), Some("日本語…"));
        assert_eq!(cut_at_word("abc", 0).as_deref(), Some(""));
        for most in 1..40 {
            let text = "Wave one: tool traps, read defaults — and résumé ünïcödé words here";
            if let Some(cut) = cut_at_word(text, most) {
                assert!(cut.chars().count() <= most, "{most}: {cut}");
            }
        }
    }

    #[test]
    fn times_read_as_milliseconds_or_iso_8601() {
        let at = |text: &str| TimestampArg::Text(text.into()).millis();
        assert_eq!(at("1970-01-01T00:00:00Z"), Ok(0));
        assert_eq!(at("2026-03-04T09:12:00Z"), Ok(1_772_615_520_000));
        assert_eq!(at("2026-03-04T13:12:00.5+04:00"), Ok(1_772_615_520_500));
        assert_eq!(at("2026-03-04T09:12"), Ok(1_772_615_520_000));
        assert_eq!(at("2026-03-04"), Ok(1_772_582_400_000));
        assert_eq!(at("1772615520000"), Ok(1_772_615_520_000));
        assert_eq!(TimestampArg::Millis(5).millis(), Ok(5));
        assert!(at("yesterday").is_err());
        assert!(at("2026-13-01").is_err());
        let parsed: TimestampArg = serde_json::from_value(serde_json::json!(42)).unwrap();
        assert_eq!(parsed, TimestampArg::Millis(42));
    }

    fn side(compartment: Option<&str>, sealed: bool) -> ReachCtx {
        ReachCtx {
            project: Some(ProjectId::parse("prj_01JD0000000000000000000001").unwrap()),
            compartment: compartment.map(|c| CompartmentId::parse(c).unwrap()),
            sealed,
            root: None,
            line: None,
        }
    }

    fn work(own: ReachCtx, between: Vec<ReachCtx>, root: ReachCtx) -> Reaching {
        Reaching { own, root, between }
    }

    #[test]
    fn sealed_work_sees_only_its_own_and_is_seen_by_nothing_else() {
        let a = "cmp_01JD0000000000000000000001";
        let b = "cmp_01JD0000000000000000000002";
        let open = work(side(None, false), vec![], side(None, false));
        let in_a = work(side(Some(a), true), vec![], side(Some(a), true));
        let in_b = work(side(Some(b), true), vec![], side(Some(b), true));
        // A helper outside a under a root in a: sealed by its root.
        let under_a = work(side(None, false), vec![], side(Some(a), true));
        // A thread whose middle parent is in a, own and root open.
        let through_a = work(side(None, false), vec![side(Some(a), true)], side(None, false));
        assert!(sees_thread(&open, &open));
        assert!(!sees_thread(&open, &in_a) && !sees_thread(&in_a, &open));
        assert!(sees_thread(&in_a, &in_a));
        assert!(!sees_thread(&in_a, &in_b) && !sees_thread(&in_b, &in_a));
        assert!(!sees_thread(&open, &under_a), "a sealed root is never skipped");
        assert!(!sees_thread(&open, &through_a), "nor a sealed middle");
        assert!(!sees_thread(&in_a, &under_a), "an open project side is outside a");
        let unsealed_a = work(side(Some(a), false), vec![], side(Some(a), false));
        assert!(sees_thread(&open, &unsealed_a), "an open compartment isolates nothing");
    }

    #[test]
    fn a_thread_that_straddles_sees_no_sealed_thread_and_bridges_nothing() {
        let a = "cmp_01JD0000000000000000000001";
        let b = "cmp_01JD0000000000000000000002";
        let open = work(side(None, false), vec![], side(None, false));
        let in_a = work(side(Some(a), true), vec![], side(Some(a), true));
        let in_b = work(side(Some(b), true), vec![], side(Some(b), true));
        // Crossed: an open project's thread under a parent in a.
        let crossed = work(side(None, false), vec![], side(Some(a), true));
        let crossed_mid = work(side(None, false), vec![side(Some(a), true)], side(None, false));
        // Straddles a and b.
        let both = work(side(Some(a), true), vec![], side(Some(b), true));
        for viewer in [&crossed, &crossed_mid, &both] {
            for other in [&in_a, &in_b, &crossed, &crossed_mid, &both, &open] {
                assert!(!sees_thread(viewer, other), "{viewer:?} saw {other:?}");
            }
        }
        // Nor does a thread wholly in a see them.
        for other in [&crossed, &crossed_mid, &both] {
            assert!(!sees_thread(&in_a, other) && !sees_thread(&in_b, other) && !sees_thread(&open, other));
        }
        // A side outside every project decides nothing: a helper outside
        // projects under a root in a is wholly in a.
        let mut helper = work(side(None, false), vec![], side(Some(a), true));
        helper.own.project = None;
        assert!(sees_thread(&helper, &in_a) && sees_thread(&in_a, &helper));
        assert!(!sees_thread(&helper, &in_b) && !sees_thread(&helper, &open) && !sees_thread(&open, &helper));
        // An unsealed side in a's compartment is not sealed in it.
        let half = work(side(Some(a), false), vec![], side(Some(a), true));
        assert!(!sees_thread(&half, &in_a) && !sees_thread(&in_a, &half));
    }

    /// Every side a reach can have here: outside projects, an open
    /// project, a project in an open compartment, a project sealed in a or
    /// in b, and a side outside projects sealed in a.
    fn every_side() -> Vec<ReachCtx> {
        let a = "cmp_01JD0000000000000000000001";
        let b = "cmp_01JD0000000000000000000002";
        let mut outside = side(None, false);
        outside.project = None;
        let mut odd = side(Some(a), true);
        odd.project = None;
        // A root that could not be found: sealed in no compartment.
        let mut missing = side(None, true);
        missing.project = None;
        vec![outside, side(None, false), side(Some(a), false), side(Some(a), true), side(Some(b), true), odd, missing]
    }

    fn every_reaching() -> Vec<Reaching> {
        let sides = every_side();
        let mut out = Vec::new();
        for own in &sides {
            for root in &sides {
                out.push(work(own.clone(), vec![], root.clone()));
                for between in &sides {
                    out.push(work(own.clone(), vec![between.clone()], root.clone()));
                }
            }
        }
        out
    }

    /// The property behind thing walls: for work that does not straddle,
    /// one thread sees another exactly when both are on one wall, and work
    /// that straddles sees nothing and is seen by nothing.
    #[test]
    fn two_threads_see_each_other_exactly_when_they_are_on_one_wall() {
        let all = every_reaching();
        let mut walls = std::collections::BTreeSet::new();
        for viewer in &all {
            let mine = wall_of(viewer);
            walls.insert(mine.clone());
            for other in &all {
                let theirs = wall_of(other);
                if mine == Wall::Straddle || theirs == Wall::Straddle {
                    assert!(!sees_thread(viewer, other), "straddling work saw or was seen: {viewer:?} {other:?}");
                    continue;
                }
                assert_eq!(sees_thread(viewer, other), mine == theirs, "{viewer:?} ({mine:?}) and {other:?} ({theirs:?})");
            }
        }
        assert_eq!(walls.len(), 4, "open, sealed in a, sealed in b and straddling all came up: {walls:?}");
    }

    /// A parent that could not be found (or past `ROOT_DEPTH`) is read as a
    /// root sealed in no compartment: the work straddles, sees nothing and is
    /// seen by nothing, whatever else it is.
    #[test]
    fn work_under_a_missing_parent_straddles_and_sees_nothing() {
        let a = "cmp_01JD0000000000000000000001";
        let mut missing = side(None, true);
        missing.project = None;
        let mut outside = side(None, false);
        outside.project = None;
        let open = work(side(None, false), vec![], side(None, false));
        let in_a = work(side(Some(a), true), vec![], side(Some(a), true));
        let orphans = [
            work(outside.clone(), vec![], missing.clone()),
            work(side(None, false), vec![], missing.clone()),
            work(side(Some(a), true), vec![], missing.clone()),
            work(outside.clone(), vec![side(Some(a), true)], missing.clone()),
        ];
        for orphan in &orphans {
            assert!(orphan.sealed());
            assert_eq!(wall_of(orphan), Wall::Straddle, "{orphan:?}");
            for other in [&open, &in_a, orphan] {
                assert!(!sees_thread(orphan, other) && !sees_thread(other, orphan), "{orphan:?} and {other:?}");
            }
        }
    }

    /// `is_open` is `wall_of == Open` over every shape of work, and an
    /// unknown wall (a missing or too-deep parent) is never open, though
    /// `sealed_in` names no compartment for it.
    #[test]
    fn open_work_is_exactly_the_open_wall_and_an_unknown_wall_is_not_open() {
        for reaching in every_reaching() {
            assert_eq!(is_open(&reaching), wall_of(&reaching) == Wall::Open, "{reaching:?}");
            if unknown_wall(&reaching) {
                assert!(!is_open(&reaching), "{reaching:?}");
                assert_eq!(wall_of(&reaching), Wall::Straddle, "{reaching:?}");
            }
        }
        let mut missing = side(None, true);
        missing.project = None;
        let mut outside = side(None, false);
        outside.project = None;
        // A helper outside projects whose root could not be found.
        let orphan = work(outside.clone(), vec![], missing.clone());
        assert!(sealed_in(&orphan).is_empty(), "sealed_in names no wall for it");
        assert!(unknown_wall(&orphan) && !is_open(&orphan));
        for other in [&orphan, &work(outside.clone(), vec![], outside.clone())] {
            assert!(!sees_thread(&orphan, other) && !sees_thread(other, &orphan));
        }
        let open = work(side(None, false), vec![], side(None, false));
        assert!(!unknown_wall(&open) && is_open(&open));
        let a = "cmp_01JD0000000000000000000001";
        let in_a = work(side(Some(a), true), vec![], side(Some(a), true));
        assert!(!unknown_wall(&in_a) && !is_open(&in_a));
        let in_a_lost = work(side(Some(a), true), vec![], missing);
        assert!(unknown_wall(&in_a_lost) && !is_open(&in_a_lost));
        assert_eq!(wall_of(&in_a_lost), Wall::Straddle);
    }

    #[test]
    fn walls_join_to_one_or_straddle() {
        let a = CompartmentId::parse("cmp_01JD0000000000000000000001").unwrap();
        let b = CompartmentId::parse("cmp_01JD0000000000000000000002").unwrap();
        assert_eq!(Wall::joined([]), Wall::Open);
        assert_eq!(Wall::joined([Wall::Sealed(a.clone()), Wall::Sealed(a.clone())]), Wall::Sealed(a.clone()));
        assert_eq!(Wall::joined([Wall::Sealed(a.clone()), Wall::Open]), Wall::Straddle);
        assert_eq!(Wall::joined([Wall::Sealed(a.clone()), Wall::Sealed(b)]), Wall::Straddle);
        assert_eq!(Wall::joined([Wall::Straddle, Wall::Straddle]), Wall::Straddle);
        assert_eq!(Wall::kept(Some(&a)), Wall::Sealed(a.clone()));
        assert_eq!(Wall::kept(None), Wall::Open);
        assert_eq!(Wall::Sealed(a.clone()).compartment(), Some(&a));
        assert_eq!(Wall::Straddle.compartment(), None);
    }
}
