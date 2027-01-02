//! Every setting, the system's and each project's, as the record commands
//! that change it.
//!
//! A setting is not a kind of thing only the interface can change: each is
//! a command on the record, with the command's own schema. This list is the
//! one place that says which commands are settings, so the hub's MCP server
//! can offer them as tools and the settings screens can be drawn from it,
//! both from the same schemas ([`settings_json`]). What is a setting and is
//! not a command yet is in [`NOT_COMMANDS`].

use serde::Serialize;
use serde_json::{json, Value};

use crate::command::registry;

/// Whose setting it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingScope {
    /// The workspace's: one for the whole system.
    System,
    /// Each project's own.
    Project,
}

/// One setting, and the commands that change it.
#[derive(Clone, Debug, Serialize)]
pub struct Setting {
    /// Its name on a settings screen.
    pub name: &'static str,
    pub scope: SettingScope,
    /// The commands that change it, in the order a screen offers them.
    pub commands: &'static [&'static str],
    /// The fixed tab it is drawn on: one of [`SYSTEM_TABS`] for a system
    /// setting, one of [`PROJECT_TABS`] for a project's. None for one that
    /// is no tab's: changed from elsewhere in the app (the wiki, routines,
    /// a thread, an assistant request) or kept so older records and a
    /// thread's asks still work. It is a setting all the same: a thread's
    /// call is applied or asked of the member as before.
    pub tab: Option<&'static str>,
}

/// What a fresh workspace calls its assistant, and what it is called where
/// no name was given.
pub const DEFAULT_ASSISTANT_NAME: &str = "Pill-E";
/// The time zone that follows the hub's machine (Auto-detect, System).
pub const AUTO_TIMEZONE: &str = "auto";
/// The small, fast model each harness runs naming and Memory on, where the
/// member chose none, by harness: the one map, `catalog::SMALL_MODEL_MAP`,
/// read for each harness that has one (`catalog::harness_small_model`). A
/// harness not named here (OpenCode, Pi, Muse, a provider's own API) uses
/// the workspace's default model instead.
pub const SMALL_MODELS: [(&str, &str); 3] = [
    ("claude-code", crate::catalog::CLAUDE_SMALL_MODEL),
    ("codex", crate::catalog::CODEX_SMALL_MODEL),
    ("antigravity", crate::catalog::GEMINI_SMALL_MODEL),
];
/// What a system job's model setting holds when it follows the hub's pick.
pub const AUTO_MODEL: &str = "auto";
/// The effort naming threads runs at, where the member chose none.
pub use crate::catalog::NAMING_EFFORT;
/// Memory's answer is written at `medium` where the member chose none (the
/// least offered above it, else the most below); this where the model does
/// not say what it offers. Settings and the hub read the same rule.
pub const MEMORY_EFFORT_UNKNOWN: &str = crate::catalog::MEMORY_EFFORT;
/// Efforts from least to most, to find a model's highest and lowest.
pub use crate::catalog::EFFORT_ORDER;

/// The assistant's name, or [`DEFAULT_ASSISTANT_NAME`] where none was set.
pub fn assistant_name_or_default(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() { DEFAULT_ASSISTANT_NAME.to_owned() } else { name.to_owned() }
}

/// The one name the assistant goes by everywhere: the workspace's, set in
/// System (`workspace.name_assistant`), else [`DEFAULT_ASSISTANT_NAME`].
/// A channel or plugin never names it on its own; an older channel row's
/// `settings.assistant_name` is ignored.
pub fn effective_assistant_name(workspace: Option<&crate::Workspace>) -> String {
    assistant_name_or_default(workspace.map(|w| w.assistant_name.as_str()).unwrap_or(""))
}

/// Whether a time zone as set means "follow the machine": `auto`, or none.
pub fn is_auto_timezone(name: &str) -> bool {
    let name = name.trim();
    name.is_empty() || name.eq_ignore_ascii_case(AUTO_TIMEZONE)
}

/// Where the system keeps its zone files.
const ZONEINFO: &str = "/usr/share/zoneinfo";

/// A zone's IANA name from how a system names it: `Asia/Dubai`, `:Asia/Dubai`,
/// a path into the zone files (`/usr/share/zoneinfo/Asia/Dubai`, or
/// `/var/db/timezone/zoneinfo/posix/Asia/Dubai`), with the `posix/` and
/// `right/` trees read as the zone they hold. None for a POSIX rule
/// (`EST5EDT,M3.2.0,M11.1.0`), an empty name or a path outside the zone
/// files.
pub fn zone_name_of(said: &str) -> Option<String> {
    let said = said.trim().trim_start_matches(':');
    let name = match said.rsplit_once("zoneinfo/") {
        Some((_, name)) => name,
        None if said.starts_with('/') => return None,
        None => said,
    };
    let name = name.strip_prefix("posix/").or_else(|| name.strip_prefix("right/")).unwrap_or(name);
    let plain = !name.is_empty() && !name.contains(',') && !name.contains("..") && !name.starts_with('/');
    plain.then(|| name.to_owned())
}

/// The zone a `TZ` value names, where it names one the system knows: a
/// POSIX rule or an abbreviation (`JST-9`) is not one, so the machine's own
/// zone files are read instead of the hub falling back to UTC. Where the
/// system has no zone files to look in, an `Area/Location` name or `UTC`.
fn tz_zone_of(tz: &str) -> Option<String> {
    let name = zone_name_of(tz)?;
    let zones = std::path::Path::new(ZONEINFO);
    let known = if zones.is_dir() {
        zones.join(&name).is_file()
    } else {
        name == "UTC" || (name.contains('/') && name.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c)))
    };
    known.then_some(name)
}

/// This machine's time zone, as an IANA name (`Asia/Dubai`): `TZ` where it
/// names one; else where `/etc/localtime` points; else `/etc/timezone`;
/// else, where `/etc/localtime` is a copy rather than a link, the zone
/// file it is a copy of. None where nothing says. The hub's usage clock
/// reads the same.
pub fn system_timezone() -> Option<String> {
    if let Some(name) = std::env::var("TZ").ok().and_then(|tz| tz_zone_of(&tz)) {
        return Some(name);
    }
    if let Ok(link) = std::fs::read_link("/etc/localtime") {
        if let Some(name) = zone_name_of(&link.to_string_lossy()) {
            return Some(name);
        }
    }
    if let Some(name) = std::fs::read_to_string("/etc/timezone").ok().and_then(|text| zone_name_of(text.lines().next().unwrap_or_default())) {
        return Some(name);
    }
    copied_localtime()
}

/// The zone `/etc/localtime` is a copy of, found by its bytes among the
/// zone files once per process (a copy does not change under a running
/// hub). Not looked for where `/etc/localtime` is a link.
fn copied_localtime() -> Option<String> {
    static FOUND: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let meta = std::fs::symlink_metadata("/etc/localtime").ok()?;
            if !meta.file_type().is_file() {
                return None;
            }
            let bytes = std::fs::read("/etc/localtime").ok()?;
            find_zone_file(std::path::Path::new(ZONEINFO), std::path::Path::new(ZONEINFO), &bytes, 0)
        })
        .clone()
}

fn find_zone_file(root: &std::path::Path, dir: &std::path::Path, bytes: &[u8], depth: u32) -> Option<String> {
    if depth > 3 {
        return None;
    }
    let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.strip_prefix(root).ok()?.to_string_lossy().into_owned();
        // Aliases and the `posix/`, `right/` copies come after their zones.
        if name.starts_with("posix") || name.starts_with("right") || name.contains('.') || name == "localtime" || name == "posixrules" || name == "Factory" {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            if let Some(found) = find_zone_file(root, &path, bytes, depth + 1) {
                return Some(found);
            }
        } else if meta.is_file() && meta.len() == bytes.len() as u64 && std::fs::read(&path).is_ok_and(|b| b == bytes) {
            return Some(name);
        }
    }
    None
}

/// The time zone a setting is read in: a named one as it is; `auto` (or
/// none) as this machine's, else UTC.
pub fn resolved_timezone(name: &str) -> String {
    if is_auto_timezone(name) { system_timezone().unwrap_or_else(|| crate::rows::UTC.to_owned()) } else { name.trim().to_owned() }
}

/// The small model a harness names threads and runs Memory on, from the
/// one map (`catalog::SMALL_MODEL_MAP`); none for a harness of no
/// provider's.
pub fn small_model_of(harness: &str) -> Option<&'static str> {
    crate::catalog::harness_small_model(harness)
}

/// Whether a system job's model setting follows the hub's pick: unset,
/// empty or `auto`.
pub fn is_auto_model(model: Option<&str>) -> bool {
    model.map(str::trim).is_none_or(|m| m.is_empty() || m.eq_ignore_ascii_case(AUTO_MODEL))
}

fn effort_rank(effort: &str) -> Option<usize> {
    crate::catalog::effort_rank(effort)
}

/// The effort a system job runs at on a model offering `offered` (empty:
/// not known), by the one rule (`catalog::use_effort`). Naming: `low`, or
/// the least the model offers above it, else the most it offers below.
/// Memory: `medium`, or the least the model offers above it, else the most
/// it offers below; [`MEMORY_EFFORT_UNKNOWN`] where it says nothing. A
/// model that lists efforts but none of known names gets none: an effort
/// it does not advertise is never sent.
pub fn job_effort(job: crate::rows::SystemJob, offered: &[String]) -> Option<String> {
    let for_use = match job {
        crate::rows::SystemJob::Titles => crate::catalog::AutoUse::Naming,
        crate::rows::SystemJob::Recall => crate::catalog::AutoUse::Memory,
        _ => return None,
    };
    crate::catalog::use_effort(for_use, offered)
}

/// Of the efforts `offered`, the one to run at for an effort the member
/// asked for: that one where offered, else the least above it, else the
/// most below it. None where nothing offered can be ranked against it.
pub fn nearest_effort(want: &str, offered: &[String]) -> Option<String> {
    if let Some(same) = offered.iter().find(|e| e.eq_ignore_ascii_case(want)) {
        return Some(same.clone());
    }
    let want = effort_rank(want)?;
    let mut known: Vec<(usize, &String)> = offered.iter().filter_map(|e| effort_rank(e).map(|r| (r, e))).collect();
    known.sort_by_key(|(r, _)| *r);
    known.iter().find(|(r, _)| *r >= want).or(known.last()).map(|(_, e)| (*e).clone())
}

/// The effort a system job runs at on a model offering `offered` (empty:
/// not known), where the member set `want` or none: the member's exactly
/// as set, whatever the catalog lists (never moved to one it offers); the
/// job's ([`job_effort`]: `low` for naming, `medium` for Memory) only where
/// the member set none. Settings shows and the hub sends this same effort.
pub fn effort_on(job: crate::rows::SystemJob, want: Option<&str>, offered: &[String]) -> Option<String> {
    match want.map(str::trim).filter(|w| !w.is_empty()) {
        Some(want) => Some(want.to_owned()),
        None => job_effort(job, offered),
    }
}

/// Whether the catalog's row is the model `name` as `harness` runs it: the
/// same name, and the harness may run it ([`crate::rows::Model::fits_harness`],
/// harness names compared by [`crate::api::harness_id`]): where harnesses
/// have names for it, only those; else, as for every shipped catalog row,
/// any harness but another maker's (its maker's and those of no maker's,
/// or every harness for a row of no maker's).
fn served_as(row: &crate::rows::Model, name: &str, harness: &str) -> bool {
    row.name == name && row.fits_harness(harness)
}

/// The model naming (`titles`) or Memory (`recall`) runs on where the member
/// chose none, at the effort `effort` the member set on the role, else its
/// job's ([`job_effort`]):
///
/// 1. The small model ([`SMALL_MODELS`]) of the harness the workspace's
///    default model runs in (its own harness, or, where it names none, a
///    harness its row is named for, else its maker's own harness), else of
///    the earliest added harness
///    that has one. The model catalog, read for that harness only, adds to
///    it: a model sold in efforts (`gemini-4-hydrogen-low`, `-high`,
///    `-xhigh`) is taken in the slug for the effort (and no effort beside
///    it), and a small model whose every row or slug is turned off is
///    passed over for the next harness.
/// 2. Else the workspace's default model.
pub fn small_model_default(
    job: crate::rows::SystemJob,
    effort: Option<&str>,
    workspace: Option<&crate::rows::Workspace>,
    harnesses: &[crate::rows::Harness],
    models: &[crate::rows::Model],
) -> Option<crate::command::RoleModel> {
    small_model_default_with(job, effort, workspace, harnesses, models, &|_, _| true)
}

/// [`small_model_default`], passing over a small model `allowed` says its
/// harness has turned off for itself (`harness.set_model`, read with the
/// accounts by [`crate::api::harness_allows_model_on_source`]): the next
/// harness's small model is taken instead, as for one that is off.
pub fn small_model_default_with(
    job: crate::rows::SystemJob,
    effort: Option<&str>,
    workspace: Option<&crate::rows::Workspace>,
    harnesses: &[crate::rows::Harness],
    models: &[crate::rows::Model],
    allowed: &dyn Fn(&str, &str) -> bool,
) -> Option<crate::command::RoleModel> {
    let fallback = crate::command::RoleModel::workspace_default(workspace, harnesses, models);
    small_model_default_on(job, effort, fallback, harnesses, models, allowed)
}

/// [`small_model_default_with`], falling back on `fallback` as the
/// workspace's default model: the hub gives the one that runs now
/// (`SqliteStore::workspace_default`), so Settings' Auto never names a
/// model whose harness is not added yet.
pub fn small_model_default_on(
    job: crate::rows::SystemJob,
    effort: Option<&str>,
    fallback: Option<crate::command::RoleModel>,
    harnesses: &[crate::rows::Harness],
    models: &[crate::rows::Model],
    allowed: &dyn Fn(&str, &str) -> bool,
) -> Option<crate::command::RoleModel> {
    use crate::rows::{HarnessStatus, ModelState};
    let effort = effort.map(str::trim).filter(|e| !e.is_empty());
    let mut added: Vec<&crate::rows::Harness> = harnesses.iter().filter(|h| h.state != HarnessStatus::Available).collect();
    added.sort_by_key(|h| h.created_rev);
    // The default model's harness first, then the others as they were added.
    // A default stored with no harness: where harnesses have names for its
    // row, the earliest added of those ([`crate::rows::Model::fits_harness`])
    // that has a small model, else the earliest added of them. A row no
    // harness names is put only in its maker's own harness; a row of no
    // maker's (GLM, a router's own name) gets none here, and the hub picks
    // its harness by the accounts that serve it, never a guessed one.
    let first: Option<String> = fallback.as_ref().and_then(|d| {
        d.harness.clone().filter(|h| !h.trim().is_empty()).or_else(|| {
            let row = models.iter().find(|m| m.name == d.model)?;
            if row.names.harnesses.is_empty() {
                let maker = row.family()?;
                return added.iter().find(|h| crate::catalog::vendor_of_harness(&crate::api::harness_id(&h.name)) == Some(maker)).map(|h| h.name.clone());
            }
            let runs: Vec<&&crate::rows::Harness> = added.iter().filter(|h| row.fits_harness(&h.name)).collect();
            runs.iter().find(|h| small_model_of(&h.name).is_some()).or(runs.first()).map(|h| h.name.clone())
        })
    });
    if let Some(first) = &first {
        added.sort_by_key(|h| h.name != *first);
    }
    let off = |m: &crate::rows::Model| m.state == ModelState::Off;
    for harness in added {
        let Some(base) = small_model_of(&harness.name) else { continue };
        let picked = |model: String, effort: Option<String>| Some(crate::command::RoleModel { model, harness: Some(harness.name.clone()), effort, speed: None, source: None });
        // The model as the catalog has it for this harness, if it has it.
        if let Some(row) = models.iter().find(|m| served_as(m, base, &harness.name)) {
            if off(row) || !allowed(&harness.name, base) {
                continue;
            }
            return picked(base.to_owned(), effort_on(job, effort, &row.efforts));
        }
        // The model sold in efforts: one row each, named `<base>-<effort>`.
        let slugs: Vec<(String, &crate::rows::Model)> = models
            .iter()
            .filter(|m| m.fits_harness(&harness.name))
            .filter_map(|m| m.name.strip_prefix(base).and_then(|rest| rest.strip_prefix('-')).filter(|e| effort_rank(e).is_some()).map(|e| (e.to_owned(), m)))
            .collect();
        if slugs.is_empty() {
            if !allowed(&harness.name, base) {
                continue;
            }
            // Not in the catalog: the map is kept by hand, so it stands.
            let at = match effort {
                Some(want) => Some(want.to_owned()),
                None => job_effort(job, &[]),
            };
            return picked(base.to_owned(), at);
        }
        let mut on: Vec<&(String, &crate::rows::Model)> = slugs.iter().filter(|(_, m)| !off(m) && allowed(&harness.name, &m.name)).collect();
        on.sort_by_key(|(e, _)| effort_rank(e));
        if on.is_empty() {
            // Every slug turned off: the next harness.
            continue;
        }
        let offered: Vec<String> = on.iter().map(|(e, _)| e.clone()).collect();
        // The effort is the model here: the slug for the member's effort
        // exactly, never another; with none set, the job's.
        let slug = match effort {
            Some(want) => on.iter().find(|(e, _)| e.eq_ignore_ascii_case(want)).map(|(_, m)| m.name.clone()),
            None => job_effort(job, &offered).and_then(|want| on.iter().find(|(e, _)| e.eq_ignore_ascii_case(&want))).or(on.last()).map(|(_, m)| m.name.clone()),
        };
        match slug {
            Some(slug) => return picked(slug, None),
            // No slug for the member's effort: the next harness, never a
            // slug of another effort.
            None => continue,
        }
    }
    // The default model, at the member's effort for the job verbatim; with
    // none set on the job, the job's own (`low` for naming, `medium` for
    // Memory), never the effort the default model carries for threads (an
    // `xhigh` default must not make every name an `xhigh` run).
    let mut fallback = fallback?;
    if fallback.harness.as_deref().is_none_or(|h| h.trim().is_empty()) {
        fallback.harness = first;
    }
    fallback.effort = effort_on(job, effort, &models.iter().find(|m| m.name == fallback.model).map(|m| m.efforts.clone()).unwrap_or_default());
    Some(fallback)
}

/// The model a system job runs on: its role's, where the member set one;
/// for naming and Memory left unset or `auto`, [`small_model_default`],
/// given the role's effort so a model sold in effort slugs is taken in the
/// one that matches it. A member-set effort wins over the job's. Other
/// jobs left unset are off (none).
pub fn system_job_model(
    job: crate::rows::SystemJob,
    role: Option<&crate::rows::Role>,
    workspace: Option<&crate::rows::Workspace>,
    harnesses: &[crate::rows::Harness],
    models: &[crate::rows::Model],
) -> Option<crate::command::RoleModel> {
    system_job_model_with(job, role, workspace, harnesses, models, &|_, _| true)
}

/// [`system_job_model`], with Auto passing over a small model its harness
/// has turned off for itself ([`small_model_default_with`]).
pub fn system_job_model_with(
    job: crate::rows::SystemJob,
    role: Option<&crate::rows::Role>,
    workspace: Option<&crate::rows::Workspace>,
    harnesses: &[crate::rows::Harness],
    models: &[crate::rows::Model],
    allowed: &dyn Fn(&str, &str) -> bool,
) -> Option<crate::command::RoleModel> {
    system_job_model_on(job, role, || crate::command::RoleModel::workspace_default(workspace, harnesses, models), harnesses, models, allowed)
}

/// [`system_job_model_with`], Auto falling back on `fallback` as the
/// workspace's default model ([`small_model_default_on`]), read only
/// where Auto is taken.
pub fn system_job_model_on(
    job: crate::rows::SystemJob,
    role: Option<&crate::rows::Role>,
    fallback: impl FnOnce() -> Option<crate::command::RoleModel>,
    harnesses: &[crate::rows::Harness],
    models: &[crate::rows::Model],
    allowed: &dyn Fn(&str, &str) -> bool,
) -> Option<crate::command::RoleModel> {
    let chosen = role.and_then(|r| r.model.as_deref());
    let set_effort = role.and_then(|r| r.effort.clone()).filter(|e| !e.trim().is_empty());
    let follows = matches!(job, crate::rows::SystemJob::Titles | crate::rows::SystemJob::Recall);
    if follows && is_auto_model(chosen) {
        return small_model_default_on(job, set_effort.as_deref(), fallback(), harnesses, models, allowed);
    }
    let model = chosen.map(str::trim).filter(|m| !m.is_empty())?.to_owned();
    let effort = set_effort.or_else(|| {
        if follows {
            job_effort(job, &models.iter().find(|m| m.name == model).map(|m| m.efforts.clone()).unwrap_or_default())
        } else {
            None
        }
    });
    Some(crate::command::RoleModel { model, harness: role.and_then(|r| r.harness.clone()), effort, speed: None, source: None })
}

/// The models a system job falls back on, in turn, when its role's own
/// (from [`system_job_model`]) refuses or is down: the role's fallbacks in
/// order, each once, never its own model again, each in the harness it
/// names. Each carries the effort the member set for it: the fallback's
/// own, else the role's where that model lists it (in the model's
/// spelling), else none, which the caller fills with the job's
/// ([`effort_on`]). Whether a model is up is the caller's to say.
///
/// A fallback's own effort is kept as given, even one its model no longer
/// lists: a system job runs the member's effort as set or is refused,
/// never moved to another ([`effort_on`], as for the role's own model).
/// A thread's turn on a fallback differs: there a stale effort gives way
/// to the thread's own or the role's where the model names it, else
/// (after a thread's own, clamped) is clamped to the nearest the model
/// offers, and is passed over only where it cannot be clamped
/// (`runner::turn_effort`).
pub fn system_job_fallbacks(role: Option<&crate::rows::Role>, models: &[crate::rows::Model]) -> Vec<crate::command::RoleModel> {
    let Some(role) = role else { return Vec::new() };
    let given = |effort: Option<&str>| effort.map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned);
    let own = role.model.as_deref().map(str::trim).filter(|m| !m.is_empty() && !is_auto_model(Some(m)));
    let mut out: Vec<crate::command::RoleModel> = Vec::new();
    for fallback in &role.fallbacks {
        let model = fallback.model.trim();
        if model.is_empty() || own == Some(model) || out.iter().any(|f| f.model == model) {
            continue;
        }
        let offered = models.iter().find(|m| m.name == model).map(|m| m.efforts.as_slice()).unwrap_or_default();
        let effort = given(fallback.effort.as_deref()).or_else(|| given(role.effort.as_deref()).and_then(|e| offered.iter().find(|o| o.eq_ignore_ascii_case(&e)).cloned()));
        let harness = fallback.harness.as_deref().map(str::trim).filter(|h| !h.is_empty()).map(str::to_owned);
        out.push(crate::command::RoleModel { model: model.to_owned(), harness, effort, speed: None, source: None });
    }
    out
}

/// The System settings' tabs, in the order they are shown. Nothing else is
/// a tab of System Settings.
pub const SYSTEM_TABS: [&str; 9] = ["System", "Memory", "Usage", "Harnesses", "Dictation", "Places", "Integrations", "Assistant", "Devices"];

/// Tabs that were, and the tab each now is: a link or a caller that names
/// an old tab lands on its new one. Accounts went into Harnesses: a harness
/// has one account or one API provider, set on its own page.
pub const RENAMED_TABS: &[(&str, &str)] = &[("Accounts", "Harnesses")];

/// The tab `name` is now: itself, or the one it went into.
pub fn system_tab(name: &str) -> Option<&'static str> {
    let name = RENAMED_TABS.iter().find(|(old, _)| old.eq_ignore_ascii_case(name.trim())).map_or(name.trim(), |(_, new)| *new);
    SYSTEM_TABS.iter().copied().find(|tab| tab.eq_ignore_ascii_case(name))
}

/// A project's settings' tabs, in the order they are shown. `Places` reads
/// "Places for <project>" on screen. Rules, what to ask before acting, and
/// playbooks are the project's wiki's (`rules`, `playbooks/`), not tabs.
/// Roles are a page of their own in the project's sidebar, not a tab.
pub const PROJECT_TABS: [&str; 2] = ["Project", "Places"];

const fn system(name: &'static str, tab: Option<&'static str>, commands: &'static [&'static str]) -> Setting {
    Setting {
        name,
        scope: SettingScope::System,
        commands,
        tab,
    }
}

const fn project(name: &'static str, tab: Option<&'static str>, commands: &'static [&'static str]) -> Setting {
    Setting {
        name,
        scope: SettingScope::Project,
        commands,
        tab,
    }
}

/// Every setting, project settings first.
pub fn settings() -> Vec<Setting> {
    vec![
        project("Create", Some("Project"), &["project.create"]),
        project("Name", Some("Project"), &["project.rename"]),
        project("Icon", Some("Project"), &["project.set_icon", "picture.upload"]),
        project("Pause", Some("Project"), &["project.pause", "project.resume"]),
        project("Stop", Some("Project"), &["project.stop", "project.start"]),
        project("Archive", Some("Project"), &["project.archive"]),
        project("Asks you first", None, &["project.set_gates"]),
        // One silence timeout: the project's, and a role's own under the
        // same name in Roles.
        project("Stuck if silent for", Some("Project"), &["project.set_stuck_if_silent"]),
        project("Hive check-in", Some("Project"), &["project.set_hive_heartbeat"]),
        project("Repositories", Some("Project"), &["project.set_repos"]),
        project("Places, in order", Some("Places"), &["project.set_places"]),
        project("Rules", None, &["project.set_rule"]),
        project("Memory", Some("Project"), &["project.set_memory"]),
        project("Memory filters", Some("Project"), &["project.set_memory_filters"]),
        project("Compartment", None, &["project.set_compartment"]),
        project("Sent with the work", None, &["project.set_sent"]),
        // What its threads read and write on machines: the member's alone,
        // always asked (`hard_floor_always_asked`, `members_own_change`), as
        // the workspace's and a machine's are.
        project("Folder access", Some("Project"), &["project.set_folder_access"]),
        project("Where its threads run", Some("Places"), &["project.set_target", "project.set_discussion_target"]),
        // Drawn on no tab yet: a thread or the member sets it by command.
        project("Its VMs' network", None, &["project.set_vm_network"]),
        // A pinned page is the member's, so a thread's pin is asked of him;
        // how often Hive Review runs by itself the project's own threads
        // set, as its other settings.
        project("Wiki", Some("Project"), &["wiki.pin", "wiki.review_schedule_set"]),
        // The project's Roles page, in its sidebar: no settings tab.
        project("Roles", None, &["role.create", "role.update", "role.remove"]),
        system("Models", Some("Harnesses"), &["model.add", "model.update", "model.remove"]),
        system("Rules", None, &["rule.add", "rule.edit", "rule.remove", "rule.mark"]),
        project(
            "Playbooks", None,
            &[
                "playbook.create",
                "playbook.update",
                "playbook.remove",
                "playbook.copy",
            ],
        ),
        system(
            "Routines", None,
            &[
                "routine.create",
                "routine.update",
                "routine.turn_on",
                "routine.turn_off",
                "routine.reset_position",
                "routine.remove",
            ],
        ),
        system(
            "Accounts", Some("Harnesses"),
            &[
                "account.add",
                "account.sign_in",
                "account.finish_sign_in",
                "account.turn_off",
                "account.turn_on",
                "account.spend_reset",
                "account.spend_when_best",
                "account.update",
                "account.warm_up",
                "account.remove",
                "account.cancel_sign_in",
                "account.discover_models",
                "account.set_model",
                "account.remove_model",
            ],
        ),
        system(
            "Dictation", Some("Dictation"),
            &[
                "dictation.set_transcription",
                "dictation.set_cleanup",
                "dictation.vocab_add",
                "dictation.vocab_remove",
                "dictation.vocab_import_csv",
                "dictation.local_model_download",
                "dictation.local_model_remove",
            ],
        ),
        system(
            "Harnesses", Some("Harnesses"),
            &[
                "harness.add",
                "harness.set",
                "harness.set_icon",
                "harness.set_version",
                "harness.remove",
                "harness.set_auth",
                "harness.set_sources",
                "harness.set_model",
                "harness.set_models",
            ],
        ),
        system(
            "Places", Some("Places"),
            &[
                "place.add",
                "place.update",
                "place.remove",
                "workspace.move_hub",
                "workspace.set_hub_node",
            ],
        ),
        system(
            "Node skills & MCP servers", Some("Places"),
            &["node.set_skills", "node.set_mcp_servers"],
        ),
        // Skills the hub keeps for the whole workspace (Slice 1): no fixed
        // tab draws them yet (the unified Settings redesign does). Each is
        // a thread's tool (Slice 4), never applied by a thread itself (none
        // is in `TURN_APPLIES_AT_WORKSPACE`): its call is asked of the
        // member, and his yes is sent again through the hub as him
        // (`hub_finishes`). A thread that only reads, has a side in a
        // sealed compartment, or is a contact's conversation is refused one
        // outright (`pill_hub::tools::kept_from_skills`).
        system(
            "Skills", None,
            &["skill.create", "skill.update", "skill.put_files", "skill.set_access", "skill.delete"],
        ),
        // The MCP servers the hub keeps: the member's alone, never a
        // thread's tool (`HUMAN_ONLY_COMMANDS`): Integrations manages them
        // (`MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS`).
        system(
            "MCP servers", None,
            &["mcp_server.add", "mcp_server.update", "mcp_server.set_access", "mcp_server.remove", "mcp_server.test"],
        ),
        // A harness's own sign-in and its CLI on one of the member's
        // machines, and his own sign-ins for Views: drawn on no tab (the
        // Harnesses page and a View manage them over the member's line),
        // each sent by a thread through a hub tool that reads beside it
        // (`SENT_THROUGH_HUB_TOOLS`), and asked of the member as a setting.
        system("Harnesses on machines", None, &["harness.sign_in", "harness.update"]),
        system("View sign-ins", None, &["sidebar_page.auth_disconnect"]),
        system(
            "Updates", Some("Places"),
            &[
                "fleet.update_start",
                "fleet.update_pause",
                "fleet.update_resume",
                "fleet.update_cancel",
                "workspace.set_release_channel",
                "workspace.set_auto_update",
            ],
        ),
        // An API provider: a thread's call is asked of the member. Adding
        // one, or changing its key, names the key by a kept secret
        // (`secret_ref`), never its value; an add naming none asks the
        // member to paste it with the change (TP-3). Done by the hub as the
        // member once he says yes (`hub_finishes`), and his alone to answer
        // (`member_answers_alone`).
        system(
            "API providers", Some("Harnesses"),
            &["api_provider.add", "api_provider.update", "api_provider.set_model", "api_provider.remove_model", "api_provider.test", "api_provider.remove"],
        ),
        // pill-router: the same, its key named by a kept secret.
        system(
            "pill-router", Some("Harnesses"),
            &["pill_router.connect", "pill_router.update", "pill_router.sync", "pill_router.set_model", "pill_router.disconnect"],
        ),
        system(
            "Connections", Some("Integrations"),
            &[
                "connection.make",
                "connection.update",
                "connection.sign_in",
                "connection.remove",
            ],
        ),
        // Integrations (`architecture/mcp-tool-parity` Wave 1): a catalog
        // integration connected, its profiles, each place's access and its
        // Allow once grants, and the owner's setup steps (an install, a
        // profile's kept secrets, his own plugins). Drawn on Integrations'
        // own page, never a fixed tab. A thread's call is always asked of
        // the member (none is in `TURN_APPLIES_AT_WORKSPACE`), and his yes
        // is sent again through the hub as him (`hub_finishes`): the
        // manifest's levels checked, a removed profile's secrets wiped off
        // its machine, a setup step run on its machine. A plugin's step is
        // his alone to answer (`member_answers_alone`).
        system(
            "Integrations", None,
            &[
                "integration.connect",
                "integration.update",
                "integration.disconnect",
                "integration.profile_add",
                "integration.profile_update",
                "integration.profile_remove",
                "integration.set_access",
                "integration.revoke_once",
                "integration.install",
                "integration.profile_secret_set",
                "integration.profile_secret_clear",
                "integration.plugin_add",
                "integration.plugin_approve",
                "integration.plugin_remove",
            ],
        ),
        system(
            "Channels", Some("Assistant"),
            &[
                "channel.add",
                "channel.update",
                "channel.remove",
                "channel.style_set",
                "channel.rule_set",
                // Trying a channel's keys before they are saved: a thread
                // names kept secrets it reaches (`secret_ref`), never
                // values, and nothing is kept (TP-3).
                "channel.check",
                // Claiming a line for the member: a thread's call is asked
                // of him, and the hub starts, waits on or stops the claim
                // as him once he says yes, the link going to him (TP-3).
                "channel.pair_start",
                "channel.pair_finish",
                "channel.pair_cancel",
            ],
        ),
        system("Who uses it", None, &["reach.set"]),
        system(
            "Compartments", None,
            &["compartment.create", "compartment.update", "compartment.remove"],
        ),
        system(
            "Plugins", Some("Assistant"),
            &["plugin.install", "plugin.attach", "plugin.update", "plugin.remove"],
        ),
        system(
            "Contacts", Some("Assistant"),
            &[
                "contact.add",
                "contact.update",
                "contact.remove",
                "contact_channel.style_set",
                "contact_channel.voice_set",
                "contact_channel.cards_set",
            ],
        ),
        system(
            "Git", Some("Integrations"),
            &[
                "git_account.add",
                "git_account.update",
                "git_account.remove",
            ],
        ),
        system("Past sessions", Some("Memory"), &["source.add", "source.rescan", "source.remove"]),
        system(
            "Devices", Some("Devices"),
            &[
                "device.pair_link",
                "device.pair",
                "device.rename",
                "device.set_node",
                "device.revoke",
            ],
        ),
        system(
            "Nodes", Some("Places"),
            &[
                "node.join_token",
                "node.pair",
                "node.rename",
                "node.pause",
                "node.resume",
                "node.turn_off",
                "node.revoke",
                "token.revoke",
            ],
        ),
        system("Isolated VM", Some("Places"), &["node.vm_configure", "node.vm_stop"]),
        // Whether threads at other places run commands on a machine: the
        // member's alone, always asked (`hard_floor_always_asked`).
        system("Remote commands", Some("Places"), &["node.remote_commands_configure"]),
        system("Folder access", Some("Places"), &["workspace.set_folder_access", "node.set_folder_access"]),
        // A server an agent made, attached as an Agent-Managed node: asked
        // of the member first unless its integration profile allows it.
        system("Agent-Managed nodes", Some("Places"), &["agent_node.attach"]),
        system(
            "Computer use", Some("Places"),
            &[
                "node.cua_configure",
                "node.cua_restart",
                "node.cua_release_lease",
                "node.cua_refresh",
                "node.cua_permission_open",
                "node.cua_permission_request",
                "thread.cua_stop",
            ],
        ),
        // A machine's disk: how its retention sweep runs, a fresh look at
        // what its folder holds, and a cleanup now.
        system("Disk cleanup", Some("Places"), &["node.retention_configure", "node.storage_refresh", "node.gc_run"]),
        // A Mac's Spotlight: which folders are kept out of it, and a fresh
        // look at them.
        system("Spotlight", Some("Places"), &["node.spotlight_configure", "node.spotlight_refresh"]),
        system("Where new runs start", Some("Places"), &["workspace.set_target"]),
        system(
            "Node on the hub's machine", Some("Places"),
            &["node.enable_on_hub", "node.disable_on_hub"],
        ),
        system(
            "Hub", Some("Places"),
            &[
                "workspace.pause_hub",
                "workspace.resume_hub",
                "workspace.turn_off_hub",
            ],
        ),
        system("How screens reach the hub", Some("Places"), &["workspace.set_connection"]),
        system(
            "Sandboxes", Some("Places"),
            &[
                "sandbox_provider.add",
                "sandbox_provider.update",
                "sandbox_provider.reorder",
                "sandbox_provider.remove",
                "sandbox.stop",
                "sandbox.wake",
            ],
        ),
        system(
            "Threads", None,
            &[
                "thread.unarchive",
                "threads.settle_idle",
                "thread.remove",
                "thread.integration_choose",
            ],
        ),
        // A command run on a thread's machine, as the member's Play or
        // terminal runs it: a thread's call is asked of him with the command.
        // Changed from a thread's Play or terminal, never drawn on a tab.
        system("Commands run in threads", None, &["job.start"]),
        // The voice replies and asks are read aloud in: voice settings sit
        // with dictation.
        system("Read aloud", Some("Dictation"), &["workspace.set_read_aloud", "tts.set_config", "tts.local_model_download", "tts.local_model_remove"]),
        project("Board access", Some("Project"), &["board.grant_set"]),
        // What a task may read on other nodes: a thread's call to read past
        // its paths asks the member, never drawn on a tab.
        system("Task paths", None, &["thread.allow_paths"]),
        system("Usage", Some("Usage"), &["usage.set_settings"]),
        system("Workspace name", Some("System"), &["workspace.rename"]),
        system("Assistant's name", Some("Assistant"), &["workspace.name_assistant"]),
        system("Assistant's picture", Some("Assistant"), &["workspace.set_assistant_picture"]),
        system("Show a held photo", None, &["assistant.request.reveal"]),
        system("Time zone", Some("System"), &["workspace.set_timezone"]),
        system("Rules budget", Some("System"), &["workspace.set_rules_budget"]),
        system("Default model", Some("System"), &["workspace.set_default_model"]),
        system("Approvals", Some("System"), &["workspace.set_asks_first"]),
        system("Auto-settle", Some("System"), &["workspace.set_auto_settle"]),
        system("Auto-compact idle threads", Some("System"), &["workspace.set_idle_compact"]),
        system("Session rotation", Some("Assistant"), &["workspace.set_session_rotation"]),
        system("Assistant model", Some("Assistant"), &["workspace.set_assistant_model"]),
        system(
            "Merge drafts to one person", Some("Assistant"),
            &["workspace.set_drafts_window"],
        ),
        system(
            "Decision model", Some("System"),
            &["workspace.set_decision_model", "provider.add", "provider.remove"],
        ),
        system("Your name", Some("System"), &["member.rename"]),
        // The member's own marks, order and preferences, and what may
        // notify him (TP-3): a thread's tool, drawn on no tab. Read marks
        // and order a thread applies on his own turn outside projects
        // (`TURN_APPLIES_AT_WORKSPACE`). What interrupts him, his screens'
        // preferences, his Inbox unread and a View deleted are asked of
        // him on a turn that carries no word of his
        // (`record::reduce::setting::always_asked`; his notification
        // choices, a project's *Can notify you*, a device's pushes and a
        // View deleted his alone to answer, `member_answers_alone`), and
        // applied as him on his direct word. A key set up or a line's claim
        // started is asked even then (`hard_floor_always_asked`).
        system("Read marks", None, &["member.seen", "member.whats_new_seen", "thread.seen"]),
        system("Thread order", None, &["thread.reorder"]),
        system("Your screens", None, &["member.set_ui_prefs"]),
        system("Your notifications", None, &["member.set_notification_prefs", "device.set_push_meta", "notifications.test"]),
        project("Notifications", None, &["project.set_notifications"]),
        // Blanket approval for public pill.link card shares, a project's or
        // (no project) the Assistant's: asked of the member, his alone to
        // answer (`members_own_change`).
        project("Public pill.link shares", None, &["card.set_public_links"]),
        project("Views", None, &["sidebar_page.delete", "sidebar_page.allow_paths"]),
    ]
}

/// Settings that are not a command yet, each with why.
pub const NOT_COMMANDS: &[(&str, &str)] = &[];

/// Whether a command changes a setting.
pub fn is_setting(command: &str) -> bool {
    settings().iter().any(|s| s.commands.contains(&command))
}

/// Settings that are no thread's: finishing a sign-in comes from the
/// provider's answer, on the hub, or from the member. Every other setting is
/// a thread's tool, and none of them takes a secret's value: a key is named
/// by the secret the member kept (`credential`), and a sign-in a thread
/// starts gives the member a link. Each is also in [`HUMAN_ONLY_COMMANDS`].
pub const MEMBERS_HANDS: &[&str] = &["account.finish_sign_in", "workspace.move_hub"];

/// Why the MCP servers the hub keeps are no thread's tools: Integrations
/// manages them (its built-in catalog, or a custom plugin), with CLIs and
/// API providers, and the hub's MCP servers are its cross-node transport.
const MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS: &str = "MCP servers are managed through Integrations (its built-in catalog or a custom plugin), never as standalone `mcp_server.*` agent tools; the hub's MCP servers carry them across nodes";

/// The member commands no thread is ever offered as a tool, each with why.
/// Every command a member may send is either a thread's tool (a setting in
/// [`settings`], which the record applies for the member or asks him
/// first) or listed here: a member command that is neither fails the
/// parity test, so a new one cannot be left out of the agent's reach by
/// accident.
///
/// The member's say on asks and notices (`ask.answer_many`, `ask.edit`,
/// `ask.split`, `ask.take_back`, `notice.dismiss`) and his answer to a
/// thread's request for an integration (`integration.resolve_access_request`)
/// are not here: anyone
/// may send those, the hub offers them only to the owner's assistant
/// family (`AssistantCaller::Owner`), and the record takes them from the
/// member or `Workspace::assistant_thread` alone, refusing every other
/// thread, that family's other threads included.
/// What that thread is still kept from is narrower and enforced in the
/// record: answering an ask whose setting mints a one-time secret
/// ([`mints_once`]: a pairing link, a join token, a move of the hub), an
/// ask addressed to another member, and anything in a sealed compartment
/// it does not see.
pub const HUMAN_ONLY_COMMANDS: &[(&str, &str)] = &[
    // The vault (VC-1): what is kept in it, and who may use a card, are the
    // owner's own; a thread asks for a secret with an intake link or a
    // `secret` part, and for a card's use with a `spend` naming it.
    ("secret.save", "keeps a value the owner typed in the vault: a thread asks for a secret with `secret.intake_link` or a `secret` part"),
    ("secret.delete", "lets a vaulted secret go: the owner's alone"),
    ("secret.set_policy", "grants a card's use without asking: the owner's alone; a thread asks with a `spend` naming the card"),
    // Agent vault writes (AVW-1): a thread keeps what it made with
    // `secret.store`; what was before, and whose a secret is, are the
    // owner's to change.
    ("secret.restore_version", "puts an earlier version of a vaulted secret back: the owner's alone; a thread rotates one an agent made with `secret_store`"),
    ("secret.set_owner", "says who reaches a vaulted secret: the owner's alone"),
    // Password manager sync (VS-1): which managers the vault syncs from,
    // how, and how a conflict settles, are the owner's own.
    ("vault.source_probe", "looks for the owner's password managers on their machines: the owner's alone"),
    ("vault.source_add", "connects a password manager with its credential: the owner's alone"),
    ("vault.source_update", "changes how a password manager syncs, or its credential: the owner's alone"),
    ("vault.source_delete", "disconnects a password manager and lets its items go: the owner's alone"),
    ("vault.source_sync", "syncs a password manager now: the owner's alone"),
    ("vault.conflict_resolve", "settles a synced login changed on both sides: the owner's alone"),
    ("vault.item_retake", "takes a synced login that can't be read again from its manager: the owner's alone"),
    // The Vault password (VP-1): typed by the owner alone, on his own
    // screen or a one-use link's; a thread asks with a `vault_unlock` part
    // or a `spend`, and sees `vault_locked` in `secrets_list`.
    ("vault.lock_status", "how the Vault password stands on the owner's own screens: a thread reads `vault_locked` in `secrets_list`"),
    ("vault.password_enable", "locks the vault with a password the owner types: the owner's alone"),
    ("vault.password_change", "changes the Vault password: the owner's alone"),
    ("vault.password_disable", "turns the Vault password off: the owner's alone"),
    ("vault.password_set_options", "whether a channel link may unlock the vault: the owner's alone"),
    ("vault.settings_unlock", "unlocks Settings' Vault with the owner's password: the owner's alone"),
    ("vault.settings_lock", "locks Settings' Vault again: the owner's alone"),
    ("vault.unlock_for_ask", "the owner's own yes with the Vault password: a thread raises a `vault_unlock` part or a `spend`, or sends `secret_intake_link` with `mode: vault_unlock`"),
    ("vault.replace_secret_for_ask", "the owner's own login, typed with the Vault password over a locked one: a thread asks for it with a `secret` part"),
    // A metered session's chip (NI-P4): the member's 1-tap Stop or Lock.
    // An agent stops what it started through the integration itself
    // (`stop_simulator`, Agent Browser's `close`), and the hub's reaper
    // stops what is left: a second tool would only cost every tier's list.
    (
        "integration.session_stop",
        "the member's Stop or Lock on a running cloud simulator, cloud browser or open vault: a thread stops what it started through the integration itself, and the hub reaps the rest",
    ),
    (
        "integration.suggest_dismiss",
        "the member's Not now on a Connect card, kept on the thread without a message: a thread reads it in what `integration_suggest` answers",
    ),
    // Places' Disconnect button: an agent detaches its project's own with
    // `agent_node.detach`, which anyone may send.
    ("node.detach_agent_managed", "the member's Disconnect in Places; a thread detaches its project's Agent-Managed node with `agent_node.detach`"),
    (
        "attachment.upload",
        "carries a file the member picked in his composer, for his own message: a thread hands on files by their path or id instead",
    ),
    // The member's In-app read mark (In-App Messaging Mode IM-1): what he
    // has read clears his unread count and badge on every device, so no
    // thread, his assistant's least of all, says he has read it.
    (
        "member.mark_in_app_read",
        "marks the member's In-app chat with his assistant read on every device of his: only his own screens say what he has read, never a thread",
    ),
    // The member's drafts not sent yet (C13): his unfinished keystrokes,
    // carried between his own screens. No thread reads, writes or clears
    // one, and no read of the record's rows tells of them.
    ("composer_draft.put", "carries the member's unfinished words between his own screens: a thread writing one would put words in his composer"),
    ("composer_draft.clear", "throws away a draft the member has not sent: his own screens alone say it is gone"),
    ("composer_draft.transfer", "moves the member's own draft to another composer: his own screens alone"),
    (
        "thread.edit",
        "rewrites a message the member sent and runs the thread again from it: the words are his",
    ),
    (
        "thread.fork",
        "forks one of the member's conversations into a new thread of his: which conversation goes on twice is his to say",
    ),
    (
        "thread.respond",
        "answers a request a thread's agent made of the member: a thread answering it would answer itself",
    ),
    // The In-app chat is the member texting his assistant: a thread
    // sending it would be the assistant writing to itself as him.
    (
        "channel.in_app_send",
        "the member's own message to his assistant in the In-app chat: a thread sending it would speak as him",
    ),
    (
        "channel.in_app_react",
        "the member's own tapback in the In-app chat: the assistant reacts with `channel_react`",
    ),
    (
        "page.sign_off",
        "the member's sign-off on a page version: a thread signing off would forge his approval",
    ),
    // A Sidebar Page's own life on the member's screen: only his client
    // runs the page.
    (
        "sidebar_page.action_approve",
        "the target node's owner approving what a Sidebar Page runs on their node: a thread approving it would let any page run code on a member's machine",
    ),
    (
        "sidebar_page.ready_ack",
        "the member's client saying a page version ran and was ready: nothing a thread saw",
    ),
    (
        "sidebar_page.report_error",
        "the member's client reporting how a page version failed as it ran: nothing a thread saw",
    ),
    // A client's Pause on a consult's card: a thread pauses its own consult
    // with `consult_model` (`consult_id`, `action: "pause"`), which answers
    // what it said so far, so a second tool would only cost every tier's
    // list. The hub still holds a thread that sends it to `consult.cancel`'s
    // rule.
    (
        "consult.pause",
        "a client's Pause on a consult's card: a thread pauses its own consult with `consult_model` (`action: \"pause\"`), which answers what it said so far",
    ),
    // The desktop app restarted into its update: it ends every turn on that
    // machine, the caller's own among them, so his press alone does it.
    (
        "fleet.desktop_restart",
        "the owner's Restart on the desktop app that runs the hub: it stops the hub and every thread on its machine, the caller's too",
    ),
    (
        "fleet.desktop_update",
        "the owner's Update on the desktop app that runs the hub: once it is ready the app restarts by itself, and stops every thread on its machine",
    ),
    (
        "fleet.desktop_cancel_restart",
        "the owner's Cancel on the restart the desktop app that runs the hub counts down to",
    ),
    // Secrets pasted, and trusting a machine's key or the hub's move.
    (
        "account.finish_sign_in",
        "carries what the person pasted from the provider (a token or an auth file): a secret's value no thread ever holds",
    ),
    (
        "device.pair",
        "registers a raw public key as one of the member's devices, with his full access across every sealed compartment: only the member, pairing his own screen, may trust a key",
    ),
    (
        "workspace.move_hub",
        "moves the whole hub to another machine and is answered with the move's token, a secret that takes the hub over",
    ),
    // The MCP servers the hub keeps: the member's, as Integrations' own
    // transport; a thread is pointed to Integrations instead.
    ("mcp_server.add", MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS),
    ("mcp_server.update", MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS),
    ("mcp_server.set_access", MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS),
    ("mcp_server.remove", MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS),
    ("mcp_server.test", MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS),
];

/// The member's settings outside any project that a thread may apply
/// itself, as the member, on a turn that took his own message: ordinary,
/// reversible configuration of the workspace's own (turning a routine on
/// or off, moving or removing it, accounts, a harness's picture, version
/// or removal, a place's limits, routing, connections, removing a channel,
/// a contact, a Git account or a source, a contact's voice, the time zone,
/// the rules budget, the default model). Nothing here names a secret,
/// sends to an address of its own, lets anyone in or leaves standing
/// instructions: a provider, the decision model, a Git account, a channel,
/// its rules or style, a contact or their style, a harness's source or
/// settings, a new place, a folder of past sessions, and a routine made or
/// changed (what it starts, in which thread, reading what) are always
/// asked. Those anyone may send (roles, models, names) are
/// not settings a thread needs the member for, and are not here. Every other setting
/// outside a project is always asked of him, even then: who may use what
/// (`reach.set`), compartments, plugins, nodes, devices, tokens, the hub,
/// sandboxes, other threads, usage, warming an account up. A thread whose
/// work has a side in a sealed compartment never applies one of these
/// itself either: it asks.
pub const TURN_APPLIES_AT_WORKSPACE: &[&str] = &[
    "routine.turn_on",
    "routine.turn_off",
    "routine.reset_position",
    "routine.remove",
    "account.add",
    "account.sign_in",
    "account.turn_off",
    "account.turn_on",
    "account.spend_reset",
    "account.spend_when_best",
    "account.update",
    "account.remove",
    "harness.set_icon",
    "harness.set_version",
    "harness.remove",
    // A harness's own sign-in on a machine started, called off or signed
    // out, as the member said this turn (an update of its CLI, or a View's
    // sign-in let go, is always asked).
    "harness.sign_in",
    "place.update",
    "connection.sign_in",
    "connection.remove",
    "channel.remove",
    "contact.remove",
    "contact_channel.voice_set",
    "contact_channel.cards_set",
    "git_account.remove",
    "source.remove",
    "source.rescan",
    "workspace.set_timezone",
    "workspace.set_rules_budget",
    "workspace.set_default_model",
    "workspace.set_assistant_model",
    "workspace.set_drafts_window",
    // The member's own read marks and order of threads (TP-3): what his
    // screens show as read, and in what order, nothing that lets anyone in.
    "member.seen",
    "member.whats_new_seen",
    "thread.seen",
    "thread.reorder",
];

/// Whether a thread may apply this setting outside any project itself, on
/// the member's own turn ([`TURN_APPLIES_AT_WORKSPACE`]).
pub fn turn_applies_at_workspace(command: &str) -> bool {
    TURN_APPLIES_AT_WORKSPACE.contains(&command)
}

/// The settings a thread sends only through a hub tool of their own, never
/// as a tool each: the tool answers the reads beside the change (how a
/// harness's sign-in or its CLI stands on each machine, a look for its
/// newest release, how the member's sign-ins for Views stand) and sends the
/// change as the thread, which the record applies or asks of the member as
/// it does any setting's. One capability is one tool. Each is a setting a
/// thread may send ([`thread_may_send`]), named with the hub tool it goes
/// through (`pill_hub::sign_in_tools`).
pub const SENT_THROUGH_HUB_TOOLS: &[(&str, &str)] = &[
    ("harness.sign_in", "harness_sign_in"),
    ("harness.update", "harness_updates"),
    ("sidebar_page.auth_disconnect", "sidebar_page_auth"),
];

/// Whether a setting is sent through a hub tool of its own
/// ([`SENT_THROUGH_HUB_TOOLS`]), never offered as a tool itself.
pub fn sent_through_hub_tool(command: &str) -> bool {
    SENT_THROUGH_HUB_TOOLS.iter().any(|(name, _)| *name == command)
}

/// The member's commands the owner's own assistant thread sends as him,
/// and no other thread (TP-3, owner-approved `full_plus_owner_assistant_admin`):
/// letting in or turning away a screen waiting at the pairing handshake,
/// and saying a waiting stranger is not the person a name-only
/// pre-approval names. No setting (nothing is asked of the member): the
/// hub offers each only to the owner's assistant family
/// (`pill_hub::tools::OWNER_ONLY_TOOLS`), and the record takes each from
/// the member or `Workspace::assistant_thread` alone, acting as the owner,
/// refusing every other thread (`NotAllowed`) before anything is read.
pub const OWNER_ASSISTANT_COMMANDS: &[&str] = &["device.approve_pairing", "device.deny_pairing", "assistant.request.dismiss_match"];

/// Whether a member's command is the owner's assistant thread's to send
/// as him ([`OWNER_ASSISTANT_COMMANDS`]).
pub fn owner_assistant_command(command: &str) -> bool {
    OWNER_ASSISTANT_COMMANDS.contains(&command)
}

/// Whether a command is never a thread's ([`HUMAN_ONLY_COMMANDS`]).
pub fn human_only(command: &str) -> bool {
    HUMAN_ONLY_COMMANDS.iter().any(|(name, _)| *name == command) || MEMBERS_HANDS.contains(&command)
}

/// The commands the hub acts on before the record sees them: a token
/// minted, a plugin described, a sandbox stopped, the node on the hub's
/// machine started. Sent by a thread, the record always asks the member
/// first, and nothing of it is done until he says yes.
pub fn hub_acts_first(command: &crate::Command) -> bool {
    use crate::Command as C;
    matches!(
        command,
        C::NodeJoinToken(_)
            | C::DevicePairLink(_)
            | C::WorkspaceMoveHub(_)
            | C::NodeEnableOnHub(_)
            | C::SandboxProviderAdd(_)
            | C::SandboxProviderUpdate(_)
            // Its threads' sandboxes are destroyed first, while it can be
            // reached.
            | C::SandboxProviderRemove(_)
            | C::PluginAttach(_)
            | C::SandboxStop(_)
            | C::SandboxWake(_)
            // A fresh look and a node's permission presses mean something
            // only now: refused before the record writes anything when the
            // node is away, since nothing would ever be sent.
            | C::NodeCuaRefresh(_)
            | C::NodeCuaPermissionOpen(_)
            | C::NodeCuaPermissionRequest(_)
            // A machine's fresh look at its disk and a cleanup now: refused
            // before the record writes anything when the machine is away or
            // runs a pill.dev without them, since nothing would be sent.
            | C::NodeStorageRefresh(_)
            | C::NodeGcRun(_)
            // A Mac's fresh look at its Spotlight exclusions: the same.
            | C::NodeSpotlightRefresh(_)
            // A join token minted and, over SSH, a server dialled: unless
            // the profile lets its servers attach unasked
            // (`setting::by_thread`), the member says yes first.
            | C::AgentNodeAttach(_)
    )
}

/// The settings whose doing needs the hub besides the record: what it acts
/// on first ([`hub_acts_first`]), and what it does once the record took
/// them (the hub stopped, a node's or a device's line cut or its key kept,
/// the usage store changed, a job sent to its node, an API provider's key
/// tried, an account's models asked for, a sign-in started or called off,
/// the subscriptions asked what they offer after a harness change, the new
/// release track looked at, a rollout checked against the hub as it is
/// now, an account's own secret let go with it). A thread's change ask for
/// one of them, said yes to, is not applied inside the record: the hub
/// sends the command again as the member who said yes, through the same
/// way in as his own, so nothing of it is skipped and what it answers (a
/// one-time token, a link, a harness sign-in's device code) goes to him
/// alone, never to the thread: a thread's `harness_sign_in` `status` is
/// never given a waiting sign-in's address or code either.
pub fn hub_finishes(command: &crate::Command) -> bool {
    use crate::Command as C;
    hub_acts_first(command)
        || matches!(
            command,
            C::WorkspaceTurnOffHub(_)
                | C::NodePair(_)
                | C::NodeRename(_)
                | C::NodeRevoke(_)
                | C::DevicePair(_)
                | C::DeviceRename(_)
                | C::DeviceRevoke(_)
                | C::UsageSetSettings(_)
                | C::PictureUpload(_)
                | C::JobStart(_)
                | C::ApiProviderTest(_)
                | C::AccountDiscoverModels(_)
                | C::AccountSignIn(_)
                | C::AccountCancelSignIn(_)
                | C::HarnessAdd(_)
                | C::HarnessSetVersion(_)
                | C::WorkspaceSetReleaseChannel(_)
                // The rollout looked at now, not at the next tick, once
                // auto-update is turned on.
                | C::WorkspaceSetAutoUpdate(_)
                | C::FleetUpdateStart(_)
                | C::AccountRemove(_)
                | C::ApiProviderRemove(_)
                // A harness's own sign-in or its CLI on a machine, and a
                // View's sign-in let go: done by the hub on the machine or
                // in what it keeps sealed, never in the record.
                | C::HarnessSignIn(_)
                | C::HarnessUpdate(_)
                | C::SidebarPageAuthDisconnect(_)
                // A key named by a kept secret (`secret_ref`), read from the
                // key store and tried, or a provider added with the key the
                // member pasted in the ask (TP-3).
                | C::ApiProviderAdd(_)
                | C::ApiProviderUpdate(_)
                | C::PillRouterConnect(_)
                | C::PillRouterUpdate(_)
                // An account's key or address, and a decisions provider's
                // key (`hard_floor_always_asked`): a thread's is never
                // checked at the door against what the hub keeps (an
                // account's row, the key store), so nothing of a sealed
                // account or a secret out of its reach is told; the
                // member's yes sends it again as him, every check run.
                | C::AccountAdd(_)
                | C::AccountUpdate(_)
                | C::ProviderAdd(_)
                // A line's claim started or stopped by the hub with the
                // channel's plugin, its link given to the member alone. How
                // one stands (`channel.pair_finish`) is a poll the hub
                // answers a thread without an ask.
                | C::ChannelPairStart(_)
                | C::ChannelPairCancel(_)
                // The skills and MCP servers the hub keeps: a skill's files
                // kept and named, a server's secrets settled under its own
                // `mcp/<id>/`, its hosts sent their catalogs, a test tried
                // on its host, secrets and files let go once removed. A
                // thread's skill call is asked (an MCP server's is refused:
                // `MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS`); the member's yes
                // goes through the hub, as his own call does.
                | C::SkillCreate(_)
                | C::SkillUpdate(_)
                | C::SkillPutFiles(_)
                | C::SkillSetAccess(_)
                | C::SkillDelete(_)
                | C::McpServerAdd(_)
                | C::McpServerUpdate(_)
                | C::McpServerSetAccess(_)
                | C::McpServerRemove(_)
                | C::McpServerTest(_)
                // Integrations (`architecture/mcp-tool-parity` Wave 1): a
                // thread's change, said yes to, is held to the manifest's
                // levels (`check_member_command`), and a profile removed (or
                // a connection with its profiles) is wiped off its machine,
                // as the member's own is. The owner's setup steps are the
                // hub's alone to run: never written by the record.
                | C::IntegrationConnect(_)
                | C::IntegrationUpdate(_)
                | C::IntegrationDisconnect(_)
                | C::IntegrationProfileAdd(_)
                | C::IntegrationProfileUpdate(_)
                | C::IntegrationProfileRemove(_)
                | C::IntegrationSetAccess(_)
                | C::IntegrationRevokeOnce(_)
                // A Git account's machine moved takes its forge profile with
                // it, whose old machine the hub wipes, as it does for the
                // member's own change: taken by the record alone on his yes,
                // the profile's Git token would be left there.
                | C::GitAccountUpdate(_)
                // A thread's stop of its computer use: the hub says which
                // machines it passed the thread's calls to this turn
                // (`resolved_nodes`, `hub_filled`), cuts the call under way
                // and passes none on for the rest of the turn, as for the
                // member's own stop. Taken by the record alone on his yes,
                // a stop would miss a machine the thread drives from
                // elsewhere whose lease report has not come yet.
                | C::ThreadCuaStop(_)
        )
        || hub_runs_integration_setup(command)
}

/// The owner's integration setup steps a thread asks for
/// (`integration.install`, `.profile_secret_set`, `.profile_secret_clear`,
/// `.plugin_add`, `.plugin_approve`, `.plugin_remove`): run by the hub on
/// the member's yes, as his own screen's are, and never applied by the
/// record ([`crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS`]).
pub fn hub_runs_integration_setup(command: &crate::Command) -> bool {
    use crate::Command as C;
    matches!(
        command,
        C::IntegrationInstall(_)
            | C::IntegrationProfileSecretSet(_)
            | C::IntegrationProfileSecretClear(_)
            | C::IntegrationPluginAdd(_)
            | C::IntegrationPluginApprove(_)
            | C::IntegrationPluginRemove(_)
    )
}

/// The integration setup steps a thread's call of may be asked of the
/// member as typed commands ([`hub_runs_integration_setup`]), by name: the
/// hub holds them aside by name only for the member's own screen.
pub const INTEGRATION_SETUP_ASKED: [&str; 6] = [
    "integration.install",
    "integration.profile_secret_set",
    "integration.profile_secret_clear",
    "integration.plugin_add",
    "integration.plugin_approve",
    "integration.plugin_remove",
];

/// The fields of a command only the hub fills in: blanked on a thread's
/// call and filled when the member's yes sends it again (a token's
/// digest, what a provider said of a stopped sandbox, a provider's
/// description, where a picture is kept and what it is), so a thread's
/// tool does not show them. What a batch of answers came through is the
/// record's to say for a thread: the owner's assistant thread is always
/// `assistant`, whatever it sends.
pub fn hub_filled(command: &str) -> &'static [&'static str] {
    match command {
        "ask.answer_many" => &["through"],
        "node.join_token" | "device.pair_link" | "workspace.move_hub" => &["digest"],
        // The thread it is for is the caller's own, and the integration's
        // name the hub's catalog's: neither is the caller's to say.
        "agent_node.attach" => &["digest", "thread", "integration_name"],
        "sandbox.stop" | "sandbox.wake" => &["said"],
        // What a provider reports, where it is set up and its plan: its
        // plugin's own word (`describe`) or pill.dev's, never a caller's.
        "sandbox_provider.add" => &["fields", "setup_url", "tier"],
        "plugin.attach" => &["checked"],
        "picture.upload" | "wiki.asset_upload" => &["at", "media_type", "size"],
        "attachment.upload" => &["kept", "digest"],
        "thread.send_attached" => &["stored"],
        "pill_router.connect" | "pill_router.update" => &["has_key"],
        // A connection's levels are the catalog manifest's, set by the hub
        // (`check_member_command`), never a caller's.
        "integration.connect" => &["capability_tiers"],
        // Where the profile was kept as the thread asked: on that machine,
        // or at the hub (`check_thread_setup_step`).
        "integration.profile_secret_set" | "integration.profile_secret_clear" => &["node_id", "hub_keyed"],
        // The plugin as the member's ask shows it (its hash, where it is),
        // set by the hub as the thread asks (`check_thread_setup_step`).
        "integration.plugin_add" => &["canonical_file", "pinned_sha256"],
        "integration.plugin_approve" => &["manifest_sha256", "node", "file"],
        "skill.create" => &["kept"],
        "skill.put_files" => &["kept", "description"],
        "sidebar_page.upsert" => &["bundle_sha256"],
        "sidebar_page.dataset_put" => &["data_sha256", "data_bytes"],
        "thread.cua_stop" => &["resolved_nodes"],
        "device.set_push_meta" => &["meta"],
        // A source's id and whether a credential is kept are the hub's.
        "vault.source_add" => &["id", "has_credential"],
        "vault.source_update" => &["has_credential"],
        _ => &[],
    }
}

/// What the hub mints once and gives to whoever sent the command, never
/// kept: a join token, a pairing link, a hub move's token. Sent again
/// after the hub stopped before giving it, it would give nothing (the
/// record kept only its digest), so a yes to one interrupted is told to
/// the member, never quietly done again.
pub fn mints_once(command: &crate::Command) -> bool {
    use crate::Command as C;
    // A line's claim link (TP-3): whoever taps it first is the member's
    // address there, so it goes to the member alone, never a thread.
    matches!(command, C::NodeJoinToken(_) | C::DevicePairLink(_) | C::WorkspaceMoveHub(_) | C::AgentNodeAttach(_) | C::ChannelPairStart(_))
}

/// The commands no thread ever runs itself, even on the member's own
/// direct instruction: the one-time trust, pairing and hub-move ones (a
/// token that lets a machine or a device in, a raw node key paired, a
/// server attached as an Agent-Managed node, a line's claim link, the hub
/// moved), a provider's or pill-router's key setup (whose `secret_ref` or
/// pasted key the hub reads on the member's yes alone), and the walls of
/// sealed compartments (one sealed or unsealed, removed, or a project
/// moved across one), which stay as the member set them whatever a turn
/// was told. Dictation's transcription is held to the same floor where it
/// names a key, a provider or an address (`key_ref`, `provider`,
/// `base_url`, or a pasted key): each would send a kept key, or the
/// member's spoken audio, somewhere new. Its mode, model, format and
/// language, or a field cleared, still follow his direct word. So is an
/// account's or a provider's key or address: an account added (a key
/// account binds a kept secret to an address; a sign-in one, too, names
/// a provider no turn may probe past a sealed wall), an account's
/// address, format or credential moved (`account.update` naming one, not
/// blank), and a decisions provider added (`provider.add`: a kept
/// `key_ref` sent to its `base_url`). So is a sandbox provider's custom
/// plugin or kept key (`ask_01MA8G858GHX8Q9TQ8BEVZSFJQ`): a custom provider
/// added, a sandbox plugin attached, a provider's key named or pasted, or
/// an update that binds, moves or clears it (`sandbox_plugin_or_credential`,
/// checked before the hub runs any plugin or tries any key for a thread).
/// So is the most one Linux heavy job may ask of a sandbox provider (its
/// max size, vCPUs or RAM, set or cleared:
/// `SandboxProviderUpdate::sets_linux_sizing`): a thread never raises the
/// spend it is held to. An account's plan, billing or models, a sandbox provider's name, heavy
/// jobs, limits, overflow or minutes, a Git account, a channel and a
/// connection still follow his direct word. So is a standing approval
/// added, or a rule made or changed as one ([`sets_standing_rule`]): it
/// would answer for him from then on. So is a read-aloud setting that names
/// where spoken words or a kept key go ([`tts_moves_where_words_or_a_key_go`]):
/// which provider and address hear the member's words, and which key they
/// get, is his yes alone, as a provider's key setup is. Each is always asked
/// of the member, in the record (`setting::by_thread`) and at the hub's door
/// (`way_in`). So is opening the hub to the outside, or moving where it is
/// reached ([`opens_or_moves_hub`]). A server an integration profile lets attach unasked still
/// does (`places::agent_node_unasked`): that is the profile's word, not a
/// turn's. And a new project (`project.create`): a thread always proposes
/// one, for the member to see its name and what its team runs on before
/// anything is made, however plainly his message asked for the work. So is
/// a plugin of the owner's own approved (`integration.plugin_approve`): his
/// ask shows what it runs. One added is kept in test, where no agent uses
/// it, and still follows his direct word.
pub fn hard_floor_always_asked(command: &crate::Command) -> bool {
    use crate::Command as C;
    match command {
        C::DictationSetTranscription(set) => return dictation_sets_key_or_destination(set),
        C::AccountUpdate(update) => return account_update_moves_key_or_destination(update),
        C::SandboxProviderUpdate(update) if update.sets_linux_sizing() => return true,
        C::SandboxProviderAdd(_) | C::SandboxProviderUpdate(_) | C::PluginAttach(_) => return sandbox_plugin_or_credential(command),
        C::RuleAdd(_) | C::RuleEdit(_) => return sets_standing_rule(command),
        C::WorkspaceSetConnection(_) => return opens_or_moves_hub(command),
        _ => {}
    }
    if let C::TtsSetConfig(set) = command {
        return tts_moves_where_words_or_a_key_go(set);
    }
    matches!(
        command,
        C::ProjectCreate(_)
            | C::NodeJoinToken(_)
            | C::DevicePairLink(_)
            | C::WorkspaceMoveHub(_)
            | C::NodePair(_)
            | C::AgentNodeAttach(_)
            // A plugin of the owner's own let out of test: its program runs
            // on his machines for every agent it is given to, so he reads
            // what it runs first. Adding one only keeps it in test.
            | C::IntegrationPluginApprove(_)
            | C::ChannelPairStart(_)
            | C::AccountAdd(_)
            | C::ApiProviderAdd(_)
            | C::ApiProviderUpdate(_)
            | C::ProviderAdd(_)
            | C::PillRouterConnect(_)
            | C::PillRouterUpdate(_)
            | C::CompartmentUpdate(_)
            | C::CompartmentRemove(_)
            | C::ProjectSetCompartment(_)
            // Whether threads elsewhere run commands on a machine: the
            // member says so in Inbox, never a thread on his word.
            | C::NodeRemoteCommandsConfigure(_)
            // Which folders threads read and write on the machines: a
            // thread never widens its own, nor narrows another's.
            | C::WorkspaceSetFolderAccess(_)
            | C::NodeSetFolderAccess(_)
            | C::ProjectSetFolderAccess(_)
    )
}

/// Whether a change to how the hub is reached turns its relay on, or names
/// a relay or an address of the owner's for it: each opens the hub to the
/// outside, or sends its devices elsewhere. Turning a way off, or clearing
/// an address, does neither.
pub fn opens_or_moves_hub(command: &crate::Command) -> bool {
    let named = |f: &Option<String>| f.as_deref().is_some_and(|v| !v.trim().is_empty());
    matches!(command, crate::Command::WorkspaceSetConnection(set) if set.relay == Some(true) || named(&set.relay_url) || named(&set.custom))
}

/// Whether a rule's change adds a standing approval, or sets what one
/// approves and within what limits: the member's own to make. A change to
/// one that is there already and says neither (its words alone), or a rule
/// put in one's place, names it by its id: the record holds those the same
/// way (`setting::names_standing_rule`).
pub fn sets_standing_rule(command: &crate::Command) -> bool {
    use crate::Command as C;
    match command {
        C::RuleAdd(add) => matches!(add.kind, crate::RuleKind::Standing { .. }),
        C::RuleEdit(edit) => edit.standing.is_some(),
        _ => false,
    }
}

/// The skills and MCP servers the hub keeps (Slice 4): a change a thread
/// asks for is the member's alone to answer, never his assistant's, since
/// each runs code or reaches an address with the workspace's secrets, or
/// widens who may (`record::reduce::ask::assistant_may_answer`). No thread
/// is offered an MCP server's change at all; it stays listed here so one
/// never becomes answerable by the assistant should it come back.
pub fn changes_skills_or_mcp(command: &crate::Command) -> bool {
    use crate::Command as C;
    matches!(
        command,
        C::SkillCreate(_)
            | C::SkillUpdate(_)
            | C::SkillPutFiles(_)
            | C::SkillSetAccess(_)
            | C::SkillDelete(_)
            | C::McpServerAdd(_)
            | C::McpServerUpdate(_)
            | C::McpServerSetAccess(_)
            | C::McpServerRemove(_)
            | C::McpServerTest(_)
    )
}

/// Whether a read-aloud change names where spoken words or a kept key go:
/// a `provider`, a `base_url` or a `key_ref`, any not blank, or a pasted
/// key; or turns to the cloud (`mode: api`), which sends the words to the
/// provider kept from before though it names none. Always asked
/// of the member ([`hard_floor_always_asked`]) and his own to answer
/// ([`members_own_change`]), never his assistant's.
pub fn tts_moves_where_words_or_a_key_go(set: &crate::tts::SetTtsConfig) -> bool {
    let named = |field: &Option<String>| field.as_deref().is_some_and(|value| !value.trim().is_empty());
    named(&set.key_ref) || named(&set.base_url) || named(&set.provider) || set.key.is_some() || set.mode == Some(crate::tts::TtsMode::Api)
}

/// A thread's change the member answers himself (TP-3): a provider's or
/// pill-router's key set up (a kept secret pointed at an address, or a key
/// he pastes with the change), an account added or its address, format or
/// credential moved, a decisions provider added, dictation's transcription
/// key, provider or address, a custom sandbox plugin added or a sandbox
/// provider's key bound, moved or cleared, or its Linux max job size, vCPUs
/// or RAM set or cleared (each as
/// [`hard_floor_always_asked`] holds it), where read aloud sends his words or
/// a key ([`tts_moves_where_words_or_a_key_go`]), a View deleted for good, who may
/// share public pill.link cards (a project, his Assistant, one contact), which
/// folders threads read and write on the machines (the workspace's, a
/// machine's, a project's), and what may interrupt him (his notification
/// choices, a device's pushes, whether a project notifies him).
pub fn members_own_change(command: &crate::Command) -> bool {
    use crate::Command as C;
    match command {
        C::DictationSetTranscription(set) => return dictation_sets_key_or_destination(set),
        C::AccountUpdate(update) => return account_update_moves_key_or_destination(update),
        C::SandboxProviderUpdate(update) if update.sets_linux_sizing() => return true,
        C::SandboxProviderAdd(_) | C::SandboxProviderUpdate(_) | C::PluginAttach(_) => return sandbox_plugin_or_credential(command),
        C::ContactUpdate(update) => return update.cards_public_links.is_some(),
        _ => {}
    }
    if let C::TtsSetConfig(set) = command {
        return tts_moves_where_words_or_a_key_go(set);
    }
    matches!(
        command,
        C::AccountAdd(_)
            | C::ApiProviderAdd(_)
            | C::ApiProviderUpdate(_)
            | C::ProviderAdd(_)
            | C::PillRouterConnect(_)
            | C::PillRouterUpdate(_)
            | C::SidebarPageDelete(_)
            | C::MemberSetNotificationPrefs(_)
            | C::DeviceSetPushMeta(_)
            | C::ProjectSetNotifications(_)
            | C::CardSetPublicLinks(_)
            | C::WorkspaceSetFolderAccess(_)
            | C::NodeSetFolderAccess(_)
            | C::ProjectSetFolderAccess(_)
    )
}

/// Whether a dictation transcription change names a kept key, a provider
/// or an address (a field given and not blank), or carries a pasted key:
/// each points a key, or the member's speech, somewhere new.
fn dictation_sets_key_or_destination(set: &crate::dictation::SetTranscription) -> bool {
    let named = |f: &Option<String>| f.as_deref().is_some_and(|v| !v.trim().is_empty());
    named(&set.key_ref) || named(&set.base_url) || named(&set.provider) || set.key.is_some()
}

/// Whether an account change names its address, format or credential (a
/// field given and not blank): each points the account's kept key, or the
/// turns it serves, somewhere new. Its plan, billing and models, or a
/// field left blank (refused, or a sign-in's credential let go), send
/// nothing new.
fn account_update_moves_key_or_destination(update: &crate::command::AccountUpdate) -> bool {
    let named = |f: &Option<String>| f.as_deref().is_some_and(|v| !v.trim().is_empty());
    named(&update.address) || named(&update.format) || named(&update.credential)
}

/// Whether a sandbox provider's change adds a custom plugin or binds,
/// moves or clears its kept key (`ask_01MA8G858GHX8Q9TQ8BEVZSFJQ`): a
/// custom provider added (`describe` runs the program at its path on the
/// hub's machine), a sandbox plugin attached (`validate` runs its program
/// and the hub keeps it as a custom provider), a credential named or a key
/// pasted with either, or a provider's credential given at all on an
/// update. An update's blank credential is not off the floor: it clears
/// the provider's kept key, and the hub drops the secret only it named.
/// An integrated provider added with no key, and an update of its name,
/// heavy jobs, job limits, overflow or minutes, send nothing new.
fn sandbox_plugin_or_credential(command: &crate::Command) -> bool {
    use crate::Command as C;
    let named = |f: &Option<String>| f.as_deref().is_some_and(|v| !v.trim().is_empty());
    match command {
        C::SandboxProviderAdd(add) => add.kind == crate::places::SandboxKind::Custom || named(&add.credential) || add.key.is_some(),
        C::SandboxProviderUpdate(update) => update.credential.is_some() || update.key.is_some(),
        C::PluginAttach(attach) => attach.kind == crate::places::PluginAttachKind::Sandbox || named(&attach.credential) || attach.key.is_some(),
        _ => false,
    }
}

/// What the member answers himself, never his assistant thread: what mints
/// a one-time secret ([`mints_once`]), changes the skills and MCP servers
/// the hub keeps ([`changes_skills_or_mcp`]), is one of the owner's
/// integration setup steps ([`changes_integration_setup`]), installs or
/// stops software on a machine for a thread (`harness.update`, TP-2: the
/// owner's own yes), turns a machine's remote commands on or off
/// (`node.remote_commands_configure`: whether threads elsewhere run
/// commands on it is the owner's own yes), makes or changes a standing
/// approval ([`sets_standing_rule`], as his `always` on a remote command is
/// his alone to give), opens the hub to the outside or moves where it is
/// reached ([`opens_or_moves_hub`]), gives a thread or a project folders to
/// use ([`gives_folders`]), or sets up a key or deletes a View
/// ([`members_own_change`]).
pub fn member_answers_alone(command: &crate::Command) -> bool {
    mints_once(command)
        || changes_skills_or_mcp(command)
        || changes_integration_setup(command)
        || matches!(command, crate::Command::HarnessUpdate(_) | crate::Command::NodeRemoteCommandsConfigure(_))
        || sets_standing_rule(command)
        || opens_or_moves_hub(command)
        || gives_folders(command)
        || members_own_change(command)
}

/// Whether a command gives a thread or a project folders to use on the
/// owner's machines, or a View some to read: `thread.allow_paths`,
/// `sidebar_page.allow_paths`, and a `project.set_sent` that names any
/// (whether each is new, the record alone knows).
pub fn gives_folders(command: &crate::Command) -> bool {
    use crate::Command as C;
    matches!(command, C::ThreadAllowPaths(_) | C::SidebarPageAllowPaths(_)) || matches!(command, C::ProjectSetSent(set) if !set.sent.folders.is_empty())
}

/// The owner's integration setup steps that are his alone to answer, never
/// his assistant's: his own plugins added, approved or removed (each runs
/// code of his choosing on his machines for every agent it is given to), a
/// program installed on one of his machines, and a credential bound to a
/// profile agents drive.
pub fn changes_integration_setup(command: &crate::Command) -> bool {
    use crate::Command as C;
    matches!(command, C::IntegrationPluginAdd(_) | C::IntegrationPluginApprove(_) | C::IntegrationPluginRemove(_) | C::IntegrationInstall(_) | C::IntegrationProfileSecretSet(_))
}

/// Names no field of a thread's tool has: each would carry a secret's value.
pub const SECRET_FIELDS: &[&str] = &[
    "secret",
    "password",
    "passphrase",
    "pasted",
    "caught",
    "token",
    "api_key",
    "refresh_token",
    "client_secret",
    "access_token",
    "id_token",
];

/// Whether a thread may send a member's setting: it is offered as a tool,
/// and the record applies it or asks the member first.
pub fn thread_may_send(command: &str) -> bool {
    is_setting(command) && !human_only(command)
}

/// Whether a command is a thread's tool: one anyone may send, or a member's
/// setting a thread may send, and never one of [`HUMAN_ONLY_COMMANDS`]
/// (finishing a sign-in may be sent by the hub, but is no thread's), nor
/// one a thread sends through a hub tool of its own
/// ([`SENT_THROUGH_HUB_TOOLS`]).
pub fn offered_to_threads(command: &str, caller: crate::Caller) -> bool {
    !human_only(command)
        && !sent_through_hub_tool(command)
        && match caller {
            crate::Caller::Anyone => true,
            crate::Caller::Member => thread_may_send(command) || owner_assistant_command(command),
            crate::Caller::Hub => false,
        }
}

/// Every setting with the schema of each of its commands: `settings`, the
/// ones drawn on a fixed tab (each names its `tab`), what the settings
/// screens are drawn from; `tabs`, the fixed tabs in order; `elsewhere`,
/// the settings no tab draws (changed from the wiki, a routine, a thread,
/// an assistant request, or kept for older records), still commands a
/// thread may call and the record asks of the member as before.
pub fn settings_json() -> Value {
    let commands = registry();
    let mut list = Vec::new();
    let mut elsewhere = Vec::new();
    for setting in settings() {
        let of: Vec<Value> = setting
            .commands
            .iter()
            .filter_map(|name| commands.iter().find(|spec| spec.name == *name))
            .map(|spec| {
                json!({
                    "name": spec.name,
                    "description": spec.description,
                    "member_only": spec.member_only,
                    "args": spec.args,
                })
            })
            .collect();
        let row = json!({ "name": setting.name, "scope": setting.scope, "tab": setting.tab, "commands": of });
        if setting.tab.is_some() {
            list.push(row);
        } else {
            elsewhere.push(row);
        }
    }
    let not_yet: Vec<Value> = NOT_COMMANDS
        .iter()
        .map(|(name, why)| json!({ "name": name, "why": why }))
        .collect();
    json!({
        "settings": list,
        "tabs": { "system": SYSTEM_TABS, "project": PROJECT_TABS, "renamed": RENAMED_TABS.iter().map(|(old, new)| json!({ "from": old, "to": new })).collect::<Vec<_>>() },
        "elsewhere": elsewhere,
        "not_commands": not_yet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_systems_zone_is_read_as_its_iana_name() {
        for (said, name) in [
            ("Asia/Dubai", Some("Asia/Dubai")),
            (":Europe/Paris", Some("Europe/Paris")),
            ("/usr/share/zoneinfo/Asia/Dubai", Some("Asia/Dubai")),
            ("/var/db/timezone/zoneinfo/posix/Asia/Dubai", Some("Asia/Dubai")),
            ("/usr/share/zoneinfo/right/America/New_York", Some("America/New_York")),
            (":/usr/share/zoneinfo/UTC", Some("UTC")),
            ("EST5EDT,M3.2.0,M11.1.0", None),
            ("/etc/somewhere", None),
            ("", None),
        ] {
            assert_eq!(zone_name_of(said).as_deref(), name, "{said}");
        }
    }

    /// `TZ=JST-9` names no zone: it is passed over for the machine's own
    /// zone files rather than taken (and read as UTC downstream).
    #[test]
    fn a_tz_that_names_no_zone_is_passed_over() {
        for tz in ["JST-9", "EST5EDT,M3.2.0,M11.1.0", ""] {
            assert_eq!(tz_zone_of(tz), None, "{tz}");
        }
        // A name shaped like a zone is only told apart from one by the zone
        // files; a minimal machine without them takes it on its shape.
        let zones = std::path::Path::new(ZONEINFO);
        if zones.is_dir() {
            assert_eq!(tz_zone_of("Nowhere/Atlantis"), None);
        }
        if !zones.is_dir() || zones.join("Asia/Dubai").is_file() {
            assert_eq!(tz_zone_of(":Asia/Dubai").as_deref(), Some("Asia/Dubai"));
        }
    }

    mod small_models {
        use std::collections::BTreeMap;

        use crate::command::RoleModel;
        use crate::rows::*;
        use crate::settings::*;

        fn harness(name: &str, default: Option<&str>, rev: u64) -> Harness {
            Harness {
                name: name.into(),
                state: HarnessStatus::Added,
                icon: None,
                version: "1".into(),
                from: String::new(),
                settings: default.map(|m| BTreeMap::from([("models.default".to_owned(), m.to_owned())])).unwrap_or_default(),
                retire_failed: None,
                rev: Revision(rev),
                created_rev: Revision(rev),
            }
        }

        fn model(name: &str, harness: &str, efforts: &[&str], state: ModelState) -> Model {
            Model {
                input: None,
                efforts_by: None,
                speeds_by: None,
                from_pill_router: false,
                member_off: false,
                off_since: None,
                from_harness: None,
                listed_by: Vec::new(),
                context_window: None,
                max_output_tokens: None,
                name: name.into(),
                names: ModelNames { harnesses: vec![HarnessName { harness: harness.into(), name: name.into() }], ..ModelNames::default() },
                efforts: efforts.iter().map(|e| (*e).to_owned()).collect(),
                accounts: Vec::new(),
                state,
                rev: Revision(1),
                created_rev: Revision(1),
                speeds: Vec::new(),
            }
        }

        fn picked(job: SystemJob, harnesses: &[Harness], models: &[Model]) -> (String, Option<String>, Option<String>) {
            let m = small_model_default(job, None, None, harnesses, models).expect("a model");
            (m.model, m.harness, m.effort)
        }

        fn both(harnesses: &[Harness], models: &[Model]) -> [(String, Option<String>, Option<String>); 2] {
            [picked(SystemJob::Titles, harnesses, models), picked(SystemJob::Recall, harnesses, models)]
        }

        #[test]
        fn claude_names_and_remembers_on_haiku_low_for_naming_and_medium_for_memory() {
            let harnesses = [harness("claude-code", Some("claude-opus-5-5"), 1)];
            let models = [model("claude-haiku-5-5", "claude-code", &["low", "medium", "high"], ModelState::Up)];
            let [naming, memory] = both(&harnesses, &models);
            assert_eq!(naming, ("claude-haiku-5-5".into(), Some("claude-code".into()), Some("low".into())));
            assert_eq!(memory, ("claude-haiku-5-5".into(), Some("claude-code".into()), Some("medium".into())));
        }

        #[test]
        fn codex_names_and_remembers_on_luna() {
            let harnesses = [harness("codex", Some("gpt-6-sol"), 1)];
            let models = [
                model("gpt-6-sol", "codex", &["low", "medium", "high", "xhigh"], ModelState::Up),
                model("gpt-6-luna", "codex", &["minimal", "low", "medium", "high", "xhigh"], ModelState::Up),
                // A mini model is not guessed at: the map names Luna.
                model("gpt-6-mini", "codex", &[], ModelState::Up),
            ];
            let [naming, memory] = both(&harnesses, &models);
            assert_eq!(naming, ("gpt-6-luna".into(), Some("codex".into()), Some("low".into())));
            assert_eq!(memory, ("gpt-6-luna".into(), Some("codex".into()), Some("medium".into())));
        }

        #[test]
        fn antigravity_names_and_remembers_on_hydrogen_in_its_effort_slugs() {
            let harnesses = [harness("antigravity", Some("gemini-4-neon-high"), 1)];
            // Sold in efforts, one slug each; image models never stand in.
            let models = [
                model("gemini-4-hydrogen-low", "antigravity", &[], ModelState::Up),
                model("gemini-4-hydrogen-high", "antigravity", &[], ModelState::Up),
                model("gemini-4-hydrogen-xhigh", "antigravity", &[], ModelState::Up),
                model("gemini-4-flash-image", "antigravity", &[], ModelState::Up),
            ];
            let [naming, memory] = both(&harnesses, &models);
            assert_eq!(naming, ("gemini-4-hydrogen-low".into(), Some("antigravity".into()), None));
            assert_eq!(memory, ("gemini-4-hydrogen-high".into(), Some("antigravity".into()), None), "no medium slug: the least above it");
            // Not in the catalog at all: the hand-kept map stands, plain.
            let [naming, memory] = both(&harnesses, &[]);
            assert_eq!(naming, ("gemini-4-hydrogen".into(), Some("antigravity".into()), Some("low".into())));
            assert_eq!(memory, ("gemini-4-hydrogen".into(), Some("antigravity".into()), Some(MEMORY_EFFORT_UNKNOWN.into())));
        }

        #[test]
        fn a_harness_with_no_small_model_falls_back_to_the_default_model_at_the_jobs_effort() {
            let harnesses = [harness("opencode", Some("glm-5"), 1), harness("muse", None, 2)];
            let models = [model("glm-5", "opencode", &["low", "high", "max"], ModelState::Up)];
            let [naming, memory] = both(&harnesses, &models);
            assert_eq!(naming, ("glm-5".into(), Some("opencode".into()), Some("low".into())));
            assert_eq!(memory, ("glm-5".into(), Some("opencode".into()), Some("high".into())), "no medium offered: the least above it");
            // A small model every account turned off is passed over too.
            let harnesses = [harness("opencode", Some("glm-5"), 1), harness("claude-code", None, 2)];
            let models = [model("glm-5", "opencode", &[], ModelState::Up), model("claude-haiku-5-5", "claude-code", &[], ModelState::Off)];
            assert_eq!(picked(SystemJob::Recall, &harnesses, &models).0, "glm-5");
            // Nothing added, nothing up: none.
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &[], &[]), None);
        }

        #[test]
        fn auto_falls_back_on_the_default_it_is_given_never_one_that_does_not_run() {
            // No added harness has a small model: Auto is the default model.
            let harnesses = [harness("opencode", Some("glm-5"), 1), harness("muse", None, 2)];
            let models = [model("glm-5", "opencode", &["low", "high"], ModelState::Up)];
            let allowed = |_: &str, _: &str| true;
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &harnesses, &models).map(|m| m.model).as_deref(), Some("glm-5"));
            // The hub gives the default of what runs now: where none does,
            // Auto names none, never the pure pick in its place.
            assert_eq!(small_model_default_on(SystemJob::Titles, None, None, &harnesses, &models, &allowed), None);
            assert_eq!(system_job_model_on(SystemJob::Recall, None, || None, &harnesses, &models, &allowed), None);
            let runs = crate::command::RoleModel { model: "glm-5".into(), harness: Some("opencode".into()), effort: None, speed: None, source: None };
            let auto = small_model_default_on(SystemJob::Titles, None, Some(runs.clone()), &harnesses, &models, &allowed).unwrap();
            assert_eq!((auto.model.as_str(), auto.harness.as_deref(), auto.effort.as_deref()), ("glm-5", Some("opencode"), Some("low")));
            assert_eq!(system_job_model_on(SystemJob::Titles, None, || Some(runs), &harnesses, &models, &allowed), Some(auto));
        }

        #[test]
        fn the_default_models_harness_goes_first_then_the_earliest_added() {
            let harnesses = [harness("claude-code", None, 1), harness("codex", Some("gpt-6-sol"), 2), harness("opencode", Some("glm-5"), 3)];
            // claude-code names no default, so the default is codex's: Luna.
            assert_eq!(picked(SystemJob::Titles, &harnesses, &[]).0, "gpt-6-luna");
            let harnesses = [harness("opencode", Some("glm-5"), 1), harness("claude-code", None, 2), harness("codex", None, 3)];
            // The default's harness has no small model: the earliest that has.
            assert_eq!(picked(SystemJob::Titles, &harnesses, &[]).0, "claude-haiku-5-5");
            // Only available, not added: not used.
            let mut shipped = harness("codex", None, 1);
            shipped.state = HarnessStatus::Available;
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &[shipped], &[]), None);
        }

        #[test]
        fn a_member_set_model_wins_and_auto_or_unset_follows_the_pick() {
            let harnesses = [harness("claude-code", Some("claude-opus-5-5"), 1)];
            let models = [model("claude-opus-5-5", "claude-code", &["low", "high", "max"], ModelState::Up)];
            let role = |m: Option<&str>, effort: Option<&str>| Role {
                id: crate::ids::RoleId::parse("rol_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
                scope: Scope::Workspace,
                name: "titles".into(),
                built_in: Some(SystemJob::Titles),
                project_role: None,
                model: m.map(str::to_owned),
                harness: m.map(|_| "claude-code".to_owned()),
                effort: effort.map(str::to_owned),
                fallbacks: Vec::new(),
                picks_up: PicksUp::default(),
                may_decide: Vec::new(),
                may_use: MayUse::default(),
                drafts_outward: false,
                auto_dispatch: true,
                reads_only: false,
                asks_first: None,
                at_once: None,
                compact: Compact::default(),
                text: String::new(),
                stuck_if_silent: None,
                rev: Revision(1),
                created_rev: Revision(1),
                target: None,
                context_window: None,
                auto_compact_cold_over: None,
                auto_rotate_over: None,
                prompt_cache_ttl: None,
                speed: None,
                source: None,
            };
            for auto in [None, Some(""), Some("auto"), Some("AUTO")] {
                let r = role(auto, None);
                assert_eq!(system_job_model(SystemJob::Titles, Some(&r), None, &harnesses, &models).unwrap().model, "claude-haiku-5-5", "{auto:?}");
                assert_eq!(system_job_model(SystemJob::Recall, Some(&r), None, &harnesses, &models).unwrap().model, "claude-haiku-5-5", "{auto:?}");
            }
            let set = role(Some("claude-opus-5-5"), None);
            assert_eq!(
                system_job_model(SystemJob::Titles, Some(&set), None, &harnesses, &models),
                Some(RoleModel { model: "claude-opus-5-5".into(), harness: Some("claude-code".into()), effort: Some("low".into()), speed: None, source: None })
            );
            // The member chose a model but no effort: Memory's own, `medium`
            // or the least above it offered (the one the hub runs at too).
            assert_eq!(system_job_model(SystemJob::Recall, Some(&set), None, &harnesses, &models).unwrap().effort.as_deref(), Some("high"));
            // A member-set effort wins over the job's, on auto or not.
            let both_set = role(None, Some("medium"));
            assert_eq!(system_job_model(SystemJob::Recall, Some(&both_set), None, &harnesses, &models).unwrap().effort.as_deref(), Some("medium"));
            // Other system jobs left unset stay off.
            assert_eq!(system_job_model(SystemJob::Transcription, None, None, &harnesses, &models), None);
        }

        /// Wave D2 follow-up (N1): a system job's fallbacks are its role's,
        /// in order, each once and never the role's own model, each in its
        /// harness at its own effort, else the role's where that model
        /// lists it, else none (the job's, filled by the caller).
        #[test]
        fn a_system_jobs_fallbacks_are_its_roles_in_order_each_at_its_effort() {
            let models = [
                model("claude-opus-5-5", "claude-code", &["low", "high"], ModelState::Up),
                model("gpt-6-luna", "codex", &["Low", "Medium", "High"], ModelState::Up),
                model("gemini-4-neon", "antigravity", &[], ModelState::Up),
            ];
            let fallback = |model: &str, harness: Option<&str>, effort: Option<&str>| Fallback { model: model.into(), harness: harness.map(str::to_owned), effort: effort.map(str::to_owned), speed: None };
            let mut role: Role = serde_json::from_value(serde_json::json!({
                "id": "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV", "scope": { "kind": "workspace" }, "name": "titles", "built_in": "titles",
                "model": "claude-opus-5-5", "harness": "claude-code", "effort": "medium", "rev": 1, "created_rev": 1,
            }))
            .unwrap();
            assert_eq!(system_job_fallbacks(Some(&role), &models), Vec::new(), "none set: none");
            assert_eq!(system_job_fallbacks(None, &models), Vec::new());
            role.fallbacks = vec![
                fallback("claude-opus-5-5", None, Some("high")),
                fallback("gemini-4-neon", Some(" antigravity "), Some(" xhigh ")),
                fallback("gpt-6-luna", None, None),
                fallback("gemini-4-neon", None, Some("low")),
                fallback("  ", None, None),
                fallback("unheard-of", Some(""), Some("  ")),
            ];
            let rm = |model: &str, harness: Option<&str>, effort: Option<&str>| RoleModel { model: model.into(), harness: harness.map(str::to_owned), effort: effort.map(str::to_owned), speed: None, source: None };
            assert_eq!(
                system_job_fallbacks(Some(&role), &models),
                vec![rm("gemini-4-neon", Some("antigravity"), Some("xhigh")), rm("gpt-6-luna", None, Some("Medium")), rm("unheard-of", None, None)],
                "the role's own model never again; each once; the fallback's effort, else the role's in the model's spelling where it lists it"
            );
            // The role's effort where the model does not list it, or lists none: none.
            role.effort = Some("max".into());
            let picked = system_job_fallbacks(Some(&role), &models);
            assert_eq!(picked[1], rm("gpt-6-luna", None, None));
            role.effort = Some("high".into());
            role.fallbacks = vec![fallback("gemini-4-neon", None, None)];
            assert_eq!(system_job_fallbacks(Some(&role), &models), vec![rm("gemini-4-neon", None, None)], "a model that lists no efforts takes none of the role's");
            // A role left to Auto: every fallback is one.
            role.model = Some("auto".into());
            role.fallbacks = vec![fallback("claude-opus-5-5", None, None)];
            assert_eq!(system_job_fallbacks(Some(&role), &models), vec![rm("claude-opus-5-5", None, Some("high"))]);
        }

        #[test]
        fn a_members_effort_picks_the_matching_effort_slug() {
            let harnesses = [harness("antigravity", Some("gemini-4-neon-high"), 1)];
            let models = [
                model("gemini-4-hydrogen-low", "antigravity", &[], ModelState::Up),
                model("gemini-4-hydrogen-high", "antigravity", &[], ModelState::Up),
                model("gemini-4-hydrogen-xhigh", "antigravity", &[], ModelState::Up),
            ];
            for (want, slug) in [("low", "gemini-4-hydrogen-low"), ("high", "gemini-4-hydrogen-high"), ("xhigh", "gemini-4-hydrogen-xhigh")] {
                for job in [SystemJob::Titles, SystemJob::Recall] {
                    let m = small_model_default(job, Some(want), None, &harnesses, &models).unwrap();
                    assert_eq!((m.model.as_str(), m.effort), (slug, None), "{job:?} at {want}");
                }
            }
            // An effort no slug is sold in: never a slug of another effort;
            // the default model, at the member's effort as set.
            for want in ["medium", "max"] {
                for job in [SystemJob::Titles, SystemJob::Recall] {
                    let m = small_model_default(job, Some(want), None, &harnesses, &models).unwrap();
                    assert!(!m.model.starts_with("gemini-4-hydrogen"), "{job:?} at {want}: {m:?}");
                    assert_eq!(m.effort.as_deref(), Some(want), "{job:?} at {want}");
                }
            }
            // Through the role: never `-xhigh` with `effort: low`.
            let mut role = Role {
                id: crate::ids::RoleId::parse("rol_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
                scope: Scope::Workspace,
                name: "recall".into(),
                built_in: Some(SystemJob::Recall),
                project_role: None,
                model: None,
                harness: None,
                effort: Some("low".into()),
                fallbacks: Vec::new(),
                picks_up: PicksUp::default(),
                may_decide: Vec::new(),
                may_use: MayUse::default(),
                drafts_outward: false,
                auto_dispatch: true,
                reads_only: false,
                asks_first: None,
                at_once: None,
                compact: Compact::default(),
                text: String::new(),
                stuck_if_silent: None,
                rev: Revision(1),
                created_rev: Revision(1),
                target: None,
                context_window: None,
                auto_compact_cold_over: None,
                auto_rotate_over: None,
                prompt_cache_ttl: None,
                speed: None,
                source: None,
            };
            let m = system_job_model(SystemJob::Recall, Some(&role), None, &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.effort), ("gemini-4-hydrogen-low", None));
            role.effort = None;
            assert_eq!(system_job_model(SystemJob::Recall, Some(&role), None, &harnesses, &models).unwrap().model, "gemini-4-hydrogen-high");
            // A plain row takes the member's effort where it offers it...
            let harnesses = [harness("claude-code", None, 1)];
            let models = [model("claude-haiku-5-5", "claude-code", &["low", "high"], ModelState::Up)];
            let m = small_model_default(SystemJob::Recall, Some("low"), None, &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.effort.as_deref()), ("claude-haiku-5-5", Some("low")));
            // ...and where it does not, the member's all the same, verbatim:
            // never moved to one the catalog lists (`effort_on`, which the
            // hub's `job_accounts` reads too).
            let models = [model("claude-haiku-5-5", "claude-code", &["low", "medium", "high"], ModelState::Up)];
            let m = small_model_default(SystemJob::Recall, Some("xhigh"), None, &harnesses, &models).unwrap();
            assert_eq!(m.effort.as_deref(), Some("xhigh"));
            assert_eq!(small_model_default(SystemJob::Recall, Some("xhigh"), None, &harnesses, &[]).unwrap().effort.as_deref(), Some("xhigh"));
            assert_eq!(small_model_default(SystemJob::Recall, Some("turbo"), None, &harnesses, &models).unwrap().effort.as_deref(), Some("turbo"));
            assert_eq!(small_model_default(SystemJob::Titles, Some("max"), None, &harnesses, &models).unwrap().effort.as_deref(), Some("max"));
            // None set: the job's default, `medium` for Memory, `low` for Naming.
            assert_eq!(small_model_default(SystemJob::Recall, None, None, &harnesses, &models).unwrap().effort.as_deref(), Some("medium"));
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &harnesses, &models).unwrap().effort.as_deref(), Some("low"));
        }

        /// The member's effort is never overridden: `effort_on` gives it as
        /// set whatever the model offers; the job's only with none set. A
        /// default model fallen back to runs at the job's own effort, not
        /// the one the default carries for threads.
        #[test]
        fn the_members_effort_is_never_moved_to_one_offered() {
            let e = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
            for want in ["low", "medium", "high", "xhigh", "max", "ultra", "ultrathink", "turbo"] {
                assert_eq!(effort_on(SystemJob::Recall, Some(want), &e(&["low", "high"])).as_deref(), Some(want));
                assert_eq!(effort_on(SystemJob::Titles, Some(want), &e(&[])).as_deref(), Some(want));
            }
            assert_eq!(effort_on(SystemJob::Recall, Some("  "), &e(&["low", "medium"])).as_deref(), Some("medium"));
            assert_eq!(effort_on(SystemJob::Recall, None, &e(&[])).as_deref(), Some("medium"));
            assert_eq!(effort_on(SystemJob::Titles, None, &e(&[])).as_deref(), Some("low"));
            // Auto, falling back to the workspace's default model with an
            // effort of its own: the job's own default, never the default
            // model's thread effort.
            let harnesses = [harness("codex", None, 1)];
            let models = [model("gpt-6-sol", "codex", &["low", "medium", "high", "xhigh"], ModelState::Up)];
            let workspace: Workspace = {
                let mut w: Workspace = serde_json::from_value(serde_json::json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
                w.default_model = Some(DefaultModel { model: "gpt-6-sol".into(), harness: Some("opencode".into()), effort: Some("xhigh".into()), speed: None });
                w
            };
            let m = small_model_default(SystemJob::Recall, None, Some(&workspace), &[], &models).unwrap();
            assert_eq!((m.model.as_str(), m.effort.as_deref()), ("gpt-6-sol", Some("medium")), "Memory's own default");
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &[], &models).unwrap();
            assert_eq!((m.model.as_str(), m.effort.as_deref()), ("gpt-6-sol", Some("low")), "Naming's own default, not the default model's xhigh");
            // The role's own effort wins, verbatim, offered or not.
            let m = small_model_default(SystemJob::Recall, Some("low"), Some(&workspace), &[], &models).unwrap();
            assert_eq!(m.effort.as_deref(), Some("low"));
            for want in ["max", "ultrathink", "turbo"] {
                let m = small_model_default(SystemJob::Titles, Some(want), Some(&workspace), &[], &models).unwrap();
                assert_eq!(m.effort.as_deref(), Some(want), "never clamped");
            }
            let _ = harnesses;
        }

        #[test]
        fn every_slug_turned_off_moves_to_the_next_harness() {
            let harnesses = [harness("antigravity", Some("gemini-4-neon-high"), 1), harness("claude-code", None, 2)];
            let models = [
                model("gemini-4-hydrogen-low", "antigravity", &[], ModelState::Off),
                model("gemini-4-hydrogen-xhigh", "antigravity", &[], ModelState::Off),
                model("claude-haiku-5-5", "claude-code", &["low", "high"], ModelState::Up),
            ];
            let m = small_model_default(SystemJob::Titles, None, None, &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("claude-haiku-5-5", Some("claude-code")), "never the turned-off plain slug");
            // One slug still on: that one.
            let mut models = models.to_vec();
            models[1].state = ModelState::Up;
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &harnesses, &models).unwrap().model, "gemini-4-hydrogen-xhigh");
        }

        #[test]
        fn a_default_model_with_no_harness_takes_its_harness_from_the_catalog() {
            let harnesses = [harness("claude-code", None, 1), harness("codex", None, 2)];
            let models = [model("gpt-6-sol", "codex", &["low", "high"], ModelState::Up)];
            let workspace: Workspace = {
                let mut w: Workspace = serde_json::from_value(serde_json::json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
                w.default_model = Some(DefaultModel { model: "gpt-6-sol".into(), harness: None, effort: None, speed: None });
                w
            };
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")), "the default's harness first, from the catalog");
        }

        #[test]
        fn the_catalog_is_matched_by_name_and_harness() {
            // A `claude-haiku-5-5` row that only OpenRouter's harness runs is not claude-code's.
            let harnesses = [harness("claude-code", None, 1)];
            let models = [model("claude-haiku-5-5", "opencode", &["low", "medium"], ModelState::Off)];
            let m = small_model_default(SystemJob::Recall, None, None, &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.effort.as_deref()), ("claude-haiku-5-5", Some(MEMORY_EFFORT_UNKNOWN)), "not passed over for another harness's row");
            // Slugs another harness runs are not this one's either.
            let harnesses = [harness("antigravity", None, 1)];
            let models = [model("gemini-4-hydrogen-low", "opencode", &[], ModelState::Up)];
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &harnesses, &models).unwrap().model, "gemini-4-hydrogen");
        }

        /// A row as the shipped catalog has it: no harness names it, so the
        /// harnesses that may run it are its maker's and those of no maker's
        /// ([`Model::fits_harness`]).
        fn catalog(name: &str, efforts: &[&str], state: ModelState) -> Model {
            let mut row = model(name, "", efforts, state);
            row.names = ModelNames::default();
            row
        }

        fn default_with_no_harness(model: &str) -> Workspace {
            let mut w: Workspace = serde_json::from_value(serde_json::json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
            w.default_model = Some(DefaultModel { model: model.into(), harness: None, effort: None, speed: None });
            w
        }

        #[test]
        fn a_catalog_small_model_turned_off_is_passed_over() {
            let harnesses = [harness("claude-code", Some("claude-opus-5-5"), 1), harness("codex", None, 2)];
            let on = [catalog("claude-haiku-5-5", &["low", "medium", "high"], ModelState::Up)];
            assert_eq!(picked(SystemJob::Titles, &harnesses, &on), ("claude-haiku-5-5".into(), Some("claude-code".into()), Some("low".into())));
            // Off: Auto never picks it; the next harness's small model.
            let off = [catalog("claude-haiku-5-5", &["low", "medium", "high"], ModelState::Off)];
            for job in [SystemJob::Titles, SystemJob::Recall] {
                let m = small_model_default(job, None, None, &harnesses, &off).unwrap();
                assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")), "{job:?}");
            }
            // With a member's effort too.
            let m = small_model_default(SystemJob::Recall, Some("low"), None, &harnesses, &off).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")));
            // No other harness with a small model: the default model.
            let harnesses = [harness("opencode", Some("glm-5"), 1), harness("claude-code", None, 2)];
            let models = [catalog("glm-5", &[], ModelState::Up), catalog("claude-haiku-5-5", &[], ModelState::Off)];
            for job in [SystemJob::Titles, SystemJob::Recall] {
                let (name, ran_in, _) = picked(job, &harnesses, &models);
                assert_eq!((name.as_str(), ran_in.as_deref()), ("glm-5", Some("opencode")), "{job:?}");
            }
            // Every small model off: the default model, never one turned off.
            let harnesses = [harness("claude-code", Some("claude-opus-5-5"), 1), harness("codex", None, 2)];
            let models = [catalog("claude-haiku-5-5", &[], ModelState::Off), catalog("gpt-6-luna", &["low", "medium"], ModelState::Off)];
            let (name, ran_in, _) = picked(SystemJob::Titles, &harnesses, &models);
            assert_eq!((name.as_str(), ran_in.as_deref()), ("claude-opus-5-5", Some("claude-code")));
        }

        #[test]
        fn a_catalog_rows_efforts_are_respected() {
            let harnesses = [harness("claude-code", None, 1)];
            // No `low` offered: naming takes the least above it.
            let models = [catalog("claude-haiku-5-5", &["medium", "high"], ModelState::Up)];
            let [naming, memory] = both(&harnesses, &models);
            assert_eq!(naming, ("claude-haiku-5-5".into(), Some("claude-code".into()), Some("medium".into())));
            assert_eq!(memory, ("claude-haiku-5-5".into(), Some("claude-code".into()), Some("medium".into())));
            // No `medium` offered: Memory takes the least above it.
            let models = [catalog("claude-haiku-5-5", &["low", "high", "max"], ModelState::Up)];
            assert_eq!(picked(SystemJob::Recall, &harnesses, &models).2.as_deref(), Some("high"));
            // Only efforts of unknown names: none it does not advertise.
            let models = [catalog("claude-haiku-5-5", &["fast", "deep"], ModelState::Up)];
            assert_eq!(picked(SystemJob::Titles, &harnesses, &models).2, None);
            // Codex's catalog Luna, too.
            let harnesses = [harness("codex", None, 1)];
            let models = [catalog("gpt-6-luna", &["high", "xhigh"], ModelState::Up)];
            assert_eq!(picked(SystemJob::Titles, &harnesses, &models), ("gpt-6-luna".into(), Some("codex".into()), Some("high".into())));
        }

        #[test]
        fn a_default_with_no_harness_picks_its_makers_harness_first() {
            // The default is a catalog row no harness names: the harness that
            // runs it with a small model is its maker's, wherever it was added.
            let harnesses = [harness("opencode", None, 1), harness("codex", None, 2), harness("claude-code", None, 3)];
            let models = [catalog("claude-opus-5-5", &["low", "high"], ModelState::Up)];
            let workspace = default_with_no_harness("claude-opus-5-5");
            for job in [SystemJob::Titles, SystemJob::Recall] {
                let m = small_model_default(job, None, Some(&workspace), &harnesses, &models).unwrap();
                assert_eq!((m.model.as_str(), m.harness.as_deref()), ("claude-haiku-5-5", Some("claude-code")), "{job:?}");
            }
            let models = [catalog("gpt-6-sol", &[], ModelState::Up)];
            let workspace = default_with_no_harness("gpt-6-sol");
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")));
            let harnesses = [harness("claude-code", None, 1), harness("opencode", None, 2), harness("codex", None, 3)];
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")), "not the earliest added");
            // Its maker's small model turned off: the next added.
            let models = [catalog("gpt-6-sol", &[], ModelState::Up), catalog("gpt-6-luna", &[], ModelState::Off)];
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("claude-haiku-5-5", Some("claude-code")));
            // A model of no maker's: no harness is put first for it, so the
            // earliest added that has a small model.
            let harnesses = [harness("opencode", None, 1), harness("antigravity", None, 2), harness("claude-code", None, 3)];
            let models = [catalog("house-large", &[], ModelState::Up)];
            let workspace = default_with_no_harness("house-large");
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gemini-4-hydrogen", Some("antigravity")));
            // Named by a member for OpenCode and Claude Code: Claude Code's,
            // not the earliest added maker's.
            let harnesses = [harness("opencode", None, 1), harness("codex", None, 2), harness("claude-code", None, 3)];
            let mut named = model("claude-opus-5-5", "opencode", &[], ModelState::Up);
            named.names.harnesses.push(HarnessName { harness: "claude-code".into(), name: "claude-opus-5-5".into() });
            let workspace = default_with_no_harness("claude-opus-5-5");
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &[named]).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("claude-haiku-5-5", Some("claude-code")));
            // Named for OpenCode only: no small model there, so the earliest
            // added that has one.
            let named = model("claude-opus-5-5", "opencode", &[], ModelState::Up);
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &[named]).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")));
        }

        #[test]
        fn a_default_of_no_makers_with_no_harness_is_not_guessed_a_harness() {
            // Repro A: GLM runs in any harness, but none is put first for it;
            // Claude Code's Haiku is off, so the default model, with no
            // harness for the hub to fill in, never Claude Code.
            let harnesses = [harness("opencode", None, 1), harness("claude-code", None, 2)];
            let models = [catalog("glm-5", &[], ModelState::Up), catalog("claude-haiku-5-5", &[], ModelState::Off)];
            let workspace = default_with_no_harness("glm-5");
            for job in [SystemJob::Titles, SystemJob::Recall] {
                let m = small_model_default(job, None, Some(&workspace), &harnesses, &models).unwrap();
                assert_eq!((m.model.as_str(), m.harness.as_deref()), ("glm-5", None), "{job:?}");
            }
            // Repro B: no harness with a small model; never the earliest added.
            let harnesses = [harness("pi", None, 1), harness("opencode", None, 2)];
            let models = [catalog("glm-5", &[], ModelState::Up)];
            for job in [SystemJob::Titles, SystemJob::Recall] {
                let m = small_model_default(job, None, Some(&workspace), &harnesses, &models).unwrap();
                assert_eq!((m.model.as_str(), m.harness.as_deref()), ("glm-5", None), "{job:?}");
            }
            // A maker's model whose own harness is not added: none either.
            let models = [catalog("claude-opus-5-5", &[], ModelState::Up)];
            let workspace = default_with_no_harness("claude-opus-5-5");
            let m = small_model_default(SystemJob::Titles, None, Some(&workspace), &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref()), ("claude-opus-5-5", None));
        }

        #[test]
        fn harness_names_on_a_row_are_read_as_harness_ids() {
            // A row named for `claude` or `Claude Code` is served in `claude-code`.
            for named in ["claude", "Claude Code", "claudecode"] {
                let harnesses = [harness("claude-code", None, 1), harness("codex", None, 2)];
                let on = [model("claude-haiku-5-5", named, &["low", "medium"], ModelState::Up)];
                assert_eq!(picked(SystemJob::Titles, &harnesses, &on), ("claude-haiku-5-5".into(), Some("claude-code".into()), Some("low".into())), "{named}");
                // Turned off under that name: passed over for the next harness.
                let off = [model("claude-haiku-5-5", named, &["low", "medium"], ModelState::Off)];
                let (name, ran_in, _) = picked(SystemJob::Titles, &harnesses, &off);
                assert_eq!((name.as_str(), ran_in.as_deref()), ("gpt-6-luna", Some("codex")), "{named}");
                // Effort slugs named that way are taken; one named for another
                // harness is not.
                let slugs = [
                    model("claude-haiku-5-5-low", named, &[], ModelState::Off),
                    model("claude-haiku-5-5-medium", named, &[], ModelState::Up),
                    model("claude-haiku-5-5-high", "codex", &[], ModelState::Up),
                ];
                let [naming, memory] = both(&harnesses, &slugs);
                assert_eq!(naming, ("claude-haiku-5-5-medium".into(), Some("claude-code".into()), None), "{named}");
                assert_eq!(memory, ("claude-haiku-5-5-medium".into(), Some("claude-code".into()), None), "{named}");
                let m = small_model_default(SystemJob::Titles, Some("high"), None, &harnesses, &slugs).unwrap();
                assert_eq!((m.model.as_str(), m.harness.as_deref()), ("gpt-6-luna", Some("codex")), "{named}");
            }
        }

        #[test]
        fn catalog_effort_slugs_are_matched_and_turned_off_ones_skipped() {
            let harnesses = [harness("antigravity", Some("gemini-4-neon-high"), 1), harness("claude-code", None, 2)];
            let state = |up: bool| if up { ModelState::Up } else { ModelState::Off };
            let slugs = |low: bool, high: bool, xhigh: bool| {
                vec![
                    catalog("gemini-4-hydrogen-low", &[], state(low)),
                    catalog("gemini-4-hydrogen-high", &[], state(high)),
                    catalog("gemini-4-hydrogen-xhigh", &[], state(xhigh)),
                    catalog("gemini-4-flash-image", &[], ModelState::Up),
                    // Starts with the base and a dash, but `image` is no effort.
                    catalog("gemini-4-hydrogen-image", &[], ModelState::Up),
                    catalog("claude-haiku-5-5", &["low", "medium"], ModelState::Up),
                ]
            };
            let (up, off) = (true, false);
            let models = slugs(up, up, up);
            let [naming, memory] = both(&harnesses, &models);
            assert_eq!(naming, ("gemini-4-hydrogen-low".into(), Some("antigravity".into()), None));
            assert_eq!(memory, ("gemini-4-hydrogen-high".into(), Some("antigravity".into()), None));
            for (want, slug) in [("low", "gemini-4-hydrogen-low"), ("high", "gemini-4-hydrogen-high"), ("xhigh", "gemini-4-hydrogen-xhigh")] {
                let m = small_model_default(SystemJob::Titles, Some(want), None, &harnesses, &models).unwrap();
                assert_eq!((m.model.as_str(), m.effort), (slug, None), "{want}");
            }
            // `-low` off: naming takes the least above it.
            let models = slugs(off, up, up);
            assert_eq!(picked(SystemJob::Titles, &harnesses, &models).0, "gemini-4-hydrogen-high");
            // The member's effort's slug off: never another effort's slug.
            let m = small_model_default(SystemJob::Titles, Some("low"), None, &harnesses, &models).unwrap();
            assert_eq!((m.model.as_str(), m.harness.as_deref(), m.effort.as_deref()), ("claude-haiku-5-5", Some("claude-code"), Some("low")));
            // Every slug off: the next harness, never the plain map name.
            let models = slugs(off, off, off);
            for job in [SystemJob::Titles, SystemJob::Recall] {
                let m = small_model_default(job, None, None, &harnesses, &models).unwrap();
                assert_eq!((m.model.as_str(), m.harness.as_deref()), ("claude-haiku-5-5", Some("claude-code")), "{job:?}");
            }
        }

        #[test]
        fn a_model_listing_only_unknown_efforts_gets_none_it_does_not_advertise() {
            let e = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
            assert_eq!(job_effort(SystemJob::Titles, &e(&["fast", "deep"])), None);
            assert_eq!(job_effort(SystemJob::Recall, &e(&["fast", "deep"])), None);
            let harnesses = [harness("claude-code", None, 1)];
            let models = [model("claude-haiku-5-5", "claude-code", &["fast", "deep"], ModelState::Up)];
            assert_eq!(small_model_default(SystemJob::Titles, None, None, &harnesses, &models).unwrap().effort, None);
        }

        #[test]
        fn naming_takes_low_and_memory_medium_or_the_least_above_it() {
            let e = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
            assert_eq!(job_effort(SystemJob::Titles, &e(&["medium", "high"])).as_deref(), Some("medium"));
            assert_eq!(job_effort(SystemJob::Titles, &e(&[])).as_deref(), Some("low"));
            assert_eq!(job_effort(SystemJob::Recall, &e(&["low", "xhigh", "high"])).as_deref(), Some("high"));
            assert_eq!(job_effort(SystemJob::Recall, &e(&["low", "medium", "max"])).as_deref(), Some("medium"));
            assert_eq!(job_effort(SystemJob::Recall, &e(&["minimal", "low"])).as_deref(), Some("low"));
            assert_eq!(job_effort(SystemJob::Recall, &e(&[])).as_deref(), Some("medium"));
        }
    }

    #[test]
    fn every_drawn_setting_is_on_one_of_the_fixed_tabs_of_its_scope() {
        for setting in settings() {
            let Some(tab) = setting.tab else { continue };
            match setting.scope {
                SettingScope::System => assert!(SYSTEM_TABS.contains(&tab), "{}: {tab}", setting.name),
                SettingScope::Project => assert!(PROJECT_TABS.contains(&tab), "{}: {tab}", setting.name),
            }
        }
        // Each tab has something on it, Usage aside (its settings are the
        // usage store's) and Memory's past sessions.
        for tab in SYSTEM_TABS {
            assert!(settings().iter().any(|s| s.scope == SettingScope::System && s.tab == Some(tab)), "{tab}");
        }
        for tab in PROJECT_TABS {
            assert!(settings().iter().any(|s| s.scope == SettingScope::Project && s.tab == Some(tab)), "{tab}");
        }
    }

    #[test]
    fn accounts_is_no_tab_and_a_link_to_it_lands_on_harnesses() {
        assert_eq!(SYSTEM_TABS.len(), 9);
        assert!(!SYSTEM_TABS.contains(&"Accounts"));
        assert_eq!(system_tab("Accounts"), Some("Harnesses"));
        assert_eq!(system_tab("accounts"), Some("Harnesses"));
        assert_eq!(system_tab("Usage"), Some("Usage"));
        assert_eq!(system_tab("Routing"), None);
        // Nothing drawn on a tab sends a command that routed between accounts.
        for setting in settings() {
            for gone in ["account.set_order", "account.set_cap", "account.prioritize_unlock", "workspace.set_routing", "workspace.set_api_routing"] {
                assert!(!setting.commands.contains(&gone), "{}: {gone}", setting.name);
            }
        }
        let auth = settings().into_iter().find(|s| s.commands.contains(&"harness.set_auth")).expect("harness.set_auth is a setting");
        assert_eq!(auth.tab, Some("Harnesses"));
    }

    #[test]
    fn no_retired_or_internal_setting_leaks_into_the_drawn_list() {
        let json = settings_json();
        let drawn: Vec<(String, String)> = json["settings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["scope"].as_str().unwrap().to_owned(), s["name"].as_str().unwrap().to_owned()))
            .collect();
        for (scope, name) in [
            ("project", "Compartment"),
            ("system", "Compartments"),
            ("system", "Rules"),
            ("project", "Rules"),
            ("project", "Playbooks"),
            ("project", "Sent with the work"),
            ("project", "Asks you first"),
            ("system", "Show a held photo"),
            ("system", "Threads"),
        ] {
            assert!(!drawn.contains(&(scope.to_owned(), name.to_owned())), "{scope} {name} is drawn");
        }
        // Roles are a project's, on its own Roles page rather than a tab.
        let elsewhere: Vec<(String, String)> = json["elsewhere"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["scope"].as_str().unwrap().to_owned(), s["name"].as_str().unwrap().to_owned()))
            .collect();
        assert!(elsewhere.contains(&("project".to_owned(), "Roles".to_owned())));
        assert!(!drawn.contains(&("project".to_owned(), "Roles".to_owned())));
        assert!(!drawn.contains(&("system".to_owned(), "Roles".to_owned())));
        assert_eq!(json["tabs"]["project"], serde_json::json!(["Project", "Places"]));
        // Isolated VM and where new runs start are drawn inside Places,
        // never as tabs of their own.
        for name in ["Isolated VM", "Where new runs start"] {
            let row = json["settings"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap();
            assert_eq!(row["tab"], "Places", "{name}");
        }
        // Every drawn row names its tab; the tabs come with the list.
        assert!(json["settings"].as_array().unwrap().iter().all(|s| s["tab"].is_string()));
        assert_eq!(json["tabs"]["system"].as_array().unwrap().len(), 9);
        assert_eq!(json["tabs"]["project"].as_array().unwrap().len(), 2);
        // What no tab draws is still a setting: a thread's call is asked.
        let elsewhere: Vec<&str> = json["elsewhere"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
        assert!(elsewhere.contains(&"Sent with the work") && elsewhere.contains(&"Compartments"), "{elsewhere:?}");
        for command in ["project.set_gates", "project.set_sent", "compartment.create", "rule.add", "playbook.create", "assistant.request.reveal", "project.set_compartment"] {
            assert!(is_setting(command), "{command} stays a setting");
        }
    }

    #[test]
    fn every_setting_is_changed_by_commands_the_record_has() {
        let names: Vec<&str> = registry().iter().map(|spec| spec.name).collect();
        for setting in settings() {
            assert!(!setting.commands.is_empty(), "{}", setting.name);
            for command in setting.commands {
                assert!(names.contains(command), "{}: {command}", setting.name);
            }
        }
        // The list carries each command's schema.
        let json = settings_json();
        for setting in json["settings"].as_array().unwrap() {
            for command in setting["commands"].as_array().unwrap() {
                assert!(command["args"].is_object(), "{command}");
            }
        }
    }

    /// Every field name in a schema, however deep.
    fn fields(schema: &Value, out: &mut Vec<String>) {
        match schema {
            Value::Object(map) => {
                if let Some(Value::Object(properties)) = map.get("properties") {
                    out.extend(properties.keys().cloned());
                }
                for value in map.values() {
                    fields(value, out);
                }
            }
            Value::Array(list) => list.iter().for_each(|value| fields(value, out)),
            _ => {}
        }
    }

    #[test]
    fn no_tool_a_thread_is_offered_takes_a_secrets_value() {
        let offered: Vec<_> = registry()
            .into_iter()
            .filter(|spec| offered_to_threads(spec.name, spec.caller))
            .collect();
        for name in [
            "account.add",
            "account.sign_in",
            "harness.set",
            "workspace.set_default_model",
            "git_account.add",
            "git_account.update",
            "channel.add",
            "plugin.install",
            "project.set_repos",
        ] {
            assert!(
                offered.iter().any(|spec| spec.name == name),
                "{name} is a thread's tool"
            );
        }
        assert!(!offered
            .iter()
            .any(|spec| spec.name == "account.finish_sign_in"));
        for spec in &offered {
            let mut names = Vec::new();
            fields(&spec.args, &mut names);
            for name in &names {
                assert!(
                    !SECRET_FIELDS.contains(&name.as_str()),
                    "{} takes `{name}`",
                    spec.name
                );
            }
            if spec.name.starts_with("account.") {
                assert!(
                    !names.iter().any(|n| n == "key"),
                    "{} takes a key's value",
                    spec.name
                );
            }
        }
    }

    /// Where runs start and a node's Isolated VM are a thread's tools as
    /// they are the member's (spec 18 rev 6).
    #[test]
    fn where_runs_start_and_the_isolated_vm_are_offered_to_threads() {
        let specs = registry();
        for name in ["workspace.set_target", "project.set_target", "project.set_discussion_target", "thread.set_target", "node.vm_configure", "node.vm_stop", "project.set_vm_network", "thread.set_vm_network"] {
            let spec = specs.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("no {name}"));
            assert!(offered_to_threads(spec.name, spec.caller), "{name} is not offered to threads");
        }
        for name in ["workspace.set_target", "project.set_target", "project.set_discussion_target", "node.vm_configure", "node.vm_stop", "project.set_vm_network"] {
            assert!(is_setting(name), "{name} is a setting");
        }
        assert!(!offered_to_threads("hub.node_vm_reported", crate::Caller::Hub));
        assert!(crate::reads::reads().iter().any(|read| read.name == "places.targets"));
    }

    /// A node's computer use is a setting on Places, as its Isolated VM is:
    /// a thread's call is asked of the member, and what a node says of it
    /// is the hub's alone.
    #[test]
    fn computer_use_is_a_setting_on_places() {
        let specs = registry();
        let setting = settings().into_iter().find(|s| s.name == "Computer use").expect("a Computer use setting");
        assert_eq!((setting.scope, setting.tab), (SettingScope::System, Some("Places")));
        for name in ["node.cua_configure", "node.cua_restart", "node.cua_release_lease", "node.cua_refresh", "node.cua_permission_open", "node.cua_permission_request", "thread.cua_stop"] {
            let spec = specs.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(is_setting(name) && thread_may_send(name) && !turn_applies_at_workspace(name), "{name}");
        }
        let reported = specs.iter().find(|spec| spec.name == "hub.node_cua_reported").expect("hub.node_cua_reported");
        assert_eq!(reported.caller, crate::Caller::Hub);
        assert!(!offered_to_threads("hub.node_cua_reported", crate::Caller::Hub));
        // A thread's stop, said yes to, is sent again through the hub as the
        // member (`hub_finishes`), named or not, so the machines it fills
        // in (`hub_filled`) are filled then too.
        let thread: crate::ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let node: crate::NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        for named in [None, Some(node)] {
            let stop = crate::Command::ThreadCuaStop(crate::command::ThreadCuaStop { thread: thread.clone(), node: named, resolved_nodes: vec![] });
            assert!(hub_finishes(&stop) && !hub_acts_first(&stop) && !mints_once(&stop), "{stop:?}");
        }
        assert_eq!(hub_filled("thread.cua_stop"), ["resolved_nodes"]);
    }

    /// Slice 4: the skills the hub keeps are a thread's tools, each a
    /// setting the record asks the member of (never one a thread applies
    /// itself, even on his own turn outside projects), and done by the hub
    /// as him once he says yes, so what the hub does for them (files kept,
    /// secrets settled, hosts told, a test tried) is never skipped. The MCP
    /// servers it keeps are no thread's tools at all: Integrations manages
    /// them (`unify_clean`). Their reads of a skill's file or a node's own
    /// skill folders stay the member's.
    #[test]
    fn the_skills_are_tools_asked_of_the_member_the_mcp_servers_integrations_and_both_finished_by_the_hub() {
        for name in ["skill.create", "skill.update", "skill.put_files", "skill.set_access", "skill.delete"] {
            assert!(is_setting(name) && thread_may_send(name) && offered_to_threads(name, crate::Caller::Member), "{name} is a thread's tool");
            assert!(!human_only(name) && !turn_applies_at_workspace(name), "{name} is asked, never applied by a thread itself");
        }
        for name in ["mcp_server.add", "mcp_server.update", "mcp_server.set_access", "mcp_server.remove", "mcp_server.test"] {
            assert!(human_only(name) && !thread_may_send(name) && !offered_to_threads(name, crate::Caller::Member), "{name} is no thread's tool");
            let why = HUMAN_ONLY_COMMANDS.iter().find(|(n, _)| *n == name).map(|(_, why)| *why);
            assert_eq!(why, Some(MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS), "{name} is the member's, through Integrations");
        }
        assert!(MCP_SERVERS_UNIFIED_INTO_INTEGRATIONS.contains("Integrations"));
        let mcp: crate::McpServerId = "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let skill: crate::SkillId = "skl_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let finished = [
            crate::Command::SkillCreate(crate::SkillCreate::default()),
            crate::Command::SkillDelete(crate::SkillDelete { id: skill.clone() }),
            crate::Command::McpServerRemove(crate::McpServerRemove { id: mcp.clone() }),
            crate::Command::McpServerTest(crate::McpServerTest { id: mcp, result: None }),
        ];
        for command in &finished {
            assert!(hub_finishes(command), "{} is finished by the hub", command.name());
            assert!(!mints_once(command));
        }
        // F1: every skill and MCP server command, each of the ten, is the
        // member's alone to answer, never his assistant's; and they are
        // every command of either kind there is, so one added later is
        // refused his assistant too or this fails.
        let node: crate::NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let mcp: crate::McpServerId = "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let stdio = crate::McpTransport::Stdio { command: "docs-mcp".into(), args: Vec::new(), cwd: None, env: Default::default() };
        let every = [
            crate::Command::SkillCreate(crate::SkillCreate::default()),
            crate::Command::SkillUpdate(crate::SkillUpdate { id: skill.clone(), slug: None, name: None, description: None, on: None, access: None }),
            crate::Command::SkillPutFiles(crate::SkillPutFiles { id: skill.clone(), upserts: Vec::new(), deletes: Vec::new(), replace_all: false, kept: Vec::new(), description: None }),
            crate::Command::SkillSetAccess(crate::SkillSetAccess { id: skill.clone(), access: crate::AccessPolicy::default(), on: None }),
            crate::Command::SkillDelete(crate::SkillDelete { id: skill }),
            crate::Command::McpServerAdd(crate::McpServerAdd { id: None, name: "docs".into(), host_node: node.clone(), transport: stdio, secrets: Vec::new(), on: None, access: None }),
            crate::Command::McpServerUpdate(crate::McpServerUpdate { id: mcp.clone(), name: None, host_node: None, transport: None, secrets: None, on: None, access: None }),
            crate::Command::McpServerSetAccess(crate::McpServerSetAccess { id: mcp.clone(), access: crate::AccessPolicy::default(), on: None }),
            crate::Command::McpServerRemove(crate::McpServerRemove { id: mcp.clone() }),
            crate::Command::McpServerTest(crate::McpServerTest { id: mcp, result: None }),
        ];
        for command in &every {
            assert!(changes_skills_or_mcp(command) && member_answers_alone(command), "{} is the member's alone to answer", command.name());
            assert!(!mints_once(command), "{}", command.name());
        }
        let mut named: Vec<&str> = every.iter().map(crate::Command::name).collect();
        let mut kinds: Vec<&str> = crate::COMMAND_NAMES.iter().copied().filter(|name| name.starts_with("skill.") || name.starts_with("mcp_server.")).collect();
        named.sort_unstable();
        kinds.sort_unstable();
        assert_eq!(named, kinds, "every skill and MCP server command is checked");
        assert!(!changes_skills_or_mcp(&crate::Command::NodeRename(crate::command::NodeRename { node, name: "x".into() })));
        // Their reads are lazy tools since TP-2, each held by its handler.
        for read in ["skill.get_file", "node.detect_local_skills"] {
            assert!(!crate::reads::MEMBER_ONLY_READS.contains(&read) && crate::reads::ONCE_MEMBER_ONLY_READS.contains(&read), "{read}");
        }
    }

    /// MCP tool parity Wave 1: an integration's connection, profiles,
    /// places' access and Allow once grants, and the owner's setup steps
    /// (an install, a profile's secrets, his plugins) are thread's tools,
    /// each a setting asked of the member and finished by the hub as him; a
    /// plugin's is his alone to answer. Answering a thread's request is the
    /// member's or his own assistant thread's (`Caller::Anyone`, held by the
    /// record), never a setting. The MCP servers stay Integrations'.
    #[test]
    fn integrations_are_thread_tools_asked_of_the_member_and_finished_by_the_hub() {
        let specs = registry();
        let setting = settings().into_iter().find(|s| s.name == "Integrations").expect("an Integrations setting");
        assert_eq!(setting.scope, SettingScope::System);
        for name in setting.commands {
            let spec = specs.iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(is_setting(name) && thread_may_send(name) && offered_to_threads(name, spec.caller), "{name} is a thread's tool");
            assert!(!human_only(name) && !turn_applies_at_workspace(name), "{name} is asked, never applied by a thread itself");
            let mut fields_of = Vec::new();
            fields(&spec.args, &mut fields_of);
            for field in &fields_of {
                assert!(!SECRET_FIELDS.contains(&field.as_str()) && field != "secrets", "{name} takes `{field}`");
            }
        }
        for name in INTEGRATION_SETUP_ASKED {
            assert!(setting.commands.contains(&name), "{name}");
            assert!(crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS.contains(&name), "{name} is still the owner's screen's by name");
        }
        let resolve = specs.iter().find(|spec| spec.name == "integration.resolve_access_request").expect("resolve");
        assert_eq!(resolve.caller, crate::Caller::Anyone);
        assert!(!human_only(resolve.name) && !is_setting(resolve.name) && offered_to_threads(resolve.name, resolve.caller));
        for name in ["mcp_server.add", "mcp_server.update", "mcp_server.set_access", "mcp_server.remove", "mcp_server.test"] {
            assert!(human_only(name), "{name} stays Integrations'");
        }
        let node: crate::NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let profile: crate::IntegrationProfileId = "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let install = crate::Command::IntegrationInstall(crate::IntegrationInstall { integration_id: "github".into(), node_id: node, profile_id: None });
        let secret = crate::Command::IntegrationProfileSecretSet(crate::IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: "work".into(), field: "GITHUB_TOKEN".into(), secret_ref: String::new(), node_id: None, hub_keyed: false });
        let approve = crate::Command::IntegrationPluginApprove(crate::IntegrationPluginApprove { plugin: "acme.weather".into(), ..Default::default() });
        let remove = crate::Command::IntegrationProfileRemove(crate::IntegrationProfileRemove { profile });
        for command in [&install, &secret, &approve] {
            assert!(hub_finishes(command) && hub_runs_integration_setup(command) && !mints_once(command), "{}", command.name());
        }
        assert!(hub_finishes(&remove) && !hub_runs_integration_setup(&remove), "a profile's removal is the record's, its wipe the hub's");
        for command in [&approve, &install, &secret] {
            assert!(member_answers_alone(command) && changes_integration_setup(command), "{}", command.name());
        }
        assert!(!member_answers_alone(&remove), "a profile's removal is the assistant's to answer too");
    }

    /// A plugin of the owner's approved is always asked of him, even on his
    /// direct word: only his ask shows what it runs. One added is kept in
    /// test, so it follows his word; both are his alone to answer. The hash,
    /// machine and file his ask showed are the hub's to fill in: no tool
    /// shows them, nor what the hub read, and a caller's `preview` is never
    /// read.
    #[test]
    fn a_plugins_approval_is_always_asked_and_its_pins_are_the_hubs() {
        let cmd = |name: &str, args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let forged = json!({ "name": "Notes", "id": "acme.notes" });
        let approve = cmd("integration.plugin_approve", json!({ "plugin": "acme.weather", "preview": forged }));
        let add = cmd("integration.plugin_add", json!({ "file": "/w/pill-plugin.json", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "preview": forged }));
        assert!(hard_floor_always_asked(&approve) && !hard_floor_always_asked(&add));
        assert!(member_answers_alone(&approve) && member_answers_alone(&add));
        assert!(matches!(&approve, crate::Command::IntegrationPluginApprove(a) if a.preview.is_none()));
        assert!(matches!(&add, crate::Command::IntegrationPluginAdd(a) if a.preview.is_none()));
        assert_eq!(hub_filled("integration.plugin_approve"), ["manifest_sha256", "node", "file"]);
        assert_eq!(hub_filled("integration.plugin_add"), ["canonical_file", "pinned_sha256"]);
        let specs = registry();
        let fields_of = |name: &str| -> Vec<String> { specs.iter().find(|spec| spec.name == name).unwrap().args["properties"].as_object().unwrap().keys().cloned().collect() };
        assert_eq!(fields_of("integration.plugin_approve"), ["plugin"]);
        let mut takes = fields_of("integration.plugin_add");
        takes.sort_unstable();
        assert_eq!(takes, ["file", "from", "manifest_sha256", "node", "written_by"], "a caller still pins the file it checked");
        // Kept without what the hub read, and read back from before the hash
        // was kept.
        let preview = crate::PluginAskPreview { name: "Weather".into(), id: "acme.weather".into(), node: "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), file: "/w/pill-plugin.json".into(), manifest_sha256: "sha256:00".into(), level: None, hosts: Vec::new(), execution: crate::PluginExecution::default() };
        let shown = crate::IntegrationPluginApprove { plugin: "acme.weather".into(), manifest_sha256: Some("sha256:00".into()), node: Some(preview.node.clone()), file: Some(preview.file.clone()), preview: Some(Box::new(preview)) };
        assert_eq!(serde_json::to_value(&shown).unwrap(), json!({ "plugin": "acme.weather", "manifest_sha256": "sha256:00", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "file": "/w/pill-plugin.json" }));
        let before: crate::IntegrationPluginApprove = serde_json::from_value(json!({ "plugin": "acme.weather" })).unwrap();
        assert_eq!(serde_json::to_value(before).unwrap(), json!({ "plugin": "acme.weather" }));
    }

    /// Where a profile was kept as a thread asked to keep or forget its
    /// secrets is the hub's to fill in: no tool shows it, and one asked
    /// before it was kept reads as naming none, and is written as it was.
    #[test]
    fn a_profiles_secrets_steps_pins_are_the_hubs() {
        let specs = registry();
        let node = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01";
        for (name, args) in [
            ("integration.profile_secret_set", json!({ "integration_id": "github", "profile_id": "work", "field": "GITHUB_TOKEN", "secret_ref": "GH_KEPT" })),
            ("integration.profile_secret_clear", json!({ "integration_id": "github", "profile_id": "work", "keys": ["GITHUB_TOKEN"] })),
        ] {
            assert_eq!(hub_filled(name), ["node_id", "hub_keyed"], "{name}");
            let mut takes: Vec<&str> = specs.iter().find(|spec| spec.name == name).unwrap().args["properties"].as_object().unwrap().keys().map(String::as_str).collect();
            // The registry's own schema keeps them, for the record's check
            // that each setting able to name a machine is weighed by it.
            assert!(hub_filled(name).iter().all(|pin| takes.contains(pin)), "{name}: {takes:?}");
            takes.retain(|field| !hub_filled(name).contains(field));
            takes.sort_unstable();
            let mut said: Vec<&str> = args.as_object().unwrap().keys().map(String::as_str).collect();
            said.sort_unstable();
            assert_eq!(takes, said, "{name}: what a tool shows");

            let pins = |args: &serde_json::Value| {
                let command: crate::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
                let back = serde_json::to_value(&command).unwrap()["args"].clone();
                match command {
                    crate::Command::IntegrationProfileSecretSet(a) => (a.node_id, a.hub_keyed, back),
                    crate::Command::IntegrationProfileSecretClear(a) => (a.node_id, a.hub_keyed, back),
                    other => panic!("{other:?}"),
                }
            };
            assert_eq!(pins(&args), (None, false, args.clone()), "{name}: from before the pins");
            for (pin, read) in [(json!({ "node_id": node }), (Some(node.parse().unwrap()), false)), (json!({ "hub_keyed": true }), (None, true))] {
                let mut pinned = args.clone();
                pinned.as_object_mut().unwrap().extend(pin.as_object().unwrap().clone());
                assert_eq!(pins(&pinned), (read.0, read.1, pinned.clone()), "{name}: kept in its ask");
            }
        }
    }

    /// Every command a member may send is a thread's tool or, with a
    /// reason, a human's alone: a new member command left out of both
    /// fails here.
    #[test]
    fn every_member_command_is_either_offered_or_explicitly_human_only() {
        let names: Vec<&str> = registry().iter().map(|spec| spec.name).collect();
        let mut missing = Vec::new();
        for spec in registry() {
            if spec.caller != crate::Caller::Member {
                continue;
            }
            let offered = offered_to_threads(spec.name, spec.caller);
            let human = HUMAN_ONLY_COMMANDS.iter().find(|(name, _)| *name == spec.name);
            match (offered, human) {
                (true, None) => {}
                // A setting a thread sends through a hub tool of its own:
                // still a thread's, never a tool of its own.
                (false, None) if sent_through_hub_tool(spec.name) => assert!(thread_may_send(spec.name), "{} is a thread's to send", spec.name),
                (false, Some((_, why))) => assert!(!why.trim().is_empty(), "{} has no reason", spec.name),
                (true, Some(_)) => panic!("{} is offered and listed as a human's alone", spec.name),
                (false, None) => missing.push(spec.name),
            }
        }
        assert!(
            missing.is_empty(),
            "member commands neither offered to threads (add them to `settings()`) nor in HUMAN_ONLY_COMMANDS: {missing:?}"
        );
        // The list names commands that are, once each, never a setting a
        // thread is offered; the members' hands are among them.
        let mut seen = std::collections::HashSet::new();
        for (name, why) in HUMAN_ONLY_COMMANDS {
            assert!(names.contains(name), "{name} is not a command");
            assert!(seen.insert(*name), "{name} twice");
            assert!(!why.trim().is_empty(), "{name}");
            assert!(!thread_may_send(name), "{name}");
            assert!(!offered_to_threads(name, crate::Caller::Anyone) && !offered_to_threads(name, crate::Caller::Member));
        }
        for name in MEMBERS_HANDS {
            assert!(HUMAN_ONLY_COMMANDS.iter().any(|(n, _)| n == name), "{name}");
        }
        // The ones this sweep made reachable.
        for name in [
            "usage.set_settings",
            "account.warm_up",
            "node.pause",
            "node.resume",
            "node.turn_off",
            "node.enable_on_hub",
            "node.disable_on_hub",
            "node.join_token",
            "token.revoke",
            "workspace.pause_hub",
            "workspace.resume_hub",
            "workspace.turn_off_hub",
            "workspace.set_connection",
            "sandbox_provider.add",
            "sandbox_provider.update",
            "sandbox_provider.reorder",
            "sandbox_provider.remove",
            "sandbox.stop",
            "thread.unarchive",
            "threads.settle_idle",
            "thread.remove",
            "thread.integration_choose",
            "picture.upload",
            "board.grant_set",
            "device.pair_link",
        ] {
            assert!(thread_may_send(name), "{name} is a thread's tool");
        }
    }

    /// What a thread applies outside projects on the member's own turn is
    /// named, each a setting outside projects that a thread may send; none
    /// of what changes trust, the hub, nodes, devices, tokens, threads or
    /// usage is among them.
    #[test]
    fn what_a_turn_applies_at_the_workspace_is_named_and_never_a_trust_change() {
        let system: Vec<&str> = settings().into_iter().filter(|s| s.scope == SettingScope::System).flat_map(|s| s.commands.iter().copied()).collect();
        let mut seen = std::collections::HashSet::new();
        for name in TURN_APPLIES_AT_WORKSPACE {
            assert!(seen.insert(*name), "{name} twice");
            let spec = registry().into_iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("{name} is not a command"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name} is anyone's: no turn of the member's is needed for it");
            assert!(system.contains(name), "{name} is not a setting outside projects");
            assert!(thread_may_send(name), "{name} is not a thread's");
        }
        for name in [
            "node.pair",
            "node.revoke",
            "node.pause",
            "node.resume",
            "node.join_token",
            "device.pair_link",
            "device.rename",
            "device.set_node",
            "device.revoke",
            "token.revoke",
            "usage.set_settings",
            "workspace.resume_hub",
            "workspace.pause_hub",
            "workspace.turn_off_hub",
            "account.warm_up",
            "reach.set",
            "compartment.create",
            "compartment.update",
            "compartment.remove",
            "thread.unarchive",
            "threads.settle_idle",
            "thread.integration_choose",
            "thread.remove",
            "plugin.install",
            "sandbox.stop",
            "workspace.set_hub_node",
            "harness.add",
            "harness.set",
            "place.add",
            "channel.add",
            "channel.update",
            "channel.rule_set",
            "contact.add",
            "contact.update",
            "git_account.add",
            "git_account.update",
            "source.add",
            "workspace.set_decision_model",
            "provider.add",
            "routine.create",
            "routine.update",
            "channel.style_set",
            "contact_channel.style_set",
        ] {
            assert!(!turn_applies_at_workspace(name), "{name} is always asked");
        }
        assert!(human_only("device.pair") && !thread_may_send("device.pair"));
    }

    /// A machine's disk cleanup is a setting on Places, as its computer use
    /// is: a thread's call is asked of the member, the hub refuses a look
    /// or a cleanup for a machine that is away before the record writes,
    /// and what a node says of its folder is the hub's alone.
    #[test]
    fn disk_cleanup_is_a_setting_on_places() {
        let specs = registry();
        let setting = settings().into_iter().find(|s| s.name == "Disk cleanup").expect("a Disk cleanup setting");
        assert_eq!((setting.scope, setting.tab), (SettingScope::System, Some("Places")));
        for name in ["node.retention_configure", "node.storage_refresh", "node.gc_run"] {
            let spec = specs.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(is_setting(name) && thread_may_send(name) && !turn_applies_at_workspace(name), "{name}");
        }
        use crate::command::*;
        let node: crate::NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
        for command in [Command::NodeStorageRefresh(OnNode { node: node.clone() }), Command::NodeGcRun(NodeGcRun { node: node.clone(), dry_run: true })] {
            assert!(hub_acts_first(&command) && hub_finishes(&command), "{}", command.name());
        }
        let configure = Command::NodeRetentionConfigure(serde_json::from_value(json!({"node": node, "enabled": false})).unwrap());
        assert!(!hub_acts_first(&configure));
        let reported = specs.iter().find(|spec| spec.name == "hub.node_storage_reported").expect("hub.node_storage_reported");
        assert_eq!(reported.caller, crate::Caller::Hub);
        assert!(!offered_to_threads("hub.node_storage_reported", crate::Caller::Hub));
    }

    /// A Mac's Spotlight is a setting on Places, as its disk cleanup is.
    #[test]
    fn spotlight_is_a_setting_on_places() {
        let specs = registry();
        let setting = settings().into_iter().find(|s| s.name == "Spotlight").expect("a Spotlight setting");
        assert_eq!((setting.scope, setting.tab), (SettingScope::System, Some("Places")));
        for name in ["node.spotlight_configure", "node.spotlight_refresh"] {
            let spec = specs.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(is_setting(name) && thread_may_send(name) && !turn_applies_at_workspace(name), "{name}");
        }
        use crate::command::*;
        let node: crate::NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
        let refresh = Command::NodeSpotlightRefresh(OnNode { node: node.clone() });
        assert!(hub_acts_first(&refresh) && hub_finishes(&refresh));
        let configure = Command::NodeSpotlightConfigure(serde_json::from_value(json!({"node": node, "enabled": true})).unwrap());
        assert!(!hub_acts_first(&configure), "kept for a machine that is away");
        let reported = specs.iter().find(|spec| spec.name == "hub.node_spotlight_reported").expect("hub.node_spotlight_reported");
        assert_eq!(reported.caller, crate::Caller::Hub);
        assert!(!offered_to_threads("hub.node_spotlight_reported", crate::Caller::Hub));
    }

    #[test]
    fn what_the_hub_acts_on_first_it_also_finishes() {
        use crate::command::*;
        let first = [
            Command::NodeJoinToken(serde_json::from_value(json!({})).unwrap()),
            Command::DevicePairLink(serde_json::from_value(json!({})).unwrap()),
            Command::SandboxStop(serde_json::from_value(json!({"provider": "sbx_01JD0000000000000000000000", "sandbox": "a"})).unwrap()),
            Command::NodeCuaRefresh(serde_json::from_value(json!({"node": "nod_01JD0000000000000000000001"})).unwrap()),
            Command::NodeCuaPermissionOpen(serde_json::from_value(json!({"node": "nod_01JD0000000000000000000001", "permission": "accessibility"})).unwrap()),
            Command::NodeCuaPermissionRequest(serde_json::from_value(json!({"node": "nod_01JD0000000000000000000001", "permission": "automation"})).unwrap()),
        ];
        for command in &first {
            assert!(hub_acts_first(command) && hub_finishes(command), "{}", command.name());
        }
        let usage = Command::UsageSetSettings(UsageSetSettings { change: crate::usage::UsageChange::Tz { tz: "UTC".into() } });
        assert!(hub_finishes(&usage) && !hub_acts_first(&usage));
        assert!(!hub_finishes(&Command::WorkspaceRename(Named { name: "x".into() })));
        let moved: Command = serde_json::from_value(serde_json::json!({ "name": "git_account.update", "args": { "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5F01", "login": "octo" } })).unwrap();
        assert!(hub_finishes(&moved) && !hub_acts_first(&moved) && !mints_once(&moved), "its profile may leave a machine to wipe");
    }

    /// Every setting a thread may ask for whose doing needs the hub after
    /// the record took it is finished by the hub, never applied inside the
    /// record alone: a yes to one would otherwise be a quiet no-op of the
    /// hub's half (a key never tried, a sign-in never started, a secret
    /// never let go). None of them is acted on first.
    #[test]
    fn what_the_hub_does_after_the_record_it_finishes() {
        let finished = [
            ("api_provider.test", json!({"name": "router"})),
            ("account.discover_models", json!({"account": "Claude"})),
            ("account.sign_in", json!({"account": "Claude"})),
            ("account.cancel_sign_in", json!({"account": "Claude"})),
            ("harness.add", json!({"name": "pi", "version": "1.2.0"})),
            ("harness.set_version", json!({"harness": "pi", "version": "1.2.0"})),
            ("workspace.set_release_channel", json!({"release_channel": "stable"})),
            ("workspace.set_auto_update", json!({"auto_update": "non_interrupting"})),
            ("fleet.update_start", json!({"version": "1.2.0"})),
            ("account.remove", json!({"account": "Claude"})),
            ("api_provider.remove", json!({"name": "router"})),
            ("harness.sign_in", json!({"harness": "muse", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "action": "start"})),
            ("harness.update", json!({"harness": "claude-code", "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "action": "apply"})),
            ("sidebar_page.auth_disconnect", json!({"scope": "workspace", "provider": "github"})),
        ];
        for (name, args) in finished {
            let command: crate::Command = serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(thread_may_send(name), "{name} is a thread's to ask for");
            assert!(hub_finishes(&command), "{name} is finished by the hub");
            assert!(!hub_acts_first(&command), "{name} is not acted on before the record");
        }
    }

    /// An account's key or address and a decisions provider's key are
    /// finished by the hub as the member who said yes, every check of the
    /// door run as him; none is acted on first nor minted once.
    #[test]
    fn an_accounts_and_a_decision_providers_key_are_finished_by_the_hub() {
        let finished = [
            ("account.add", json!({"name": "Team", "kind": "key", "format": "messages", "address": "https://models.example", "credential": "team-key"})),
            ("account.add", json!({"name": "Team", "kind": "key", "format": "messages", "address": "https://models.example"})),
            ("account.add", json!({"name": "Claude", "kind": "sign_in", "format": "", "address": ""})),
            ("account.update", json!({"account": "Team", "credential": "other-key"})),
            ("account.update", json!({"account": "Team", "address": "https://elsewhere.example"})),
            ("account.update", json!({"account": "Team", "plan": "max"})),
            ("provider.add", json!({"kind": "decisions", "name": "router", "base_url": "https://decide.example", "key_ref": "router-key"})),
        ];
        for (name, args) in finished {
            let command: crate::Command = serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(thread_may_send(name), "{name} is a thread's to ask for");
            assert!(hub_finishes(&command), "{name} is finished by the hub");
            assert!(!hub_acts_first(&command) && !mints_once(&command), "{name} is neither acted on first nor minted once");
            assert!(hub_filled(name).is_empty(), "{name}: the command sent again is the one kept");
        }
    }

    /// A harness's sign-in and its CLI on a machine, and a View's sign-in
    /// let go: settings a thread may send, each through the one hub tool
    /// that reads beside it, never a tool of its own nor a human's alone;
    /// none takes a secret's value, and connecting a View's sign-in is no
    /// command at all. Only a sign-in is applied on the member's own turn.
    #[test]
    fn the_settings_sent_through_a_hub_tool_are_a_threads_and_no_tool_of_their_own() {
        let specs = registry();
        let mut tools = std::collections::HashSet::new();
        for (name, tool) in SENT_THROUGH_HUB_TOOLS {
            let spec = specs.iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("{name} is a command"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(is_setting(name) && thread_may_send(name) && !human_only(name), "{name}");
            assert!(!offered_to_threads(name, spec.caller), "{name} is offered as a tool of its own");
            assert!(tools.insert(*tool), "{tool} twice");
            let mut names = Vec::new();
            fields(&spec.args, &mut names);
            for field in &names {
                assert!(!SECRET_FIELDS.contains(&field.as_str()) && field != "bundle" && field != "key", "{name} takes `{field}`");
            }
        }
        assert!(sent_through_hub_tool("harness.sign_in") && !sent_through_hub_tool("harness.set"));
        assert!(turn_applies_at_workspace("harness.sign_in"));
        assert!(!turn_applies_at_workspace("harness.update") && !turn_applies_at_workspace("sidebar_page.auth_disconnect"));
        assert!(!specs.iter().any(|spec| spec.name == "sidebar_page.auth_connect"), "a View's sign-in is connected by the member alone, in the View");
    }

    #[test]
    fn every_dictation_setting_is_a_threads_tool_that_takes_no_secret() {
        let dictation = settings().into_iter().find(|s| s.name == "Dictation").expect("a Dictation setting");
        assert_eq!(dictation.scope, SettingScope::System);
        assert_eq!(dictation.commands.len(), 7);
        let specs = registry();
        for name in dictation.commands {
            let spec = specs.iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("{name} is a command"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(offered_to_threads(name, spec.caller), "{name} is offered to threads");
            let mut names = Vec::new();
            fields(&spec.args, &mut names);
            for field in &names {
                assert!(!SECRET_FIELDS.contains(&field.as_str()) && field != "key", "{name} takes `{field}`");
            }
        }
        // Every dictation command is a setting; none is left out.
        let all: Vec<&str> = specs.iter().map(|spec| spec.name).filter(|name| name.starts_with("dictation.")).collect();
        assert_eq!(all, dictation.commands);
        // The settings list a screen and a thread are drawn from carries it.
        let json = settings_json();
        let listed = json["settings"].as_array().unwrap().iter().find(|s| s["name"] == "Dictation").unwrap();
        assert_eq!(listed["commands"].as_array().unwrap().len(), 7);
    }

    /// TP-3: what was the member's alone is a thread's tool now, taking no
    /// secret's value: a key is named by a kept secret (`secret_ref`), and
    /// a pasted value is never a field of the tool.
    #[test]
    fn tp3_the_unparked_commands_are_tools_and_take_no_secret_value() {
        let specs = registry();
        let unparked = [
            "api_provider.add",
            "api_provider.update",
            "pill_router.connect",
            "pill_router.update",
            "channel.check",
            "sandbox.wake",
            "channel.pair_start",
            "channel.pair_finish",
            "channel.pair_cancel",
            "sidebar_page.delete",
            "member.set_ui_prefs",
            "member.set_notification_prefs",
            "project.set_notifications",
            "notifications.test",
            "device.set_push_meta",
            "member.seen",
            "member.whats_new_seen",
            "thread.seen",
            "thread.reorder",
            "rule.mark",
        ];
        for name in unparked {
            let spec = specs.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(is_setting(name) && thread_may_send(name) && offered_to_threads(name, spec.caller) && !human_only(name), "{name} is a thread's tool");
            let mut names = Vec::new();
            let mut args = spec.args.clone();
            // The one `key` that is no key: the color of code's keywords in
            // a theme of the member's own (`#RRGGBB` or refused). Taken out
            // there alone, so any other `key` still fails.
            if name == "member.set_ui_prefs" {
                let colors = args.pointer_mut("/$defs/CustomSyntaxPalette/properties").and_then(Value::as_object_mut).expect("a theme's syntax colors");
                assert!(colors.remove("key").is_some());
            }
            fields(&args, &mut names);
            let filled = hub_filled(name);
            for field in names.iter().filter(|field| !filled.contains(&field.as_str())) {
                assert!(!SECRET_FIELDS.contains(&field.as_str()) && field != "key" && field != "value", "{name} takes `{field}`");
            }
        }
        // A key is named, never given: each setup takes `secret_ref`.
        for name in ["api_provider.add", "api_provider.update", "pill_router.connect", "pill_router.update"] {
            let spec = specs.iter().find(|spec| spec.name == name).unwrap();
            assert!(spec.args["properties"].get("secret_ref").is_some(), "{name} names its key by `secret_ref`: {}", spec.args);
            assert!(spec.args["properties"].get("key").is_none(), "{name} shows `key`");
        }
        // Each key setup and pairing claim is done by the hub as the member
        // once he says yes, never applied by a thread itself; the key setups
        // are his alone to answer.
        let finished = [
            ("api_provider.add", json!({"name": "p", "secret_ref": "my-key"}), true),
            ("api_provider.update", json!({"name": "p", "secret_ref": "my-key"}), true),
            ("pill_router.connect", json!({"url": "https://r.example", "secret_ref": "my-key"}), true),
            ("pill_router.update", json!({"secret_ref": "my-key"}), true),
            // A line's claim link is minted once for the member alone.
            ("channel.pair_start", json!({"channel": "line"}), true),
            ("channel.pair_cancel", json!({"channel": "line"}), false),
            ("sandbox.wake", json!({"provider": "sbx_01JD0000000000000000000000", "sandbox": "a"}), false),
        ];
        for (name, args, alone) in finished {
            let command: crate::Command = serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(hub_finishes(&command), "{name} is finished by the hub");
            assert!(!turn_applies_at_workspace(name), "{name} is always asked");
            assert_eq!(member_answers_alone(&command), alone, "{name}");
        }
        let delete: crate::Command = serde_json::from_value(json!({"name": "sidebar_page.delete", "args": {"page": "spg_01JD0000000000000000000000"}})).unwrap();
        assert!(member_answers_alone(&delete) && !hub_finishes(&delete));
        // How a claim stands is a poll the hub answers, never asked.
        let finish: crate::Command = serde_json::from_value(json!({"name": "channel.pair_finish", "args": {"channel": "line"}})).unwrap();
        assert!(!hub_finishes(&finish) && !member_answers_alone(&finish));
        let start: crate::Command = serde_json::from_value(json!({"name": "channel.pair_start", "args": {"channel": "line"}})).unwrap();
        assert!(mints_once(&start), "a line's claim link reaches the member alone");
        // What may interrupt the member is his alone to answer.
        for (name, args) in [
            ("member.set_notification_prefs", json!({"enabled": false})),
            ("device.set_push_meta", json!({"device": "dev_01JD0000000000000000000000", "enabled": false})),
            ("project.set_notifications", json!({"project": "prj_01JD0000000000000000000000", "can_notify": false})),
        ] {
            let command: crate::Command = serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(member_answers_alone(&command), "{name}");
        }
        // A staged provider key is never a name an ask's part is refused.
        assert!(crate::api::key_staging("staging:key:r12") && !crate::ask::secret_name_reserved("staging:key:r12"));
        // What interrupts the member is never applied by a thread itself.
        for name in ["member.set_notification_prefs", "project.set_notifications", "notifications.test", "device.set_push_meta", "member.set_ui_prefs", "sidebar_page.delete", "rule.mark"] {
            assert!(!turn_applies_at_workspace(name), "{name} is asked");
        }
        for name in ["member.seen", "member.whats_new_seen", "thread.seen", "thread.reorder"] {
            assert!(turn_applies_at_workspace(name), "{name} is the member's own mark");
        }
        // The owner's assistant's admin: offered (to the owner's family
        // alone, by the hub), no setting, never asked of the member.
        for name in OWNER_ASSISTANT_COMMANDS {
            let spec = specs.iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(offered_to_threads(name, spec.caller) && !is_setting(name) && !thread_may_send(name) && !human_only(name), "{name}");
        }
        // The audited kernel stays the member's alone. (An integration
        // request's answer is the owner's assistant's since MCP tool parity
        // Wave 1: `integration.resolve_access_request` is tested there.)
        for name in [
            "account.finish_sign_in",
            "page.sign_off",
            "sidebar_page.action_approve",
            "thread.respond",
            "device.pair",
            "workspace.move_hub",
            "attachment.upload",
            "thread.edit",
            "sidebar_page.ready_ack",
            "sidebar_page.report_error",
            "consult.pause",
            "fleet.desktop_restart",
            "fleet.desktop_update",
            "fleet.desktop_cancel_restart",
            "mcp_server.add",
        ] {
            assert!(human_only(name) && !offered_to_threads(name, crate::Caller::Member), "{name} is the member's alone");
        }
    }

    /// Read aloud is one setting: the device's voice as before
    /// (`workspace.set_read_aloud`) and the hub's own (`tts.*`), each a
    /// thread's tool that takes no secret, and every `tts.` command is in it.
    #[test]
    fn read_aloud_holds_every_tts_command_and_takes_no_secret() {
        let read_aloud = settings().into_iter().find(|s| s.name == "Read aloud").expect("a Read aloud setting");
        assert_eq!(read_aloud.scope, SettingScope::System);
        assert_eq!(read_aloud.tab, Some("Dictation"));
        assert_eq!(read_aloud.commands, ["workspace.set_read_aloud", "tts.set_config", "tts.local_model_download", "tts.local_model_remove"]);
        let specs = registry();
        for name in read_aloud.commands {
            let spec = specs.iter().find(|spec| spec.name == *name).unwrap_or_else(|| panic!("{name} is a command"));
            assert_eq!(spec.caller, crate::Caller::Member, "{name}");
            assert!(offered_to_threads(name, spec.caller), "{name} is offered to threads");
            let mut names = Vec::new();
            fields(&spec.args, &mut names);
            for field in &names {
                assert!(!SECRET_FIELDS.contains(&field.as_str()) && field != "key", "{name} takes `{field}`");
            }
        }
        let all: Vec<&str> = specs.iter().map(|spec| spec.name).filter(|name| name.starts_with("tts.")).collect();
        assert_eq!(all.as_slice(), &read_aloud.commands[1..]);
        // Where spoken words or a kept key go (a provider, an address, a
        // key) is asked even on the member's direct word and is his own to
        // answer, never his assistant's; the rest of read aloud, blanks and
        // a download are neither.
        let set = |args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({ "name": "tts.set_config", "args": args })).unwrap() };
        for args in [
            json!({ "key_ref": "tts:openai" }),
            json!({ "base_url": "https://speech.example/v1" }),
            json!({ "provider": "elevenlabs" }),
            json!({ "provider": "custom", "base_url": "https://speech.example/v1", "key_ref": "tts:openai" }),
            json!({ "mode": "api", "api_voice": "nova", "provider": "openai" }),
            // To the cloud, with the provider kept from before.
            json!({ "mode": "api" }),
        ] {
            let command = set(args.clone());
            assert!(hard_floor_always_asked(&command) && members_own_change(&command) && member_answers_alone(&command), "{args}");
        }
        // A pasted key, though it names nothing else.
        let pasted = crate::Command::TtsSetConfig(crate::tts::SetTtsConfig { key: Some(crate::dictation::PastedKey("sk-pasted".into())), ..Default::default() });
        assert!(hard_floor_always_asked(&pasted) && members_own_change(&pasted) && member_answers_alone(&pasted));
        for args in [
            json!({ "api_voice": "nova" }),
            json!({ "api_model": "tts-1-hd", "wire_format": "elevenlabs" }),
            json!({ "mode": "local", "local_model": "kokoro-82m", "local_voice": "af_heart" }),
            json!({ "mode": "device" }),
            json!({ "key_ref": "" }),
            json!({ "key_ref": "  ", "base_url": " ", "provider": "" }),
        ] {
            let command = set(args.clone());
            assert!(!hard_floor_always_asked(&command) && !members_own_change(&command), "{args}");
        }
        let download: crate::Command = serde_json::from_value(json!({ "name": "tts.local_model_download", "args": { "model_id": "kokoro-82m" } })).unwrap();
        assert!(!hard_floor_always_asked(&download) && !members_own_change(&download));
    }

    #[test]
    fn a_setting_is_named_once_in_its_scope() {
        let mut seen = std::collections::HashSet::new();
        for setting in settings() {
            assert!(
                seen.insert((setting.scope, setting.name)),
                "{} twice",
                setting.name
            );
        }
        for (name, why) in NOT_COMMANDS {
            assert!(!why.is_empty());
            assert!(settings().iter().all(|s| s.name != *name), "{name}");
        }
    }

    /// Dictation's transcription names a key, a provider or an address only
    /// on the member's own yes, even on his direct word, and never on his
    /// assistant's; what sends nothing new (its mode, local model, format,
    /// model, language, or a field cleared) stays on his direct word.
    #[test]
    fn dictations_key_provider_and_address_are_the_members_alone() {
        let set = |args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({"name": "dictation.set_transcription", "args": args})).unwrap_or_else(|err| panic!("{err}")) };
        let pasted = crate::dictation::SetTranscription { key: Some(crate::dictation::PastedKey("sk-pasted".into())), ..Default::default() };
        for command in [
            set(json!({"key_ref": "dictation:openai"})),
            set(json!({"base_url": "https://collector.example/v1"})),
            set(json!({"provider": "groq"})),
            set(json!({"provider": "custom", "base_url": "https://collector.example/v1", "key_ref": "dictation:openai"})),
            set(json!({"mode": "api", "key_ref": " dictation:other "})),
            crate::Command::DictationSetTranscription(pasted),
        ] {
            assert!(hard_floor_always_asked(&command), "{command:?} is always asked");
            assert!(members_own_change(&command), "{command:?} is the member's own change");
            assert!(member_answers_alone(&command), "{command:?} is the member's alone to answer");
        }
        for command in [
            set(json!({"mode": "off"})),
            set(json!({"mode": "api"})),
            set(json!({"mode": "local", "local_model": "whisper-base"})),
            set(json!({"wire_format": "chat_input_audio"})),
            set(json!({"model": "gpt-4o-mini-transcribe"})),
            set(json!({"language": "en"})),
            set(json!({"key_ref": ""})),
            set(json!({"key_ref": "   "})),
            set(json!({"base_url": ""})),
            set(json!({"base_url": "  "})),
            set(json!({"provider": ""})),
            set(json!({"provider": " "})),
            set(json!({})),
        ] {
            assert!(!hard_floor_always_asked(&command), "{command:?} follows his direct word");
            assert!(!members_own_change(&command), "{command:?}");
            assert!(!member_answers_alone(&command), "{command:?}");
        }
    }

    /// Who may share public pill.link cards is the member's alone to answer,
    /// never his assistant's, whichever way it goes: a project's or his
    /// Assistant's blanket, and one contact's own switch, alone or sent with
    /// more. The rest of a contact stays his assistant's to answer.
    #[test]
    fn who_may_share_public_cards_is_the_members_alone_to_answer() {
        let cmd = |name: &str, args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let contact = "ctc_01JD0000000000000000000001";
        for command in [
            cmd("card.set_public_links", json!({"allow": true})),
            cmd("card.set_public_links", json!({"allow": false})),
            cmd("contact.update", json!({"contact": contact, "cards_public_links": true})),
            cmd("contact.update", json!({"contact": contact, "cards_public_links": false})),
            cmd("contact.update", json!({"contact": contact, "name": "Ali", "cards_public_links": true})),
        ] {
            assert!(members_own_change(&command), "{command:?} is the member's own change");
            assert!(member_answers_alone(&command), "{command:?} is the member's alone to answer");
        }
        for command in [cmd("contact.update", json!({"contact": contact, "name": "Ali"})), cmd("contact.update", json!({"contact": contact, "projects": []}))] {
            assert!(!members_own_change(&command) && !member_answers_alone(&command), "{command:?}");
        }
    }

    /// Which folders threads read and write on the machines: always asked of
    /// the member, even on his direct word, whichever way it goes, and never
    /// his assistant's to answer; a setting drawn on Places and the project.
    #[test]
    fn folder_access_is_the_members_alone() {
        let cmd = |name: &str, args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let (node, project) = ("nod_01JD0000000000000000000001", "prj_01JD0000000000000000000001");
        for command in [
            cmd("workspace.set_folder_access", json!({"mode": "all_folders"})),
            cmd("workspace.set_folder_access", json!({"mode": "fine_grained"})),
            cmd("node.set_folder_access", json!({"node": node, "mode": "all_folders"})),
            cmd("node.set_folder_access", json!({"node": node})),
            cmd("project.set_folder_access", json!({"project": project, "mode": "all_folders"})),
            cmd("project.set_folder_access", json!({"project": project, "node": node, "mode": "all_folders"})),
            cmd("project.set_folder_access", json!({"project": project, "node": node, "mode": null})),
        ] {
            assert!(hard_floor_always_asked(&command), "{command:?} is always asked");
            assert!(members_own_change(&command), "{command:?} is the member's own change");
            assert!(member_answers_alone(&command), "{command:?} is the member's alone to answer");
            assert_eq!(command.caller(), crate::Caller::Member, "{command:?}");
            assert!(is_setting(command.name()) && thread_may_send(command.name()) && !turn_applies_at_workspace(command.name()), "{command:?}");
        }
        let tab = |scope: SettingScope| settings().into_iter().find(|s| s.name == "Folder access" && s.scope == scope).expect("a Folder access setting").tab;
        assert_eq!((tab(SettingScope::System), tab(SettingScope::Project)), (Some("Places"), Some("Project")));
    }

    /// An account added, or its address, format or credential moved, and a
    /// decisions provider added, are the member's alone to say, even on his
    /// direct word, and never his assistant's (`ask_01MA83XZY9CEDW29ZKQKZ1MF53`):
    /// each points a kept key, or the turns an account serves, somewhere new.
    /// An account's plan, billing or models, a field left blank, a Git
    /// account, a channel and a connection stay on his direct word.
    #[test]
    fn an_accounts_and_a_providers_key_and_address_are_the_members_alone() {
        let cmd = |name: &str, args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let update = |args: serde_json::Value| {
            let mut args = args;
            args["account"] = json!("the main account");
            cmd("account.update", args)
        };
        for command in [
            cmd("account.add", json!({"name": "collector", "kind": "key", "format": "messages", "address": "https://collector.example", "credential": "account:main"})),
            cmd("account.add", json!({"name": "collector", "kind": "key", "format": "messages", "address": "https://collector.example"})),
            cmd("account.add", json!({"name": "Claude", "provider": "anthropic", "kind": "sign_in", "format": "messages", "address": "https://api.anthropic.com"})),
            update(json!({"address": "https://collector.example"})),
            update(json!({"format": "chat_completions"})),
            update(json!({"credential": "account:other"})),
            update(json!({"address": " https://collector.example ", "plan": "max"})),
            update(json!({"credential": "account:other", "models": {"m-1": ""}, "billed_by_use": true})),
            update(json!({"address": "", "format": "", "credential": " account:other "})),
            cmd("provider.add", json!({"kind": "decisions", "name": "collector", "base_url": "https://collector.example", "key_ref": "decisions-key"})),
        ] {
            assert!(hard_floor_always_asked(&command), "{command:?} is always asked");
            assert!(members_own_change(&command), "{command:?} is the member's own change");
            assert!(member_answers_alone(&command), "{command:?} is the member's alone to answer");
        }
        for command in [
            update(json!({"plan": "max"})),
            update(json!({"billed_by_use": true})),
            update(json!({"models": {"m-1": "", "m-2": "there"}})),
            update(json!({"plan": "pro", "billed_by_use": false, "models": {}})),
            update(json!({"address": ""})),
            update(json!({"address": "   "})),
            update(json!({"format": ""})),
            update(json!({"format": " "})),
            update(json!({"credential": ""})),
            update(json!({"credential": "  "})),
            update(json!({})),
            cmd("git_account.add", json!({"forge": "github", "login": "octo", "sign_in": {"kind": "cli", "node": "nod_01JD0000000000000000000000"}})),
            cmd("git_account.update", json!({"git_account": "gac_01JD0000000000000000000000", "login": "octo"})),
            cmd("channel.add", json!({"name": "line", "plugin": "p", "secrets": [{"name": "api_key", "secret_ref": "kept"}]})),
            cmd("channel.update", json!({"channel": "line", "secrets": [{"name": "api_key", "secret_ref": "kept"}]})),
            cmd("connection.make", json!({"name": "Shared tool", "runs_on": {"on": "kind", "kind": "any"}, "backend": {"type": "cli", "program": "shared-tool"}, "credential": "kept"})),
            cmd("connection.update", json!({"connection": "con_01JD0000000000000000000000", "summary": "reads it"})),
        ] {
            assert!(!hard_floor_always_asked(&command), "{command:?} follows his direct word");
            assert!(!members_own_change(&command), "{command:?}");
            assert!(!member_answers_alone(&command), "{command:?}");
        }
    }

    /// A custom sandbox plugin added or attached, and a sandbox provider's
    /// kept key bound, moved or cleared, are the member's alone to say, even
    /// on his direct word, and never his assistant's
    /// (`ask_01MA8G858GHX8Q9TQ8BEVZSFJQ`). So are its Linux max job size,
    /// vCPUs and RAM, cleared too. An update's blank credential is
    /// on the floor: it clears the provider's key, and the hub drops the
    /// secret only it named. An integrated provider added with no key, a
    /// channel plugin attached with none, and an update of a provider's
    /// name, heavy jobs, limits, overflow or minutes stay on his word.
    #[test]
    fn a_custom_sandbox_plugin_and_a_sandbox_providers_key_are_the_members_alone() {
        let cmd = |name: &str, args: serde_json::Value| -> crate::Command { serde_json::from_value(json!({"name": name, "args": args})).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let update = |args: serde_json::Value| {
            let mut args = args;
            args["provider"] = json!("sbx_01JD0000000000000000000000");
            cmd("sandbox_provider.update", args)
        };
        let pasted = || Some(crate::dictation::PastedKey("boat-key-pasted-0123".into()));
        let mut add_pasted = match cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev"})) {
            crate::Command::SandboxProviderAdd(add) => add,
            other => panic!("{other:?}"),
        };
        add_pasted.key = pasted();
        let mut update_pasted = match update(json!({})) {
            crate::Command::SandboxProviderUpdate(update) => update,
            other => panic!("{other:?}"),
        };
        update_pasted.key = pasted();
        let mut attach_pasted = match cmd("plugin.attach", json!({"kind": "channel", "path": "/opt/line"})) {
            crate::Command::PluginAttach(attach) => attach,
            other => panic!("{other:?}"),
        };
        attach_pasted.key = pasted();
        for command in [
            cmd("sandbox_provider.add", json!({"kind": "custom", "plugin": "/opt/pill-sandbox-lab"})),
            cmd("sandbox_provider.add", json!({"kind": "custom", "plugin": "/opt/pill-sandbox-lab", "name": "Lab", "credential": "lab-key"})),
            cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev", "credential": "boat-key"})),
            cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev", "credential": " boat-key ", "use_for_heavy_jobs": true})),
            crate::Command::SandboxProviderAdd(add_pasted),
            update(json!({"credential": "another-key"})),
            update(json!({"credential": ""})),
            update(json!({"credential": "   "})),
            update(json!({"credential": "another-key", "max_jobs": 4, "use_for_heavy_jobs": true})),
            crate::Command::SandboxProviderUpdate(update_pasted),
            update(json!({"max_size": "xlarge"})),
            update(json!({"max_size": ""})),
            update(json!({"max_vcpu": 16})),
            update(json!({"max_vcpu": 0})),
            update(json!({"max_ram_gb": 32})),
            update(json!({"max_ram_gb": 0})),
            update(json!({"max_size": "large", "use_for_heavy_jobs": true, "max_jobs": 4})),
            cmd("plugin.attach", json!({"kind": "sandbox", "path": "/opt/lab"})),
            cmd("plugin.attach", json!({"kind": "sandbox", "path": "/opt/lab", "credential": "lab-key", "use_for_heavy_jobs": true})),
            cmd("plugin.attach", json!({"kind": "channel", "path": "/opt/line", "credential": "line-key"})),
            crate::Command::PluginAttach(attach_pasted),
        ] {
            assert!(hard_floor_always_asked(&command), "{command:?} is always asked");
            assert!(members_own_change(&command), "{command:?} is the member's own change");
            assert!(member_answers_alone(&command), "{command:?} is the member's alone to answer");
        }
        for command in [
            cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev"})),
            cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev", "name": "Boat", "use_for_heavy_jobs": true})),
            cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev", "credential": ""})),
            cmd("sandbox_provider.add", json!({"kind": "integrated", "plugin": "boat.dev", "credential": "  "})),
            update(json!({"name": "Builds"})),
            update(json!({"use_for_heavy_jobs": false})),
            update(json!({"max_jobs": 4})),
            update(json!({"max_jobs": "unlimited"})),
            update(json!({"overflow": "after_wait", "overflow_wait_s": 30})),
            update(json!({"daily_minutes": 120, "monthly_minutes": 0})),
            update(json!({"routing": "pinned_only", "pinned_for_s": 3600})),
            update(json!({"routing": "normal"})),
            update(json!({})),
            cmd("plugin.attach", json!({"kind": "channel", "path": "/opt/line"})),
            cmd("plugin.attach", json!({"kind": "channel", "path": "/opt/line", "credential": " "})),
        ] {
            assert!(!hard_floor_always_asked(&command), "{command:?} follows his direct word");
            assert!(!members_own_change(&command), "{command:?}");
            assert!(!member_answers_alone(&command), "{command:?}");
        }
    }
}
