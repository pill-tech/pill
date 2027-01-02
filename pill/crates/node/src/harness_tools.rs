//! The node's own MCP servers and skills, put where each harness reads them.
//!
//! Where that is comes with the harness's settings ([`HarnessTools`]): a
//! file it reads MCP servers from, in JSON or TOML, the key they go under
//! and the shape of one server; and its folder of skills. This module names
//! no harness.
//!
//! A harness's file holds more than pill's servers: the member's own, and
//! whatever else the harness keeps there. So the servers are merged in, and
//! what the node wrote last time is kept in its folder
//! (`harness-tools.json`): a server or skill the node no longer has is taken
//! out again, and one it never wrote is never touched.
//!
//! Every file and folder written here is in the node's own folder, under
//! the harness's home (`<data>/homes/<harness>`, `{home}` in its settings):
//! the person's own home folder is only read ([`Paths`]).
//!
//! A skill has one entry in the node's folder (`skills/<name>`): a link to
//! a folder on the node it comes `from`, or a clone of a git address, made
//! once in the background. Each harness's folder of skills links to that
//! entry, so every harness sees the same skill. A harness that refuses a
//! link out of its home ([`SKILLS_COPIED_FOR`]) is given a copy of it
//! instead, kept up to date before each run.
//!
//! A skill or MCP server named for projects (`projects`) is never written
//! where every thread reads it. Before a run of one of those projects'
//! threads, its skills are linked into the thread's own working folder,
//! where the harness reads a project's skills (`project_skills`), or copied
//! there for a harness given copies, and kept out of `git status`
//! ([`put_project_skills`]); its MCP servers are added
//! to that run alone ([`project_tool_servers`]), one reached at an address
//! through `pill-node mcp-http` ([`crate::mcp_http`]).
//!
//! Claude Code and Muse Code start no server a file of theirs names
//! ([`servers_given_by_run`]): every thread's are added to each run of them
//! too ([`every_threads_servers`]), and Claude Code's own state is cleared of
//! any ([`crate::claude_state`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use pill_platform::sealed_root::{self, at::Dir};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pill_proto::wire::{HarnessSettings, McpFile, Settings};
use pill_proto::{NodeSkill, ProjectId, userinfo};
use serde_json::{json, Map, Value};

/// What the node wrote last time, in its folder.
const RECORD: &str = "harness-tools.json";

/// A name beside `target` that no other write uses, now or at the same
/// moment: for this process, this call.
fn beside(target: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.pill-new.{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// Write `body` at `beside` (made new: something there already, a link
/// say, is never written through), with `target`'s permissions, and move it
/// onto `target`. What is left beside on a failure is taken away.
fn write_beside(beside: &Path, target: &Path, body: &str) -> Result<(), String> {
    let written = (|| {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(beside)
            .map_err(|err| format!("{}: {err}", beside.display()))?;
        file.write_all(body.as_bytes()).map_err(|err| format!("{}: {err}", beside.display()))?;
        drop(file);
        if let Ok(meta) = std::fs::metadata(target) {
            let _ = std::fs::set_permissions(beside, meta.permissions());
        }
        std::fs::rename(beside, target).map_err(|err| format!("{}: {err}", target.display()))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(beside);
    }
    written
}
/// How long one clone may take.
const CLONE_WAIT: Duration = Duration::from_secs(120);

/// One file or folder is changed by one writer at a time: runs start side
/// by side.
static WRITING: Mutex<()> = Mutex::new(());

/// [`WRITING`] held by a thread of its own till what this gives is dropped,
/// or `most` is over: how a test tells what waits on it where. Those that do
/// run Muse's stand-in, on Unix alone.
#[cfg(all(test, unix))]
pub(crate) fn write_lock_held_elsewhere(most: Duration) -> std::sync::mpsc::Sender<()> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (holds, held) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = holds.send(());
        let _ = released.recv_timeout(most);
    });
    held.recv().unwrap();
    release
}

/// One of the node's MCP servers, read from its target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Started as a command, its words split as a shell would.
    Command { command: String, args: Vec<String> },
    /// Reached at an address.
    Address(String),
}

/// Read a server's target: an `http(s)://` address, or a command line.
///
/// An address with a user name, token or password in it, or one the hub
/// cut from such an address (`***`), is refused, as the hub refuses it
/// ([`userinfo::mcp_address_has_userinfo`]): it would be written into a
/// harness's file, or handed to the bridge, which signs in with it. The
/// refusal says it with the user part cut, never the secret, so the
/// warning it is logged in never holds it; and the server is left out of
/// every harness's file, taking out one the node wrote there before.
pub fn parse_target(target: &str) -> Result<Target, String> {
    if userinfo::mcp_address_has_userinfo(target) {
        return Err(signs_in(&userinfo::redact_mcp_target(target.trim())));
    }
    let target = target.trim();
    let scheme = target.get(..8).unwrap_or(target).to_ascii_lowercase();
    if scheme.starts_with("https://") || scheme.starts_with("http://") {
        // As a harness's URL parser reads it too (the `url` crate is
        // WHATWG URL's, as Claude Code's and Codex's are): a user name or
        // a password it would sign in with, in any spelling the check
        // above might not know, is refused all the same. Said from what
        // the parser read, never the address as written: the check above
        // found nothing to cut in it.
        if let Ok(url) = reqwest::Url::parse(target)
            && (!url.username().is_empty() || url.password().is_some())
        {
            return Err(signs_in(&said_without_userinfo(&url)));
        }
        return Ok(Target::Address(target.to_owned()));
    }
    let mut words = shell_words::split(target).map_err(|err| format!("its command line cannot be read: {err}"))?;
    if words.is_empty() {
        return Err("it names no command".into());
    }
    let command = words.remove(0);
    Ok(Target::Command { command, args: words })
}

/// Why an address that signs in is refused, said as `said` (its user part
/// cut).
fn signs_in(said: &str) -> String {
    format!("its address has a user name, token or password in it ({said}): give it without them, and its key as a secret header of an MCP server the hub keeps")
}

/// An address a URL parser read a user part in, said by its scheme and its
/// host alone (`https://***@host`): no user name, password, port, path,
/// query or fragment of it.
fn said_without_userinfo(url: &reqwest::Url) -> String {
    format!("{}://***@{}", url.scheme(), url.host_str().unwrap_or("..."))
}

/// The node's servers that are on, every thread's (named for no project),
/// and can be read, by name: what is written where every thread's harness
/// reads it.
pub fn targets(settings: &Settings) -> Vec<(String, Target)> {
    settings
        .mcp_servers
        .iter()
        .filter(|server| server.on && server.global())
        // Computer use's name is pill.dev's own: a server of the person's
        // by that name would inherit its approvals. Never written.
        .filter(|server| !pill_proto::cua::computer_use_name(&server.name))
        .filter_map(|server| match parse_target(&server.target) {
            Ok(target) => Some((server.name.clone(), target)),
            Err(why) => {
                tracing::warn!(server = %server.name, "an MCP server is left out: {why}");
                None
            }
        })
        .collect()
}

/// Names a run already has for tool servers of its own: the hub's,
/// computer use's and the engine's. A project's server of one of these
/// names is never added.
pub const RESERVED_SERVER_NAMES: [&str; 3] = ["pill", "zeron", pill_proto::cua::CUA_SERVER];

/// The node's servers every thread has ([`targets`]), for one run of Claude
/// Code outside an Isolated VM. It is started with the servers of its run
/// and no other (`--strict-mcp-config`), so they are given to each run, not
/// written in the `.claude.json` every run may change
/// ([`crate::claude_state`]).
/// One at an address is given as that address: Claude Code speaks HTTP
/// itself, as it did when it read it from there.
///
/// `taken`: the names of the servers the run has already, in any case. One
/// of those, one kept for the run's own ([`RESERVED_SERVER_NAMES`]) or for
/// computer use, or one the settings name twice is left out and warned of:
/// the run's own wins, then the first. Names are held against each other as
/// Claude Code spells them in its tools ([`claude_name`]), where `pill cua`
/// would be `pill_cua` and have its approvals. One that is not plain
/// ([`plain_server_name`]) is still given: the hub takes any for a server of
/// every thread, and Claude Code starts it.
pub fn global_tool_servers(settings: &Settings, taken: &BTreeSet<String>) -> Vec<crate::engine::ToolServer> {
    let mut taken: BTreeSet<String> = taken.iter().map(|name| claude_name(name)).collect();
    taken.extend(RESERVED_SERVER_NAMES.iter().map(|name| (*name).to_owned()));
    targets(settings)
        .into_iter()
        .filter(|(name, _)| {
            let spelled = claude_name(name);
            if spelled.is_empty() || pill_proto::cua::computer_use_name(&spelled) || !taken.insert(spelled) {
                tracing::warn!(server = %name, "an MCP server has no name, or that of one the run already has: left out");
                return false;
            }
            true
        })
        .map(|(name, target)| match target {
            Target::Command { command, args } => crate::engine::ToolServer { name, command, args, ..Default::default() },
            Target::Address(url) => crate::engine::ToolServer { name, url: Some(url), ..Default::default() },
        })
        .collect()
}

/// [`global_tool_servers`] for one run of `harness`, which is given them
/// with the run ([`servers_given_by_run`]). One at an address is given as
/// this node's own `pill-node mcp-http` to a harness that starts its servers
/// as commands ([`bridged`]).
pub fn every_threads_servers(settings: &Settings, harness: &str, taken: &BTreeSet<String>) -> Vec<crate::engine::ToolServer> {
    let servers = global_tool_servers(settings, taken);
    if crate::node::speaks_http_mcp(harness) {
        return servers;
    }
    servers
        .into_iter()
        .filter_map(|server| match server.url {
            None => Some(server),
            Some(url) => match bridged(server.name.clone(), url) {
                Ok(bridge) => Some(bridge),
                Err(why) => {
                    tracing::warn!(server = %server.name, "an MCP server is left out: {why}");
                    None
                }
            },
        })
        .collect()
}

/// The server `name` at `url` as a command: this node's own `pill-node
/// mcp-http`, which carries it over stdio ([`crate::mcp_http`]). The address
/// is in the environment, never the arguments: it may hold a key, and `ps`
/// shows any process's arguments to every local user.
fn bridged(name: String, url: String) -> Result<crate::engine::ToolServer, String> {
    crate::mcp_http::parse_url(&url)?;
    let exe = std::env::current_exe().map_err(|err| format!("it is reached at an address, and this node's own program cannot be found ({err})"))?;
    Ok(crate::engine::ToolServer {
        name,
        command: exe.to_string_lossy().into_owned(),
        args: vec![crate::mcp_http::ARG.to_owned()],
        env: BTreeMap::from([(crate::mcp_http::URL_VAR.to_owned(), url)]),
        ..Default::default()
    })
}

/// A server's name as Claude Code spells it in its tools' names (each
/// character but a letter, a digit, `_` and `-` as `_`), in lower case.
pub(crate) fn claude_name(name: &str) -> String {
    name.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// A server name every harness takes as one key: `[A-Za-z0-9_-]`, never
/// empty (a `.` would be a key inside a key in a dotted config override).
fn plain_server_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The node's servers that are on and named for `project`, for one run of
/// one of its threads: never for a thread outside it, nor outside any.
///
/// `taken`: the names of the servers the run has already (in any case). A
/// harness keys its servers by name, the last one winning, so one of those
/// names, of a server every thread has, or of the run's own (`pill`,
/// `zeron`) is left out and warned of, and so is one whose name is not
/// plain ([`plain_server_name`]). One reached at an address is given as this
/// node's own `pill-node mcp-http` (the address in its environment,
/// [`crate::mcp_http::URL_VAR`]), which carries it over stdio
/// ([`crate::mcp_http`]), to a harness that speaks HTTP MCP itself too: the
/// address may hold a key, which the relay never says in an error where a
/// harness may, and the relay follows the redirects a harness may refuse.
/// One whose address cannot be read is left out.
pub fn project_tool_servers(settings: &Settings, project: Option<&ProjectId>, taken: &BTreeSet<String>) -> Vec<crate::engine::ToolServer> {
    let mut taken: BTreeSet<String> = taken.iter().map(|name| name.to_ascii_lowercase()).collect();
    taken.extend(RESERVED_SERVER_NAMES.iter().map(|name| (*name).to_owned()));
    taken.extend(settings.mcp_servers.iter().filter(|server| server.on && server.global()).map(|server| server.name.to_ascii_lowercase()));
    let mut out = Vec::new();
    for server in settings.mcp_servers.iter().filter(|server| server.on && server.scoped_to(project)) {
        if !plain_server_name(&server.name) {
            tracing::warn!(server = %server.name, "a project's MCP server is named with more than letters, digits, `_` and `-`: left out");
            continue;
        }
        if pill_proto::cua::computer_use_name(&server.name) {
            tracing::warn!(server = %server.name, "a project's MCP server is named as computer use is: left out");
            continue;
        }
        if !taken.insert(server.name.to_ascii_lowercase()) {
            tracing::warn!(server = %server.name, "a project's MCP server has the name of one the run already has: left out");
            continue;
        }
        match parse_target(&server.target) {
            Ok(Target::Command { command, args }) => out.push(crate::engine::ToolServer { name: server.name.clone(), command, args, env: BTreeMap::new(), ..Default::default() }),
            Ok(Target::Address(url)) => match bridged(server.name.clone(), url) {
                Ok(bridge) => out.push(bridge),
                Err(why) => tracing::warn!(server = %server.name, "a project's MCP server is left out: {why}"),
            },
            Err(why) => tracing::warn!(server = %server.name, "a project's MCP server is left out: {why}"),
        }
    }
    out
}

fn fill(shape: &Value, name: &str, command: Option<&str>, args: &[String], url: Option<&str>) -> Value {
    match shape {
        Value::String(text) if text == "{args}" => json!(args),
        Value::String(text) if text == "{command_line}" => {
            Value::Array(command.into_iter().map(str::to_owned).chain(args.iter().cloned()).map(Value::String).collect())
        }
        Value::String(text) => Value::String(
            text.replace("{name}", name).replace("{command}", command.unwrap_or_default()).replace("{url}", url.unwrap_or_default()),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|item| fill(item, name, command, args, url)).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), fill(value, name, command, args, url))).collect()),
        other => other.clone(),
    }
}

/// The node's servers in one harness's shape, by name. One by address is
/// left out where the harness takes none.
pub fn shaped(file: &McpFile, targets: &[(String, Target)]) -> Map<String, Value> {
    let mut servers = Map::new();
    for (name, target) in targets {
        let server = match target {
            Target::Command { command, args } => Some(fill(&file.stdio, name, Some(command), args, None)),
            Target::Address(url) => file.http.as_ref().map(|shape| fill(shape, name, None, &[], Some(url))),
        };
        match server {
            Some(server) => {
                servers.insert(name.clone(), server);
            }
            None => tracing::warn!(server = %name, file = %file.path, "this harness takes no MCP server by address"),
        }
    }
    servers
}

/// [`shaped`] for `harness`, each server that is a command told apart from
/// what a turn starts by its environment ([`crate::process::TOOL_SERVER`]),
/// where the harness's file says one under a name known here.
pub fn shaped_for(harness: &str, file: &McpFile, targets: &[(String, Target)]) -> Map<String, Value> {
    let mut servers = shaped(file, targets);
    let key = match pill_proto::api::harness_id(harness).as_str() {
        "antigravity" | "codex" | "codex-security" | "pi" => "env",
        "opencode" => "environment",
        _ => return servers,
    };
    for (name, _) in targets.iter().filter(|(_, target)| matches!(target, Target::Command { .. })) {
        if let Some(Value::Object(server)) = servers.get_mut(name)
            && let Value::Object(env) = server.entry(key).or_insert_with(|| json!({}))
        {
            env.insert(crate::process::TOOL_SERVER.to_owned(), json!("1"));
        }
    }
    servers
}

/// The command lines of the node's MCP servers that are on, every thread's
/// and a project's, each as its words: what a harness starts one by.
pub fn command_lines(settings: &Settings) -> Vec<Vec<String>> {
    let on = settings.mcp_servers.iter().filter(|server| server.on);
    on.filter_map(|server| match parse_target(&server.target) {
        Ok(Target::Command { command, args }) => Some(std::iter::once(command).chain(args).collect()),
        _ => None,
    })
    .collect()
}

/// `text` with `servers` under the file's key: each name in `owned` (what
/// was written last time) is taken out first. Each of the file's `defaults`
/// not at its top yet is put there; everything else is left as it is. Where
/// nothing changes, `text` comes back as it was. What is warned
/// of is kept by the file's path as the settings name it: where the file
/// really is is known, [`merge_written`] with it is what keeps it apart from
/// another harness's file named the same.
pub fn merge(file: &McpFile, text: &str, servers: &Map<String, Value>, owned: &BTreeSet<String>) -> Result<String, String> {
    merge_written(file, text, servers, owned, &file.path).map(|(text, _)| text)
}

/// [`merge`], and the names of the servers it wrote. A name already in the
/// file and not in `owned` is the member's own: it is left as it is, and
/// the node's server of that name is not written, warned of once while it
/// stays there ([`warn_servers_not_ours`], by `place`: where the file is).
pub fn merge_written(
    file: &McpFile,
    text: &str,
    servers: &Map<String, Value>,
    owned: &BTreeSet<String>,
    place: &str,
) -> Result<(String, BTreeSet<String>), String> {
    let path: Vec<&str> = file.at.split('.').filter(|part| !part.is_empty()).collect();
    if path.is_empty() {
        return Err(format!("{}: no key is named for the MCP servers", file.path));
    }
    let mut taken = BTreeSet::new();
    let merged = if servers.is_empty() && owned.is_empty() {
        // No server to write: a file already there still gets the defaults it
        // is missing, and nothing else. One not there, or empty, stays so; one
        // that cannot be read is the harness's to complain of, left as it is.
        let healed = if file.defaults.is_empty() || text.trim().is_empty() {
            None
        } else {
            match file.format.as_str() {
                "json" => heal_json(text, &file.defaults),
                "toml" => heal_toml(text, &file.defaults),
                _ => None,
            }
        };
        (healed.unwrap_or_else(|| text.to_owned()), BTreeSet::new())
    } else {
        match file.format.as_str() {
            "json" => merge_json(text, &file.defaults, &path, servers, owned, &mut taken)?,
            "toml" => merge_toml(text, &file.defaults, &path, servers, owned, &mut taken)?,
            other => return Err(format!("{}: {other} is not a format MCP servers are written in", file.path)),
        }
    };
    warn_servers_not_ours(place, &taken);
    Ok(merged)
}

/// Warn that the node's MCP servers named `taken` are already in the file
/// at `place`, not the node's, and left alone: once while each stays there,
/// never on every turn (#2876 Note 5), as [`warn_not_ours`] does for
/// skills. What was warned of about a name no longer taken there (the
/// node's now, gone, or no longer one of the node's) is over: warned of
/// again should it come back.
fn warn_servers_not_ours(place: &str, taken: &BTreeSet<String>) {
    let prefix = format!("mcp not ours:{place}\0");
    let mut anew = Vec::new();
    {
        let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let over: Vec<String> = warned
            .range(prefix.clone()..)
            .map(|(about, _)| about)
            .take_while(|about| about.starts_with(&prefix))
            .filter(|about| !taken.contains(&about[prefix.len()..]))
            .cloned()
            .collect();
        for about in over {
            warned.remove(&about);
        }
        for name in taken {
            if warned.insert(format!("{prefix}{name}"), String::new()).is_none() {
                anew.push(name);
            }
        }
    }
    for name in anew {
        #[cfg(test)]
        tests::MCP_NOT_OURS_WARNED.with(|count| count.set(count.get() + 1));
        tracing::warn!(server = %name, file = %place, "an MCP server of that name is already there, not the node's: left alone");
    }
}

/// Put each of `defaults` not at the top of `doc` there; whether one was.
/// Where the top is not an object, nothing is put.
fn json_defaults(doc: &mut Value, defaults: &BTreeMap<String, Value>) -> bool {
    let Value::Object(top) = doc else { return false };
    let mut added = false;
    for (key, value) in defaults {
        if !top.contains_key(key) {
            top.insert(key.clone(), value.clone());
            added = true;
        }
    }
    added
}

/// `text` with the `defaults` it is missing, where any is: else, or where it
/// is not a JSON object, none.
fn heal_json(text: &str, defaults: &BTreeMap<String, Value>) -> Option<String> {
    let mut doc: Value = serde_json::from_str(text).ok()?;
    if !json_defaults(&mut doc, defaults) {
        return None;
    }
    serde_json::to_string_pretty(&doc).ok().map(|out| out + "\n")
}

fn merge_json(
    text: &str,
    defaults: &BTreeMap<String, Value>,
    path: &[&str],
    servers: &Map<String, Value>,
    owned: &BTreeSet<String>,
    taken: &mut BTreeSet<String>,
) -> Result<(String, BTreeSet<String>), String> {
    let mut doc: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|err| format!("not JSON: {err}"))? };
    let defaults_added = json_defaults(&mut doc, defaults);
    let mut at = &mut doc;
    for key in path {
        let Value::Object(map) = at else { return Err(format!("{key} is not inside an object")) };
        at = map.entry((*key).to_owned()).or_insert_with(|| json!({}));
    }
    let Value::Object(table) = at else { return Err(format!("{} is not an object", path.join("."))) };
    let before = table.clone();
    for name in owned {
        table.remove(name);
    }
    let mut written = BTreeSet::new();
    for (name, server) in servers {
        if table.contains_key(name) {
            taken.insert(name.clone());
            continue;
        }
        table.insert(name.clone(), server.clone());
        written.insert(name.clone());
    }
    if *table == before && !defaults_added {
        return Ok((text.to_owned(), written));
    }
    let out = serde_json::to_string_pretty(&doc).map(|out| out + "\n").map_err(|err| err.to_string())?;
    Ok((out, written))
}

fn toml_value(value: &Value) -> Option<toml_edit::Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(on) => (*on).into(),
        Value::Number(number) => match number.as_i64() {
            Some(whole) => whole.into(),
            None => number.as_f64()?.into(),
        },
        Value::String(text) => text.as_str().into(),
        Value::Array(items) => toml_edit::Value::Array(items.iter().filter_map(toml_value).collect()),
        Value::Object(map) => {
            let mut table = toml_edit::InlineTable::new();
            for (key, value) in map {
                if let Some(value) = toml_value(value) {
                    table.insert(key, value);
                }
            }
            toml_edit::Value::InlineTable(table)
        }
    })
}

fn toml_table(map: &Map<String, Value>) -> toml_edit::Table {
    let mut table = toml_edit::Table::new();
    for (key, value) in map {
        if let Some(value) = toml_value(value) {
            table.insert(key, toml_edit::Item::Value(value));
        }
    }
    table
}

/// Put each of `defaults` not at the top of `doc` there. One TOML cannot
/// hold (a null) is left out.
fn toml_defaults(doc: &mut toml_edit::DocumentMut, defaults: &BTreeMap<String, Value>) {
    for (key, value) in defaults {
        if !doc.contains_key(key)
            && let Some(value) = toml_value(value)
        {
            doc.insert(key, toml_edit::Item::Value(value));
        }
    }
}

/// `text` with the `defaults` it is missing, where any is: else, or where it
/// is not TOML, none.
fn heal_toml(text: &str, defaults: &BTreeMap<String, Value>) -> Option<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().ok()?;
    let before = doc.to_string();
    toml_defaults(&mut doc, defaults);
    let after = doc.to_string();
    (after != before).then_some(after)
}

fn merge_toml(
    text: &str,
    defaults: &BTreeMap<String, Value>,
    path: &[&str],
    servers: &Map<String, Value>,
    owned: &BTreeSet<String>,
    taken: &mut BTreeSet<String>,
) -> Result<(String, BTreeSet<String>), String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("not TOML: {err}"))?;
    // A table's own text leaves out the tables in it: the whole is compared.
    let before = doc.to_string();
    toml_defaults(&mut doc, defaults);
    let mut at = doc.as_table_mut();
    for key in path {
        let item = at.entry(key).or_insert_with(|| {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            toml_edit::Item::Table(table)
        });
        at = item.as_table_mut().ok_or_else(|| format!("{key} is not a table"))?;
    }
    for name in owned {
        at.remove(name);
    }
    let mut written = BTreeSet::new();
    for (name, server) in servers {
        let table = match server {
            Value::Object(map) => toml_table(map),
            _ => return Err(format!("the MCP server {name} is not shaped as a table")),
        };
        if at.contains_key(name) {
            taken.insert(name.clone());
            continue;
        }
        at.insert(name, toml_edit::Item::Table(table));
        written.insert(name.clone());
    }
    let after = doc.to_string();
    Ok((if after == before { text.to_owned() } else { after }, written))
}

// ----------------------------------------------------------------- on disk

/// The variable that names the person's own home folder. The node only
/// ever reads there (past sessions, a skill's folder); a hub that starts the
/// node sets it, so a test can point it at a fixture.
pub const REAL_HOME: &str = "PILL_NODE_REAL_HOME";
/// Each harness's own folder, in the node's: `homes/<harness>`.
pub const HOMES: &str = "homes";
/// The node's skills, one entry each: a link to a folder on the node, or a
/// clone.
pub const SKILLS: &str = "skills";
/// Where a clone is made before it is in place.
const SKILLS_PARTIAL: &str = ".skills-partial";

/// The person's own home folder: [`REAL_HOME`], else `HOME`, else on
/// Windows, which sets no `HOME`, `USERPROFILE`.
pub fn real_home() -> PathBuf {
    test_real_home()
        .map(PathBuf::into_os_string)
        .or_else(|| std::env::var_os(REAL_HOME))
        .filter(|home| !home.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|home| !home.is_empty()))
        .or_else(|| if cfg!(windows) { std::env::var_os("USERPROFILE").filter(|home| !home.is_empty()) } else { None })
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(test)]
thread_local! {
    /// A unit test's own person's home ([`real_home`]), on its thread
    /// alone: never the process's environment, which `cargo test` shares
    /// between the tests it runs at once.
    pub static TEST_REAL_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn test_real_home() -> Option<PathBuf> {
    TEST_REAL_HOME.with(|home| home.borrow().clone())
}

#[cfg(not(test))]
fn test_real_home() -> Option<PathBuf> {
    None
}

/// Where the node writes and where it reads.
///
/// Everything a harness is given is written in the node's folder, under
/// `{home}` (`<data>/homes/<harness>`) or `{data}`. `~/` is the person's own
/// home folder, and is only ever read: past sessions and a skill's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// The node's folder, whole.
    pub data: PathBuf,
    /// The person's home folder ([`real_home`]).
    pub real_home: PathBuf,
}

impl Paths {
    pub fn new(data: &Path) -> Paths {
        Paths::with_home(data, real_home())
    }

    pub fn with_home(data: &Path, real_home: PathBuf) -> Paths {
        let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
        let data = lexical(&data).unwrap_or(data);
        Paths { data, real_home }
    }

    /// The folder every harness's home is in.
    pub fn homes(&self) -> PathBuf {
        self.data.join(HOMES)
    }

    /// One harness's own folder. A name that is not one folder's is refused:
    /// it could reach out of `homes/`.
    pub fn harness_home(&self, harness: &str) -> Result<PathBuf, String> {
        if !plain_name(harness) || harness.trim() != harness {
            return Err(format!("{harness:?} is not a harness's name a folder can have"));
        }
        Ok(self.homes().join(harness))
    }

    /// Where a path of a harness's settings is written: `{home}` and
    /// `{data}` filled in. Only a place in the harnesses' homes inside the
    /// node's folder (`<data>/homes/…`) is given back: `~/`, a path with `..`
    /// in it, one that is not whole, one that reaches out of the node's
    /// folder (through a link, too), and one elsewhere in the node's folder
    /// (its own files: its store, its record, its skills, the engine's) are
    /// refused.
    pub fn write_target(&self, harness: &str, path: &str) -> Result<PathBuf, String> {
        let said = path.trim();
        if said.starts_with('~') {
            return Err(format!("{said}: a harness's file is written only in the node's folder ({{home}}/…), never in the home folder"));
        }
        let home = self.harness_home(harness)?;
        let filled = said.replace("{home}", &home.to_string_lossy()).replace("{data}", &self.data.to_string_lossy());
        let filled = PathBuf::from(filled);
        if !filled.is_absolute() {
            return Err(format!("{said}: not a whole path; a harness's file is written at {{home}}/…"));
        }
        if filled.components().any(|part| matches!(part, std::path::Component::ParentDir)) {
            return Err(format!("{said}: a harness's file may not name `..`"));
        }
        let normal = lexical(&filled).ok_or_else(|| format!("{said}: cannot be read as a path"))?;
        self.inside(&normal)?;
        if !normal.starts_with(self.homes()) || normal == self.homes() {
            return Err(format!("{said}: the node's own files are not a harness's; a harness's file is written in its home ({{home}}/…)"));
        }
        Ok(normal)
    }

    /// Where a path that is only read is: `~/` in the person's home.
    pub fn read_source(&self, path: &str) -> Result<PathBuf, String> {
        let said = path.trim();
        let rest = if said == "~" { Some("") } else { said.strip_prefix("~/") };
        match rest {
            Some(_) if self.real_home.as_os_str().is_empty() => Err(format!("{said}: this node has no home folder to read from")),
            Some("") => Ok(self.real_home.clone()),
            Some(rest) => Ok(self.real_home.join(rest)),
            None if Path::new(said).is_absolute() => Ok(PathBuf::from(said)),
            None => Err(format!("{said}: neither in the home folder (~/) nor a whole path")),
        }
    }

    /// That `path` is in the node's folder, as written and where it really
    /// is: a link on the way out of it is refused.
    pub fn inside(&self, path: &Path) -> Result<(), String> {
        if !path.starts_with(&self.data) {
            return Err(format!("{}: outside the node's folder {}; a harness's file is written only there", path.display(), self.data.display()));
        }
        let real = really(path)?;
        let data = really(&self.data)?;
        if !real.starts_with(&data) {
            return Err(format!("{} leads to {}, outside the node's folder", path.display(), real.display()));
        }
        Ok(())
    }
}

/// `path` with `.` taken out. `None` where `..` would climb above its root.
fn lexical(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other),
        }
    }
    Some(out)
}

/// Where `path` really is: the part of it that is there resolved, links
/// and all, and the rest as written. A link to nowhere on the way is
/// refused: what was made through it would land wherever it leads.
fn really(path: &Path) -> Result<PathBuf, String> {
    really_by(path, cfg!(windows), |at| std::fs::canonicalize(at))
}

/// Whether `real` is where NTFS says a file is that was replaced or deleted
/// while it was open to be looked at: an entry of `$Extend\$Deleted`, a
/// folder of NTFS's own at the top of each volume. It is no longer what its
/// name leads to.
///
/// Matched at any depth, not at a drive's top alone: a volume mounted in a
/// folder has its top there. So what really is in a folder of these two
/// names is taken for gone too: refused, never written elsewhere.
fn gone_meanwhile(real: &Path) -> bool {
    let parts: Vec<&OsStr> = real.components().map(|part| part.as_os_str()).collect();
    parts.windows(3).any(|at| at[0].eq_ignore_ascii_case("$Extend") && at[1].eq_ignore_ascii_case("$Deleted"))
}

/// [`really`], each name resolved by `resolve` ([`std::fs::canonicalize`]),
/// whose answer may be [`gone_meanwhile`] on `windows` alone.
fn really_by(path: &Path, windows: bool, mut resolve: impl FnMut(&Path) -> std::io::Result<PathBuf>) -> Result<PathBuf, String> {
    // Looks again at a name that came between the two looks below, or whose
    // file another write replaced during the first.
    const LOOKS: usize = 8;
    let mut missing = Vec::new();
    let mut at = path.to_path_buf();
    let mut looks = 0;
    loop {
        match resolve(&at) {
            Ok(real) if windows && gone_meanwhile(&real) => {
                if looks == LOOKS {
                    return Err(format!("{} was replaced each time it was looked at", at.display()));
                }
                looks += 1;
            }
            Ok(mut real) => {
                for part in missing.iter().rev() {
                    real.push(part);
                }
                return Ok(real);
            }
            Err(err) if at.symlink_metadata().is_ok() => {
                // Not a link: something was put there (another write's
                // file moved into place, say) after canonicalize missed it.
                let link = at.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink());
                if link {
                    return Err(format!("{} is a link that leads nowhere", at.display()));
                }
                if looks == LOOKS {
                    return Err(format!("{} could not be looked at: {err}", at.display()));
                }
                looks += 1;
            }
            Err(_) => match (at.file_name().map(ToOwned::to_owned), at.parent().map(Path::to_path_buf)) {
                (Some(name), Some(parent)) => {
                    missing.push(name);
                    at = parent;
                }
                _ => return Ok(path.to_path_buf()),
            },
        }
    }
}

/// Write `body` to `path` whole: beside it first and moved into place, so a
/// harness starting at the same moment never reads half a file. A file that
/// is a link is written where it leads, and keeps its permissions; but only
/// in `within` (the node's folder): a link, or a folder on the way, that
/// leads out of it is refused, and nothing is written.
pub fn write_whole(within: &Path, path: &Path, body: &str) -> Result<(), String> {
    let within = really(within)?;
    let out = |at: &Path| format!("{}: leads out of the node's folder ({}); not written", path.display(), at.display());
    if let Some(dir) = path.parent() {
        let real = really(dir)?;
        if !real.starts_with(&within) {
            return Err(out(&real));
        }
        std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    // Where it is written: where the link leads, when it is one.
    let target = really(path)?;
    if !target.starts_with(&within) {
        return Err(out(&target));
    }
    // Any caller to come: whatever it writes is in the node's folder.
    debug_assert!(
        target.parent().and_then(|dir| std::fs::canonicalize(dir).ok()).is_some_and(|dir| dir.starts_with(&within)),
        "write_whole would write {} outside {}",
        target.display(),
        within.display()
    );
    // A name of this write's own beside it: two writes at once never share
    // one, and one that is there (a link, say) is never written through.
    let beside = beside(&target);
    let dir = really(beside.parent().unwrap_or(&target))?;
    if !dir.starts_with(&within) {
        return Err(out(&dir));
    }
    write_beside(&beside, &target, body)
}

/// What the node wrote for the harnesses, kept in its folder.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Record {
    /// By `mcp:<path>` and `skills:<path>`, whole paths in the node's
    /// folder: the names the node wrote there.
    #[serde(default)]
    written: BTreeMap<String, BTreeSet<String>>,
    /// The entries of `skills/` the node made, by name: where each comes from.
    #[serde(default)]
    skills: BTreeMap<String, String>,
    /// By the folder of a project's skills in a working folder (where both
    /// really are): the copies the node made there, by name, each by its
    /// folder's [`CopyId`]. A copy is the node's only in the folder it was
    /// made in: one carried into another worktree, or checked out there, is
    /// the member's ([`put_project_skills`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    copies: BTreeMap<String, BTreeMap<String, CopyId>>,
    /// By name, for a skill from a folder on the node: that folder as it
    /// was when the member named it, where it really was and what it was. A
    /// copy is read from there alone, while it is still that folder
    /// ([`copy_root`]), never from wherever its path leads now.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    roots: BTreeMap<String, Pinned>,
    /// Skills from a folder whose folder could not be noted when the member
    /// named it: never copied, and never noted later from wherever the path
    /// leads then, until the member names it again (#1933 P1-1).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    roots_refused: BTreeSet<String>,
}

/// A skill's folder as it was when the member named it ([`Record::roots`]).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Pinned {
    /// Where it really was: no link on the way.
    path: String,
    id: CopyId,
}

/// Where a copy of a skill is read from: a folder where it really is,
/// opened from `/` a part at a time, never through a link
/// ([`at::open_root`]); with `id`, only while it is still that folder.
#[derive(Clone, Debug)]
struct SkillRoot {
    path: PathBuf,
    id: Option<CopyId>,
    /// The skill's name, to find the folder in `path` that holds its
    /// `SKILL.md` (`path` itself, `<name>/` or `skills/<name>/`, as
    /// [`skill_root`] does), from `path` held open and never through a link
    /// ([`skill_in`]). None: `path` is the skill's folder.
    find: Option<String>,
}

impl SkillRoot {
    /// The folder at `path` as it is now, pinned: where it really is, and
    /// what it is. Only when the member names it ([`source_of`]).
    fn pin(path: &Path) -> Result<SkillRoot, String> {
        let real = std::fs::canonicalize(path).map_err(io(path))?;
        let held = at::open_root(&real).map_err(io(&real))?;
        let id = at::fstat(&held).map_err(io(&real))?.id;
        Ok(SkillRoot { path: real, id: Some(id), find: None })
    }
}

/// Where in the folder held open as `held` the skill `name` is: the folder
/// itself, `<name>/` or `skills/<name>/`, whichever holds a `SKILL.md`, as
/// [`skill_root`] picks, but each opened from `held`, a part at a time,
/// never through a link: a link put there by what runs in a shared folder
/// leads nowhere (#1933 P1-1). None holds one: the folder itself.
fn skill_in(held: &Dir, name: &str) -> PathBuf {
    let candidates = [PathBuf::new(), PathBuf::from(name), Path::new("skills").join(name)];
    candidates
        .into_iter()
        .find(|relative| {
            at::open_under(held, relative, false)
                .and_then(|dir| at::stat(&dir, OsStr::new("SKILL.md")))
                .is_ok_and(|now| matches!(now.kind, at::Kind::File | at::Kind::Link))
        })
        .unwrap_or_default()
}

/// A folder the node copied a skill into, as the file system knows it: its
/// device and inode. A folder copied, moved in or checked out in its place
/// is another. One recorded is compared with [`same_copy`]; but a skill's
/// own folder, as the member named it ([`Pinned`]), whole.
type CopyId = [u64; 2];

/// Whether the folder that is `now` where the node made one is the one it
/// recorded. On Unix by its inode alone: the device number is the system's
/// for as long as the volume is mounted, and another after a restart (seen
/// on macOS for the internal disk and external ones alike), and a record
/// outlives those. Only for a folder found at the very path its record
/// names, in a folder of the node's own, whose mark is asked for too: a
/// folder anywhere else has to be compared whole. Windows' volume serial
/// stays as it is, so there both are compared.
fn same_copy(recorded: &CopyId, now: &CopyId) -> bool {
    if cfg!(unix) { recorded[1] == now[1] } else { recorded == now }
}

fn read_record(data: &Path) -> Record {
    std::fs::read_to_string(data.join(RECORD)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn keep_record(data: &Path, record: &Record) {
    let body = serde_json::to_string_pretty(record).unwrap_or_default();
    if std::fs::read_to_string(data.join(RECORD)).is_ok_and(|now| now == body) {
        return;
    }
    if let Err(why) = write_whole(data, &data.join(RECORD), &body) {
        tracing::warn!("what was written for the harnesses could not be kept: {why}");
    }
}

/// Put the node's MCP servers and skills where `harness` reads them, in its
/// own folder inside the node's.
///
/// `in_files` are the paths of the harness's own files the node writes from
/// its settings: the servers are merged into those as they are written
/// ([`merge`]), and only another file is merged into here. `creating`: a
/// file or folder that is not there yet may be made; else one whose folder
/// is not there is left for the harness's first run.
///
/// Nothing here stops a run: what cannot be written is warned of.
///
/// Claude Code and Muse Code are given their servers with each run instead
/// ([`every_threads_servers`]): Claude Code's state is only ever cleared of
/// them here, whatever its settings say, and a file of Muse Code's of those
/// the node wrote there before.
pub fn apply(settings: &Settings, harness: &HarnessSettings, in_files: &[String], paths: &Paths, creating: bool) {
    let claude = pill_proto::api::harness_id(&harness.harness) == "claude-code";
    if harness.tools.is_none() && !claude {
        return;
    }
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut record = read_record(&paths.data);
    let before = record.clone();
    if claude {
        if let Err(why) = crate::claude_state::clear(paths, &harness.harness) {
            tracing::warn!(harness = %harness.harness, "MCP servers and env not cleared from its state (.claude.json): {why}");
        }
        // What the node itself wrote there before went with the rest.
        if let Some(file) = harness.tools.as_ref().and_then(|tools| tools.mcp.as_ref())
            && let Ok(path) = paths.write_target(&harness.harness, &file.path)
        {
            record.written.remove(&format!("mcp:{}", path.display()));
        }
    } else if let Some(file) = harness.tools.as_ref().and_then(|tools| tools.mcp.as_ref()).filter(|file| !in_files.iter().any(|at| at.trim() == file.path.trim()))
        && let Err(why) = put_servers(settings, &harness.harness, file, paths, &mut record, creating)
    {
        tracing::warn!(harness = %harness.harness, file = %file.path, "MCP servers not written: {why}");
    }
    // The hub keeps the skills now (Slice 2): none of the node's own is
    // linked, copied or cloned for a harness again. What it linked before
    // stays until a run on a hub that gives turns their skills takes it
    // away ([`clear_legacy_skills`]); the hub's skills a turn is given are
    // laid out for it ([`put_hub_skills`]).
    prune_skills(settings, paths, &mut record);
    if record != before {
        keep_record(&paths.data, &record);
    }
}

/// Whether `harness` is given the node's MCP servers with each run and
/// starts none a file of its own names: Claude Code (`--strict-mcp-config`)
/// and Muse Code (`zeron_harness::muse`'s `own_servers`).
pub fn servers_given_by_run(harness: &str) -> bool {
    matches!(pill_proto::api::harness_id(harness).as_str(), "claude-code" | "muse")
}

fn put_servers(settings: &Settings, harness: &str, file: &McpFile, paths: &Paths, record: &mut Record, creating: bool) -> Result<(), String> {
    let servers = if servers_given_by_run(harness) { Map::new() } else { shaped_for(harness, file, &targets(settings)) };
    let path = paths.write_target(harness, &file.path)?;
    crate::settings::never_a_sign_in(&file.path, &path, paths)?;
    let place = path.display().to_string();
    let key = format!("mcp:{place}");
    let owned = record.written.get(&key).cloned().unwrap_or_default();
    if servers.is_empty() && owned.is_empty() {
        // None of the node's left for the file: what was warned of there is
        // over. A file already there may still be missing a default the
        // harness needs: it is given that, and is never made for it alone.
        let text = if file.defaults.is_empty() { None } else { std::fs::read_to_string(&path).ok() };
        let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
            warn_servers_not_ours(&place, &BTreeSet::new());
            return Ok(());
        };
        let (merged, _) = merge_written(file, &text, &servers, &owned, &place)?;
        if merged != text {
            write_whole(&paths.data, &path, &merged)?;
        }
        return Ok(());
    }
    if !creating && !path.exists() && !path.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let (merged, names) = merge_written(file, &text, &servers, &owned, &place)?;
    if merged != text {
        write_whole(&paths.data, &path, &merged)?;
    }
    if names.is_empty() {
        record.written.remove(&key);
    } else {
        record.written.insert(key, names);
    }
    Ok(())
}

/// A harness's MCP file that is already there given the top-level
/// `defaults` its settings name and it lacks (Muse's `schema_version: 1`,
/// without which Muse 1.4.28 reads none of its `settings.json` and its host
/// ends at once), before the harness runs outside a turn (its sign-in).
/// Only that: a file not there, empty, or not readable as its format is
/// never made or changed; its servers and every key already in it stay as
/// they are; `harness-tools.json` is never touched. Whether it was changed.
/// A path out of the harnesses' homes, one in the place of a harness's sign-in,
/// beneath it or above it ([`crate::settings::never_a_sign_in`]), or a file there that cannot be
/// read, is an error. Written as [`apply`] writes, one writer at a time in this
/// node; `pill-node sign-in`, a process of its own, may still race a run
/// the node starts meanwhile, which then writes the file whole again.
pub fn heal_mcp_defaults(table: &HarnessSettings, paths: &Paths) -> Result<bool, String> {
    let Some(file) = table.tools.as_ref().and_then(|tools| tools.mcp.as_ref()) else { return Ok(false) };
    if file.defaults.is_empty() {
        return Ok(false);
    }
    let path = paths.write_target(&table.harness, &file.path)?;
    crate::settings::never_a_sign_in(&file.path, &path, paths)?;
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    if text.trim().is_empty() {
        return Ok(false);
    }
    let healed = match file.format.as_str() {
        "json" => heal_json(&text, &file.defaults),
        "toml" => heal_toml(&text, &file.defaults),
        _ => None,
    };
    let Some(healed) = healed.filter(|healed| *healed != text) else { return Ok(false) };
    write_whole(&paths.data, &path, &healed)?;
    Ok(true)
}

/// What names a gateway at the top of Muse's `settings.json`.
const MUSE_GATEWAY: &str = "endpoint_transport";

/// Muse's `settings.json` at `file`, in the home of `harness`, rid of the
/// gateway it names ([`MUSE_GATEWAY`]), every other key kept: before Muse
/// runs there on its own account, which a gateway is never to be sent the
/// key of. One not there is not made, and one naming none is not written.
/// Whether it was changed. An error where it cannot be read or written, or is
/// no JSON object yet speaks of a gateway: Muse might read one there. Written
/// as [`heal_mcp_defaults`] writes.
pub(crate) fn drop_muse_gateway(harness: &str, file: &Path, paths: &Paths) -> Result<bool, String> {
    let path = paths.write_target(harness, &file.to_string_lossy())?;
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let Ok(Value::Object(mut top)) = serde_json::from_str(&text) else {
        return if text.contains(MUSE_GATEWAY) { Err(format!("{}: names a gateway ({MUSE_GATEWAY}), and is not JSON it can be taken out of", path.display())) } else { Ok(false) };
    };
    if top.remove(MUSE_GATEWAY).is_none() {
        return Ok(false);
    }
    let rid = serde_json::to_string_pretty(&top).map_err(|err| format!("{}: {err}", path.display()))?;
    write_whole(&paths.data, &path, &(rid + "\n"))?;
    Ok(true)
}

/// A skill's name is one folder's name.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

fn git_address(from: &str) -> bool {
    ["https://", "http://", "ssh://", "git@", "file://"].iter().any(|start| from.starts_with(start)) || from.ends_with(".git")
}

/// The folder in `root` that holds the skill: `root` itself, or
/// `<name>/` or `skills/<name>/` in it, whichever has a `SKILL.md`. One
/// inside `root` only where it really is: `<name>` or `skills` a link out of
/// it (a clone's own, which whoever wrote it decides) is never picked, and
/// that is warned of, so a harness's link to the skill never leads out of
/// its folder (B55 follow-up, N3). A link that stays inside `root` is
/// followed here, unlike [`skill_in`], which follows none. Links above
/// `root` are its own: it is compared where it really is.
fn skill_root(root: &Path, name: &str) -> PathBuf {
    if root.join("SKILL.md").is_file() {
        return root.to_path_buf();
    }
    let Ok(real_root) = std::fs::canonicalize(root) else { return root.to_path_buf() };
    for dir in [root.join(name), root.join("skills").join(name)] {
        if !dir.join("SKILL.md").is_file() {
            continue;
        }
        let about = format!("skill out of its folder:{}", dir.display());
        match std::fs::canonicalize(&dir) {
            Ok(real) if real.starts_with(&real_root) => {
                warned_over(&about);
                return dir;
            }
            Ok(real) => {
                if warn_anew(&about, real.display().to_string()) {
                    tracing::warn!(skill = %name, at = %dir.display(), leads_to = %real.display(), "a skill's folder leads out of the folder it comes from: not used");
                }
            }
            Err(_) => {}
        }
    }
    root.to_path_buf()
}

fn fetching() -> &'static Mutex<HashSet<PathBuf>> {
    static FETCHING: std::sync::OnceLock<Mutex<HashSet<PathBuf>>> = std::sync::OnceLock::new();
    FETCHING.get_or_init(Default::default)
}

/// Clone `from` to the skill's entry in the background, once at a time, and
/// note it as the node's. It is linked by a later write, once it is there.
fn fetch(from: &str, data: &Path, name: &str) {
    // Never on a command line, nor in the clone's `.git/config`: refused
    // before, in [`source_of`], and here whoever calls.
    if userinfo::has_userinfo(from) {
        tracing::warn!(skill = %name, from = %userinfo::redact_address(from), "a skill's git address has a user name, token or password in it: not fetched");
        return;
    }
    let into = data.join(SKILLS).join(name);
    if !fetching().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(into.clone()) {
        return;
    }
    let (from, data, name) = (from.to_owned(), data.to_path_buf(), name.to_owned());
    std::thread::spawn(move || {
        let partial = data.join(SKILLS_PARTIAL).join(&name);
        let _ = std::fs::remove_dir_all(&partial);
        let done = (|| -> Result<(), String> {
            if let Some(dir) = partial.parent() {
                std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
            }
            // No program is looked for in the clone: git's `git-lfs`, nor the
            // `ssh` named below.
            let mut clone = pill_git_confine::command();
            // Never a prompt for a password or a host key either, in the
            // background with no terminal: ssh is told so, unless git was
            // given its own ssh command, which this would win over.
            // (git is looked for before the spawn lock is taken.)
            let own_ssh = ["GIT_SSH_COMMAND", "GIT_SSH"].iter().any(|name| std::env::var_os(name).is_some()) || {
                let mut asked = pill_git_confine::command();
                asked.args(["config", "--get", "core.sshCommand"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
                crate::process::with_spawn_lock(|| asked.spawn()).and_then(std::process::Child::wait_with_output).is_ok_and(|said| said.status.success())
            };
            if !own_ssh {
                clone.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
            }
            clone
                .args(["clone", "--quiet", "--depth", "1", "--", &from])
                .arg(&partial)
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped());
            let mut child = crate::process::with_spawn_lock(|| clone.spawn())
                .map_err(|err| format!("git could not be run: {err}"))?;
            let started = Instant::now();
            loop {
                match child.try_wait().map_err(|err| err.to_string())? {
                    Some(status) if status.success() => break,
                    Some(_) => {
                        let mut said = String::new();
                        if let Some(mut err) = child.stderr.take() {
                            let _ = std::io::Read::read_to_string(&mut err, &mut said);
                        }
                        return Err(format!("git clone failed: {}", userinfo::redact(said.trim())));
                    }
                    None if started.elapsed() > CLONE_WAIT => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(format!("git clone took more than {}s", CLONE_WAIT.as_secs()));
                    }
                    None => std::thread::sleep(Duration::from_millis(100)),
                }
            }
            let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if into.symlink_metadata().is_ok() {
                return Err(format!("{} is there already", into.display()));
            }
            std::fs::create_dir_all(data.join(SKILLS)).map_err(|err| err.to_string())?;
            std::fs::rename(&partial, &into).map_err(|err| err.to_string())?;
            let mut record = read_record(&data);
            record.skills.insert(name.clone(), from.clone());
            keep_record(&data, &record);
            Ok(())
        })();
        if let Err(why) = done {
            let _ = std::fs::remove_dir_all(&partial);
            tracing::warn!(from = %userinfo::redact_address(&from), "a skill could not be fetched: {why}");
        }
        let _ = std::fs::remove_dir(data.join(SKILLS_PARTIAL));
        fetching().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&into);
    });
}

/// Take away the node's own entry of `skills/` (a link or a clone).
fn remove_entry(at: &Path) -> Result<(), String> {
    let meta = at.symlink_metadata().map_err(|err| format!("{}: {err}", at.display()))?;
    let done = if meta.is_dir() { std::fs::remove_dir_all(at) } else { std::fs::remove_file(at) };
    done.map_err(|err| format!("{}: {err}", at.display()))
}

/// A skill's entry of `skills/`, made where it is not there yet: a link to
/// its folder on the node, or a clone of its git address (in the background:
/// `None` until it is there). What a harness links to.
fn source_of(skill: &NodeSkill, paths: &Paths, record: &mut Record) -> Option<PathBuf> {
    let from = skill.from.trim();
    let name = skill.name.as_str();
    if from.is_empty() {
        tracing::warn!(skill = %name, "a skill names nowhere it comes from");
        return None;
    }
    let entry = paths.data.join(SKILLS).join(name);
    let ours = record.skills.get(name).map(String::as_str);
    let there = entry.symlink_metadata().ok();
    let not_ours = || warn_source_not_ours(name, &entry);
    // Gone, or the node's (taken away or kept below): what was warned of
    // about it is over, warned of again should one not the node's come back.
    if there.is_none() || ours.is_some() {
        warned_over(&source_not_ours_key(&entry));
    }
    if userinfo::has_userinfo(from) {
        refuse_userinfo(name, from, &paths.data, there.is_some() && ours.is_some(), record);
        return None;
    }
    warned_over(&userinfo_key(name));
    if git_address(from) {
        if ours == Some(from) && there.as_ref().is_some_and(|meta| meta.is_dir()) {
            return Some(skill_root(&entry, name));
        }
        match (&there, ours) {
            // Another address, or a link to a folder, before: it goes.
            (Some(_), Some(_)) => {
                if let Err(why) = remove_entry(&entry) {
                    tracing::warn!(skill = %name, "a skill's old entry could not be taken away: {why}");
                    return None;
                }
                record.skills.remove(name);
                record.roots.remove(name);
                record.roots_refused.remove(name);
            }
            (Some(_), None) => {
                not_ours();
                return None;
            }
            (None, _) => {}
        }
        fetch(from, &paths.data, name);
        return None;
    }
    if !(from.starts_with('/') || from.starts_with("~/")) {
        tracing::warn!(skill = %name, from = %userinfo::redact(from), "a skill comes from neither a folder on this node nor a git address");
        return None;
    }
    let dir = match paths.read_source(from) {
        Ok(dir) if dir.is_dir() => dir,
        _ => {
            tracing::warn!(skill = %name, from = %userinfo::redact(from), "a skill's folder is not on this node");
            return None;
        }
    };
    let root = skill_root(&dir, name);
    // The folder the member named, as it is when they name it (or, for an
    // entry made before, when first seen): copies are read from there
    // alone, never from wherever the path leads later (#1852 P2-2). Only
    // then: never when the entry is made again because the folder holding
    // `SKILL.md` moved, which what runs in a shared folder decides (#1933
    // P1-1). One that cannot be noted is refused until named again.
    let named = ours != Some(from);
    let note = |record: &mut Record| {
        if named {
            record.roots_refused.remove(name);
        } else if record.roots.contains_key(name) || record.roots_refused.contains(name) {
            return;
        }
        let pinned = SkillRoot::pin(&dir).and_then(|pinned| {
            let path = pinned.path.to_str().ok_or_else(|| format!("{}: not a path the record can keep", pinned.path.display()))?.to_owned();
            Ok(Pinned { path, id: pinned.id.unwrap_or_default() })
        });
        match pinned {
            Ok(pinned) => {
                record.roots.insert(name.to_owned(), pinned);
            }
            Err(why) => {
                record.roots.remove(name);
                record.roots_refused.insert(name.to_owned());
                tracing::warn!(skill = %name, "a skill's folder could not be noted: it is linked, never copied, until it is named again: {why}");
            }
        }
    };
    match &there {
        Some(meta) if meta.is_symlink() && std::fs::read_link(&entry).is_ok_and(|now| now == root) => {
            warned_over(&source_not_ours_key(&entry));
            note(record);
            record.skills.insert(name.to_owned(), from.to_owned());
            return Some(entry);
        }
        Some(_) if ours.is_none() => {
            not_ours();
            return None;
        }
        Some(_) => {
            if let Err(why) = remove_entry(&entry) {
                tracing::warn!(skill = %name, "a skill's old entry could not be taken away: {why}");
                return None;
            }
        }
        None => {}
    }
    let made = std::fs::create_dir_all(paths.data.join(SKILLS)).and_then(|()| sealed_root::make_link(&root, &entry));
    match made {
        Ok(()) => {
            note(record);
            record.skills.insert(name.to_owned(), from.to_owned());
            Some(entry)
        }
        Err(err) => {
            tracing::warn!(skill = %name, "a skill's entry could not be made: {err}");
            None
        }
    }
}

/// A skill whose git address has a user name, token or password in it
/// ([`userinfo::has_userinfo`]): never cloned, so the secret is never on a
/// `git clone` command line nor kept in a clone's `.git/config` (the hub
/// refuses such an address; this is for one it took before). The node's own
/// entry for it (`ours`), a clone made from it before, say, with the secret
/// in its `.git/config`, is taken away, and the record of where it came from
/// with it; and so is a clone of it begun and never finished
/// (`.skills-partial/<name>`, left by a node stopped while it cloned), when
/// none is being made now. Warned of once while it stays, the address said
/// without its user part.
fn refuse_userinfo(name: &str, from: &str, data: &Path, ours: bool, record: &mut Record) {
    let entry = data.join(SKILLS).join(name);
    {
        // Held while it is taken away: no fetch of it begins meanwhile.
        let busy = fetching().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let partial = data.join(SKILLS_PARTIAL).join(name);
        if !busy.contains(&entry) && partial.symlink_metadata().is_ok() {
            if let Err(why) = remove_entry(&partial) {
                tracing::warn!(skill = %name, "a skill's unfinished clone could not be taken away: {}", userinfo::redact(&why));
            }
            let _ = std::fs::remove_dir(data.join(SKILLS_PARTIAL));
        }
    }
    if ours {
        if let Err(why) = remove_entry(&entry) {
            tracing::warn!(skill = %name, "a skill's old entry could not be taken away: {}", userinfo::redact(&why));
        } else {
            record.skills.remove(name);
            record.roots.remove(name);
            record.roots_refused.remove(name);
        }
    } else if record.skills.get(name).is_some_and(|was| userinfo::has_userinfo(was)) {
        // No entry left, but the record still says where it came from.
        record.skills.remove(name);
    }
    let said = userinfo::redact_address(from);
    if warn_anew(&userinfo_key(name), said.clone()) {
        #[cfg(test)]
        tests::USERINFO_WARNED.with(|count| count.set(count.get() + 1));
        tracing::warn!(skill = %name, from = %said, "a skill's git address has a user name, token or password in it: not fetched; give it without them, and let git sign in with its credential helper, or use an SSH address");
    }
}

/// What [`refuse_userinfo`] is kept by in [`WARNED`].
fn userinfo_key(name: &str) -> String {
    format!("address with userinfo:{name}")
}

/// The node's entries of `skills/` for skills it has no more, and no
/// harness's folder links to: taken away.
fn prune_skills(settings: &Settings, paths: &Paths, record: &mut Record) {
    let on: BTreeSet<&str> = settings.skills.iter().filter(|skill| skill.on).map(|skill| skill.name.as_str()).collect();
    let linked: BTreeSet<String> = record.written.iter().filter(|(key, _)| key.starts_with("skills:")).flat_map(|(_, names)| names.iter().cloned()).collect();
    let gone: Vec<String> = record.skills.keys().filter(|name| !on.contains(name.as_str()) && !linked.contains(*name)).cloned().collect();
    for name in gone {
        // A name the record holds that is not one folder's (the record was
        // edited, say) is never followed out of `skills/`.
        if !plain_name(&name) {
            tracing::warn!(skill = %name, "a skill's name in the record is not one folder's: dropped");
            record.skills.remove(&name);
            record.roots.remove(&name);
            record.roots_refused.remove(&name);
            continue;
        }
        let entry = paths.data.join(SKILLS).join(&name);
        if entry.symlink_metadata().is_ok()
            && let Err(why) = remove_entry(&entry)
        {
            tracing::warn!(skill = %name, "a skill's entry could not be taken away: {why}");
            continue;
        }
        record.skills.remove(&name);
        record.roots.remove(&name);
        record.roots_refused.remove(&name);
    }
    // A skill from a folder named again is noted again.
    let skills = &record.skills;
    record.roots.retain(|name, _| skills.contains_key(name));
    record.roots_refused.retain(|name| skills.contains_key(name));
}

/// Where a copy of the skill `name` is read from, `source` being what
/// [`source_of`] gave for it. One from a folder on the node: that folder as
/// it was when the member named it ([`Record::roots`]), never where its
/// path leads now; a folder that may be shared into an Isolated VM may have
/// been swapped for a link to any of the node's since (#1852 P2-2). A clone
/// (in the node's own `skills/`): where its entry really is, then the rest
/// of the way as named, never through a link in the clone.
fn copy_root(name: &str, source: &Path, paths: &Paths, record: &Record) -> Result<SkillRoot, String> {
    let entry = paths.data.join(SKILLS).join(name);
    if entry.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
        let pinned = record.roots.get(name).ok_or_else(|| format!("{}: where its folder is was never noted; never copied", entry.display()))?;
        return Ok(SkillRoot { path: PathBuf::from(&pinned.path), id: Some(pinned.id), find: Some(name.to_owned()) });
    }
    if !source.starts_with(&entry) {
        return Err(format!("{}: not a skill's entry of the node's", source.display()));
    }
    let real = std::fs::canonicalize(&entry).map_err(io(&entry))?;
    Ok(SkillRoot { path: real, id: None, find: Some(name.to_owned()) })
}

// ------------------------------------------- a skill copied, not linked

/// Harnesses whose folder of skills holds a copy of each skill, not a link.
/// Antigravity resolves a path to where it really is before it checks it
/// against the folders it may read, so a link out of its home is refused
/// (B55). The list moves into the harness's settings once those are free to
/// change.
const SKILLS_COPIED_FOR: [&str; 1] = ["antigravity"];

fn copies_skills(harness: &str) -> bool {
    SKILLS_COPIED_FOR.contains(&harness)
}

/// The file in a copied skill's folder that says the node made it, and
/// from where. A skill the node still gives the harness is updated in a
/// folder with it, even when the record of it was lost; a folder without
/// it is never touched. A copy is taken away only for a name in the record:
/// one whose record was lost stays until its name is given again. Never
/// copied from a skill.
const COPIED_MARK: &str = ".pill-skill";
/// A skill copied has at most this many files and folders together (each
/// way a folder is reached through a link counts again), this many bytes in
/// all, and folders this deep: more is not copied at all.
const COPY_MAX_ENTRIES: usize = 4096;
/// The walk of a skill examines at most this many entries, every visit of
/// a folder counted, those left out too: a skill whose links make it read
/// more is not copied at all, and no listing is read past it.
const COPY_MAX_SEEN: usize = 4 * COPY_MAX_ENTRIES;
const COPY_MAX_BYTES: u64 = 64 << 20;
const COPY_MAX_DEPTH: usize = 32;

/// A mark is at most this long: one longer is no mark of the node's, and
/// is never read past this (B55 follow-up).
const MARK_MAX_BYTES: u64 = 4096;

/// That `at` is a folder (not a link) the node copied a skill into.
#[cfg(test)]
fn copied_here(at: &Path) -> bool {
    at.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        && at.join(COPIED_MARK).symlink_metadata().is_ok_and(|meta| meta.is_file() && meta.len() <= MARK_MAX_BYTES)
}

/// That `name` in the folder held open as `dir` is a folder (not a link)
/// the node copied a skill into: its mark a file of its own, within
/// [`MARK_MAX_BYTES`], looked at relative to `dir`, never through a link.
fn copied_in(dir: &Dir, name: &OsStr) -> bool {
    at::open_dir(dir, name).and_then(|copy| at::stat(&copy, OsStr::new(COPIED_MARK))).is_ok_and(|mark| mark.kind == at::Kind::File && mark.len <= MARK_MAX_BYTES)
}

/// What the mark says under the path a copy was made from: that it is a
/// copy, and that a copy changed where it is becomes the member's (Review
/// 2, M4). A mark without it was written before the node kept a record of
/// its copies ([`Record::copies`]).
const MARK_NOTE: &str = "# pill: a copy of the skill at the path above, updated before each run. \
To change the skill, change it there: a copy changed here becomes yours, and is never updated or taken away again.";

/// The mark of a copy of the skill at `source`: its path as it is, bytes
/// and all (never a lossy rendering of it, M5), then [`MARK_NOTE`].
fn mark_body(source: &Path) -> Vec<u8> {
    let mut body = source.as_os_str().as_encoded_bytes().to_vec();
    body.push(b'\n');
    body.extend_from_slice(MARK_NOTE.as_bytes());
    body.push(b'\n');
    debug_assert!(body.len() as u64 <= MARK_MAX_BYTES, "a mark longer than a mark may be: {} bytes", body.len());
    body
}

/// A copy's mark, as read.
#[derive(Debug)]
struct Mark {
    /// The path it names, its first line.
    from: OsString,
    /// Written with [`MARK_NOTE`]: a copy the node keeps a record of.
    current: bool,
    /// When the node last finished writing the copy, by the file system's
    /// own clock (the mark's own time changed, as the files' are read: no
    /// second clock to drift, #1852 Minor 3): a file in it changed since
    /// was changed by someone else. None for a mark from before, and for a
    /// copy the node was writing when it stopped ([`in_progress`]): nothing
    /// in it is anyone else's change.
    synced: Option<std::time::SystemTime>,
}

/// The time a mark is given while the node writes its copy, far ahead of
/// any real one: a copy whose writing was cut short (the node restarted, a
/// deploy) is never taken for one the member changed (#1852 P2-1). Its time
/// is set to now once the writing is done.
fn in_progress() -> std::time::SystemTime {
    // 2100-01-01.
    std::time::UNIX_EPOCH + Duration::from_secs(4_102_444_800)
}

/// Set the time of the mark in the copy held open as `copy`: a file of its
/// own alone, never a link, never waited on.
fn mark_time(copy: &Dir, time: std::time::SystemTime) -> std::io::Result<()> {
    if at::stat(copy, OsStr::new(COPIED_MARK))?.kind != at::Kind::File {
        return Err(std::io::Error::other("the mark is not a file"));
    }
    let mark = at::open_file(copy, OsStr::new(COPIED_MARK), at::OpenFile::write().nonblocking())?;
    if !mark.metadata()?.is_file() {
        return Err(std::io::Error::other("the mark is not a file"));
    }
    mark.set_modified(time)
}

/// What tools leave in a folder they run in: Python's compiled modules,
/// Finder's settings of a folder. Never a change of the member's in a copy
/// (#1852 P2-1), and taken away with anything else the skill has not.
fn left_by_tools(name: &OsStr, dir: bool) -> bool {
    let name = name.as_encoded_bytes();
    if dir {
        name == b"__pycache__"
    } else {
        name == b".DS_Store" || name.ends_with(b".pyc") || name.ends_with(b".pyo")
    }
}

/// That `from`, the path the mark of a copy named `name` in a working
/// folder names, is one of the node's own entries of `skills/` (`ours`, as
/// said and where it really is) of that same name: `<ours>/<name>`, or a
/// folder in it (a git skill's, [`skill_root`]). Absolute, never with `..`.
/// A copy whose mark names another entry (a member's `cp -R` of the node's
/// copy, say) or none of the node's is the member's: never taken away or
/// written over.
fn marks_ours(from: &OsStr, name: &OsStr, ours: &[&Path]) -> bool {
    let from = Path::new(from);
    from.is_absolute()
        && !from.components().any(|part| part == std::path::Component::ParentDir)
        && ours.iter().any(|ours| {
            from.strip_prefix(ours).ok().and_then(|rest| rest.components().next()).is_some_and(|first| first.as_os_str() == name)
        })
}

/// The mark in the copy held open as `copy`: a file of its own (never a
/// link, never waited on), at most [`MARK_MAX_BYTES`] of it read. One
/// longer is no mark (never one cut short and read as if whole).
fn read_mark(copy: &Dir) -> Option<Mark> {
    use std::io::Read;
    if at::stat(copy, OsStr::new(COPIED_MARK)).ok()?.kind != at::Kind::File {
        return None;
    }
    let file = at::open_file(copy, OsStr::new(COPIED_MARK), at::OpenFile::read().nonblocking()).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let now = at::fstat(&file).ok()?;
    if now.len > MARK_MAX_BYTES {
        return None;
    }
    let mut said = Vec::new();
    file.take(MARK_MAX_BYTES + 1).read_to_end(&mut said).ok()?;
    if said.len() as u64 > MARK_MAX_BYTES {
        return None;
    }
    let (from, rest) = match said.iter().position(|&byte| byte == b'\n') {
        Some(end) => (&said[..end], &said[end + 1..]),
        None => (&said[..], &[][..]),
    };
    let current = rest.strip_suffix(b"\n").unwrap_or(rest) == MARK_NOTE.as_bytes();
    let finished = now.modified.is_some_and(|modified| modified < in_progress());
    Some(Mark { from: sealed_root::name_from_bytes(from), current, synced: if current && finished { now.changed } else { None } })
}

/// Whether the copy held open as `copy` is no longer as the node left it: a
/// file in it written, or a folder moved in ([`Since`]), since its mark says
/// the node last finished writing it, or a link or anything else that is no
/// file or folder put in it since, what tools leave aside
/// ([`left_by_tools`]). A copy whose mark keeps no such time (one from
/// before, one cut short, not the node's) is never found changed. One that
/// cannot be looked through whole is. [`look_at_copy`] with no plan.
fn changed_in(copy: &Dir, mark: &Mark) -> bool {
    look_at_copy(copy, mark, None) == Look::Changed
}

/// What one look through a copy found ([`look_at_copy`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// Something in it written, moved in or linked since the node last
    /// finished writing it ([`changed_in`]).
    Changed,
    /// Not changed, and already what the plan holds, nothing else.
    Matches,
    /// Not changed, and not known to be what the plan holds.
    Differs,
}

/// One walk through the copy held open as `copy`, marked `mark`, answering
/// both whether it was changed where it is since the node last wrote it
/// ([`changed_in`]) and, given `plan`, whether it already holds what the
/// plan does and nothing else, as [`write_copy`] would leave it: each folder
/// of the plan a folder, each file a file of the same length, permissions
/// and time changed, and nothing the plan has not (a link, a stray, what
/// tools left). What the node never puts in a copy (a link, a pipe) is a
/// change when it came there since, or is older than the copy (in a folder
/// moved in); one swapped in while the node was writing, which stopped it
/// part way, is not: the next write takes it away and finishes the copy. Each entry is looked at once, by the same
/// `fstatat`, so an edit can never land between the two answers (B91
/// follow-up, M2). Only read, a folder at a time from the copy held open, never through a link;
/// a copy that cannot be looked through whole is changed when its mark
/// keeps a time, and never matches.
fn look_at_copy(copy: &Dir, mark: &Mark, plan: Option<&Plan>) -> Look {
    let pieces = plan.map(|plan| &plan.pieces);
    if mark.synced.is_none() && pieces.is_none() {
        return Look::Differs;
    }
    // What a copy that cannot be looked through whole is.
    let cut_short = if mark.synced.is_some() { Look::Changed } else { Look::Differs };
    let mut matches = pieces.is_some();
    // Entries looked at for a change (bounded as the walk of a skill is),
    // and those matched against the plan.
    let (mut seen, mut planned) = (0usize, 0usize);
    let since = mark.synced.map(|synced| Since::of(copy, synced));
    // Folders by where they are in the copy, opened as they are reached:
    // never more than one folder's way down held open at once, each with
    // what tells a change in it (`watch`). A folder
    // tools left ([`left_by_tools`]), planned all the same (a skill's own
    // `__pycache__`), is only matched, never looked through for a change.
    let mut folders = vec![(PathBuf::new(), since.as_ref())];
    while let Some((relative, watch)) = folders.pop() {
        if watch.is_none() && !matches {
            continue;
        }
        race_point(if watch.is_some() { "look: a folder" } else { "look: a folder only matched" });
        let listed = at::open_under(copy, &relative, false).and_then(|dir| at::names(&dir).map(|names| (dir, names)));
        let Ok((dir, names)) = listed else {
            if watch.is_some() {
                return cut_short;
            }
            // A folder only matched (a planned `__pycache__`, say) that
            // cannot be looked through: not what the plan holds, but the
            // folders still to look through for a change are looked
            // through all the same (#2314 Minor 1).
            if mark.synced.is_none() {
                return Look::Differs;
            }
            matches = false;
            continue;
        };
        for name in names {
            // Only matched, and no longer matching: nothing more to learn
            // in this folder.
            if watch.is_none() && !matches {
                break;
            }
            if watch.is_some() {
                seen += 1;
                if seen > COPY_MAX_SEEN {
                    return cut_short;
                }
            }
            let to = relative.join(&name);
            if to.as_os_str() == COPIED_MARK {
                continue;
            }
            let now = at::stat(&dir, &name);
            if matches && let Some(pieces) = pieces {
                planned += 1;
                matches = planned <= pieces.len()
                    && now.as_ref().is_ok_and(|now| match pieces.get(&to) {
                        Some(Piece::Dir) => now.kind == at::Kind::Dir,
                        Some(Piece::File { len, modified, mode, .. }) => {
                            now.kind == at::Kind::File && now.len == *len && now.mode == *mode && now.modified == Some(*modified)
                        }
                        None => false,
                    });
                // No change to look for: nothing more to learn.
                if !matches && mark.synced.is_none() {
                    return Look::Differs;
                }
            }
            let Some(since) = watch else {
                // Only matched: a folder of the plan is matched in turn.
                if matches && now.is_ok_and(|now| now.kind == at::Kind::Dir) {
                    folders.push((to, None));
                }
                continue;
            };
            // Gone since it was listed: nothing written there.
            let Ok(now) = now else { continue };
            if left_by_tools(&name, now.kind == at::Kind::Dir) {
                if matches && now.kind == at::Kind::Dir {
                    folders.push((to, None));
                }
                continue;
            }
            match now.kind {
                at::Kind::File if since.written_by_node(&now) => {}
                at::Kind::Dir if relative.components().count() < COPY_MAX_DEPTH && !since.moved_in(&now) => folders.push((to, watch)),
                at::Kind::File | at::Kind::Dir => return Look::Changed,
                // A link or anything else: the node puts none there. One from
                // while it was writing stopped it part way; any other, older
                // than the copy too, is the member's.
                _ if !since.written_by_node(&now) => return Look::Changed,
                _ => {}
            }
        }
    }
    if matches && pieces.is_some_and(|pieces| planned == pieces.len()) { Look::Matches } else { Look::Differs }
}

/// A copy of a skill the node made, found in a working folder.
#[derive(Debug)]
struct OurCopy {
    /// Changed there since the node last wrote it ([`changed_in`]): the
    /// member's from now on.
    changed: bool,
}

/// The folder `name` in `dir` as the node's own copy of its entry of
/// `skills/` of that name: a folder (not a link) whose mark names it
/// ([`marks_ours`]) and which is the very folder the node made there by
/// its record (`recorded`). With no record of one of that name there, a
/// copy whose mark is from before the record is the node's still (and
/// recorded from now on); one with a current mark is a copy brought from
/// elsewhere, the member's.
fn our_copy(dir: &Dir, name: &OsStr, ours: &[&Path], recorded: Option<&CopyId>) -> Option<OurCopy> {
    let copy = at::open_dir(dir, name).ok()?;
    let mark = read_mark(&copy).filter(|mark| marks_ours(&mark.from, name, ours))?;
    let id = at::fstat(&copy).ok()?.id;
    let ours = match recorded {
        Some(recorded) => same_copy(recorded, &id),
        None => !mark.current,
    };
    ours.then(|| OurCopy { changed: changed_in(&copy, &mark) })
}

/// The folder `name` in `dir`, when it is a copy marked as the node's copy
/// of its entry of that name: its [`CopyId`], to keep in the record.
fn marked_copy(dir: &Dir, name: &OsStr, ours: &[&Path]) -> Option<CopyId> {
    let copy = at::open_dir(dir, name).ok()?;
    read_mark(&copy).filter(|mark| marks_ours(&mark.from, name, ours))?;
    at::fstat(&copy).ok().map(|now| now.id)
}

/// That the copy `name` in the folder held open as `dir` (a harness's
/// home) was changed where it is since the node last wrote it
/// ([`changed_in`]).
fn copy_changed(dir: &Dir, name: &str) -> bool {
    let Ok(copy) = at::open_dir(dir, OsStr::new(name)) else { return false };
    read_mark(&copy).is_some_and(|mark| changed_in(&copy, &mark))
}


/// One thing of a skill to copy, by where it goes in the copy.
#[derive(Debug)]
enum Piece {
    Dir,
    /// A file, `from` where it really is in the skill's folder.
    File { from: PathBuf, len: u64, modified: std::time::SystemTime, mode: u32 },
}

/// What a copy of a skill holds, and the skill's folder held open: every
/// file of it is read relative to that, a part at a time, never through a
/// link. A skill's folder may be in a folder shared into an Isolated VM
/// (a project's checkout, say), where what runs may swap a folder or file
/// in it for a link at any moment: one put there since the walk is never
/// followed out of the skill (Review 2, Minor 4).
#[derive(Debug)]
struct Plan {
    /// The skill's folder, held open, and where it really is.
    root: Dir,
    path: PathBuf,
    pieces: BTreeMap<PathBuf, Piece>,
    /// The links of the skill left out of it.
    left_out: LeftOut,
}

impl Plan {
    /// The file `from` in the skill (where it really is in its folder),
    /// opened from the folder held open: only a file of its own, never
    /// waited on.
    fn open(&self, from: &Path) -> std::io::Result<std::fs::File> {
        let (Some(up), Some(name)) = (from.parent(), from.file_name()) else {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a file's place"));
        };
        let dir = at::open_under(&self.root, up, false)?;
        let file = at::open_file(&dir, name, at::OpenFile::read().nonblocking())?;
        if !file.metadata()?.is_file() {
            return Err(std::io::Error::other("not a file"));
        }
        Ok(file)
    }
}

/// What a copy of the skill at `source` holds: its folders and files, read
/// where they really are. A link inside the skill is copied as what it leads
/// to only while that stays inside the skill; one that leads out of it, or
/// nowhere, is left out (it could carry any file of the node's into the
/// harness's home). `.git` and anything but a file or folder are left out.
/// A skill over the bounds is refused whole. What is left out is counted by
/// why ([`Plan::left_out`]): warned of when the copy is written
/// ([`warn_left_out`]), or here when the skill cannot be copied at all.
fn plan_copy(root: &SkillRoot) -> Result<Plan, String> {
    let mut left_out = LeftOut::default();
    let planned = walk_skill(root, &mut left_out);
    match planned {
        Ok(mut plan) => {
            plan.left_out = left_out;
            Ok(plan)
        }
        Err(why) => {
            warn_left_out(&root.path, &left_out, true);
            Err(why)
        }
    }
}

/// Warn of the links of the skill at `skill` left out of its copy, counted
/// by why: once, and again only once what was left out changes, never on
/// every run (B91). `writing`: its copy is being written. A copy left as it
/// is warns only of a change since the node last saw the skill: on the
/// node's first look after a restart, what is left out is only noted.
fn warn_left_out(skill: &Path, left_out: &LeftOut, writing: bool) {
    let about = format!("left out:{}", skill.display());
    // Nothing left out is noted too (as nothing said): a link left out
    // after that is a change, warned of even when the copy is not written.
    if *left_out == LeftOut::default() {
        WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(about, String::new());
        return;
    }
    let said = format!("{left_out:?}");
    if !writing {
        let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if warned.insert(about.clone(), said.clone()).is_none_or(|before| before == said) {
            return;
        }
    } else if !warn_anew(&about, said) {
        return;
    }
    #[cfg(test)]
    tests::LEFT_OUT_WARNED.with(|count| count.set(count.get() + 1));
    tracing::warn!(
        skill = %skill.display(),
        nowhere = left_out.nowhere,
        out_of_it = left_out.out_of_it,
        into_git = left_out.into_git,
        back_up = left_out.back_up,
        "links in a skill left out of its copy: leading nowhere, out of it, into its .git, back up into it"
    );
}

/// What the node last warned of, by what it is about: said again only once
/// what it says changes, never on every run. Antigravity's skills are
/// synced before each of its turns, and a project's skills before each run
/// starts; a skill whose links are left out, or a copy that is the
/// member's, was warned of on every one (B91). Kept about:
/// - each skill's own folder whose links are left out ([`warn_left_out`]);
/// - each place in a harness's own home a skill is put
///   ([`put_skills`]: `changed:`, `not copied:`, `not ours:`
///   ([`warn_not_ours`]));
/// - each entry of the node's own `skills/` that is not the node's
///   ([`warn_source_not_ours`]);
/// - each of the node's MCP servers left out of a harness's file because a
///   server of that name there is not the node's ([`warn_servers_not_ours`]),
///   by where the file is, never by its path as the settings name it;
/// - each skill of a project by what is said of it, never by the working
///   folder it is in ([`warn_project`]): kept with the place last warned of,
///   so what is kept grows with the node's skills and harnesses, never with
///   its threads (B91 follow-up, M1).
static WARNED: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// That `said` about `about` is new: not what was last warned of it. Kept
/// as what was last warned of it.
fn warn_anew(about: &str, said: String) -> bool {
    let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if warned.get(about) == Some(&said) {
        return false;
    }
    warned.insert(about.to_owned(), said);
    true
}

/// What was warned of about `about` holds no more: warned of again should
/// it come back.
fn warned_over(about: &str) {
    WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(about);
}

/// Warn that what is at `link`, in a harness's own home, where the node
/// would put its skill `skill`, is not the node's, and left alone ([`put_skills`]):
/// once while it stays there, never on every Antigravity turn (#2314 Minor 2).
fn warn_not_ours(skill: &str, link: &Path) {
    if !warn_anew(&not_ours_key(link), String::new()) {
        return;
    }
    #[cfg(test)]
    tests::NOT_OURS_WARNED.with(|count| count.set(count.get() + 1));
    tracing::warn!(skill = %skill, link = %link.display(), "a skill of that name is already there, not the node's: left alone");
}

/// What [`warn_not_ours`] is kept by in [`WARNED`]: the place in a
/// harness's own home the node would put its skill.
fn not_ours_key(link: &Path) -> String {
    format!("not ours:{}", link.display())
}

/// Warn that the entry `entry` of the node's own `skills/`, where the node
/// would put its skill `skill`, is not the node's, and left alone
/// ([`source_of`]): once while it stays there, never on every [`apply`]
/// (#3884 Note 6). Kept by the entry: what is warned of is over once the
/// entry is gone or the node's ([`warned_over`] of [`source_not_ours_key`]).
fn warn_source_not_ours(skill: &str, entry: &Path) {
    if !warn_anew(&source_not_ours_key(entry), String::new()) {
        return;
    }
    #[cfg(test)]
    tests::SOURCE_NOT_OURS_WARNED.with(|count| count.set(count.get() + 1));
    tracing::warn!(skill = %skill, entry = %entry.display(), "a skill of that name is already in the node's skills, not the node's: left alone");
}

/// What [`warn_source_not_ours`] is kept by in [`WARNED`]: the entry of the
/// node's own `skills/`.
fn source_not_ours_key(entry: &Path) -> String {
    format!("source not ours:{}", entry.display())
}

/// What [`put_project_skills`] warns of about a project's skill.
/// `not owned` is about no one skill, but the folder they are not put in.
const PROJECT_WARNINGS: [&str; 6] = ["changed", "pruned changed", "not ours", "not copied", "not linked", "not owned"];

/// That `what` (one of [`PROJECT_WARNINGS`]) about the project's skill
/// `skill` at `place` in a working folder, saying `detail`, is new: not what
/// was last warned of it ([`WARNED`]). Kept by the skill and what is said,
/// with the place: the same skill in the same state in another thread's
/// folder is warned of too, once, and once again only when the two take
/// turns.
fn warn_project(what: &str, skill: &str, place: &Path, detail: &str) -> bool {
    debug_assert!(PROJECT_WARNINGS.contains(&what), "{what}");
    let anew = warn_anew(&format!("project {what}:{skill}"), format!("{}\0{detail}", place.display()));
    #[cfg(test)]
    if anew {
        tests::PROJECT_WARNED.with(|count| count.set(count.get() + 1));
    }
    anew
}

/// The project's skill `skill` at `place` is as it should be: what was
/// warned of about it there is over, warned of again should it come back.
/// What was last warned of about it elsewhere is kept.
fn project_warned_over(skill: &str, place: &Path) {
    let place = place.display().to_string();
    let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for what in PROJECT_WARNINGS {
        let about = format!("project {what}:{skill}");
        if warned.get(&about).is_some_and(|said| said.split('\0').next() == Some(place.as_str())) {
            warned.remove(&about);
        }
    }
}

/// The links a walk of a skill left out, by why.
#[derive(Debug, Default, PartialEq, Eq)]
struct LeftOut {
    nowhere: usize,
    out_of_it: usize,
    into_git: usize,
    back_up: usize,
}

/// What a link in a skill's folder leads to, where it really is in that
/// folder (`root`, held open as `held`), and what that is: never through a
/// link (one put there since the link was resolved fails), and None when
/// it is not there any more.
fn link_in_skill(held: &Dir, real: &Path) -> Option<at::Stat> {
    match (real.parent(), real.file_name()) {
        (Some(up), Some(name)) => at::stat(&at::open_under(held, up, false).ok()?, name).ok(),
        // The skill's folder itself.
        _ => at::fstat(held).ok(),
    }
}

fn walk_skill(skill: &SkillRoot, left_out: &mut LeftOut) -> Result<Plan, String> {
    // Where it really was, held open a part at a time from `/`, never
    // through a link, and never resolved again: a link put on the way since
    // (in place of the skill's folder itself, say) fails, as does another
    // folder put in its place.
    let named = &skill.path;
    let held = at::open_root(named).map_err(|err| {
        if sealed_root::is_link_or_not_dir(&err) {
            format!("{}: not a folder, or a link on the way to it: not copied", named.display())
        } else {
            format!("{}: {err}", named.display())
        }
    })?;
    if let Some(id) = skill.id {
        let now = at::fstat(&held).map_err(io(named))?;
        if now.id != id {
            return Err(format!(
                "{}: not the folder the skill was named from (put in its place since): not copied; name the skill again to copy what is there now",
                named.display()
            ));
        }
    }
    // The skill's own folder in it, found from it held open.
    let inside = skill.find.as_deref().map(|name| skill_in(&held, name)).unwrap_or_default();
    let held = at::open_under(&held, &inside, false).map_err(io(&named.join(&inside)))?;
    let root = named.join(&inside);
    let source = &root;
    let mut plan = BTreeMap::new();
    let mut bytes = 0u64;
    let mut seen = 0usize;
    // Each folder: where it really is in the skill's folder, where it goes,
    // and the folders it is in (where they really are), so a link back up
    // is never walked again.
    let mut stack: Vec<(PathBuf, PathBuf, Vec<PathBuf>)> = vec![(PathBuf::new(), PathBuf::new(), vec![PathBuf::new()])];
    while let Some((real_dir, relative, chain)) = stack.pop() {
        if chain.len() > COPY_MAX_DEPTH {
            return Err(format!("{}: folders deeper than {COPY_MAX_DEPTH}", source.display()));
        }
        let shown = root.join(&real_dir);
        let dir = at::open_under(&held, &real_dir, false).map_err(io(&shown))?;
        // Every entry counts as it is read, before anything is left out: a
        // folder past the bound is never read whole.
        let mut names = at::names(&dir).map_err(io(&shown))?;
        if seen.saturating_add(names.len()) > COPY_MAX_SEEN {
            return Err(format!("{}: more than {COPY_MAX_SEEN} entries to look at", source.display()));
        }
        seen += names.len();
        names.sort();
        for name in names {
            if name == ".git" || (relative.as_os_str().is_empty() && name == COPIED_MARK) {
                continue;
            }
            let to = relative.join(&name);
            let Ok(now) = at::stat(&dir, &name) else { continue };
            let (real, now) = if now.kind == at::Kind::Link {
                // Where it leads is looked up by its path, then reached
                // from the folder held open alone.
                let Ok(real) = std::fs::canonicalize(shown.join(&name)) else {
                    left_out.nowhere += 1;
                    continue;
                };
                let Ok(real) = real.strip_prefix(&root).map(Path::to_path_buf) else {
                    left_out.out_of_it += 1;
                    continue;
                };
                if real.components().any(|part| part.as_os_str() == ".git") {
                    left_out.into_git += 1;
                    continue;
                }
                let Some(now) = link_in_skill(&held, &real) else { continue };
                (real, now)
            } else {
                (real_dir.join(&name), now)
            };
            let (dir_here, file_here) = (now.kind == at::Kind::Dir, now.kind == at::Kind::File);
            if (dir_here || file_here) && plan.len() >= COPY_MAX_ENTRIES {
                return Err(format!("{}: more than {COPY_MAX_ENTRIES} files and folders", source.display()));
            }
            if dir_here {
                if chain.contains(&real) {
                    left_out.back_up += 1;
                    continue;
                }
                let mut deeper = chain.clone();
                deeper.push(real.clone());
                plan.insert(to.clone(), Piece::Dir);
                stack.push((real, to, deeper));
            } else if file_here {
                bytes = bytes.saturating_add(now.len);
                if bytes > COPY_MAX_BYTES {
                    return Err(format!("{}: more than {COPY_MAX_BYTES} bytes", source.display()));
                }
                let modified = now.modified.ok_or_else(|| format!("{}: no time it was changed", root.join(&real).display()))?;
                plan.insert(to, Piece::File { from: real, len: now.len, modified, mode: now.mode });
            }
        }
    }
    Ok(Plan { root: held, path: root, pieces: plan, left_out: LeftOut::default() })
}

/// An error of the file system, said with the path it was at.
fn io(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

// --------------------------------------- folders held open, not walked again

/// A point where something else writing in the same folder may act. In
/// tests a hook acts there ([`tests`]); otherwise nothing.
fn race_point(_point: &'static str) {
    #[cfg(test)]
    tests::RACE.with(|hook| {
        if let Some(hook) = hook.borrow_mut().as_mut() {
            hook(_point);
        }
    });
}

// File system calls relative to a folder held open: the sealed walker of
// `pill-platform` (`sealed_root::at`; on Unix the `*at` calls from a
// descriptor, on Windows `NtCreateFile` relative to a handle). A thread's
// working folder is shared, read and write, with what runs in it (an
// Isolated VM mounts it): a path in it may be a link by the next call, even
// one that was checked. So nothing there is walked again by path: each
// folder is opened a part at a time from one held open, never through a
// link, and every read, write and removal is relative to it (B55
// follow-up, Review 1 P1-1).
pub(crate) use pill_platform::sealed_root::at;

/// How deep a folder the node takes away may be.
pub(crate) const REMOVE_MAX_DEPTH: usize = 2 * COPY_MAX_DEPTH;

/// A name for a file being written in a folder, then moved onto its own:
/// no other write uses it, now or at the same moment.
fn new_name() -> OsString {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    OsString::from(format!(".pill-new.{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// Write `body` as `name` in `dir`, with permissions `mode`: made new
/// beside it, then moved onto it, never written through a link nor half
/// there.
pub(crate) fn write_at(dir: &Dir, name: &OsStr, body: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    let temp = new_name();
    let done = (|| {
        let mut file = at::open_file(dir, &temp, at::OpenFile::create_new(mode))?;
        file.write_all(body)?;
        sealed_root::set_mode(&file, mode)?;
        drop(file);
        at::rename(dir, &temp, name)
    })();
    if done.is_err() {
        let _ = at::remove_file(dir, &temp);
    }
    done
}

/// Write the skill's file `from` (where it really is in its folder, read
/// from `plan`'s folder held open) beside its place in `dir`, under a name
/// of its own ([`new_name`]): never written through a link, never seen as
/// the copy's own until [`Staged::commit`] moves it into place. Its time
/// changed is kept, so the next sync sees it unchanged; set-id bits are
/// not. Gives the name it is written under; nothing is left on an error.
fn stage_file(plan: &Plan, from: &Path, dir: &Dir, len: u64, modified: std::time::SystemTime, mode: u32) -> std::io::Result<OsString> {
    use std::io::Read;
    // Never waits on what was swapped in since it was planned (a FIFO,
    // say): only a file is copied, and no more of it than was planned.
    let source = plan.open(from)?;
    let temp = new_name();
    let done = (|| {
        let mut out = at::open_file(dir, &temp, at::OpenFile::create_new(0o600))?;
        let copied = std::io::copy(&mut source.take(len), &mut out)?;
        if copied != len {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "shorter than when it was looked at"));
        }
        sealed_root::set_mode(&out, mode)?;
        out.set_modified(modified)
    })();
    match done {
        Ok(()) => Ok(temp),
        Err(err) => {
            let _ = at::remove_file(dir, &temp);
            Err(err)
        }
    }
}

/// What a copy being brought up to date has written so far that is not
/// yet the copy's own: each file written beside its place, and each folder
/// made for one. Until it is committed ([`Staged::commit`]) the copy holds
/// what it held before, and all of it can be taken away again
/// ([`Staged::undo`]): a file of the skill that cannot be read part way
/// leaves no copy half one and half the other (B55 follow-up, M7). One
/// change only is made as it is written, and never undone: a file or link
/// in the place of a folder the plan adds is taken away for the folder (the
/// skill has it no more; the next sync puts the copy right).
#[derive(Default)]
struct Staged {
    /// By the folder in the copy it is in: the name it is written under,
    /// and its place. In the plan's order.
    files: Vec<(PathBuf, OsString, OsString)>,
    /// The folders made for the plan, in the order they were made.
    made: Vec<PathBuf>,
    /// Where each file written is in the copy, for the clean-up to leave.
    temps: BTreeSet<PathBuf>,
}

impl Staged {
    /// Take away everything written, then the folders made, the deepest
    /// first: each only while empty, relative to the copy held open, never
    /// through a link. What cannot be (a folder swapped for a link since,
    /// say) is left for the next clean-up of the copy.
    fn undo(&self, copy: &Dir) {
        self.remove_files(copy, 0);
        for relative in self.made.iter().rev() {
            let (Some(up), Some(name)) = (relative.parent(), relative.file_name()) else { continue };
            if let Ok(dir) = at::open_under(copy, up, false) {
                let _ = at::remove_dir(&dir, name);
            }
        }
    }

    /// Take away the files written from the `from`th on.
    fn remove_files(&self, copy: &Dir, from: usize) {
        let mut open: Option<(&Path, Dir)> = None;
        for (up, temp, _) in self.files.iter().skip(from) {
            if open.as_ref().is_none_or(|(held, _)| *held != up.as_path()) {
                open = at::open_under(copy, up, false).ok().map(|dir| (up.as_path(), dir));
            }
            if let Some((_, dir)) = &open {
                let _ = at::remove_file(dir, temp);
            }
        }
    }

    /// Move every file written into its place: a folder there (the skill
    /// had one where it now has a file) taken away first. A file that
    /// cannot be moved stops it, and the rest written are taken away: the
    /// copy is finished at the next run.
    fn commit(&self, copy: &Dir, shown: &Path) -> Result<(), String> {
        let mut open: Option<(&Path, Dir)> = None;
        for (index, (up, temp, name)) in self.files.iter().enumerate() {
            let to = shown.join(up).join(name);
            let moved = (|| {
                if open.as_ref().is_none_or(|(held, _)| *held != up.as_path()) {
                    open = Some((up.as_path(), at::open_under(copy, up, false)?));
                }
                let Some((_, dir)) = &open else { unreachable!("opened above") };
                if at::stat(dir, name).is_ok_and(|now| now.kind == at::Kind::Dir) {
                    at::remove_all(dir, name, REMOVE_MAX_DEPTH)?;
                }
                at::rename(dir, temp, name)
            })();
            if let Err(err) = moved {
                self.remove_files(copy, index);
                return Err(io(&to)(err));
            }
            race_point("copy: a file moved into place");
        }
        Ok(())
    }
}

/// What came of keeping a copy of a skill up to date.
#[derive(Debug, PartialEq, Eq)]
enum Copied {
    /// Made, or brought up to date: something written.
    Done,
    /// Already what the skill is: nothing written.
    Unchanged,
    /// Changed where it is since the node last wrote it ([`changed_in`]):
    /// left as it is, the member's from now on.
    Changed,
}

/// Make `at` a copy of the skill whose entry of `skills/` is `source` (its
/// mark names it), read from `root` ([`copy_root`]): only what changed is
/// written, and what the skill has no more is taken away. Nothing is
/// written when a folder of the skill cannot be read or the skill is over
/// the bounds; nor when a file of it cannot be read: the copy stays what it
/// was ([`Staged`]), but for a file in the place of a folder the skill now
/// has, taken away as it is written. `name` in the folder held open as
/// `dir` (the node's own: a harness's home; `shown` where it is) is a
/// folder the node copied into (any mark of the node's), or not there.
fn copy_skill(root: &SkillRoot, source: &Path, dir: &Dir, name: &OsStr, shown: &Path) -> Result<Copied, String> {
    let plan = plan_copy(root)?;
    copy_skill_at(&plan, source, dir, name, shown, &|_| true)
}

/// A copy the node made as `name` in `dir` in this same sync, of the
/// skill at `source`, which could not be finished: taken away again while
/// it holds nothing but its mark (unmarked, it would be left alone for
/// good). One that holds anything else (written in by someone else since,
/// even between the look and the removal) stays, marked again should the
/// mark have gone: the node's to finish at the next run. Never through a
/// link.
fn unmake_copy(dir: &Dir, name: &OsStr, copy: &Dir, source: &Path) {
    let Ok(names) = at::names(copy) else { return };
    if !names.iter().all(|there| there.as_os_str() == COPIED_MARK) {
        return;
    }
    let had_mark = at::remove_file(copy, OsStr::new(COPIED_MARK)).is_ok();
    if at::remove_dir(dir, name).is_err() && had_mark {
        let _ = write_at(copy, OsStr::new(COPIED_MARK), &mark_body(source), 0o644);
    }
}

/// [`copy_skill`] of the skill at `source` (as `plan` says it is) as `name`
/// in the folder held open as `dir`: the copy is held open from when it is
/// checked, and everything in it is read, written and taken away relative
/// to it, never by a path again, so a link put in its place, or in place of
/// a folder in it, is never written or cleaned through. A folder there
/// already is written in only when its mark names a path `accept`s, and
/// never when a file in it was changed since the node last wrote it
/// ([`Copied::Changed`]). `shown` is where it is, for what is said.
fn copy_skill_at(plan: &Plan, source: &Path, dir: &Dir, name: &OsStr, shown: &Path, accept: &dyn Fn(&OsStr) -> bool) -> Result<Copied, String> {
    let made = match at::make_dir(dir, name, 0o755) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(err) => return Err(io(shown)(err)),
    };
    race_point("copy: made");
    let copy = at::open_dir(dir, name).map_err(|err| format!("{}: {err}; not a folder the node made, left as it is", shown.display()))?;
    let had = read_mark(&copy);
    if !made && !had.as_ref().is_some_and(|mark| accept(&mark.from)) {
        return Err(format!("{}: there already, and not a copy the node made", shown.display()));
    }
    // Changed, and already what the skill is, found in one look (B91
    // follow-up, M2). Already what the skill is, and last written whole by
    // the node: left as it is, nothing written, not even its mark's time
    // (B91). A copy whose writing was cut short, or marked from another
    // path, is written.
    let current = !made && had.as_ref().is_some_and(|mark| mark.synced.is_some() && mark.from == source.as_os_str());
    match had.as_ref().map(|mark| look_at_copy(&copy, mark, current.then_some(plan))) {
        Some(Look::Changed) => return Ok(Copied::Changed),
        Some(Look::Matches) => {
            warn_left_out(&plan.path, &plan.left_out, false);
            return Ok(Copied::Unchanged);
        }
        Some(Look::Differs) | None => {}
    }
    warn_left_out(&plan.path, &plan.left_out, true);
    if !had.is_some_and(|mark| mark.current && mark.from == source.as_os_str()) {
        let marked = at::remove_all(&copy, OsStr::new(COPIED_MARK), 1)
            .and_then(|()| write_at(&copy, OsStr::new(COPIED_MARK), &mark_body(source), 0o644))
            .map_err(io(&shown.join(COPIED_MARK)));
        if let Err(why) = marked {
            if made {
                unmake_copy(dir, name, &copy, source);
            }
            return Err(why);
        }
    }
    // Being written from here: should the node stop part way, what it
    // wrote is never taken for a change of the member's.
    if let Err(err) = mark_time(&copy, in_progress()) {
        if made {
            unmake_copy(dir, name, &copy, source);
        }
        return Err(io(&shown.join(COPIED_MARK))(err));
    }
    race_point("copy: marked");
    let written = write_copy(plan, &copy, shown);
    // A copy made now that holds nothing of the skill's: taken away again.
    if let Err(why) = &written
        && made
    {
        unmake_copy(dir, name, &copy, source);
        if at::stat(dir, name).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
            return Err(why.clone());
        }
    }
    // Done, even part way: the mark's own time changed is now after
    // everything written, so only a file changed after this is someone
    // else's. Should this fail, the copy stays one being written: kept up
    // to date, an edit in it not kept.
    if let Err(err) = mark_time(&copy, std::time::SystemTime::now()) {
        tracing::warn!(at = %shown.display(), "a skill's copy is kept up to date over any edit in it: its mark could not be kept: {err}");
    }
    written.map(|()| Copied::Done)
}

/// Bring the copy held open as `copy` to what `plan` holds, in two steps.
/// First every file that changed is written beside its place, and every
/// folder the plan adds made: should a file of the skill not be read (its
/// permissions, an error reading it, one swapped for something else), all
/// of that is taken away again and the copy holds what it held before
/// (B55 follow-up, M7), but for a file or link in the place of a folder the
/// plan adds: that is taken away as the folder is made, and not put back
/// (the next sync puts the copy right). Then what the skill has no more is
/// taken away, and each file written moved into its place.
fn write_copy(plan: &Plan, copy: &Dir, shown: &Path) -> Result<(), String> {
    let mut staged = Staged::default();
    if let Err(why) = stage_copy(plan, copy, shown, &mut staged) {
        staged.undo(copy);
        return Err(why);
    }
    if let Err(why) = clean_at(copy, Path::new(""), &plan.pieces, &staged.temps, shown) {
        staged.undo(copy);
        return Err(why);
    }
    race_point("copy: cleaned");
    staged.commit(copy, shown)
}

/// The first step of [`write_copy`]: what changed written beside its place
/// in the copy held open as `copy`, noted in `staged`.
fn stage_copy(plan: &Plan, copy: &Dir, shown: &Path, staged: &mut Staged) -> Result<(), String> {
    // Folders before what is in them: the plan is in path order. The
    // folders on the way to the last piece are kept open, a part each.
    let mut open: Vec<(OsString, Dir)> = Vec::new();
    for (relative, piece) in &plan.pieces {
        let to = shown.join(relative);
        let parts: Vec<&OsStr> = relative.iter().collect();
        let Some((last, up)) = parts.split_last() else { continue };
        let same = open.iter().zip(up.iter()).take_while(|((have, _), want)| have.as_os_str() == **want).count();
        open.truncate(same);
        for part in &up[same..] {
            let next = at::open_dir(open.last().map_or(copy, |(_, fd)| fd), part).map_err(io(&to))?;
            open.push(((*part).to_owned(), next));
        }
        let here = open.last().map_or(copy, |(_, fd)| fd);
        match piece {
            Piece::Dir => {
                // Something else in its place (a file the skill had there
                // before, a link put there since) goes: the folder is needed
                // for what is written in it.
                if at::stat(here, last).is_ok_and(|now| now.kind != at::Kind::Dir) {
                    at::remove_all(here, last, REMOVE_MAX_DEPTH).map_err(io(&to))?;
                }
                match at::make_dir(here, last, 0o755) {
                    Ok(()) => staged.made.push(relative.clone()),
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(err) => return Err(io(&to)(err)),
                }
            }
            Piece::File { from, len, modified, mode } => {
                let same = at::stat(here, last)
                    .is_ok_and(|now| now.kind == at::Kind::File && now.len == *len && now.mode == *mode && now.modified == Some(*modified));
                if !same {
                    let temp = stage_file(plan, from, here, *len, *modified, *mode)
                        .map_err(|err| format!("{} -> {}: {err}", plan.path.join(from).display(), to.display()))?;
                    let up: PathBuf = up.iter().collect();
                    staged.temps.insert(up.join(&temp));
                    staged.files.push((up, temp, (*last).to_owned()));
                    race_point("copy: a file written");
                }
            }
        }
    }
    Ok(())
}

/// What the copy's folder held open as `dir` (`relative` in it) holds that
/// the skill has not, or not as that kind: taken away, the files written
/// for it (`temps`) aside. A link is never followed: links are taken away
/// whole.
fn clean_at(dir: &Dir, relative: &Path, plan: &BTreeMap<PathBuf, Piece>, temps: &BTreeSet<PathBuf>, shown: &Path) -> Result<(), String> {
    if relative.components().count() > COPY_MAX_DEPTH {
        return Err(format!("{}: folders deeper than {COPY_MAX_DEPTH}", shown.display()));
    }
    for name in at::names(dir).map_err(io(&shown.join(relative)))? {
        let to = relative.join(&name);
        if to.as_os_str() == COPIED_MARK || temps.contains(&to) {
            continue;
        }
        let Ok(now) = at::stat(dir, &name) else { continue };
        let keep = match plan.get(&to) {
            Some(Piece::Dir) => now.kind == at::Kind::Dir,
            // A file written for it replaces it.
            Some(Piece::File { .. }) => now.kind == at::Kind::File,
            None => false,
        };
        if !keep {
            at::remove_all(dir, &name, REMOVE_MAX_DEPTH).map_err(io(&shown.join(&to)))?;
        } else if now.kind == at::Kind::Dir {
            race_point("copy: cleaning a folder");
            let inner = at::open_dir(dir, &name).map_err(io(&shown.join(&to)))?;
            clean_at(&inner, &to, plan, temps, shown)?;
        }
    }
    Ok(())
}

fn put_skills(skills: &[NodeSkill], harness: &str, folder: &str, paths: &Paths, record: &mut Record, creating: bool) -> Result<(), String> {
    let dir = paths.write_target(harness, folder)?;
    let copies = copies_skills(harness);
    let key = format!("skills:{}", dir.display());
    // A name the record holds that is not one folder's is never followed
    // out of the harness's folder.
    let owned: BTreeSet<String> = record.written.get(&key).cloned().unwrap_or_default().into_iter().filter(|name| plain_name(name)).collect();
    // Only every thread's: a project's own is linked into its threads'
    // folders alone, and one linked here before it was named for a project
    // is taken out below with the rest the node no longer has.
    let wanted: BTreeMap<String, PathBuf> = skills
        .iter()
        .filter(|skill| skill.on && skill.global())
        .filter(|skill| {
            let plain = plain_name(&skill.name);
            if !plain {
                tracing::warn!(skill = %skill.name, "a skill's name is not one folder's name");
            }
            plain
        })
        .filter_map(|skill| Some((skill.name.clone(), source_of(skill, paths, record)?)))
        .collect();
    if wanted.is_empty() && owned.is_empty() {
        return Ok(());
    }
    if !creating && !dir.is_dir() && !dir.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    // The harness's folder, held open: everything in it is looked at,
    // taken away and written relative to it, never by a path again, so a
    // link the harness puts in place of a copy is never followed (B55
    // follow-up).
    let mut home = match at::open_path(&dir) {
        Ok(home) => Some(home),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(io(&dir)(err)),
    };
    let mut linked = BTreeSet::new();
    let (mut copied, mut unchanged, mut removed) = (0usize, 0usize, 0usize);
    // What the node linked or copied before and has no more: its link or
    // its copy goes. A folder without the node's mark is never taken.
    for name in owned.iter().filter(|name| !wanted.contains_key(*name)) {
        let Some(home) = &home else { break };
        let (link, name_os) = (dir.join(name), OsStr::new(name.as_str()));
        let Ok(now) = at::stat(home, name_os) else { continue };
        if now.kind == at::Kind::Link {
            at::remove_file(home, name_os).map_err(io(&link))?;
            removed += 1;
        } else if now.kind == at::Kind::Dir && copied_in(home, name_os) {
            if copy_changed(home, name) {
                if warn_anew(&format!("changed:{}", link.display()), String::new()) {
                    tracing::warn!(skill = %name, at = %link.display(), "a skill's copy was changed where it is: left as it is, now the member's");
                }
                continue;
            }
            at::remove_all(home, name_os, REMOVE_MAX_DEPTH).map_err(io(&link))?;
            removed += 1;
            warned_over(&format!("changed:{}", link.display()));
        }
    }
    for (name, source) in &wanted {
        let (link, name_os) = (dir.join(name), OsStr::new(name.as_str()));
        if home.is_none() {
            std::fs::create_dir_all(&dir).map_err(io(&dir))?;
            home = Some(at::open_path(&dir).map_err(io(&dir))?);
        }
        let Some(home) = &home else { unreachable!("opened above") };
        let not_ours = not_ours_key(&link);
        match at::stat(home, name_os) {
            Ok(now) if now.kind == at::Kind::Link => {
                let to_source = at::read_link(home, name_os).is_ok_and(|now| now == *source);
                if to_source && !copies {
                    warned_over(&not_ours);
                    linked.insert(name.clone());
                    continue;
                }
                if !to_source && !owned.contains(name) {
                    warn_not_ours(name, &link);
                    continue;
                }
                warned_over(&not_ours);
                // The node's link: made again, or copied in its place.
                at::remove_file(home, name_os).map_err(io(&link))?;
            }
            Ok(now) if now.kind == at::Kind::Dir && copied_in(home, name_os) => {
                warned_over(&not_ours);
                if copy_changed(home, name) {
                    if warn_anew(&format!("changed:{}", link.display()), String::new()) {
                        tracing::warn!(skill = %name, at = %link.display(), "a skill's copy was changed where it is: left as it is, now the member's, never updated again");
                    }
                    continue;
                }
                if !copies {
                    at::remove_all(home, name_os, REMOVE_MAX_DEPTH).map_err(io(&link))?;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => warned_over(&not_ours),
            _ => {
                warn_not_ours(name, &link);
                continue;
            }
        }
        if copies {
            let (changed, failed) = (format!("changed:{}", link.display()), format!("not copied:{}", link.display()));
            match copy_root(name, source, paths, record).and_then(|root| copy_skill(&root, source, home, name_os, &link)) {
                Ok(done @ (Copied::Done | Copied::Unchanged)) => {
                    if done == Copied::Done {
                        copied += 1;
                    } else {
                        unchanged += 1;
                    }
                    warned_over(&changed);
                    warned_over(&failed);
                }
                // Changed since it was looked at above: the member's.
                Ok(Copied::Changed) => continue,
                Err(why) => {
                    if warn_anew(&failed, why.clone()) {
                        tracing::warn!(skill = %name, at = %link.display(), "a skill could not be copied: {why}");
                    }
                }
            }
            // A copy the node began is its own to finish or take away later.
            if copied_in(home, name_os) {
                linked.insert(name.clone());
            }
            continue;
        }
        at::symlink(source, home, name_os).map_err(io(&link))?;
        linked.insert(name.clone());
    }
    if copies {
        tracing::debug!(harness = %harness, at = %dir.display(), copied, unchanged, removed, "skills copied into the harness's home");
    }
    if linked.is_empty() {
        record.written.remove(&key);
    } else {
        record.written.insert(key, linked);
    }
    Ok(())
}

// ------------------------------------------------- a project's own skills

/// Where a harness reads a project's own skills, inside a working folder:
/// a plain relative path, no `..`, nothing inside `.git`, never empty.
fn project_skills_dir(said: &str) -> Result<PathBuf, String> {
    let said = said.trim().trim_end_matches('/');
    let path = PathBuf::from(said);
    let plain = !said.is_empty()
        && path.components().all(|part| match part {
            std::path::Component::Normal(name) => !name.to_string_lossy().eq_ignore_ascii_case(".git"),
            _ => false,
        });
    if !plain {
        return Err(format!("{said:?}: a project's skills are read from a folder inside the working folder (`.agents/skills`), never inside `.git`"));
    }
    Ok(path)
}

/// The folder the node makes for a thread's own: `{data}/threads/<thread>`.
pub const THREADS: &str = "threads";

/// Whether `folder` is, where it really is, inside a folder the node made
/// for one of `owners` (`{data}/threads/<owner>`: a thread's own folder or
/// its worktree, or the folder of the thread a helper was started from).
/// A folder the member named (their home, a checkout readers share) never
/// is.
pub fn owned_by(paths: &Paths, folder: &Path, owners: &[&str]) -> bool {
    open_owned(paths, folder, owners).is_some()
}

/// A working folder held open, and the folder the node made for the thread
/// it is in (what an Isolated VM mounts: everything in it may change under
/// the node, but not it).
struct Owned {
    /// The working folder, held open, and where it really was when opened.
    folder: Dir,
    folder_real: PathBuf,
    /// The thread's own folder, held open, as the node names it and where
    /// it really is.
    top: Dir,
    top_said: PathBuf,
    top_real: PathBuf,
}

/// `folder` held open, when it is inside a folder the node made for one of
/// `owners` ([`owned_by`]): that folder opened where it really is (the
/// node's own, which nothing in a thread can move), then the rest of the
/// way a part at a time, never through a link, so a link swapped in on the
/// way since it was looked at is never followed.
fn open_owned(paths: &Paths, folder: &Path, owners: &[&str]) -> Option<Owned> {
    let real = std::fs::canonicalize(folder).ok()?;
    owners.iter().filter(|owner| plain_name(owner)).find_map(|owner| {
        let top_said = paths.data.join(THREADS).join(owner);
        let top_real = std::fs::canonicalize(&top_said).ok()?;
        let rest = real.strip_prefix(&top_real).ok()?;
        race_point("folder: found");
        let top = at::open_path(&top_real).ok()?;
        let held = at::open_under(&top, rest, false).ok()?;
        Some(Owned { folder: held, folder_real: real.clone(), top, top_said, top_real })
    })
}

/// A skill's name as a link's name: one folder's, with no control
/// character in it.
fn link_name(name: &str) -> bool {
    plain_name(name) && !name.chars().any(char::is_control)
}

/// One working folder's skills are changed by one run start at a time, by
/// the folder where it really is: a copy made there never holds up a run
/// start in another folder, as it would under [`WRITING`] (Review 1, M2).
fn folder_lock(folder: &Path) -> std::sync::Arc<Mutex<()>> {
    static FOLDERS: std::sync::OnceLock<Mutex<std::collections::HashMap<PathBuf, std::sync::Arc<Mutex<()>>>>> = std::sync::OnceLock::new();
    let mut folders = FOLDERS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // A folder no run start holds any more is forgotten.
    folders.retain(|_, lock| std::sync::Arc::strong_count(lock) > 1);
    folders.entry(folder.to_path_buf()).or_default().clone()
}

/// One `info/exclude` changed at a time, apart from [`WRITING`]: git is
/// asked where it is before, never while every run start waits.
static EXCLUDING: Mutex<()> = Mutex::new(());

/// What is at a skill's name in a working folder, before a run.
enum There {
    Nothing,
    /// The node's link, to where it leads.
    Link(PathBuf),
    /// The node's copy.
    Copy,
}

/// Link the node's skills named for `project` into the thread's working
/// `folder`, where `harness` reads a project's own skills
/// (`HarnessTools::project_skills`), before a run: one link each, to its
/// entry in the node's folder. Where a harness that refuses a link out of
/// its workspace ([`SKILLS_COPIED_FOR`]) reads that same folder, whichever
/// harness runs now, each is a copy instead, made and kept as [`copy_skill`]
/// does: a link the node made there before becomes a copy, and a copy
/// becomes a link again only where no such harness reads. A skill that
/// cannot be copied (over the bounds, say) is linked all the same when the
/// harness running now reads a link (Review 2, Minor 1). A link or copy the
/// node made there before for a skill this thread is not given (another
/// project's, one taken off, one every thread now has) is taken away, in
/// the folder of every harness's project skills; anything else there is
/// never touched. A copy is the node's only in the folder it made it in, by
/// its record ([`Record::copies`]), and when its mark names the node's
/// entry of its own name ([`marks_ours`]): a copy carried into another
/// worktree, or checked out there, is the member's (Review 2, Minor 3). A
/// copy with a file changed in it since the node last wrote it becomes the
/// member's too: never written over or taken away again (Review 1, M4).
/// Inside a git checkout the links and copies are named in its
/// `info/exclude`, so `git status` stays as it was. Gives how many skills
/// are linked or copied.
///
/// Only a folder the node made for the thread is ever written in
/// ([`owned_by`], `owners` being the thread and the one it was started
/// from): anywhere else (the member's home, a checkout readers share)
/// nothing is linked or taken away, and that is warned of once. A folder
/// outside a project, or a project with none of its own, gets no link, and
/// no folder is made for none. What runs in the folder may write in it at
/// the same moment (an Isolated VM shares it): it is held open once found,
/// and nothing in it is reached by a path again ([`at`]), so no link put
/// there, on the way or in a copy, is ever followed out of it.
pub fn put_project_skills(
    settings: &Settings,
    harness: &HarnessSettings,
    folder: &Path,
    owners: &[&str],
    project: Option<&ProjectId>,
    paths: &Paths,
    made: Option<&MadeWorktree>,
) -> Result<usize, String> {
    let Some(said) = harness.tools.as_ref().and_then(|tools| tools.project_skills.as_deref()) else { return Ok(0) };
    let relative = project_skills_dir(said)?;
    if folder.as_os_str().is_empty() || !folder.is_absolute() || !folder.is_dir() {
        return Ok(0);
    }
    let given: Vec<&NodeSkill> = settings.skills.iter().filter(|skill| skill.on && skill.scoped_to(project)).collect();
    // Held open from here: everything below is done relative to it, never
    // by a path again ([`at`]).
    let Some(owned) = open_owned(paths, folder, owners) else {
        if !given.is_empty() && warn_project("not owned", "", folder, "") {
            tracing::warn!(folder = %folder.display(), "not a folder the node made for this thread: the project's skills are not linked there, nor anything there taken away");
        }
        return Ok(0);
    };
    let root = &owned.folder;
    for skill in given.iter().filter(|skill| !link_name(&skill.name)) {
        tracing::warn!(skill = %skill.name.escape_debug(), "a project's skill is not named as one folder: not linked");
    }
    let ours = paths.data.join(SKILLS);
    let ours_real = std::fs::canonicalize(&ours).unwrap_or_else(|_| ours.clone());
    let into_ours = |to: &Path| to.starts_with(&ours) || to.starts_with(&ours_real);
    let both: [&Path; 2] = [&ours, &ours_real];
    let harness_dir = |table: &HarnessSettings| table.tools.as_ref()?.project_skills.as_deref().and_then(|said| project_skills_dir(said).ok());
    // A copy of each, not a link, where a harness that refuses a link out of
    // its workspace (Antigravity, B55) reads this folder, whichever harness
    // runs now: Codex and Muse read `.agents/skills` too, and a link there
    // would break an Antigravity run in the same folder (Review 1, M1). The
    // harness running now may read a link all the same.
    let needs_copies = copies_skills(&harness.harness);
    let copies = needs_copies || settings.harnesses.iter().any(|table| copies_skills(&table.harness) && harness_dir(table).is_some_and(|dir| dir == relative));
    // Every harness's folder of a project's skills: the thread may have run
    // on another harness before.
    let mut dirs: Vec<PathBuf> = settings.harnesses.iter().filter_map(harness_dir).collect();
    dirs.push(relative.clone());
    dirs.sort();
    dirs.dedup();
    let key_of = |dir: &Path| owned.folder_real.join(dir).to_string_lossy().into_owned();
    let lock = folder_lock(&owned.folder_real);
    let _here = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // The record is read, and the skills' entries made, under [`WRITING`];
    // the folder is written in under its own lock alone.
    let (wanted, roots, mut copied) = {
        let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut record = read_record(&paths.data);
        let before = record.clone();
        let wanted: BTreeMap<String, PathBuf> = given
            .iter()
            .filter(|skill| link_name(&skill.name))
            .filter_map(|skill| Some((skill.name.clone(), source_of(skill, paths, &mut record)?)))
            .collect();
        if record != before {
            keep_record(&paths.data, &record);
        }
        let copied: BTreeMap<PathBuf, BTreeMap<String, CopyId>> = dirs.iter().map(|dir| (dir.clone(), record.copies.get(&key_of(dir)).cloned().unwrap_or_default())).collect();
        // Where each is copied from, as the record has it.
        let roots: BTreeMap<String, Result<SkillRoot, String>> = if copies {
            wanted.iter().map(|(name, source)| (name.clone(), copy_root(name, source, paths, &record))).collect()
        } else {
            BTreeMap::new()
        };
        (wanted, roots, copied)
    };
    let recorded_before = copied.clone();
    let mut linked = BTreeSet::new();
    let mut pruned = false;
    let (mut copied_now, mut unchanged, mut removed) = (0usize, 0usize, 0usize);
    // What the node linked or copied before and this thread is not given:
    // taken away. One that cannot be taken away is warned of, and the rest
    // go on (Review 1, M3).
    for dir in &dirs {
        let recorded = copied.entry(dir.clone()).or_default();
        let Ok(skills) = at::open_under(root, dir, false) else { continue };
        let Ok(names) = at::names(&skills) else { continue };
        // A copy recorded that is not there any more: forgotten.
        recorded.retain(|name, _| names.iter().any(|there| there.as_os_str() == OsStr::new(name)));
        for name in names {
            let key = name.to_str();
            if key.is_some_and(|name| wanted.contains_key(name)) {
                continue;
            }
            let shown = folder.join(dir).join(&name);
            let Ok(now) = at::stat(&skills, &name) else { continue };
            // Something else in the place of a copy recorded: forgotten.
            if let Some(key) = key
                && recorded.get(key).is_some_and(|id| now.kind != at::Kind::Dir || !same_copy(id, &now.id))
            {
                recorded.remove(key);
            }
            let taken = match now.kind {
                at::Kind::Link if at::read_link(&skills, &name).is_ok_and(|to| into_ours(&to)) => {
                    race_point("prune: a link");
                    at::remove_file(&skills, &name)
                }
                at::Kind::Dir => {
                    let Some(copy) = our_copy(&skills, &name, &both, key.and_then(|key| recorded.get(key))) else { continue };
                    if copy.changed {
                        if warn_project("pruned changed", &name.to_string_lossy(), &shown, "") {
                            tracing::warn!(at = %shown.display(), "a project's skill no longer given was changed in the working folder: left as it is, now the member's");
                        }
                        if let Some(key) = key {
                            recorded.remove(key);
                        }
                        continue;
                    }
                    race_point("prune: a copy");
                    at::remove_all(&skills, &name, REMOVE_MAX_DEPTH)
                }
                _ => continue,
            };
            match taken {
                Ok(()) => {
                    pruned = true;
                    removed += 1;
                    project_warned_over(&name.to_string_lossy(), &shown);
                    if let Some(key) = key {
                        recorded.remove(key);
                    }
                }
                Err(err) => tracing::warn!(at = %shown.display(), "a project's skill no longer given could not be taken away: {err}"),
            }
        }
    }
    let shown = folder.join(&relative);
    let skills = if wanted.is_empty() {
        None
    } else {
        let opened = at::open_under(root, &relative, true).map_err(|err| {
            if sealed_root::is_link_or_not_dir(&err) {
                format!("{}: a folder on the way there is a link, or not a folder: a project's skills are not linked through it", shown.display())
            } else {
                format!("{}: {err}", shown.display())
            }
        })?;
        Some(opened)
    };
    if let Some(skills) = &skills {
        let recorded = copied.entry(relative.clone()).or_default();
        for (name, source) in &wanted {
            let name_os = OsStr::new(name.as_str());
            let at_path = shown.join(name);
            let not_ours = || {
                if warn_project("not ours", name, &at_path, "") {
                    tracing::warn!(skill = %name, at = %at_path.display(), "a skill of that name is already in the working folder, not the node's: left alone");
                }
            };
            let changed = || {
                if warn_project("changed", name, &at_path, "") {
                    tracing::warn!(skill = %name, at = %at_path.display(), "the node's copy of a project's skill was changed in the working folder: left as it is, now the member's, never updated again");
                }
            };
            // Put there as it should be: what was warned of about it there
            // is over.
            let done = || project_warned_over(name, &at_path);
            let now = at::stat(skills, name_os);
            // Something else in the place of a copy recorded, or nothing: forgotten.
            let gone = match &now {
                Ok(now) => recorded.get(name).is_some_and(|id| now.kind != at::Kind::Dir || !same_copy(id, &now.id)),
                Err(err) => err.kind() == std::io::ErrorKind::NotFound,
            };
            if gone {
                recorded.remove(name);
            }
            let there = match now {
                Ok(now) if now.kind == at::Kind::Link => match at::read_link(skills, name_os) {
                    Ok(to) if into_ours(&to) => There::Link(to),
                    _ => {
                        not_ours();
                        continue;
                    }
                },
                Ok(now) if now.kind == at::Kind::Dir => match our_copy(skills, name_os, &both, recorded.get(name)) {
                    Some(copy) if copy.changed => {
                        changed();
                        recorded.remove(name);
                        continue;
                    }
                    Some(_) => There::Copy,
                    None => {
                        not_ours();
                        continue;
                    }
                },
                Ok(_) => {
                    not_ours();
                    continue;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => There::Nothing,
                Err(err) => {
                    if warn_project("not linked", name, &at_path, &err.to_string()) {
                        tracing::warn!(skill = %name, at = %at_path.display(), "not linked: {err}");
                    }
                    continue;
                }
            };
            // A copy where a harness that reads this folder needs one; else,
            // or where it cannot be copied and the harness running now
            // reads a link, a link.
            let plan = if copies {
                match roots.get(name).cloned().unwrap_or_else(|| Err("not noted".into())).and_then(|root| plan_copy(&root)) {
                    Ok(plan) => Some(plan),
                    Err(why) if needs_copies => {
                        if warn_project("not copied", name, &at_path, &why) {
                            tracing::warn!(skill = %name, at = %at_path.display(), "a project's skill could not be copied: {why}");
                        }
                        // What the node has there stays, for a harness that reads it.
                        if !matches!(there, There::Nothing) {
                            linked.insert(name.clone());
                        }
                        continue;
                    }
                    Err(why) => {
                        if warn_project("not copied", name, &at_path, &format!("{why} (linked for {})", harness.harness)) {
                            tracing::warn!(skill = %name, at = %at_path.display(), harness = %harness.harness, "a project's skill could not be copied, so it is linked: {why}");
                        }
                        None
                    }
                }
            } else {
                None
            };
            if let Some(plan) = plan {
                // The node's link: copied in its place.
                if let There::Link(_) = there
                    && let Err(err) = at::remove_file(skills, name_os)
                {
                    tracing::warn!(skill = %name, at = %at_path.display(), "the node's old link could not be taken away: {err}");
                    continue;
                }
                let accept = |mark: &OsStr| marks_ours(mark, name_os, &both);
                let failed = match copy_skill_at(&plan, source, skills, name_os, &at_path, &accept) {
                    Ok(Copied::Done) => {
                        copied_now += 1;
                        false
                    }
                    Ok(Copied::Unchanged) => {
                        unchanged += 1;
                        false
                    }
                    // Changed since it was looked at above.
                    Ok(Copied::Changed) => {
                        changed();
                        recorded.remove(name);
                        continue;
                    }
                    Err(why) => {
                        if warn_project("not copied", name, &at_path, &why) {
                            tracing::warn!(skill = %name, at = %at_path.display(), "a project's skill could not be copied: {why}");
                        }
                        true
                    }
                };
                // A copy the node began is its own to finish or take away
                // later; where the harness running now reads a link, one
                // that stopped part way is linked in its place.
                match marked_copy(skills, name_os, &both) {
                    Some(_) if failed && !needs_copies => {
                        if let Err(err) = at::remove_all(skills, name_os, REMOVE_MAX_DEPTH) {
                            tracing::warn!(skill = %name, at = %at_path.display(), "the node's copy, part way, could not be taken away: {err}");
                            continue;
                        }
                        recorded.remove(name);
                    }
                    Some(id) => {
                        if !failed {
                            done();
                        }
                        recorded.insert(name.clone(), id);
                        linked.insert(name.clone());
                        continue;
                    }
                    None if failed && !needs_copies => {}
                    None => {
                        recorded.remove(name);
                        continue;
                    }
                }
            } else {
                match there {
                    There::Link(to) if to == *source => {
                        if !copies {
                            done();
                        }
                        linked.insert(name.clone());
                        continue;
                    }
                    // The node's link elsewhere: made again.
                    There::Link(_) => {
                        if let Err(err) = at::remove_file(skills, name_os) {
                            tracing::warn!(skill = %name, at = %at_path.display(), "the node's old link could not be taken away: {err}");
                            continue;
                        }
                    }
                    // The node's copy: linked in its place.
                    There::Copy => {
                        if let Err(err) = at::remove_all(skills, name_os, REMOVE_MAX_DEPTH) {
                            tracing::warn!(skill = %name, at = %at_path.display(), "the node's old copy could not be taken away: {err}");
                            continue;
                        }
                        recorded.remove(name);
                    }
                    There::Nothing => {}
                }
            }
            match at::symlink(source, skills, name_os) {
                Ok(()) => {
                    // A link in place of a copy that could not be made is
                    // not yet as it should be.
                    if !copies {
                        done();
                    }
                    linked.insert(name.clone());
                }
                Err(err) => {
                    if warn_project("not linked", name, &at_path, &err.to_string()) {
                        tracing::warn!(skill = %name, at = %at_path.display(), "a project's skill could not be linked: {err}");
                    }
                }
            }
        }
    }
    if copied != recorded_before {
        let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut record = read_record(&paths.data);
        let before = record.clone();
        for (dir, names) in copied {
            if names.is_empty() {
                record.copies.remove(&key_of(&dir));
            } else {
                record.copies.insert(key_of(&dir), names);
            }
        }
        // The folders of copies the node made that are gone (a thread's
        // folder taken away): forgotten.
        record.copies.retain(|at, _| Path::new(at).symlink_metadata().is_ok());
        if record != before {
            keep_record(&paths.data, &record);
        }
    }
    if !linked.is_empty() || pruned {
        // Named in the exclude block: what is linked here, and what is named
        // for a project on this node still (another worktree may link it).
        let scoped: BTreeSet<String> = settings.skills.iter().filter(|skill| skill.on && !skill.global()).map(|skill| skill.name.clone()).collect();
        if let Err(why) = keep_out_of_git(folder, &owned, made, &relative, &linked, &scoped) {
            tracing::warn!(folder = %folder.display(), "a project's skills may show in git status: {why}");
        }
    }
    tracing::debug!(
        folder = %folder.display(),
        harness = %harness.harness,
        copied = copied_now,
        unchanged,
        removed,
        given = linked.len(),
        "a project's skills put in the working folder"
    );
    Ok(linked.len())
}

/// Where the node names, in a checkout's `info/exclude`, the links it makes.
const EXCLUDE_START: &str = "# pill: a project's own skills, linked by the node";
const EXCLUDE_END: &str = "# pill: end";

/// `text` as a gitignore pattern matches it, and only it: each character
/// that means something in a pattern (`\`, `*`, `?`, `[`, `]`, `#`, `!`, a
/// space) after a `\`.
fn gitignore_escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '?' | '[' | ']' | '#' | '!' | ' ') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The last part of a pattern [`keep_out_of_git`] wrote, as the name it
/// was written from.
fn named_in(line: &str) -> Option<String> {
    let mut last = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => last.push(chars.next()?),
            '/' => last.clear(),
            c => last.push(c),
        }
    }
    Some(last).filter(|name| !name.is_empty())
}

/// The `info/exclude` git reads for the checkout `folder` is in, and where
/// `folder` is in it (`sub/`, or empty at its top). None outside a checkout.
/// Told from where the repository is alone ([`pill_git_confine::find_repo`]):
/// no git is run, nor a config read that what runs in the folder may write.
/// No link in the way to the file is resolved ([`exclude_dir`] opens it).
fn exclude_of(folder: &Path) -> Result<Option<(PathBuf, String)>, String> {
    let repo = match pill_git_confine::find_repo(folder) {
        Ok(Some(repo)) => repo,
        Ok(None) => return Ok(None),
        Err(why) if why.contains("not a git repository") => return Ok(None),
        Err(why) => return Err(format!("where the exclude file is could not be told: {why}")),
    };
    let real = std::fs::canonicalize(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
    let mut prefix = String::new();
    for part in repo.work_tree.as_deref().and_then(|top| real.strip_prefix(top).ok()).unwrap_or(Path::new("")) {
        prefix.push_str(&part.to_string_lossy());
        prefix.push('/');
    }
    Ok(Some((repo.common_dir.join("info/exclude"), prefix)))
}

/// An exclude file is read only up to this size: a bigger one is left as
/// it is.
const EXCLUDE_MAX_BYTES: u64 = 1 << 20;

/// The exclude file's name in a git folder's `info`.
const EXCLUDE_FILE: &str = "exclude";

/// The folder git's exclude file is in, held open, and the file's name,
/// from `said` (as git reaches it: [`exclude_of`]). A relative path is
/// from the working folder where it really is, a `..` it begins with going
/// up from there. One in the thread's own folder (the working folder's
/// checkout, or one above it there) may have been made a link on the way
/// by what runs there, so the way is opened from that folder held open, a
/// part at a time, never through a link nor a `..` (a folder not there
/// made, as git would): a `.git/info` that is a link is never followed.
/// Elsewhere (the checkout a worktree was made from) it is the same: another
/// thread's Isolated VM may work in that checkout itself, and make its `.git`
/// or the `info` in it a link to anywhere on this machine. So its git folder
/// is opened where it really is, never through a link put there since it was
/// vouched for, and its `info` from that, made if it is not there (a checkout
/// made from a template with none, say: #1640 R1). An `info` that is a link,
/// the member's own too, is left as it is: nothing is written where it leads,
/// and the skills may show in `git status`, which is said.
fn exclude_dir(said: &Path, owned: &Owned, made: Option<&MadeWorktree>) -> Result<(Dir, OsString), String> {
    let (Some(dir), Some(name)) = (said.parent(), said.file_name()) else {
        return Err(format!("git named {} for its exclude file", said.display()));
    };
    let mut whole = PathBuf::new();
    let mut parts = dir.components().peekable();
    if !dir.is_absolute() {
        whole.clone_from(&owned.folder_real);
        while let Some(std::path::Component::ParentDir | std::path::Component::CurDir) = parts.peek() {
            if parts.next() == Some(std::path::Component::ParentDir) {
                whole.pop();
            }
        }
    }
    whole.extend(parts);
    let inside = [&owned.top_real, &owned.top_said].into_iter().find_map(|top| whole.strip_prefix(top).ok());
    // Outside the thread's own folder: only the git folder the worktree
    // there was made from. What runs in the worktree may point its `.git`
    // at a git folder of its own making whose common folder is anywhere
    // (#S2 M4): never written in.
    if inside.is_none() && !common_dir_vouched(&whole, owned, made) {
        return Err(format!("{}: not the git folder this thread's worktree was made from; left as it is", whole.display()));
    }
    race_point("exclude: vouched");
    let held = match inside {
        Some(rest) => at::open_under(&owned.top, rest, true),
        None => match (whole.parent(), whole.file_name()) {
            (Some(git), Some(info)) => at::open_root(git).and_then(|git| at::open_under(&git, Path::new(info), true)),
            _ => return Err(format!("{}: not a git folder's `info`; left as it is", whole.display())),
        },
    };
    Ok((held.map_err(|err| not_opened(&whole, &err))?, name.to_owned()))
}

/// Why the folder `whole` was not opened a part at a time, never through a
/// link.
fn not_opened(whole: &Path, err: &std::io::Error) -> String {
    match sealed_root::is_link_or_not_dir(err) {
        true => format!("{}: it, or a folder on the way to it, is a link or not a folder; left as it is", whole.display()),
        false => format!("{}: {err}; left as it is", whole.display()),
    }
}

/// The git folder whose `info/exclude` counts for `folder`, where it really
/// is; none outside a repository. For a folder that is not the node's own (a
/// member's checkout a thread works in), which an Isolated VM may write:
/// neither the `gitdir:` in its `.git` nor a `commondir` is taken at its
/// word. One outside the checkout is only ever a repository that names the
/// checkout back, by what is outside it ([`pill_git_confine::find_repo`]).
pub(crate) fn exclude_git(folder: &Path) -> Result<Option<PathBuf>, String> {
    Ok(exclude_of(folder)?.and_then(|(file, _)| Some(file.parent()?.parent()?.to_path_buf())))
}

/// The exclude file of a git folder, as it was read, its folder held open:
/// what is written goes where it was read from. No other is changed by this
/// node meanwhile ([`EXCLUDING`]).
pub(crate) struct HeldExclude {
    info: Dir,
    shown: PathBuf,
    text: String,
    mode: u32,
    _one: std::sync::MutexGuard<'static, ()>,
}

impl HeldExclude {
    /// The exclude file of the git folder `git` (as [`exclude_git`] gives it:
    /// where it really is), empty when it is not there. No link is followed,
    /// one put on the way since `git` was found among them, and what cannot
    /// be read whole as text is an error ([`read_exclude`]). An `info` not
    /// there is made with `make`; without, there is none.
    pub(crate) fn open(git: &Path, make: bool) -> Result<Option<HeldExclude>, String> {
        let whole = git.join("info");
        let info = match at::open_root(git).and_then(|git| at::open_under(&git, Path::new("info"), make)) {
            Err(err) if !make && err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            opened => opened.map_err(|err| not_opened(&whole, &err))?,
        };
        let shown = whole.join(EXCLUDE_FILE);
        let one = EXCLUDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (text, mode) = read_exclude(&info, OsStr::new(EXCLUDE_FILE), &shown)?;
        Ok(Some(HeldExclude { info, shown, text, mode, _one: one }))
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Put `body` in its place.
    pub(crate) fn write(self, body: &str) -> Result<(), String> {
        write_at(&self.info, OsStr::new(EXCLUDE_FILE), body.as_bytes(), self.mode).map_err(io(&self.shown))
    }
}

/// The worktree the node made for a thread, by the node's own store, where
/// nothing in a thread writes ([`crate::store::Store::worktree`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeWorktree {
    /// Where the node made it: `{data}/threads/<thread>/tree`.
    pub tree: PathBuf,
    /// The root of the repository it was made from.
    pub repo_root: PathBuf,
}

/// Whether `info` (a git folder's `info`, outside the thread's own folder)
/// is that of the git folder the thread's worktree was made from: the
/// working folder is in the worktree the node made (`made`), and the git
/// folder is the one every record of that worktree agrees on, the node's
/// own among them ([`crate::git::vouched_common`]). Any other folder in
/// that git folder (its `hooks`, say) is not vouched for. Neither a `.git`
/// nor a `.git-common` pin is taken at its word: both are in the thread's
/// own folder, where what runs there may write them. No worktree noted: no.
fn common_dir_vouched(info: &Path, owned: &Owned, made: Option<&MadeWorktree>) -> bool {
    let (Some(common), Some(made)) = (info.parent(), made) else { return false };
    if info.file_name() != Some(OsStr::new("info")) {
        return false;
    }
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    real(&made.tree).is_some_and(|tree| owned.folder_real.starts_with(tree)) && real(common).is_some_and(|common| crate::git::vouched_common(&made.tree, &made.repo_root) == Some(common))
}

/// What the exclude file `name` in `dir` says (nothing when it is not
/// there) and its permissions. Only a file of its own is read: never a
/// link, a FIFO or a device, never waited on, never more than
/// [`EXCLUDE_MAX_BYTES`], and only as text. Anything else is left as it is.
fn read_exclude(dir: &Dir, name: &OsStr, shown: &Path) -> Result<(String, u32), String> {
    use std::io::Read;
    let left = |why: &dyn std::fmt::Display| format!("{}: {why}; left as it is", shown.display());
    match at::stat(dir, name) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok((String::new(), 0o644)),
        Err(err) => return Err(left(&err)),
        Ok(now) if now.kind != at::Kind::File => return Err(left(&"not a file of its own (a link, say)")),
        Ok(_) => {}
    }
    let file = at::open_file(dir, name, at::OpenFile::read().nonblocking()).map_err(|err| left(&err))?;
    let meta = file.metadata().map_err(|err| left(&err))?;
    if !meta.is_file() {
        return Err(left(&"not a file of its own"));
    }
    let mut bytes = Vec::new();
    file.take(EXCLUDE_MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|err| left(&err))?;
    if bytes.len() as u64 > EXCLUDE_MAX_BYTES {
        return Err(left(&format!("more than {EXCLUDE_MAX_BYTES} bytes")));
    }
    let text = String::from_utf8(bytes).map_err(|_| left(&"not text"))?;
    Ok((text, sealed_root::mode_of(&meta)))
}

/// Name each link (`relative/<name>` in `folder`, `linked`) in the
/// `info/exclude` of the git checkout `folder` is in, so `git status` never
/// shows it. The names are kept in a block of the node's own, beside
/// whatever else the file holds: a name another worktree may still link
/// stays while it is named for a project on this node (`scoped`), one that
/// is not goes, and the block goes with its last name. The member's own
/// lines are never changed: a file that cannot be read whole is left as it
/// is, and a name or folder with a control character in it is never
/// written. Outside a checkout, nothing.
///
/// `folder` is held open (`owned`): the exclude file is read and written
/// only through its own folder held open ([`exclude_dir`]), and only when it
/// is a file of its own ([`read_exclude`]). What runs in the folder may
/// make it, or a folder on the way, a link to a file of the node's, or a
/// FIFO: neither is ever followed nor waited on, so no file of the node's
/// is read into the folder (Review 2, P1-1b).
fn keep_out_of_git(folder: &Path, owned: &Owned, made: Option<&MadeWorktree>, relative: &Path, linked: &BTreeSet<String>, scoped: &BTreeSet<String>) -> Result<(), String> {
    let Some((exclude, prefix)) = exclude_of(folder)? else { return Ok(()) };
    let relative = relative.to_string_lossy().into_owned();
    if prefix.chars().chain(relative.chars()).any(char::is_control) || linked.iter().any(|name| name.chars().any(char::is_control)) {
        return Err("a folder or skill name with a control character in it is never written in a git exclude file".into());
    }
    let under = |name: &str| format!("/{}{}/{}", gitignore_escaped(&prefix), gitignore_escaped(&relative), gitignore_escaped(name));
    let (dir, name) = exclude_dir(&exclude, owned, made)?;
    let exclude = if exclude.is_absolute() { exclude } else { folder.join(exclude) };
    let _one = EXCLUDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (text, mode) = read_exclude(&dir, &name, &exclude)?;
    let (mut outside, mut had) = (Vec::new(), BTreeSet::new());
    let (mut inside, mut block) = (false, false);
    for line in text.lines() {
        match line {
            EXCLUDE_START => (inside, block) = (true, true),
            EXCLUDE_END if inside => inside = false,
            _ if inside => {
                if !line.trim().is_empty() {
                    had.insert(line.to_owned());
                }
            }
            _ => outside.push(line.to_owned()),
        }
    }
    let mut kept: BTreeSet<String> = had.iter().filter(|line| named_in(line).is_some_and(|name| scoped.contains(&name))).cloned().collect();
    kept.extend(linked.iter().map(|name| under(name)));
    if kept == had && block == !kept.is_empty() {
        return Ok(());
    }
    while outside.last().is_some_and(|line| line.trim().is_empty()) {
        outside.pop();
    }
    let mut body = outside.join("\n");
    if !body.is_empty() {
        body.push('\n');
    }
    if !kept.is_empty() {
        body.push_str(EXCLUDE_START);
        body.push('\n');
        for line in &kept {
            body.push_str(line);
            body.push('\n');
        }
        body.push_str(EXCLUDE_END);
        body.push('\n');
    }
    write_at(&dir, &name, body.as_bytes(), mode).map_err(io(&exclude))
}

// ------------------------------------------------------ the hub's skills

/// Folders inside a working folder where a harness reads a thread's
/// skills, beside each harness's own (`HarnessTools::project_skills`):
/// where the node may have laid out the hub's skills before, so each is
/// pruned of them ([`hub_skill_dirs`]). The hub's skills are laid out in
/// the running harness's folder alone ([`hub_skill_dir`]); `.gemini/skills`
/// is read by no shipped harness, so it is only ever pruned.
pub const HUB_SKILL_DIRS: [&str; 3] = [".claude/skills", ".agents/skills", ".gemini/skills"];

/// The folder a harness that names none of its own reads a thread's
/// skills from.
pub const HUB_SKILL_DIR_DEFAULT: &str = ".agents/skills";

/// The file in each skill folder the node lays out from the hub's skills:
/// the skill's id and bundle hash. A folder without it, or one the node's
/// record does not name there ([`Record::hub`]), is never the node's,
/// never taken away nor written over.
pub const HUB_SKILL_MARK: &str = ".pill-hub-skill";

/// What a skill folder being laid out is named until it is whole.
const HUB_STAGE: &str = ".pill-hub-new.";

/// A thread's own folder of the hub's skills, inside the folder the node
/// made for it (`{data}/threads/<thread>/.pill-skills`): where its skills
/// are laid out when its working folder is not its alone (a member's
/// checkout it shares, the folder of the thread that started it), and
/// where a harness that takes such a folder is pointed
/// ([`hub_skills_env`]). It holds folders of skills alone, read only:
/// Claude Code is given all of it (`--add-dir`), an Isolated VM shares it
/// read only. Never anything else of the node's (its overlays are in
/// [`HUB_OVERLAYS`], its record in [`HUB_RECORD`]).
pub const HUB_SKILLS_OWN: &str = ".pill-skills";

/// Beside [`HUB_SKILLS_OWN`], the homes of a thread's own the node makes
/// for a harness that reads its skills from its configuration (Antigravity,
/// Muse: [`hub_skills_env`]), the skills in each: never given to Claude
/// Code's `--add-dir`, never shared into an Isolated VM, and never read,
/// listed, searched or written for an agent (`pill_files::Walls`): a
/// harness's sign-in is linked into them.
pub const HUB_OVERLAYS: &str = pill_proto::node_files::THREAD_OVERLAYS;

/// Beside [`HUB_SKILLS_OWN`], what the node laid out of the hub's skills
/// for the thread, and where ([`put_hub_skills`]): the thread's alone,
/// never in the node's `harness-tools.json`, gone with the thread's folder.
pub const HUB_RECORD: &str = ".pill-hub-skills.json";

/// The folder the node made for `thread` (`{data}/threads/<thread>`):
/// where [`HUB_SKILLS_OWN`], [`HUB_OVERLAYS`] and [`HUB_RECORD`] are.
pub fn thread_own(paths: &Paths, thread: &str) -> PathBuf {
    paths.data.join(THREADS).join(thread)
}

/// [`HUB_SKILLS_OWN`] of `thread`.
pub fn hub_skills_own(paths: &Paths, thread: &str) -> PathBuf {
    thread_own(paths, thread).join(HUB_SKILLS_OWN)
}

/// Where `harness` reads a thread's skills inside its working folder: its
/// own `project_skills` from its settings, else [`HUB_SKILL_DIR_DEFAULT`].
pub fn hub_skill_dir(settings: &Settings, harness: &str) -> PathBuf {
    crate::settings::for_harness(settings, harness)
        .and_then(|table| table.tools.as_ref()?.project_skills.as_deref())
        .and_then(|said| project_skills_dir(said).ok())
        .unwrap_or_else(|| PathBuf::from(HUB_SKILL_DIR_DEFAULT))
}

/// Every folder the hub's skills may have been laid out in before: every
/// harness's own folder of a thread's skills, and [`HUB_SKILL_DIRS`], each
/// once, in order. One that is not a plain relative path inside the working
/// folder is left out.
pub fn hub_skill_dirs(settings: &Settings) -> Vec<PathBuf> {
    let own = settings.harnesses.iter().filter_map(|table| table.tools.as_ref()?.project_skills.as_deref());
    let mut dirs: Vec<PathBuf> = own.chain(HUB_SKILL_DIRS).filter_map(|said| project_skills_dir(said).ok()).collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Where, in the folder the node made for a thread ([`thread_own`]), the
/// hub's skills are laid out for `harness` when its working folder is
/// shared, so that harness reads them there and only there: where it reads
/// a folder of skills it is pointed at ([`hub_skills_env`]). Claude Code,
/// Pi, Codex and OpenCode their own folder of a thread's skills
/// ([`hub_skill_dir`]) in [`HUB_SKILLS_OWN`]; Antigravity its
/// configuration's skills in a home of the thread's own (`GEMINI_HOME`),
/// Muse its configuration's skills in a configuration folder of the
/// thread's own (`XDG_CONFIG_HOME`), both in [`HUB_OVERLAYS`].
pub fn hub_skill_dir_apart(settings: &Settings, harness: &str) -> PathBuf {
    match overlay_of(harness) {
        Some((name, skills)) => Path::new(HUB_OVERLAYS).join(name).join(skills),
        None => Path::new(HUB_SKILLS_OWN).join(hub_skill_dir(settings, harness)),
    }
}

/// A thread's own home for Antigravity, in [`HUB_OVERLAYS`]: its
/// configuration's `skills` the thread's, all else the shared home's.
const GEMINI_OVERLAY: &str = "gemini-home";
/// A thread's own configuration folder for Muse, likewise.
pub(crate) const XDG_OVERLAY: &str = "xdg-config";
/// Every overlay, with where its skills are in it.
const OVERLAYS: [(&str, &str); 2] = [(GEMINI_OVERLAY, "config/skills"), (XDG_OVERLAY, "muse/skills")];

/// The overlay `harness` is given ([`hub_skills_env`]), and where its
/// skills are in it. None for a harness pointed at a folder of skills.
fn overlay_of(harness: &str) -> Option<(&'static str, &'static str)> {
    match pill_proto::api::harness_id(harness).as_str() {
        "antigravity" => Some(OVERLAYS[0]),
        "muse" => Some(OVERLAYS[1]),
        _ => None,
    }
}

/// Every folder of the folder the node made for a thread the hub's skills
/// may have been laid out in apart from its working folder: each of
/// [`hub_skill_dirs`] in [`HUB_SKILLS_OWN`], and the overlays' own.
pub fn hub_skill_dirs_apart(settings: &Settings) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = hub_skill_dirs(settings).into_iter().map(|dir| Path::new(HUB_SKILLS_OWN).join(dir)).collect();
    dirs.extend(OVERLAYS.iter().map(|(name, skills)| Path::new(HUB_OVERLAYS).join(name).join(skills)));
    dirs.sort();
    dirs.dedup();
    dirs
}

/// How a path of an overlay reaches the shared home ([`overlay`]).
#[derive(Clone, Copy)]
enum Through {
    /// A link to the same path in the shared home, whatever is there.
    Link,
    /// A link to a file of the shared home the harness writes anew (its
    /// servers; never a sign-in, which only
    /// [`crate::settings::adopt_account_token`] keeps): written beside and moved onto
    /// its place, the link is replaced by a file of the overlay's own. That
    /// file, newer than the shared home's, is moved into the shared home
    /// (what the harness would have written there through the link), else
    /// let go, and the link made again, so the thread's home never drifts
    /// from the shared one.
    File,
}

/// Antigravity's own home: its configuration's skills, and what it keeps
/// of each conversation as it runs (`antigravity-acp/brain`), the
/// thread's; its sign-in, settings, servers, conversations and CLI's state
/// the shared home's.
const GEMINI_OWN: [&str; 4] = ["antigravity-acp", "antigravity-acp/brain", "config", "config/skills"];
/// Antigravity's sign-in in its home: linked into a thread's own home only
/// for a run on its own account ([`hub_skills_env`]).
const GEMINI_TOKEN: &str = "antigravity-acp/acp_token.json";
/// Antigravity's settings in its home: always a link to the run's mode's
/// home's, never a file of the thread's (B126 P2-B, [`hub_skills_env`]).
const GEMINI_SETTINGS: &str = "antigravity-acp/settings.json";
const GEMINI_LINKS: [(&str, Through); 5] = [
    (GEMINI_TOKEN, Through::Link),
    (GEMINI_SETTINGS, Through::Link),
    ("antigravity-acp/conversations", Through::Link),
    ("antigravity-cli", Through::Link),
    ("config/mcp_config.json", Through::File),
];
/// Muse's own configuration folder: its skills the thread's; its sign-in,
/// its settings and git's the run's mode's home's. Its settings are always
/// a link to the mode's home's, never a file of the thread's moved onto
/// them ([`hub_skills_env`]): one filtered for the thread's run
/// ([`muse_settings_overlay`]) must never land on the settings every Muse
/// thread of that mode reads.
const XDG_OWN: [&str; 2] = ["muse", "muse/skills"];
/// Muse's sign-in and its lock in its configuration folder: linked into a
/// thread's own only for a run on its own account ([`hub_skills_env`],
/// [`muse_settings_overlay`]).
const MUSE_TOKEN: &str = "muse/auth.json";
const MUSE_LOCK: &str = "muse/.auth.json.lock";
/// Muse's settings (its host MCP servers among them) in its configuration
/// folder.
const MUSE_SETTINGS: &str = "muse/settings.json";
const XDG_LINKS: [(&str, Through); 4] = [("git", Through::Link), (MUSE_TOKEN, Through::Link), (MUSE_LOCK, Through::Link), (MUSE_SETTINGS, Through::Link)];

/// `overlay`: a folder of the node's that reads as `shared` but for its
/// `own` folders (made, `0700`; a link in the place of one, taken away
/// first, never followed), each of `links` a link to the same path in
/// `shared` (that may not be there yet: the harness's sign-in written
/// later is read through it; on Windows, by the next run:
/// `overlay_link`). A link there that leads elsewhere is made
/// again; a file of the overlay's own in the place of a [`Through::File`]
/// is moved into `shared` or let go, and the link made again; anything
/// else in a link's place is left alone, warned of. Blocking.
fn overlay(shared: &Path, overlay: &Path, own: &[&str], links: &[(&str, Through)]) -> Result<(), String> {
    for dir in std::iter::once("").chain(own.iter().copied()) {
        let at = overlay.join(dir);
        if std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_symlink()) {
            crate::settings::remove_entry(&at)?;
        }
        std::fs::create_dir_all(&at).map_err(io(&at))?;
        sealed_root::set_path_mode(&at, 0o700).map_err(io(&at))?;
    }
    for &(link, through) in links {
        overlay_link(&overlay.join(link), &shared.join(link), through)?;
    }
    Ok(())
}

/// One link of [`overlay`]'s: `at`, to `to` in the shared home. Blocking.
#[cfg(not(windows))]
fn overlay_link(at: &Path, to: &Path, through: Through) -> Result<(), String> {
    match std::fs::symlink_metadata(at) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if std::fs::read_link(at).is_ok_and(|now| now == to) {
                return Ok(());
            }
            std::fs::remove_file(at).map_err(io(at))?;
        }
        Ok(meta) if meta.is_file() && matches!(through, Through::File) => adopt(at, to)?,
        Ok(_) => {
            warn_not_a_link(at);
            return Ok(());
        }
        Err(_) => {}
    }
    sealed_root::make_link(to, at).map_err(io(at))
}

/// One link of [`overlay`]'s on Windows, where an ordinary person may make
/// no symbolic link: a junction to a folder, a hard link to a file
/// (`crate::settings::link_apart`). A hard link looks like a file of the
/// harness's own, so which it is is told by its identity
/// ([`crate::settings::is_own`]). A file not in the shared home yet has no
/// link until the run after it is written there. Blocking.
#[cfg(windows)]
fn overlay_link(at: &Path, to: &Path, through: Through) -> Result<(), String> {
    if crate::settings::is_own(at, to)? {
        match std::fs::symlink_metadata(at) {
            Ok(meta) if meta.is_file() && matches!(through, Through::File) => adopt(at, to)?,
            Ok(_) => {
                warn_not_a_link(at);
                return Ok(());
            }
            Err(_) => {}
        }
    }
    if !crate::settings::link_apart(at, to)? {
        warn_not_a_link(at);
    }
    Ok(())
}

/// Something of the harness's own where an [`overlay`]'s link goes: left,
/// and said once.
fn warn_not_a_link(at: &Path) {
    if warn_anew(&format!("overlay not a link:{}", at.display()), String::new()) {
        tracing::warn!(at = %at.display(), "not a link of the node's: left alone");
    }
}

/// A file the harness wrote anew in an overlay (`at`) where the
/// node's link to `to` in the shared home was: moved onto `to` when newer
/// than it (or `to` is not there), as written through the link it would
/// have been; else let go. Never a sign-in ([`Through::File`]). Under the
/// grants' write lock. Looked at again once the lock is held: nothing to do
/// where it is no longer such a file. Blocking.
fn adopt(at: &Path, to: &Path) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    crate::grants::with_write_lock(|| {
        #[cfg(windows)]
        if !crate::settings::mode_links::is_own(at, to)? {
            return Ok(());
        }
        let meta = match std::fs::symlink_metadata(at) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(format!("{}: {err}", at.display())),
        };
        let theirs = std::fs::symlink_metadata(to).ok().and_then(|now| now.modified().ok());
        let newer = match (meta.modified().ok(), theirs) {
            (Some(mine), Some(theirs)) => mine > theirs,
            (_, None) => true,
            (None, Some(_)) => false,
        };
        if !newer {
            tracing::info!(at = %at.display(), "a file written in a thread's own home, older than the shared home's: let go");
            return std::fs::remove_file(at).map_err(io(at));
        }
        // This person's alone, whatever the harness made it.
        OsStorage.make_file_private(at).map_err(io(at))?;
        if let Some(up) = to.parent() {
            std::fs::create_dir_all(up).map_err(io(up))?;
        }
        if std::fs::rename(at, to).is_err() {
            // Another disk: copied beside it, then moved onto it.
            let beside = to.with_file_name(format!(".{}.pill-new.{}", to.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(), std::process::id()));
            copy_private(at, &beside).map_err(io(&beside)).and_then(|()| std::fs::rename(&beside, to).map_err(io(to))).inspect_err(|_| {
                let _ = std::fs::remove_file(&beside);
            })?;
            // The shared one is the new one by now: on Windows one still
            // open here is let go by a later run.
            match std::fs::remove_file(at) {
                Err(err) if cfg!(windows) => tracing::info!(at = %at.display(), "a file moved into the shared home is still open in a thread's own: left there for now: {err}"),
                removed => removed.map_err(io(at))?,
            }
        }
        tracing::info!(at = %at.display(), to = %to.display(), "a file written in a thread's own home: moved into the shared home");
        Ok(())
    })
}

/// `from` copied to `to`, for this person alone whatever `from` allows (a
/// secret may be in it), and on the disk before this returns: it is moved
/// onto its place next. One left at `to` by a node stopped part way goes.
fn copy_private(from: &Path, to: &Path) -> std::io::Result<()> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    match std::fs::remove_file(to) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut from = std::fs::File::open(from)?;
    let mut out = OsStorage.create_file_private(to)?;
    std::io::copy(&mut from, &mut out)?;
    out.sync_all()
}

/// What a run of `harness` for a thread whose working folder is shared is
/// given so it reads the hub's skills from the folder the node made for the
/// thread (`thread`, [`thread_own`]; the skills in `<thread>/<active>`,
/// [`hub_skill_dir_apart`]), in place of what `env` (the run's own, from
/// its settings) says:
/// - Claude Code: [`HUB_SKILLS_OWN`] added (`zeron_harness::EXTRA_SKILL_DIRS_ENV`,
///   `--add-dir`), whose `.claude/skills` it reads;
/// - Pi (`--skill`), Codex (`skills/extraRoots/set`) and OpenCode (its
///   inline `skills`): `<thread>/<active>`, likewise;
/// - Antigravity: `GEMINI_HOME` a home of the thread's own in
///   [`HUB_OVERLAYS`] (made here, and noted as the node's in its own folder:
///   [`overlay_made`]) whose `config/skills` are its, all else the shared
///   home's (`env`'s, its run's mode's home) through links ([`overlay`]).
///   Its sign-in (`acp_token.json`) is linked only for a run on its own
///   account (`mode`); through the gateway none is in the thread's home,
///   and one there is taken away (B126 P2-2). One agy wrote of its own over
///   the link is kept as the grants' shared one
///   ([`crate::settings::adopt_antigravity_token`], `paths`), never moved
///   onto the mode's home's link to it. Its `settings.json` is always a
///   link to its mode's home's: one agy wrote there is taken away, never
///   moved onto the mode's home's (B126 P2-B);
/// - Muse: `XDG_CONFIG_HOME` a configuration folder of the thread's own,
///   likewise for `muse/skills`, all else its run's mode's home's
///   (`env`'s). Its sign-in and lock (`muse/auth.json`,
///   `muse/.auth.json.lock`) are linked only for a run on its own account;
///   through the gateway neither is in the thread's folder, and one there
///   is taken away. A sign-in Muse wrote of its own over the link is kept as
///   the grants' shared one ([`crate::settings::adopt_muse_token`]), never
///   moved onto the mode's home's link to it; a lock is let go
///   ([`crate::settings::let_go_muse_lock`]). Its `settings.json` is always a link to its mode's
///   home's: one Muse wrote there is taken away, never moved onto the
///   mode's home's (as Antigravity's, B126 P2-B and P2-2);
///
/// Even with no skill laid out, so the run never reads the shared home's
/// skills either. Nothing for another harness. For Antigravity, each of
/// `sessions` (the thread's own) the shared home keeps a brain of and the
/// thread's own home does not yet is seeded into it ([`seed_brains`]), so
/// a session from before resumes in it whole: read from the shared home
/// itself, never its mode's home's link to it
/// ([`crate::settings::shared_of_mode_path`]). Blocking.
pub fn hub_skills_env(harness: &str, paths: &Paths, thread: &str, active: &Path, env: &BTreeMap<String, String>, sessions: &[String], mode: crate::grants::RunAuth) -> Result<Vec<(String, String)>, String> {
    if !plain_name(thread) {
        return Err(format!("{thread:?} is not a thread's name"));
    }
    let own = thread_own(paths, thread);
    let skills = own.join(active);
    std::fs::create_dir_all(&skills).map_err(io(&skills))?;
    let shown = |path: &Path| path.to_string_lossy().into_owned();
    let shared = |name: &str| env.get(name).map(PathBuf::from).filter(|at| at.is_absolute()).ok_or_else(|| format!("its settings name no {name}: the thread's own skills cannot be given to it"));
    let overlays = own.join(HUB_OVERLAYS);
    let home = |name: &str, var: &str, own_dirs: &[&str], links: &[(&str, Through)]| -> Result<Vec<(String, String)>, String> {
        std::fs::create_dir_all(&overlays).map_err(io(&overlays))?;
        sealed_root::set_path_mode(&overlays, 0o700).map_err(io(&overlays))?;
        let at = overlays.join(name);
        overlay(&shared(var)?, &at, own_dirs, links)?;
        Ok(vec![(var.to_owned(), shown(&at))])
    };
    Ok(match pill_proto::api::harness_id(harness).as_str() {
        "claude-code" => vec![(zeron_harness::EXTRA_SKILL_DIRS_ENV.to_owned(), shown(&own.join(HUB_SKILLS_OWN)))],
        "pi" | "codex" | "opencode" => vec![(zeron_harness::EXTRA_SKILL_DIRS_ENV.to_owned(), shown(&skills))],
        "antigravity" => {
            // Noted as the node's before anything is in it: only a home
            // the node made is ever handed back ([`clear_overlays`]).
            let made = overlay_made(paths, thread);
            if let Err(err) = note_made(&made) {
                return Err(format!("{}: {err}", made.display()));
            }
            let token = overlays.join(GEMINI_OVERLAY).join(GEMINI_TOKEN);
            // Only in folders of the thread's own: one made before as a link
            // to a shared home (B55) would lead to the grants' own sign-in.
            // [`overlay`] makes them folders; the next run looks again.
            let own_folders = [GEMINI_OVERLAY.to_owned(), format!("{GEMINI_OVERLAY}/antigravity-acp")].iter().all(|dir| std::fs::symlink_metadata(overlays.join(dir)).ok().is_none_or(|meta| meta.is_dir() && !meta.file_type().is_symlink()));
            // agy writes its `settings.json` anew as it signs in, over the
            // link: never kept, in either mode. The mode's home's is the
            // node's, written from the mode's own body before every run, so
            // one of the other mode's never lands on it (B126 P2-B). Taken
            // away here, so [`overlay`] links it again.
            if own_folders && let Ok(home) = shared("GEMINI_HOME") {
                drop_own_file(&overlays.join(GEMINI_OVERLAY).join(GEMINI_SETTINGS), &home.join(GEMINI_SETTINGS))?;
            }
            let links: Vec<(&str, Through)> = match mode {
                crate::grants::RunAuth::Api => {
                    if own_folders {
                        drop_sign_in(&token)?;
                    }
                    GEMINI_LINKS.iter().copied().filter(|(link, _)| *link != GEMINI_TOKEN).collect()
                }
                crate::grants::RunAuth::Account => {
                    // Never the node's own link: on Windows a file too, and
                    // an old one may be of a sign-in taken back since.
                    if own_folders && crate::settings::is_own(&token, &shared("GEMINI_HOME")?.join(GEMINI_TOKEN))? {
                        crate::settings::adopt_antigravity_token(paths, harness, &token)?;
                    }
                    // A file agy writes there after this is left for the next
                    // run to keep as above, never moved onto the mode's
                    // home's link to the shared one.
                    GEMINI_LINKS.to_vec()
                }
            };
            let given = home(GEMINI_OVERLAY, "GEMINI_HOME", &GEMINI_OWN, &links)?;
            let from = crate::settings::shared_of_mode_path(paths, harness, mode, &shared("GEMINI_HOME")?);
            let seeded = seed_brains(&from, &own, sessions);
            if seeded > 0 {
                tracing::info!(thread = %thread, seeded, "the thread's Antigravity sessions from before its own home: seeded into it");
            }
            given
        }
        "muse" => {
            let config = overlays.join(XDG_OVERLAY);
            // Only in folders of the thread's own: one made before as a link
            // would lead to the mode's home, or the shared one.
            // [`overlay`] makes them folders; the next run looks again.
            let own_folders = [XDG_OVERLAY.to_owned(), format!("{XDG_OVERLAY}/muse")].iter().all(|dir| std::fs::symlink_metadata(overlays.join(dir)).ok().is_none_or(|meta| meta.is_dir() && !meta.file_type().is_symlink()));
            // Its settings are the mode's home's, written from the mode's
            // own body before every run: a file in the place of their link
            // (one filtered for a run before, [`muse_settings_overlay`], or
            // one Muse wrote) is taken away, never moved onto them, so one
            // of the other mode's never lands on them and [`overlay`] links
            // them again.
            if own_folders && let Ok(home) = shared("XDG_CONFIG_HOME") {
                drop_own_file(&config.join(MUSE_SETTINGS), &home.join(MUSE_SETTINGS))?;
            }
            // Its sign-in and lock: on its own account alone, a sign-in Muse
            // wrote there kept as the grants' shared one; a file Muse writes
            // there after this is left for the next run to settle likewise.
            settle_muse_sign_in(paths, harness, &config, mode)?;
            home(XDG_OVERLAY, "XDG_CONFIG_HOME", &XDG_OWN, &muse_links_for(&XDG_LINKS, mode))?
        }
        _ => Vec::new(),
    })
}

/// The folder of the node's own (never a thread's working folder, never
/// [`HUB_OVERLAYS`]) where a thread whose working folder is its own is
/// given a configuration folder for Muse apart from the shared one, only
/// while its run's session MCP servers clash with the shared settings'
/// ([`muse_settings_overlay`]).
pub const MUSE_OVERLAYS: &str = "muse-overlays";

/// [`MUSE_OVERLAYS`]' folder for `thread`.
pub fn muse_overlay_dir(paths: &Paths, thread: &str) -> PathBuf {
    paths.data.join(MUSE_OVERLAYS).join(thread)
}

/// What a configuration folder of [`MUSE_OVERLAYS`] links to the run's
/// mode's one: all but its settings, which are a file of its own; its
/// sign-in and lock ([`MUSE_TOKEN`], [`MUSE_LOCK`]) on its own account
/// alone ([`muse_settings_overlay`]).
const MUSE_APART_LINKS: [(&str, Through); 4] = [("git", Through::Link), ("muse/skills", Through::Link), (MUSE_TOKEN, Through::Link), (MUSE_LOCK, Through::Link)];

/// A sign-in and lock Muse wrote of its own in a configuration folder of a
/// thread's (`config`: [`HUB_OVERLAYS`]' or [`MUSE_OVERLAYS`]') where the
/// links to its run's mode's were, for a run in `mode`: on its own account
/// the sign-in kept as the grants' shared one of `harness` where newer
/// ([`crate::settings::adopt_muse_token`]), never moved onto the mode's home's
/// link to it, and the lock let go ([`crate::settings::let_go_muse_lock`]);
/// through the gateway both taken away, never moved anywhere. Only where `config` and its `muse` are
/// folders of their own (never through a link). Blocking.
fn settle_muse_sign_in(paths: &Paths, harness: &str, config: &Path, mode: crate::grants::RunAuth) -> Result<(), String> {
    let own_folders = [config.to_path_buf(), config.join("muse")].iter().all(|dir| std::fs::symlink_metadata(dir).ok().is_none_or(|meta| meta.is_dir() && !meta.file_type().is_symlink()));
    if !own_folders {
        return Ok(());
    }
    match mode {
        crate::grants::RunAuth::Api => {
            drop_sign_in(&config.join(MUSE_TOKEN))?;
            drop_sign_in(&config.join(MUSE_LOCK))
        }
        crate::grants::RunAuth::Account => {
            crate::settings::adopt_muse_token(paths, harness, &config.join(MUSE_TOKEN))?;
            crate::settings::let_go_muse_lock(paths, harness, &config.join(MUSE_LOCK))
        }
    }
}

/// `links` for a run in `mode`: through the gateway, without Muse's sign-in
/// and lock.
fn muse_links_for(links: &[(&'static str, Through)], mode: crate::grants::RunAuth) -> Vec<(&'static str, Through)> {
    links.iter().copied().filter(|(link, _)| mode == crate::grants::RunAuth::Account || (*link != MUSE_TOKEN && *link != MUSE_LOCK)).collect()
}

/// Muse's settings without the host MCP servers named as a run's
/// ([`muse_settings_filtered`]).
#[derive(Debug, PartialEq, Eq)]
pub struct MuseFiltered {
    /// The settings as written for the run.
    pub body: Vec<u8>,
    /// The host servers left out, by name.
    pub shadowed: Vec<String>,
}

/// The host MCP servers of Muse's settings (`body`, `settings.json`) named
/// as one of `session` (lowercased names: the run's session servers and
/// [`RESERVED_SERVER_NAMES`]) in any case, as Muse Code compares them:
/// `None` when none is, else the settings without them (every other key,
/// and every other server, as it was) and their names. `Err` when the
/// settings are not a JSON object.
pub fn muse_settings_filtered(body: &[u8], session: &BTreeSet<String>) -> Result<Option<MuseFiltered>, String> {
    let mut doc: Value = serde_json::from_slice(body).map_err(|err| format!("not JSON: {err}"))?;
    let Some(top) = doc.as_object_mut() else { return Err("not a JSON object".to_owned()) };
    let Some(servers) = top.get_mut("mcpServers").and_then(Value::as_object_mut) else { return Ok(None) };
    let shadowed: Vec<String> = servers.keys().filter(|name| session.contains(&name.to_ascii_lowercase())).cloned().collect();
    if shadowed.is_empty() {
        return Ok(None);
    }
    for name in &shadowed {
        servers.remove(name);
    }
    let mut out = serde_json::to_vec_pretty(&doc).map_err(|err| err.to_string())?;
    out.push(b'\n');
    Ok(Some(MuseFiltered { body: out, shadowed }))
}

/// Writes `body` as Muse's settings in the configuration folder
/// `relative` under `base`, a folder of the node's own (a thread's own
/// folder, [`thread_own`], for its overlay in [`HUB_OVERLAYS`]; or
/// [`MUSE_OVERLAYS`]), `0600`. Every folder below `base` is opened a part
/// at a time, never through a link, so a link put in the place of one (by
/// what runs in the thread) never leads the write to the shared settings.
/// Written beside and moved onto its place: a link there is replaced
/// itself, never written through, and the settings are never missing.
fn write_muse_settings(base: &Path, relative: &Path, body: &[u8]) -> Result<(), String> {
    let at_path = base.join(relative).join(MUSE_SETTINGS);
    let held = at::open_path(base).map_err(io(base))?;
    let muse = at::open_under(&held, &relative.join("muse"), false).map_err(io(&at_path))?;
    write_at(&muse, OsStr::new("settings.json"), body, 0o600).map_err(io(&at_path))
}

/// Takes away `thread`'s configuration folder of [`MUSE_OVERLAYS`], if
/// any, for a run of `harness` in `mode`: a sign-in Muse wrote anew in it on
/// its own account kept as the grants' shared one first when newer
/// ([`settle_muse_sign_in`]), never through a link nor onto a mode's home's
/// link; nothing in it followed. Blocking.
pub fn clear_muse_overlay(paths: &Paths, thread: &str, harness: &str, mode: crate::grants::RunAuth) -> Result<(), String> {
    if !plain_name(thread) {
        return Ok(());
    }
    let root = paths.data.join(MUSE_OVERLAYS);
    let held = match at::open_path(&root) {
        Ok(held) => held,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("{}: {err}", root.display())),
    };
    let name = OsStr::new(thread);
    match at::stat(&held, name) {
        Ok(now) if now.kind == at::Kind::Dir => {}
        Ok(_) => return at::remove_file(&held, name).map_err(io(&root.join(thread))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("{}: {err}", root.join(thread).display())),
    }
    let dir = root.join(thread);
    settle_muse_sign_in(paths, harness, &dir, mode)?;
    at::remove_all(&held, name, REMOVE_MAX_DEPTH).map_err(io(&dir))
}

/// The configuration folder (`XDG_CONFIG_HOME`) a Muse run of `thread`
/// reads, so no host MCP server of the shared settings (`shared`'s
/// `muse/settings.json`, as the node just wrote them, with whatever the
/// person keeps there) has the name of one of the run's session servers
/// (`session`, lowercased: Muse Code 1.5.0 refuses the whole session on
/// such a clash). The hub's server wins: it is the one the hub grants,
/// seals and audits. The shared settings are never changed: other threads
/// (of other projects, other grants) read them at the same time.
///
/// `given`: the folder the run was given so far. A thread's own in
/// [`HUB_OVERLAYS`] (its working folder shared, [`hub_skills_env`]): its
/// settings, a link to the shared ones, made a file of its own without the
/// clashing servers while there is a clash (a link again on the next run
/// with none, [`hub_skills_env`]); it stays the run's. The shared one (its
/// working folder its own): while there is a clash, a folder of
/// [`MUSE_OVERLAYS`] reading as the shared one but for its settings,
/// outside the working folder; with none, the shared one, and that folder
/// taken away ([`clear_muse_overlay`]). Any other: left as it is.
///
/// `shared` is the configuration folder of the run's mode (`mode`,
/// [`crate::settings::prepare_mode_home`]): a folder apart links its
/// sign-in and lock on its own account alone, and a sign-in Muse wrote in it
/// is kept as the grants' shared one of `harness`, never moved onto the mode's
/// home's link ([`settle_muse_sign_in`]).
///
/// Settings not there, or not read as JSON: nothing filtered (said once),
/// and never an error of the run's. Blocking.
pub fn muse_settings_overlay(paths: &Paths, thread: &str, harness: &str, shared: &Path, given: &Path, session: &BTreeSet<String>, mode: crate::grants::RunAuth) -> Result<PathBuf, String> {
    if !plain_name(thread) || !shared.is_absolute() {
        return Ok(given.to_path_buf());
    }
    let own_relative = Path::new(HUB_OVERLAYS).join(XDG_OVERLAY);
    let own = thread_own(paths, thread).join(&own_relative);
    let apart = given == own.as_path();
    if !apart && given != shared {
        return Ok(given.to_path_buf());
    }
    let settings = shared.join(MUSE_SETTINGS);
    let filtered = match std::fs::read(&settings) {
        Ok(body) => match muse_settings_filtered(&body, session) {
            Ok(filtered) => filtered,
            Err(why) => {
                if warn_anew(&format!("muse settings unread:{}", settings.display()), why.clone()) {
                    tracing::warn!(at = %settings.display(), "Muse's settings could not be read for host MCP servers named as the run's: none is filtered: {why}");
                }
                None
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            if warn_anew(&format!("muse settings unread:{}", settings.display()), err.to_string()) {
                tracing::warn!(at = %settings.display(), "Muse's settings could not be read for host MCP servers named as the run's: none is filtered: {err}");
            }
            None
        }
    };
    if let Some(MuseFiltered { shadowed, .. }) = &filtered {
        tracing::info!(thread = %thread, shadowed = ?shadowed, "Muse host MCP servers named as the run's session servers: left out of its settings for this thread, the session's kept");
    }
    if apart {
        if let Some(MuseFiltered { body, .. }) = &filtered {
            write_muse_settings(&thread_own(paths, thread), &own_relative, body)?;
        }
        clear_muse_overlay(paths, thread, harness, mode)?;
        return Ok(given.to_path_buf());
    }
    let Some(MuseFiltered { body, .. }) = filtered else {
        clear_muse_overlay(paths, thread, harness, mode)?;
        return Ok(shared.to_path_buf());
    };
    let root = paths.data.join(MUSE_OVERLAYS);
    sealed_root::create_dir_all_mode(&root, 0o700).map_err(io(&root))?;
    if std::fs::symlink_metadata(&root).is_ok_and(|meta| !meta.is_dir() || meta.file_type().is_symlink()) {
        return Err(format!("{}: not a folder of the node's", root.display()));
    }
    let dir = muse_overlay_dir(paths, thread);
    settle_muse_sign_in(paths, harness, &dir, mode)?;
    overlay(shared, &dir, &["muse"], &muse_links_for(&MUSE_APART_LINKS, mode))?;
    write_muse_settings(&root, Path::new(thread), &body)?;
    Ok(dir)
}

/// The folder of the node's own (never a thread's working folder, never
/// [`HUB_OVERLAYS`]) where a Codex (or Codex Security) run of a thread is
/// given a home apart from its mode's (`CODEX_HOME`), only while one of its
/// run's MCP servers has the name of one in that home's `config.toml`
/// ([`codex_config_overlay`]).
pub const CODEX_OVERLAYS: &str = "codex-overlays";

/// The name of a Codex home apart in its thread's folder of
/// [`CODEX_OVERLAYS`]: one for each harness (Codex, Codex Security) and
/// mode (`.modes/<mode>`, as [`crate::settings::mode_home`] names it), so a run never
/// hands what Codex made in another harness's or mode's home apart (its
/// first-run files, an account's sign-in) to its own mode's home (m1).
/// `None` for a harness that is not one folder's name.
pub(crate) fn codex_overlay_slot(harness: &str, mode: crate::grants::RunAuth) -> Option<String> {
    let slot = format!("{harness}-{}", mode.as_str());
    (plain_name(harness) && plain_name(&slot)).then_some(slot)
}

/// [`CODEX_OVERLAYS`]' folder for a `harness` run of `thread` in `mode`:
/// `<thread>/<harness>-<mode>` ([`codex_overlay_slot`]). `None` for a
/// harness that has none.
pub fn codex_overlay_dir(paths: &Paths, harness: &str, mode: crate::grants::RunAuth, thread: &str) -> Option<PathBuf> {
    codex_overlay_slot(harness, mode).map(|slot| paths.data.join(CODEX_OVERLAYS).join(thread).join(slot))
}

/// The folder `name` in `dir`, held open, made (`mode`) where it is not
/// there and set to `mode`: anything else in its place (a link, a file)
/// taken away itself first, never followed. Blocking.
fn own_dir_at(dir: &Dir, name: &OsStr, mode: u32) -> std::io::Result<Dir> {
    match at::stat(dir, name) {
        Ok(now) if now.kind == at::Kind::Dir => {}
        Ok(_) => {
            at::remove_file(dir, name)?;
            at::make_dir(dir, name, mode)?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => match at::make_dir(dir, name, mode) {
            Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists => return Err(err),
            _ => {}
        },
        Err(err) => return Err(err),
    }
    let held = at::open_dir(dir, name)?;
    at::chmod(&held, mode)?;
    Ok(held)
}

/// Whether `err`, of making something in a folder held open, may say that
/// folder was taken away since: not found, or on Windows access denied,
/// what it says of a folder that is going.
fn taken_away(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound || (cfg!(windows) && err.kind() == std::io::ErrorKind::PermissionDenied)
}

/// Takes away the folder `name` in `dir` only where it is empty: one with
/// anything left in it (another harness's or mode's home apart, what an
/// older node left there) or gone already is left as it is. Blocking.
fn remove_if_empty(dir: &Dir, name: &OsStr) -> std::io::Result<()> {
    match at::remove_dir(dir, name) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound || sealed_root::is_not_empty(&err) => Ok(()),
        done => done,
    }
}

/// Codex's settings in its home: in a home apart, a file of its own.
const CODEX_CONFIG: &str = "config.toml";
/// Each Codex process's scratch in its home (`tmp/arg0`): a home apart
/// keeps its own, as each mode's home does.
const CODEX_TMP: &str = "tmp";
/// Codex's sign-in in its home: one it wrote over a home apart's link is
/// kept as the grants' shared one where it is the newer
/// ([`crate::settings::adopt_account_token`]), never moved onto the mode's
/// home's link to it.
const CODEX_AUTH: &str = "auth.json";
/// The lock Codex takes to write its sign-in: one made over a home apart's
/// link is let go.
const CODEX_AUTH_LOCK: &str = "auth.lock";

/// Whether `name`, in a Codex home, is one of its SQLite databases or their
/// journals: kept in the shared home alone (`CODEX_SQLITE_HOME`), never in
/// a home apart.
fn codex_sqlite(name: &str) -> bool {
    [".sqlite", ".sqlite-wal", ".sqlite-shm", ".sqlite-journal"].iter().any(|end| name.ends_with(end))
}

/// What a home apart never links to the run's mode's home: what is being
/// written (`.*`), its settings (its own), each process's scratch, the
/// databases and the pictures ([`crate::settings::CODEX_PICTURES`]).
fn codex_apart(name: &str) -> bool {
    name.starts_with('.') || name == CODEX_CONFIG || name == CODEX_TMP || name == crate::settings::CODEX_PICTURES || codex_sqlite(name)
}

/// Codex's settings without the MCP servers named as a run's
/// ([`codex_config_filtered`]).
#[derive(Debug, PartialEq, Eq)]
pub struct CodexFiltered {
    /// The settings as written for the run.
    pub body: Vec<u8>,
    /// The servers left out, by name.
    pub shadowed: Vec<String>,
}

/// The `[mcp_servers.<name>]` tables of Codex's settings (`body`,
/// `config.toml`) whose name is exactly one of `session` (the run's own
/// servers and [`RESERVED_SERVER_NAMES`]): `None` when none is, else the
/// settings without them (every other key and server, and their comments,
/// as they were) and their names. Exactly, as TOML keys are: Codex merges a
/// run's server into the table of its very name, whatever is in it
/// (live, `codex-cli 0.179.0`: a server there reached at an address, `url`,
/// leaves the run's, started as a command, refused as `url is not supported
/// for stdio`; neither a whole table, a whole `mcp_servers` nor a null in
/// the run's overrides replaces it), and keeps two whose names differ in
/// case apart. `Err` when the settings are not TOML.
pub fn codex_config_filtered(body: &str, session: &BTreeSet<String>) -> Result<Option<CodexFiltered>, String> {
    let mut doc: toml_edit::DocumentMut = body.parse().map_err(|err| format!("not TOML: {err}"))?;
    let Some(servers) = doc.get_mut("mcp_servers").and_then(toml_edit::Item::as_table_like_mut) else { return Ok(None) };
    let shadowed: Vec<String> = servers.iter().map(|(name, _)| name.to_owned()).filter(|name| session.contains(name)).collect();
    if shadowed.is_empty() {
        return Ok(None);
    }
    for name in &shadowed {
        servers.remove(name);
    }
    Ok(Some(CodexFiltered { body: doc.to_string().into_bytes(), shadowed }))
}

/// The home (`CODEX_HOME`) a Codex (or Codex Security, `harness`) run of
/// `thread` reads, so no MCP server of `home`'s `config.toml` (its mode's
/// home, as the node just wrote it, with whatever the person keeps there)
/// has the name of one of the run's own (`session`: Codex refuses the whole
/// thread, `thread/start` and `thread/resume` alike, on such a clash, see
/// [`codex_config_filtered`]). The run's server wins: it is the one the hub
/// grants, seals and audits. `home` is never changed: other threads (of
/// other projects, other grants) read it at the same time.
///
/// While there is a clash: a home of [`CODEX_OVERLAYS`] reading as `home`
/// but for its `config.toml`, a file of its own (`0600`) without the
/// clashing servers ([`link_codex_overlay`]), outside the working folder.
/// With none: `home`, and that folder taken away ([`clear_codex_overlay`]).
///
/// Settings not there, or not read as TOML: nothing filtered (said once),
/// and never an error of the run's. Blocking.
pub fn codex_config_overlay(paths: &Paths, harness: &str, mode: crate::grants::RunAuth, thread: &str, home: &Path, session: &BTreeSet<String>) -> Result<PathBuf, String> {
    let Some(slot) = codex_overlay_slot(harness, mode).filter(|_| plain_name(thread) && home.is_absolute()) else {
        return Ok(home.to_path_buf());
    };
    let root = paths.data.join(CODEX_OVERLAYS);
    if home.starts_with(&root) {
        return Ok(home.to_path_buf());
    }
    let settings = home.join(CODEX_CONFIG);
    let unread = |why: String| {
        if warn_anew(&format!("codex config unread:{}", settings.display()), why.clone()) {
            tracing::warn!(at = %settings.display(), "Codex's settings could not be read for MCP servers named as the run's: none is filtered: {why}");
        }
    };
    let filtered = match std::fs::read_to_string(&settings) {
        Ok(body) => codex_config_filtered(&body, session).unwrap_or_else(|why| {
            unread(why);
            None
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            unread(err.to_string());
            None
        }
    };
    let Some(CodexFiltered { body, shadowed }) = filtered else {
        clear_codex_overlay(paths, harness, mode, thread, Some(home))?;
        return Ok(home.to_path_buf());
    };
    tracing::info!(thread = %thread, harness = %harness, mode = mode.as_str(), shadowed = ?shadowed, "Codex MCP servers of its settings named as the run's own: left out of the settings of a home apart for this thread, the run's kept");
    sealed_root::create_dir_all_mode(&root, 0o700).map_err(io(&root))?;
    if std::fs::symlink_metadata(&root).is_ok_and(|meta| !meta.is_dir() || meta.file_type().is_symlink()) {
        return Err(format!("{}: not a folder of the node's", root.display()));
    }
    let held = at::open_path(&root).map_err(io(&root))?;
    let dir = root.join(thread).join(&slot);
    // `<thread>`, then `<thread>/<slot>`, each made `0700` and never
    // through a link. Another harness's or mode's run of the thread may
    // take away `<thread>` as it clears its own, emptied, in between: made
    // again.
    let mut tries = 0;
    let own = loop {
        tries += 1;
        let made = own_dir_at(&held, OsStr::new(thread), 0o700).and_then(|parent| own_dir_at(&parent, OsStr::new(&slot), 0o700));
        match made {
            Err(err) if taken_away(&err) && tries < 3 => continue,
            made => break made.map_err(io(&dir))?,
        }
    };
    link_codex_overlay(paths, harness, home, &own, &dir)?;
    write_at(&own, OsStr::new(CODEX_CONFIG), &body, 0o600).map_err(io(&dir.join(CODEX_CONFIG)))?;
    Ok(dir)
}

/// `own`, a home apart of [`CODEX_OVERLAYS`] held open (at `dir`, made
/// `0700` by its caller, never through a link), set right so it reads as
/// `home` but for what [`codex_apart`] keeps its own: a link to each other
/// entry of `home` (made again where it leads elsewhere; one to an entry
/// `home` no longer has taken away), its `config.toml` a file of its own
/// (written by its caller, never through a link: anything else in its
/// place is taken away). What Codex made in it of its own
/// ([`codex_overlay_hand_back`]) is handed back first. Each name is looked
/// at, linked, moved and taken away in `own` itself, never through `dir`
/// again, so a folder put at `dir` since is never written (on Windows, where
/// a link is made by its path, `dir` is kept from being put elsewhere
/// meanwhile: [`held_in_place`]). Blocking.
fn link_codex_overlay(paths: &Paths, harness: &str, home: &Path, own: &Dir, dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let _held = held_in_place(own, dir)?;
    let config = OsStr::new(CODEX_CONFIG);
    if at::stat(own, config).is_ok_and(|now| now.kind != at::Kind::File) {
        at::remove_all(own, config, REMOVE_MAX_DEPTH).map_err(io(&dir.join(config)))?;
    }
    // An older node linked it to the mode's home's.
    let pictures = OsStr::new(crate::settings::CODEX_PICTURES);
    if at::stat(own, pictures).is_ok_and(|now| now.kind == at::Kind::Link) {
        at::remove_file(own, pictures).and_then(|()| at::make_dir(own, pictures, 0o700)).map_err(io(&dir.join(pictures)))?;
    }
    let held_home = at::open_path(home).map_err(io(home))?;
    let mut wanted: BTreeSet<OsString> = at::names(&held_home).map_err(io(home))?.into_iter().filter(|name| !codex_apart(&name.to_string_lossy())).collect();
    for name in at::names(own).map_err(io(dir))? {
        if codex_apart(&name.to_string_lossy()) {
            continue;
        }
        match at::stat(own, &name) {
            Ok(now) if !codexs_own(&now, &dir.join(&name), &home.join(&name))? => {
                if !(wanted.contains(&name) && links_to(own, &name, &home.join(&name))) {
                    match at::remove_file(own, &name) {
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        done => done.map_err(io(&dir.join(&name)))?,
                    }
                }
            }
            Ok(_) => {
                if codex_overlay_hand_back(paths, harness, (own, dir), (&held_home, home), &name)? {
                    wanted.insert(name);
                } else {
                    wanted.remove(&name);
                }
            }
            Err(_) => {}
        }
    }
    for name in &wanted {
        #[cfg(windows)]
        if !crate::settings::link_apart(&dir.join(name), &home.join(name))? {
            warn_not_a_link(&dir.join(name));
        }
        #[cfg(not(windows))]
        match at::symlink(&home.join(name), own, name) {
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            made => made.map_err(io(&dir.join(name)))?,
        }
    }
    Ok(())
}

/// Whether what is at `at` in a home apart (`now`) is Codex's own, not the
/// node's link to `to` in the mode's home. On Windows, where a file's link
/// is a hard link, by its identity ([`crate::settings::is_own`]).
fn codexs_own(now: &at::Stat, at: &Path, to: &Path) -> Result<bool, String> {
    if now.kind == at::Kind::Link {
        return Ok(false);
    }
    if cfg!(windows) { crate::settings::is_own(at, to) } else { Ok(true) }
}

/// Whether the link `name` in `own` leads to `to`. On Windows it is left to
/// `crate::settings::link_apart`, which looks and points it again.
fn links_to(own: &Dir, name: &OsStr, to: &Path) -> bool {
    cfg!(windows) || at::read_link(own, name).is_ok_and(|now| now == to)
}

/// `dir` itself kept where it is while what this gives is held, once it is
/// known to be the folder held open as `own`: Windows moves or takes away no
/// folder that is open and not shared for it. It holds that folder alone,
/// not those above it nor what it is made into while empty: against another
/// run of the node's, or a slip, not a program of the same person's, which
/// reads the sign-in anyway.
#[cfg(windows)]
fn held_in_place(own: &Dir, dir: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    /// Of winnt.h and winbase.h: all but `FILE_SHARE_DELETE`; a folder
    /// opened, and itself rather than where it leads.
    const FILE_SHARE_READ_WRITE: u32 = 0x3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ_WRITE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(dir).map_err(io(dir))?;
    let (here, own) = (at::fstat(&held).map_err(io(dir))?, at::fstat(own).map_err(io(dir))?);
    if here.kind != at::Kind::Dir || here.identity != own.identity {
        return Err(format!("{}: another folder was put in its place", dir.display()));
    }
    Ok(held)
}

/// Whether `dir` is there and a folder of its own, never a link. An error
/// where it could not be looked at.
pub(crate) fn is_real_folder(dir: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => Ok(meta.is_dir() && !sealed_root::is_link(&meta)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("{}: {err}", dir.display())),
    }
}

/// `link` in `folder`, where `folder` and every folder on the way to it is
/// there and a folder of its own, never a link; none where one is not. An
/// error where one could not be looked at.
pub(crate) fn in_real_folders(folder: PathBuf, link: &Path) -> Result<Option<PathBuf>, String> {
    let mut at = folder;
    for part in link.components() {
        if !is_real_folder(&at)? {
            return Ok(None);
        }
        at.push(part);
    }
    Ok(Some(at))
}

/// Every hard link to the shared sign-in `shared` of the harness's `home`
/// in a thread's own home, on Windows: what replaces it or takes it back
/// reaches those too ([`crate::settings::replace_shared`],
/// [`crate::settings::unlink_shared`]). Under the grants' write lock.
///
/// `sign_in` is its path in `home`. Codex's in each home apart of an
/// account's run ([`CODEX_OVERLAYS`]), whether it has the link yet or not.
/// Antigravity's home ([`HUB_OVERLAYS`]) and Muse's configuration folder of
/// either kind ([`HUB_OVERLAYS`], [`MUSE_OVERLAYS`]) say
/// nothing of the mode they were made for, and one of a
/// gateway run must never be given a sign-in: only where the node's link
/// is, an old one that could not be pointed again among them
/// ([`crate::settings::mode_links::is_linked`]). Only in folders, never
/// through a link but the node's own folder of them (which may lie on
/// another disk). With them, why any that may be there could not be looked
/// for: a take-back is not done while there is one.
#[cfg(any(windows, test))]
pub(crate) fn sign_in_links(paths: &Paths, home: &Path, shared: &Path, sign_in: &Path) -> (Vec<PathBuf>, Vec<String>) {
    // Where the threads' folders are, the link in each, and whether only one
    // that is there now counts.
    let threads = || paths.data.join(THREADS);
    let places: Vec<(PathBuf, PathBuf, bool)> = if sign_in == Path::new(CODEX_AUTH) {
        let slot = home.file_name().and_then(|harness| codex_overlay_slot(&harness.to_string_lossy(), crate::grants::RunAuth::Account));
        slot.into_iter().map(|slot| (paths.data.join(CODEX_OVERLAYS), Path::new(&slot).join(CODEX_AUTH), false)).collect()
    } else if sign_in == Path::new(crate::grants::MUSE_AUTH) {
        let auth = Path::new("muse").join("auth.json");
        vec![(threads(), Path::new(HUB_OVERLAYS).join(XDG_OVERLAY).join(&auth), true), (paths.data.join(MUSE_OVERLAYS), auth, true)]
    } else {
        vec![(threads(), Path::new(HUB_OVERLAYS).join(GEMINI_OVERLAY).join(GEMINI_TOKEN), true)]
    };
    let (mut links, mut failed) = (Vec::new(), Vec::new());
    for (root, link, linked) in places {
        let threads = match std::fs::read_dir(&root) {
            Ok(threads) => threads,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                failed.push(format!("{}: {err}", root.display()));
                continue;
            }
        };
        for thread in threads {
            match thread.map_err(|err| format!("{}: {err}", root.display())).and_then(|thread| in_real_folders(thread.path(), &link)) {
                Ok(Some(at)) if !linked || crate::settings::mode_links::is_linked(&at, shared) => links.push(at),
                Ok(_) => {}
                Err(why) => failed.push(why),
            }
        }
    }
    (links, failed)
}

/// Something Codex made of its own (`name`, not a link) in a home apart
/// (`from`: held open, and where it is) where the same name in the mode's
/// home it reads as (`to`, likewise) is: its sign-in kept as the grants'
/// shared one where it is the newer, else let go
/// ([`crate::settings::adopt_account_token`]); the lock it takes to write
/// it let go (both let go where the mode's home has no sign-in, a run
/// through the gateway's); anything else moved into the mode's home where
/// that has nothing of its name (the mode's home hands it on to the shared
/// one as it is set right, [`crate::settings::prepare_mode_home`]), else
/// kept as it is (warned of once) and read by this thread alone. Looked
/// at, moved and taken away in the folders held open, never through a
/// link. True where it is linked from now on. Blocking.
fn codex_overlay_hand_back(paths: &Paths, harness: &str, from: (&Dir, &Path), to: (&Dir, &Path), name: &OsStr) -> Result<bool, String> {
    let ((own, dir), (home, home_path)) = (from, to);
    let (at_path, to_path) = (dir.join(name), home_path.join(name));
    let is_file = at::stat(own, name).is_ok_and(|now| now.kind == at::Kind::File);
    if is_file && (name == CODEX_AUTH || name == CODEX_AUTH_LOCK) {
        // Through the gateway the mode's home has no sign-in: none is read,
        // none kept. On Windows its account's has none either before the
        // first one is written, which may be this one.
        let account = Path::new(crate::settings::MODE_HOMES).join(crate::grants::RunAuth::Account.as_str());
        let signed_in = at::stat(home, name).is_ok() || (cfg!(windows) && home_path.ends_with(account));
        if signed_in && name == CODEX_AUTH {
            crate::settings::adopt_account_token(paths, harness, CODEX_AUTH, &at_path)?;
        }
        match at::remove_all(own, name, REMOVE_MAX_DEPTH) {
            // A lock another process of Codex's holds: its own until a run
            // finds it let go, never a reason to refuse this one.
            #[cfg(windows)]
            Err(err) if name == CODEX_AUTH_LOCK && crate::settings::mode_links::in_use(&err) => return Ok(false),
            removed => removed.map_err(io(&at_path))?,
        }
        return Ok(signed_in);
    }
    match at::stat(home, name) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            match at::rename_between(own, name, home, name) {
                // Windows moves nothing a program has open: left for a run
                // that finds it closed.
                #[cfg(windows)]
                Err(err) if crate::settings::mode_links::in_use(&err) => {
                    tracing::info!(at = %at_path.display(), "what Codex made in a thread's home apart is open: moved into its mode's home later");
                    return Ok(false);
                }
                moved => moved.map_err(io(&at_path))?,
            }
            tracing::info!(at = %at_path.display(), to = %to_path.display(), "what Codex made in a thread's home apart: moved into its mode's home and linked back");
            Ok(true)
        }
        Err(err) => Err(format!("{}: {err}", to_path.display())),
        Ok(_) => {
            if warn_anew(&format!("codex overlay kept apart:{}", at_path.display()), String::new()) {
                tracing::warn!(at = %at_path.display(), "a thread's Codex home apart holds something of its own its mode's home has too: both kept as they are, the thread reads its own");
            }
            Ok(false)
        }
    }
}

/// Takes away the home apart of [`CODEX_OVERLAYS`] of a `harness` run of
/// `thread` in `mode`, if any: what Codex made of its own in it handed back
/// to `home` first, the mode's home it read as
/// ([`codex_overlay_hand_back`]), never through a link; nothing in it
/// followed. Then `thread`'s folder there, only where nothing else is left
/// in it: another harness's or mode's home apart, and anything an older
/// node left there (one home apart for every harness and mode), are never
/// handed to this one's home, nor taken away. Blocking.
pub fn clear_codex_overlay(paths: &Paths, harness: &str, mode: crate::grants::RunAuth, thread: &str, home: Option<&Path>) -> Result<(), String> {
    let Some(slot) = codex_overlay_slot(harness, mode).filter(|_| plain_name(thread)) else {
        return Ok(());
    };
    let root = paths.data.join(CODEX_OVERLAYS);
    let held = match at::open_path(&root) {
        Ok(held) => held,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("{}: {err}", root.display())),
    };
    let name = OsStr::new(thread);
    let up = root.join(thread);
    match at::stat(&held, name) {
        Ok(now) if now.kind == at::Kind::Dir => {}
        Ok(_) => return at::remove_file(&held, name).map_err(io(&up)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("{}: {err}", up.display())),
    }
    let parent = match at::open_dir(&held, name) {
        Ok(parent) => parent,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("{}: {err}", up.display())),
    };
    let own_name = OsStr::new(&slot);
    let dir = up.join(&slot);
    match at::stat(&parent, own_name) {
        Ok(now) if now.kind == at::Kind::Dir => {
            if let Some(home) = home {
                let own = at::open_dir(&parent, own_name).map_err(io(&dir))?;
                #[cfg(windows)]
                let _held = held_in_place(&own, &dir)?;
                let mut back: Vec<OsString> = Vec::new();
                for entry in at::names(&own).map_err(io(&dir))? {
                    if !codex_apart(&entry.to_string_lossy())
                        && let Ok(now) = at::stat(&own, &entry)
                        && codexs_own(&now, &dir.join(&entry), &home.join(&entry))?
                    {
                        back.push(entry);
                    }
                }
                if !back.is_empty() {
                    let held_home = at::open_path(home).map_err(io(home))?;
                    for entry in &back {
                        codex_overlay_hand_back(paths, harness, (&own, &dir), (&held_home, home), entry)?;
                    }
                }
            }
            at::remove_all(&parent, own_name, REMOVE_MAX_DEPTH).map_err(io(&dir))?;
        }
        Ok(_) => at::remove_file(&parent, own_name).map_err(io(&dir))?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("{}: {err}", dir.display())),
    }
    remove_if_empty(&held, name).map_err(io(&up))
}

/// Takes away a sign-in (`at`, a file or a link) in a thread's own home
/// for a run through the gateway: never read, never moved anywhere. A
/// folder in its place is left alone, warned of. Blocking.
fn drop_sign_in(at: &Path) -> Result<(), String> {
    // Under the grants' lock: on Windows a grant written meanwhile would
    // point the link it saw at the new sign-in, here again.
    crate::grants::with_write_lock(|| {
        #[cfg(windows)]
        crate::settings::mode_links::clear_beside(at)?;
        match std::fs::symlink_metadata(at) {
            Ok(meta) if meta.is_dir() => {
                if warn_anew(&format!("overlay sign-in folder:{}", at.display()), String::new()) {
                    tracing::warn!(at = %at.display(), "a folder where a thread's own home's sign-in would be: left alone");
                }
                Ok(())
            }
            Ok(_) => {
                crate::settings::remove_entry(at)?;
                // A note left of it does no harm.
                #[cfg(windows)]
                let _ = crate::settings::mode_links::forget(at);
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("{}: {err}", at.display())),
        }
    })
}

/// Takes away a file the harness wrote of its own (`at`) in a thread's own
/// home where the node's [`Through::Link`] to `to` goes: never read, never
/// moved anywhere, so [`overlay`] links it again. A link (the node's, or one
/// [`overlay`] makes again) is left to [`overlay`]; a folder is left alone,
/// warned of by it. Blocking.
fn drop_own_file(at: &Path, to: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(at) {
        Ok(meta) if meta.is_file() && crate::settings::is_own(at, to)? => {
            tracing::info!(at = %at.display(), "a file the harness wrote in a thread's own home where its mode's home's is linked: let go");
            std::fs::remove_file(at).map_err(io(at))
        }
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("{}: {err}", at.display())),
    }
}

/// The folder of the node's own (never a thread's) where it notes each
/// thread's Antigravity home it made ([`overlay_made`]).
pub const OVERLAYS_MADE: &str = "hub_overlays";

/// The node's note that it made `thread`'s own Antigravity home
/// ([`hub_skills_env`]), in its own folder ([`OVERLAYS_MADE`]), where
/// nothing that runs in the thread's folder reaches: what alone lets that
/// home's brains go back to the shared home ([`clear_overlays`]).
pub fn overlay_made(paths: &Paths, thread: &str) -> PathBuf {
    paths.data.join(OVERLAYS_MADE).join(thread)
}

/// Notes `made` ([`overlay_made`]): an empty file of the node's, its folder
/// the node's alone (`0700`), never written through a link.
fn note_made(made: &Path) -> std::io::Result<()> {
    if let Some(up) = made.parent() {
        sealed_root::create_dir_all_mode(up, 0o700)?;
    }
    if made.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return Ok(());
    }
    write_small(made, b"")
}

/// Where a thread's own Antigravity home keeps its sessions' brains,
/// relative to the thread's own folder.
pub fn overlay_brains() -> PathBuf {
    Path::new(HUB_OVERLAYS).join(GEMINI_OVERLAY).join(GEMINI_BRAIN)
}

/// The shared home Antigravity runs in, as the node's settings name it:
/// its `GEMINI_HOME` among its home's variables, else its own (`{home}`
/// and `{data}` filled in, [`Paths::write_target`]). The one home every
/// mode's home links its sessions to (B126: `.modes/<mode>`'s `brain` and
/// `conversations`), whichever mode a run is in, so no mode is looked at
/// here. Where a thread's own home's brains go back to
/// ([`clear_overlays`]). None when the settings name none, name it with
/// anything else to fill in, or outside the harness's home in the node's
/// folder.
pub fn shared_gemini_home(settings: &Settings, paths: &Paths) -> Option<PathBuf> {
    const NAME: &str = "GEMINI_HOME";
    let table = crate::settings::for_harness(settings, "antigravity")?;
    let said = table.home.as_ref().and_then(|home| home.env.get(NAME)).or_else(|| table.env.get(NAME))?;
    let at = paths.write_target(&table.harness, said).ok()?;
    (!at.to_string_lossy().contains(['{', '}'])).then_some(at)
}

/// The overlays in the folder the node made for a thread (`thread`,
/// [`HUB_OVERLAYS`]) that `harness` is not given ([`hub_skills_env`]),
/// taken away: every one, and the folder of them, when its working folder
/// is its own again (`harness` none); else another harness's, the thread
/// having switched. Never through a link (what they link to stays): all of
/// it is reached from the thread's own folder held open ([`at`]).
///
/// Before Antigravity's home goes, the brains of the thread's own
/// `sessions` (session ids alone) in it go back to the shared home
/// (`gemini_home`, as the node's settings name it: [`shared_gemini_home`]),
/// merged file by file ([`hand_back_brains`]); only for a home the node
/// noted making ([`overlay_made`]). One it never made (put there by what
/// runs in the thread's folder) is only taken away: nothing is written
/// outside the thread's folder for it. A handback that fails keeps that
/// home for the next time, as does one whose shared home or sessions are
/// not known now (`gemini_home` or `sessions` none). Blocking.
pub fn clear_overlays(paths: &Paths, thread: &str, harness: Option<&str>, gemini_home: Option<&Path>, sessions: Option<&[String]>) {
    if !plain_name(thread) {
        return;
    }
    let own = thread_own(paths, thread);
    let Ok(held) = at::open_path(&own) else { return };
    let name = OsStr::new(HUB_OVERLAYS);
    // A link in its place (the thread's working folder may be this very
    // folder): never followed.
    if !at::stat(&held, name).is_ok_and(|now| now.kind == at::Kind::Dir) {
        return;
    }
    let Ok(overlays) = at::open_dir(&held, name) else { return };
    let kept = harness.and_then(overlay_of).map(|(name, _)| name);
    let made = overlay_made(paths, thread);
    let depth = REMOVE_MAX_DEPTH.max(BRAIN_DEPTH + 8);
    let mut kept_back = false;
    for (overlay, _) in OVERLAYS {
        if Some(overlay) == kept || !at::stat(&overlays, OsStr::new(overlay)).is_ok_and(|now| now.kind == at::Kind::Dir) {
            continue;
        }
        if overlay == GEMINI_OVERLAY && made.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            // A home the node made whose brains cannot be handed back now
            // (no shared home named, the thread's sessions unread): kept,
            // with its note, for a time they can.
            let (Some(shared), Some(sessions)) = (gemini_home, sessions) else {
                tracing::warn!(thread = %thread, shared = gemini_home.is_some(), sessions = sessions.is_some(), "the thread's own Antigravity home cannot be handed back now: it is kept");
                kept_back = true;
                continue;
            };
            match hand_back_brains(&held, shared, sessions) {
                Ok(0) => {}
                Ok(back) => tracing::info!(thread = %thread, back, "the thread's Antigravity sessions: handed back to the shared home"),
                Err(err) => {
                    tracing::warn!(thread = %thread, "the thread's Antigravity sessions could not be handed back to the shared home: its home is kept: {err}");
                    kept_back = true;
                    continue;
                }
            }
        }
        if let Err(err) = at::remove_all(&overlays, OsStr::new(overlay), depth) {
            tracing::warn!(at = %own.join(HUB_OVERLAYS).join(overlay).display(), "a thread's own overlay could not be taken away: {err}");
            kept_back = true;
        }
    }
    if kept_back {
        return;
    }
    // No Antigravity home of the thread's own left: no note of one either.
    if kept != Some(GEMINI_OVERLAY) {
        let _ = std::fs::remove_file(&made);
    }
    if kept.is_none() {
        // Anything else put there goes too, never through a link.
        if let Err(err) = at::remove_all(&held, name, depth) {
            tracing::warn!(at = %own.join(HUB_OVERLAYS).display(), "a thread's own overlays could not all be taken away: {err}");
        }
    }
}

/// Where Antigravity keeps what it holds of each session as it runs (its
/// plans, its artifacts, its transcript), one folder per session, in its
/// home.
pub const GEMINI_BRAIN: &str = "antigravity-acp/brain";
/// How deep a session's brain is copied.
const BRAIN_DEPTH: usize = 16;

/// A session of Antigravity's, as it names its brain's folders: a UUID.
fn antigravity_session(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 36 && bytes.iter().enumerate().all(|(i, &b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// `body` as the small file `path`, written beside it and moved onto it,
/// never through a link. Nothing is left on an error. Blocking.
fn write_small(path: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let temp = path.with_file_name(new_name());
    let written = (|| {
        let mut file = sealed_root::create_new_no_follow(&temp, 0o600)?;
        file.write_all(body)?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// The file `name` in `from` copied as `as_name` in `to` (made new): cloned
/// where the disk can ([`clone_file`]), else read and written; never
/// through a link, and only a plain file (a FIFO, a device or a link in
/// its place is passed over: false). Its owner's bits and modified time
/// kept. Whether it was copied.
fn copy_file_at(from: &Dir, name: &OsStr, to: &Dir, as_name: &OsStr) -> std::io::Result<bool> {
    let mut source = at::open_file(from, name, at::OpenFile::read().nonblocking())?;
    let now = at::fstat(&source)?;
    if now.kind != at::Kind::File {
        return Ok(false);
    }
    let mode = 0o600 | (now.mode & 0o100);
    let out = if clone_file(&source, to, as_name) {
        // Its mode and times set through the copy held open, whatever
        // mode the clone took.
        at::open_file(to, as_name, at::OpenFile::read().nonblocking())?
    } else {
        let mut out = at::open_file(to, as_name, at::OpenFile::create_new(mode))?;
        std::io::copy(&mut source, &mut out)?;
        out
    };
    sealed_root::set_mode(&out, mode)?;
    if let Some(modified) = now.modified {
        out.set_modified(modified)?;
    }
    Ok(true)
}

/// Whether `result` failed because what it was asked of went away (taken
/// away while a brain was copied): passed over, never a failure.
fn gone<T>(result: &std::io::Result<T>) -> bool {
    matches!(result, Err(err) if err.kind() == std::io::ErrorKind::NotFound)
}

/// Everything in `from` copied into `to` (an empty folder): folders
/// (`0700`) and plain files alone, at most `depth` folders deep; links,
/// FIFOs and devices passed over, never followed; what goes away as it is
/// copied passed over too. Blocking.
fn copy_tree_at(from: &Dir, to: &Dir, depth: usize) -> std::io::Result<()> {
    for name in at::names(from)? {
        let now = at::stat(from, &name);
        if gone(&now) {
            continue;
        }
        match now?.kind {
            at::Kind::Dir if depth > 0 => {
                at::make_dir(to, &name, 0o700)?;
                let inner = at::open_dir(from, &name);
                if gone(&inner) {
                    continue;
                }
                copy_tree_at(&inner?, &at::open_dir(to, &name)?, depth - 1)?;
            }
            at::Kind::File => {
                let copied = copy_file_at(from, &name, to, &name);
                if !gone(&copied) {
                    copied?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The folder `name` in `from` copied whole into `to` as `as_name`, which
/// is not there: into a stage of its own in `to` first ([`new_name`]),
/// moved into place once whole. Nothing is left on an error. Blocking.
fn copy_dir_into(from: &Dir, name: &OsStr, to: &Dir, as_name: &OsStr) -> std::io::Result<()> {
    let stage = new_name();
    at::make_dir(to, &stage, 0o700)?;
    let done = (|| {
        copy_tree_at(&at::open_dir(from, name)?, &at::open_dir(to, &stage)?, BRAIN_DEPTH)?;
        at::rename(to, &stage, as_name)
    })();
    if done.is_err() {
        let _ = at::remove_all(to, &stage, BRAIN_DEPTH + 1);
    }
    done
}

/// The brain of each of `sessions` (the thread's own, session ids alone)
/// the shared Antigravity home (`shared`) keeps and the thread's own home
/// (in `thread`, the folder the node made for it: [`overlay_brains`]) does
/// not, copied into it whole ([`copy_dir_into`]): real files, never links
/// (Antigravity reads and writes a session's files there only as files of
/// that home's own), so a session from before the thread had its own home
/// resumes in it with its plans, its artifacts and its transcript. One
/// seeded before is never written over. Each session on its own: one that
/// cannot be seeded is warned of, and the rest still are. How many were
/// seeded. Blocking.
pub fn seed_brains(shared: &Path, thread: &Path, sessions: &[String]) -> usize {
    let wanted: Vec<&String> = sessions.iter().filter(|session| antigravity_session(session)).collect();
    if wanted.is_empty() {
        return 0;
    }
    let from = match at::open_path(shared).and_then(|home| at::open_under(&home, Path::new(GEMINI_BRAIN), false)) {
        Ok(from) => from,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(at = %shared.join(GEMINI_BRAIN).display(), "the shared Antigravity home's brains could not be read: none is seeded: {err}");
            }
            return 0;
        }
    };
    let to = match at::open_path(thread).and_then(|own| at::open_under(&own, &overlay_brains(), false)) {
        Ok(to) => to,
        Err(err) => {
            tracing::warn!(at = %thread.join(overlay_brains()).display(), "the thread's own Antigravity home's brains could not be opened: none is seeded: {err}");
            return 0;
        }
    };
    let mut seeded = 0;
    for session in wanted {
        let name = OsStr::new(session.as_str());
        if at::stat(&to, name).is_ok() || !at::stat(&from, name).is_ok_and(|now| now.kind == at::Kind::Dir) {
            continue;
        }
        match copy_dir_into(&from, name, &to, name) {
            Ok(()) => seeded += 1,
            Err(err) => tracing::warn!(session = %session, "an Antigravity session from before could not be seeded into the thread's own home: the rest still are: {err}"),
        }
    }
    seeded
}

/// Where google's CLI keeps each session's conversation (`<id>.db`, with
/// its `-wal` and `-shm`) and brain, in its home.
pub const GEMINI_CLI_CONVERSATIONS: &str = "antigravity-cli/conversations";
pub const GEMINI_CLI_BRAIN: &str = "antigravity-cli/brain";
/// What sits beside a conversation's database while SQLite has it open.
const SQLITE_SIDES: [&str; 2] = ["-wal", "-shm"];

/// The CLI sessions of a thread (`sessions`, the thread's own, session ids
/// alone) that a gateway turn wrote in the person's own home (`real_home`,
/// `~/.gemini/antigravity-cli`) before google's CLI was given a home of its
/// own (`--gemini-dir`), copied into the shared home the node now gives it
/// (`shared`, [`shared_gemini_home`]), so such a session resumes there.
///
/// - Only the thread's own sessions, each a UUID ([`antigravity_session`]):
///   nothing else in the person's home is ever looked at.
/// - The person's home is only read, never written or taken from: their
///   `~/.gemini` as they keep it (a link of theirs followed), every folder
///   below it opened a part at a time and every file never through a link
///   ([`at`]); links, FIFOs and devices passed over; a brain at most
///   [`BRAIN_DEPTH`] folders deep.
/// - One the shared home has already (its `<id>.db`) is never written over.
///   Its brain is copied whole first ([`copy_dir_into`]) where the shared
///   home has none, then its `-wal` and `-shm` beside a name of their own
///   and moved into place (any of the shared home's not the session's own
///   taken away), its `<id>.db` last: a conversation is never there before
///   all of it is.
/// - Each session on its own: one that cannot be copied is warned of, and
///   the rest still are; nothing here stops a turn.
///
/// None where the person's home is not known, or is the shared home's own
/// (a node whose harness home is the person's). How many were copied.
/// Blocking.
pub fn seed_legacy_cli_sessions(real_home: &Path, shared: &Path, sessions: &[String]) -> usize {
    let wanted: Vec<&String> = sessions.iter().filter(|session| antigravity_session(session)).collect();
    if wanted.is_empty() || real_home.as_os_str().is_empty() || !real_home.is_absolute() {
        return 0;
    }
    let legacy = real_home.join(".gemini");
    let same = |a: &Path, b: &Path| a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b);
    if same(&legacy, shared) || shared.parent().is_some_and(|up| same(up, real_home)) {
        return 0;
    }
    // The person's own: `~/.gemini` as they keep it (a link of theirs to
    // where it really is followed: the shared home's own is passed over
    // above), all below it read a part at a time, never through a link.
    let from_gemini = match at::open_path(&legacy) {
        Ok(gemini) => gemini,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(at = %legacy.display(), "the person's ~/.gemini could not be read: no CLI session from before is carried over: {err}");
            }
            return 0;
        }
    };
    let from_conversations = match at::open_under(&from_gemini, Path::new(GEMINI_CLI_CONVERSATIONS), false) {
        Ok(from) => from,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(at = %legacy.join(GEMINI_CLI_CONVERSATIONS).display(), "the CLI's sessions from before could not be read: none is carried over: {err}");
            }
            return 0;
        }
    };
    let from_brain = at::open_under(&from_gemini, Path::new(GEMINI_CLI_BRAIN), false).ok();
    // The node's own, made before the run ([`crate::settings::prepare_home`]).
    let to = at::open_path(shared).and_then(|home| Ok((at::open_under(&home, Path::new(GEMINI_CLI_CONVERSATIONS), false)?, at::open_under(&home, Path::new(GEMINI_CLI_BRAIN), false)?)));
    let (to_conversations, to_brain) = match to {
        Ok(to) => to,
        Err(err) => {
            tracing::warn!(at = %shared.join("antigravity-cli").display(), "the CLI's shared home could not be opened: no session from before is carried over: {err}");
            return 0;
        }
    };
    let mut seeded = 0;
    for session in wanted {
        let db = OsString::from(format!("{session}.db"));
        if at::stat(&to_conversations, &db).is_ok() || !at::stat(&from_conversations, &db).is_ok_and(|now| now.kind == at::Kind::File) {
            continue;
        }
        let copied = (|| -> std::io::Result<bool> {
            let name = OsStr::new(session.as_str());
            if let Some(from_brain) = &from_brain
                && at::stat(from_brain, name).is_ok_and(|now| now.kind == at::Kind::Dir)
                && gone(&at::stat(&to_brain, name))
            {
                copy_dir_into(from_brain, name, &to_brain, name)?;
            }
            for side in SQLITE_SIDES {
                let side = OsString::from(format!("{session}.db{side}"));
                let theirs = at::stat(&from_conversations, &side);
                if theirs.as_ref().is_ok_and(|now| now.kind == at::Kind::File) {
                    copy_staged(&from_conversations, &side, &to_conversations)?;
                } else {
                    // None of the session's own: none left of another's.
                    match at::remove_file(&to_conversations, &side) {
                        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                        _ => {}
                    }
                }
            }
            copy_staged(&from_conversations, &db, &to_conversations)
        })();
        match copied {
            Ok(true) => seeded += 1,
            Ok(false) => {}
            // Taken away as it was copied: passed over.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(session = %session, "a CLI session from before could not be carried over to its shared home: the rest still are: {err}"),
        }
    }
    seeded
}

/// The file `name` in `from` copied into `to` under the same name: beside
/// it under a name of its own first ([`new_name`]), moved into place once
/// whole. Whether it was copied (a plain file alone: [`copy_file_at`]).
/// Nothing is left on an error. Blocking.
fn copy_staged(from: &Dir, name: &OsStr, to: &Dir) -> std::io::Result<bool> {
    let stage = new_name();
    let done = (|| {
        if !copy_file_at(from, name, to, &stage)? {
            let _ = at::remove_file(to, &stage);
            return Ok(false);
        }
        at::rename(to, &stage, name).map(|()| true)
    })();
    if done.is_err() {
        let _ = at::remove_file(to, &stage);
    }
    done
}

/// The files of `from` merged into `to`, at most `depth` folders deep:
/// one `to` has not, or has older (by its time written), copied there
/// under a name of its own ([`new_name`]) and moved onto its place, whole;
/// folders made as needed (`0700`). Never a file `to` alone has taken
/// away; links, FIFOs and devices passed over on either side, never
/// followed. How many files were copied. Blocking.
fn merge_tree_at(from: &Dir, to: &Dir, depth: usize) -> std::io::Result<usize> {
    let mut copied = 0;
    for name in at::names(from)? {
        let mine = at::stat(from, &name);
        if gone(&mine) {
            continue;
        }
        let mine = mine?;
        let theirs = at::stat(to, &name);
        match mine.kind {
            at::Kind::Dir if depth > 0 => {
                match &theirs {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => at::make_dir(to, &name, 0o700)?,
                    Ok(now) if now.kind == at::Kind::Dir => {}
                    // Something else of that name there: left alone.
                    _ => continue,
                }
                let inner = at::open_dir(from, &name);
                if gone(&inner) {
                    continue;
                }
                copied += merge_tree_at(&inner?, &at::open_dir(to, &name)?, depth - 1)?;
            }
            at::Kind::File => {
                let newer = match &theirs {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
                    Ok(now) if now.kind == at::Kind::File => mine.modified > now.modified,
                    _ => false,
                };
                if !newer {
                    continue;
                }
                let stage = new_name();
                let done = (|| {
                    if !copy_file_at(from, &name, to, &stage)? {
                        let _ = at::remove_file(to, &stage);
                        return Ok(false);
                    }
                    at::rename(to, &stage, &name).map(|()| true)
                })();
                if done.is_err() {
                    let _ = at::remove_file(to, &stage);
                }
                if gone(&done) {
                    continue;
                }
                if done? {
                    copied += 1;
                }
            }
            _ => {}
        }
    }
    Ok(copied)
}

/// The brains of `sessions` (the thread's own, session ids alone) in the
/// Antigravity home of the thread's folder held open as `thread`
/// ([`overlay_brains`]) handed back to the shared home `shared`, merged
/// file by file ([`merge_tree_at`]): what the shared home has not, or has
/// older, is copied there; nothing it has alone is ever taken away, so a
/// brain the thread's home began afresh never takes the place of the
/// shared one's history. No other folder found there is ever handed back.
/// How many sessions had files go back. Blocking.
fn hand_back_brains(thread: &Dir, shared: &Path, sessions: &[String]) -> Result<usize, String> {
    let wanted: Vec<&String> = sessions.iter().filter(|session| antigravity_session(session)).collect();
    if wanted.is_empty() {
        return Ok(0);
    }
    let from = match at::open_under(thread, &overlay_brains(), false) {
        Ok(from) => from,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(format!("{}: {err}", overlay_brains().display())),
    };
    let to = at::open_path(shared).and_then(|home| at::open_under(&home, Path::new(GEMINI_BRAIN), true)).map_err(|err| format!("{}: {err}", shared.join(GEMINI_BRAIN).display()))?;
    let mut back = 0;
    for session in wanted {
        let name = OsStr::new(session.as_str());
        if !at::stat(&from, name).is_ok_and(|now| now.kind == at::Kind::Dir) {
            continue;
        }
        match at::stat(&to, name) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                copy_dir_into(&from, name, &to, name).map_err(|err| format!("{session}: {err}"))?;
                back += 1;
            }
            Ok(now) if now.kind == at::Kind::Dir => {
                let mine = at::open_dir(&from, name).map_err(|err| format!("{session}: {err}"))?;
                let theirs = at::open_dir(&to, name).map_err(|err| format!("{session}: {err}"))?;
                if merge_tree_at(&mine, &theirs, BRAIN_DEPTH).map_err(|err| format!("{session}: {err}"))? > 0 {
                    back += 1;
                }
            }
            // Something else of that name in the shared home: left alone.
            _ => {}
        }
    }
    Ok(back)
}

/// What the node's mark in a skill folder says of `skill`.
fn hub_mark_of(skill: &pill_proto::ResolvedSkill) -> String {
    format!("{}\n{}\n", skill.id, skill.bundle_hash)
}

/// What the node's mark in `name` (in `dir`) says, when `name` is a folder
/// of its own (not a link) with a mark that is a file of its own (never a
/// link, a FIFO or a device), at most [`MARK_MAX_BYTES`].
fn hub_mark(dir: &Dir, name: &OsStr) -> Option<String> {
    use std::io::Read;
    let held = at::open_dir(dir, name).ok()?;
    let now = at::stat(&held, OsStr::new(HUB_SKILL_MARK)).ok()?;
    if now.kind != at::Kind::File || now.len > MARK_MAX_BYTES {
        return None;
    }
    let file = at::open_file(&held, OsStr::new(HUB_SKILL_MARK), at::OpenFile::read().nonblocking()).ok()?;
    let mut text = String::new();
    file.take(MARK_MAX_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

/// The skill folders laid out whose every byte this run of the node knows,
/// as it laid them out or checked them ([`hub_skill_intact`]): by where each
/// is, which folder it was and the bundle it holds. Nothing is flushed to the
/// disk as it is laid out, so a crash may leave one marked whole with other
/// bytes in it; a crash ends the process, so one from before it is always
/// looked at again.
static HUB_COPIES_CHECKED: Mutex<BTreeMap<PathBuf, (CopyId, String)>> = Mutex::new(BTreeMap::new());

/// The most of [`HUB_COPIES_CHECKED`]: past it all are forgotten, and each is
/// only checked once more.
const HUB_COPIES_CHECKED_MOST: usize = 8192;

/// Whether this run of the node knows the bytes of the skill folder at `at`.
fn hub_copy_checked(at: &Path, id: CopyId, skill: &pill_proto::ResolvedSkill) -> bool {
    let checked = HUB_COPIES_CHECKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    checked.get(at).is_some_and(|(was, hash)| *was == id && *hash == skill.bundle_hash)
}

/// Notes that it does ([`hub_copy_checked`]).
fn note_hub_copy_checked(at: PathBuf, id: CopyId, skill: &pill_proto::ResolvedSkill) {
    let mut checked = HUB_COPIES_CHECKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if checked.len() >= HUB_COPIES_CHECKED_MOST && !checked.contains_key(&at) {
        checked.clear();
    }
    checked.insert(at, (id, skill.bundle_hash.clone()));
}

/// Whether the skill folder `name` (in `dir`) still holds each of
/// `skill`'s files as laid out: a file of its own, of its size, runnable or
/// not as it should be, and with `read` of its hash too, its bytes read back
/// (the first time a run of the node finds it, [`hub_copy_checked`]). A file
/// taken away, or its bytes lost in a crash, is laid out again; one written
/// makes the folder the member's ([`hub_copy_untouched`]), found here by its
/// size or mode, or of the same size once the node starts anew or the
/// skill's next version comes.
fn hub_skill_intact(dir: &Dir, name: &OsStr, skill: &pill_proto::ResolvedSkill, read: bool) -> bool {
    use std::io::Read;
    let Ok(held) = at::open_dir(dir, name) else { return false };
    skill.files.iter().all(|file| {
        let path = Path::new(&file.path);
        let (Some(file_name), up) = (path.file_name(), path.parent().filter(|up| !up.as_os_str().is_empty())) else { return false };
        let inner = match up {
            Some(up) => match at::open_under(&held, up, false) {
                Ok(inner) => inner,
                Err(_) => return false,
            },
            None => match held.try_clone() {
                Ok(inner) => inner,
                Err(_) => return false,
            },
        };
        if !at::stat(&inner, file_name).is_ok_and(|now| now.kind == at::Kind::File && now.len == file.size && (now.mode & 0o111 != 0) == file.executable) {
            return false;
        }
        if !read {
            return true;
        }
        // Never waiting: what runs in the folder may put a pipe in its place.
        let mut bytes = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
        at::open_file(&inner, file_name, at::OpenFile::read().nonblocking()).and_then(|kept| kept.take(file.size.saturating_add(1)).read_to_end(&mut bytes)).is_ok()
            && bytes.len() as u64 == file.size
            && pill_proto::sha256_hex(&bytes) == file.sha256
    })
}

/// A file of the cache cloned as `name` in `dir` (made new): a copy on
/// write that shares the cache's blocks until either is written (APFS
/// `fclonefileat`, Linux `FICLONE` on btrfs or xfs), never a link to the
/// cache's own file. False where the disk cannot (another disk, another
/// kind of disk): nothing is left then.
fn clone_file(source: &std::fs::File, dir: &Dir, name: &OsStr) -> bool {
    at::clone_file(source, dir, name)
}

/// Opens the folder held open as `dir`, and all in it at most `depth` folders down, to
/// everyone to read, and leaves no file in it that its owner may write: what an Isolated
/// VM is given to read alone, whose file server has no right to pass over a mode and
/// tells the guest that all of it is root's (`vm::linux`). A link is left as it is, and
/// what is gone meanwhile is fine. All that can be set is; the first that cannot is the
/// error.
///
/// The node's mark of a hub's skill ([`HUB_SKILL_MARK`]) comes last of all in the
/// skill's folder, after the folders in it: setting permissions sets a time changed, and
/// anything changed after the mark is taken for the member's ([`hub_copy_untouched`]).
#[cfg(unix)]
pub(crate) fn hold_to_reading(dir: &Dir, depth: usize) -> std::io::Result<()> {
    let mut first = open_to_all(dir);
    let mut names = at::names(dir)?;
    names.sort_by_key(|name| name.as_os_str() == HUB_SKILL_MARK);
    for name in names {
        let held = at::stat(dir, &name).and_then(|now| match now.kind {
            at::Kind::Dir if depth == 0 => Err(std::io::Error::other("folders in it go too deep")),
            at::Kind::Dir => hold_to_reading(&at::open_dir(dir, &name)?, depth - 1),
            at::Kind::File if now.mode != read_alone(now.mode) => {
                let file = at::open_file(dir, &name, at::OpenFile::read().nonblocking())?;
                let now = at::fstat(&file)?;
                if now.kind == at::Kind::File { at::chmod(&file, read_alone(now.mode)) } else { Ok(()) }
            }
            _ => Ok(()),
        });
        match held {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            held => first = first.and(held),
        }
    }
    first
}

/// The permissions of a file of `mode` that is only read, and run if it is run now.
#[cfg(unix)]
fn read_alone(mode: u32) -> u32 {
    if mode & 0o111 == 0 { 0o444 } else { 0o555 }
}

/// Lets everyone into the folder held open as `dir`, whatever this process's mask made
/// of it.
#[cfg(unix)]
fn open_to_all(dir: &Dir) -> std::io::Result<()> {
    let mode = at::fstat(dir)?.mode;
    if mode & 0o555 == 0o555 { Ok(()) } else { at::chmod(dir, mode | 0o555) }
}

/// [`open_to_all`], of each folder on the way from `dir` (not itself) to `relative` in it.
#[cfg(unix)]
fn open_way_to_all(dir: &Dir, relative: &Path) -> std::io::Result<()> {
    let mut here = dir.try_clone()?;
    for part in relative.components() {
        here = at::open_dir(&here, part.as_os_str())?;
        open_to_all(&here)?;
    }
    Ok(())
}

/// Lay out `skill` as `slug` in `dir`, from its bundle in the node's cache
/// (`cached`), into a folder of its own beside its place ([`HUB_STAGE`]),
/// the node's mark last, then moved into place whole; gives the folder's
/// [`CopyId`]. Each file is the cache's, a plain file of its size (never
/// through a link), cloned copy-on-write where the disk can
/// ([`clone_file`]), else read, checked against its hash and written (a
/// cached bundle that is not what it names is let go, fetched again for the
/// next turn). Never a hard link to the cache: what runs in the folder
/// could write through one into every thread's copy. Runnable (`0755`) or
/// not (`0644`) as the bundle says, or with `read_only` `0555`/`0444`, the
/// node's mark too, and last ([`hold_to_reading`]): nothing in it is ever
/// changed by the node after its mark. Nothing is left on an error.
fn lay_out_hub_skill(dir: &Dir, slug: &str, skill: &pill_proto::ResolvedSkill, cached: &Path, read_only: bool) -> Result<CopyId, String> {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let stage = OsString::from(format!("{HUB_STAGE}{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    at::make_dir(dir, &stage, 0o755).map_err(|err| format!("its folder could not be made: {err}"))?;
    let let_go = |why: String| {
        // The node's own cache, changed under it: let go, so the next turn
        // fetches the bundle whole again.
        let _ = std::fs::remove_dir_all(cached);
        format!("{why}: the cached bundle is let go")
    };
    let written = (|| -> Result<(), String> {
        let held = at::open_dir(dir, &stage).map_err(|err| err.to_string())?;
        for file in &skill.files {
            let path = Path::new(&file.path);
            let Some(name) = path.file_name() else { return Err(format!("`{}` names no file", file.path)) };
            let inner = match path.parent().filter(|up| !up.as_os_str().is_empty()) {
                Some(up) => at::open_under(&held, up, true).map_err(|err| format!("`{}`: {err}", file.path))?,
                None => held.try_clone().map_err(|err| err.to_string())?,
            };
            let mut source = sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), &cached.join(path), true)
                .map_err(|err| let_go(format!("`{}` could not be read from the cache ({err})", file.path)))?;
            let meta = source.metadata().map_err(|err| format!("`{}`: {err}", file.path))?;
            if !meta.is_file() || meta.len() != file.size {
                return Err(let_go(format!("`{}` in the cache is not the file the skill names", file.path)));
            }
            let mode = match (file.executable, read_only) {
                (true, false) => 0o755,
                (false, false) => 0o644,
                (true, true) => 0o555,
                (false, true) => 0o444,
            };
            if clone_file(&source, &inner, name) {
                let out = at::open_file(&inner, name, at::OpenFile::read()).map_err(|err| format!("`{}`: {err}", file.path))?;
                sealed_root::set_mode(&out, mode).map_err(|err| format!("`{}`: {err}", file.path))?;
                continue;
            }
            let mut bytes = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
            (&mut source).take(file.size.saturating_add(1)).read_to_end(&mut bytes).map_err(|err| format!("`{}`: {err}", file.path))?;
            if bytes.len() as u64 != file.size || pill_proto::sha256_hex(&bytes) != file.sha256 {
                return Err(let_go(format!("`{}` in the cache is not the file the skill names", file.path)));
            }
            let mut out = at::open_file(&inner, name, at::OpenFile::create_new(mode)).map_err(|err| format!("`{}`: {err}", file.path))?;
            out.write_all(&bytes).map_err(|err| format!("`{}`: {err}", file.path))?;
            sealed_root::set_mode(&out, mode).map_err(|err| format!("`{}`: {err}", file.path))?;
        }
        write_at(&held, OsStr::new(HUB_SKILL_MARK), hub_mark_of(skill).as_bytes(), 0o644).map_err(|err| format!("its mark: {err}"))?;
        #[cfg(unix)]
        if read_only {
            hold_to_reading(&held, REMOVE_MAX_DEPTH).map_err(|err| format!("it could not be made read only: {err}"))?;
        }
        at::rename(dir, &stage, OsStr::new(slug)).map_err(|err| format!("it could not be moved into place: {err}"))
    })();
    if let Err(why) = written {
        let _ = at::remove_all(dir, &stage, REMOVE_MAX_DEPTH);
        return Err(why);
    }
    at::stat(dir, OsStr::new(slug)).map(|now| now.id).map_err(|err| format!("laid out, then gone: {err}"))
}

/// A working folder the node did not make, held open as its own: a cloud
/// sandbox's workspace, the sandbox being the thread's alone.
fn open_trusted(folder: &Path) -> Option<Owned> {
    let real = std::fs::canonicalize(folder).ok()?;
    let held = at::open_path(&real).ok()?;
    let top = held.try_clone().ok()?;
    Some(Owned { folder: held, folder_real: real.clone(), top, top_said: real.clone(), top_real: real })
}

/// What a turn's hub skills are laid out as ([`put_hub_skills`]).
pub struct HubLayout<'a> {
    /// Each skill the turn is given, with its bundle in the node's cache, or
    /// none when it is not there now (fetched in vain): a copy laid out
    /// before that is still as it should be is kept then.
    pub skills: &'a [(pill_proto::ResolvedSkill, Option<PathBuf>)],
    /// The running harness's folder of a thread's skills, relative to the
    /// working folder ([`hub_skill_dir`]): the only one laid out in.
    pub active: &'a Path,
    /// Every folder laid out in before ([`hub_skill_dirs`]): pruned.
    pub known: &'a [PathBuf],
    /// Files laid out read only (a thread's own folder of them, beside a
    /// working folder it shares).
    pub read_only: bool,
    /// Named in the checkout's `info/exclude` ([`keep_hub_skills_out_of_git`]).
    pub exclude: bool,
    /// The worktree the node made for the thread, if it noted one: the only
    /// git folder outside the thread's own whose `info/exclude` is written
    /// is the one that worktree was made from.
    pub made: Option<&'a MadeWorktree>,
}

/// What [`put_hub_skills`] came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaidOut {
    /// The skills laid out, by slug.
    pub slugs: Vec<String>,
    /// Whether anything was laid out, replaced or taken away: a harness's
    /// process started before then lists other skills.
    pub changed: bool,
}

/// What the node laid out of the hub's skills for a thread ([`HUB_RECORD`]):
/// by each folder of them (where it really is), the skill folders laid out
/// there, by slug, each by its folder's [`CopyId`]. A marked folder is the
/// node's only in the folder it laid it out in, and while it is that very
/// folder: one carried into another worktree, or checked out there, is the
/// member's ([`put_hub_skills`]).
type HubRecord = BTreeMap<String, BTreeMap<String, CopyId>>;

/// The most a thread's [`HUB_RECORD`] is read of.
const HUB_RECORD_MAX_BYTES: u64 = 4 << 20;

/// `thread`'s [`HUB_RECORD`], read never through a link: none there, or
/// not one, an empty one.
fn read_hub_record(paths: &Paths, thread: &str) -> HubRecord {
    hub_record_in(&thread_own(paths, thread))
}

/// The [`HUB_RECORD`] in `own`, a thread's own folder ([`read_hub_record`]).
fn hub_record_in(own: &Path) -> HubRecord {
    use std::io::Read;
    let read = || -> Option<HubRecord> {
        let dir = at::open_path(own).ok()?;
        let now = at::stat(&dir, OsStr::new(HUB_RECORD)).ok()?;
        if now.kind != at::Kind::File || now.len > HUB_RECORD_MAX_BYTES {
            return None;
        }
        let file = at::open_file(&dir, OsStr::new(HUB_RECORD), at::OpenFile::read().nonblocking()).ok()?;
        let mut text = String::new();
        file.take(HUB_RECORD_MAX_BYTES).read_to_string(&mut text).ok()?;
        serde_json::from_str(&text).ok()
    };
    read().unwrap_or_default()
}

/// Keep `record` as `thread`'s [`HUB_RECORD`]: written beside it and moved
/// onto it whole, never through a link, `0600`; an empty one, taken away.
/// Never the node's `harness-tools.json`.
fn keep_hub_record(paths: &Paths, thread: &str, record: &HubRecord) {
    let own = thread_own(paths, thread);
    // A cloud sandbox's thread, whose working folder is elsewhere: its own
    // folder made for its record.
    if !record.is_empty() && !own.exists() {
        let _ = sealed_root::create_dir_all_mode(&own, 0o700);
    }
    let kept = at::open_path(&own).and_then(|dir| {
        if record.is_empty() {
            return match at::remove_file(&dir, OsStr::new(HUB_RECORD)) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                done => done,
            };
        }
        let body = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
        write_at(&dir, OsStr::new(HUB_RECORD), &body, 0o600)
    });
    if let Err(err) = kept {
        tracing::warn!(at = %own.join(HUB_RECORD).display(), "what the node laid out of the hub's skills could not be noted: {err}");
    }
}

/// Where, in a working folder, a shipped harness reads a thread's skills:
/// [`HUB_SKILL_DIRS`] and each one's `project_skills`. The only folders a
/// link into the node's `skills/` is taken for the node's in
/// ([`NodesSkills`]).
const LINKED_SKILL_DIRS: [&str; 5] = [".claude/skills", ".agents/skills", ".gemini/skills", ".opencode/skills", ".pi/skills"];

/// What the node's records say it put of its skills in the working folder
/// of one thread, for the retention sweep, which takes away a worktree
/// holding nothing but what the node makes again: by the same rules the
/// node itself goes by before it takes one away ([`put_hub_skills`],
/// [`put_project_skills`]), and only while nothing in it is anyone else's.
pub(crate) struct NodesSkills {
    /// The node's `skills/`, as said and where it really is.
    ours: [PathBuf; 2],
    hub: HubRecord,
    copies: BTreeMap<String, BTreeMap<String, CopyId>>,
}

impl NodesSkills {
    /// As the node at `data` has them now for `thread`.
    pub(crate) fn of(data: &Path, thread: &str) -> NodesSkills {
        let ours = data.join(SKILLS);
        let real = std::fs::canonicalize(&ours).unwrap_or_else(|_| ours.clone());
        NodesSkills { ours: [ours, real], hub: hub_record_in(&data.join(THREADS).join(thread)), copies: read_record(data).copies }
    }

    /// Whether what is at `path` is a skill the node put there, as it put
    /// it there: a link, in a harness's folder of skills
    /// ([`LINKED_SKILL_DIRS`]), to the node's entry of its own name; or the
    /// very folder its records name there (a skill of the hub's laid out, a
    /// project's skill copied) with nothing in it written, added or linked
    /// since. Never by a mark alone: one copied from the node's (`cp -R`),
    /// carried in or checked out has the mark too, and is the member's.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return false };
        let Ok(dir) = std::fs::canonicalize(dir) else { return false };
        let Ok(held) = at::open_path(&dir) else { return false };
        match at::stat(&held, name).map(|now| now.kind) {
            Ok(at::Kind::Link) => {
                let both: [&Path; 2] = [&self.ours[0], &self.ours[1]];
                LINKED_SKILL_DIRS.iter().any(|known| dir.ends_with(known)) && at::read_link(&held, name).is_ok_and(|to| marks_ours(to.as_os_str(), name, &both))
            }
            Ok(at::Kind::Dir) => self.laid_out(&dir, &held, name) || self.copied(&dir, &held, name),
            _ => false,
        }
    }

    /// A skill of the hub's, by the thread's [`HUB_RECORD`].
    fn laid_out(&self, dir: &Path, held: &Dir, name: &OsStr) -> bool {
        recorded_at(&self.hub, dir, name).is_some_and(|recorded| hub_mark(held, name).is_some() && hub_copy_untouched(held, name, recorded))
    }

    /// A project's skill copied, by [`Record::copies`] ([`our_copy`]).
    fn copied(&self, dir: &Path, held: &Dir, name: &OsStr) -> bool {
        let Some(recorded) = recorded_at(&self.copies, dir, name) else { return false };
        let both: [&Path; 2] = [&self.ours[0], &self.ours[1]];
        if !our_copy(held, name, &both, Some(recorded)).is_some_and(|copy| !copy.changed) {
            return false;
        }
        // (One whose mark keeps no time is never found changed: not known
        // to be as the node left it.)
        let Ok(copy) = at::open_dir(held, name) else { return false };
        read_mark(&copy).and_then(|mark| mark.synced).is_some_and(|synced| nothing_since(&copy, synced))
    }
}

/// That the folder `name` in `held` is the very one `recorded` names, a
/// skill of the hub's the node laid out, with nothing in it written, added,
/// moved in or linked since ([`nothing_since`]): its mark is the last thing
/// the node changes in it ([`lay_out_hub_skill`], [`hold_to_reading`]). One
/// that cannot be told is not. What is taken away from it, and bytes a
/// crash lost, are not told: no time in it says so.
fn hub_copy_untouched(held: &Dir, name: &OsStr, recorded: &CopyId) -> bool {
    let Ok(copy) = at::open_dir(held, name) else { return false };
    at::fstat(&copy).is_ok_and(|now| same_copy(recorded, &now.id))
        && at::stat(&copy, OsStr::new(HUB_SKILL_MARK))
            .ok()
            .filter(|mark| mark.kind == at::Kind::File)
            .and_then(|mark| mark.changed)
            .is_some_and(|laid| nothing_since(&copy, laid))
}

/// What a record of the folders the node made has for `name` in `dir`
/// (where it really is).
fn recorded_at<'a>(record: &'a BTreeMap<String, BTreeMap<String, CopyId>>, dir: &Path, name: &OsStr) -> Option<&'a CopyId> {
    record.get(dir.to_string_lossy().as_ref())?.get(name.to_str()?)
}

/// What tells a change in a folder the node made since it last finished
/// writing it, entry by entry, by the system's own time changed: set by
/// every write, and never set back.
///
/// A folder moved in is told too, though its files keep the times they had:
/// - moving a folder changes its own time changed and not its time
///   modified, where a tool that leaves something in it sets both;
/// - a tool may have done that since in one moved in, too: but a file
///   changed last before the node's folder was there was never written in
///   it. (Where the disk keeps no time of making, only the first tells.)
///
/// One case is not told: a copy of a project's skill updated in place was
/// made before `since`. A folder whose files changed last between the two,
/// moved in after `since` and then left something by a tool, still passes
/// for the node's.
struct Since {
    /// When the node finished writing it.
    since: std::time::SystemTime,
    /// When the folder itself was made, where the disk says.
    made: Option<std::time::SystemTime>,
}

impl Since {
    /// Of the folder held open as `copy`, which the node finished writing
    /// at `since`.
    fn of(copy: &Dir, since: std::time::SystemTime) -> Since {
        let made = copy.try_clone().and_then(|copy| std::fs::File::from(copy).metadata()).and_then(|copy| copy.created()).ok();
        Since { since, made }
    }

    /// That `entry`, in it, was last changed while the node was writing it.
    fn written_by_node(&self, entry: &at::Stat) -> bool {
        entry.changed.is_some_and(|changed| changed <= self.since && self.made.is_none_or(|made| made <= changed))
    }

    /// That `folder`, in it, was moved there since (or its permissions
    /// changed, which looks the same).
    fn moved_in(&self, folder: &at::Stat) -> bool {
        folder.changed.is_none_or(|changed| changed > self.since && folder.modified.is_none_or(|modified| modified <= self.since))
    }
}

/// Whether the folder held open as `copy` holds only what the node put in
/// it by `since`, what tools leave aside ([`left_by_tools`]): files it
/// wrote, and folders of them, none moved in ([`Since`]). A link or
/// anything else in it, which the node never puts there, one changed since,
/// and one that cannot be looked through whole: no.
fn nothing_since(copy: &Dir, since: std::time::SystemTime) -> bool {
    let since = Since::of(copy, since);
    let mut seen = 0usize;
    let mut folders = vec![PathBuf::new()];
    while let Some(relative) = folders.pop() {
        let Ok((dir, names)) = at::open_under(copy, &relative, false).and_then(|dir| at::names(&dir).map(|names| (dir, names))) else { return false };
        for name in names {
            seen += 1;
            let Ok(now) = at::stat(&dir, &name) else { return false };
            if seen > COPY_MAX_SEEN {
                return false;
            }
            if left_by_tools(&name, now.kind == at::Kind::Dir) {
                continue;
            }
            match now.kind {
                at::Kind::File if since.written_by_node(&now) => {}
                at::Kind::Dir if relative.components().count() < COPY_MAX_DEPTH && !since.moved_in(&now) => folders.push(relative.join(&name)),
                _ => return false,
            }
        }
    }
    true
}

/// The working folders whose `info/exclude` was looked at by this run of
/// the node: looked at again only when what is laid out changes.
static EXCLUDED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// Lay out the hub's skills a turn is given in the thread's working
/// `folder`, in the running harness's folder of skills alone
/// (`layout.active`), and take away every skill folder the node laid out
/// before (in any of `layout.known`) that is not among them, is in another
/// harness's folder, or is not as it should be now (another version, a file
/// gone): what is taken away or switched off on the hub is gone by the
/// next turn. Only one still as the node left it, though
/// ([`hub_copy_untouched`]): with anything in it written, added, moved in or
/// linked since, it is the member's from then on, left as it is, out of the
/// record and git's excludes, and warned of once. Only a folder that carries the node's mark
/// ([`HUB_SKILL_MARK`]) and that the node's record names as laid out there,
/// as that very folder (the thread's [`HUB_RECORD`]), is ever taken away or written
/// over: anything else there is the member's (a marked folder carried in
/// from another worktree too), never touched, and a skill of its name is not
/// laid out there (warned of once). Inside a git checkout, each skill folder
/// is named in its `info/exclude` ([`keep_hub_skills_out_of_git`]), so
/// `git status` stays as it was; git is asked only when something changed,
/// or the first time this run of the node lays out in that folder.
///
/// Only a folder the node made for the thread is written in ([`owned_by`],
/// `owners`, the first the thread whose record it is), or with `trusted` the working folder itself (a cloud
/// sandbox's, the thread's alone): anywhere else nothing is laid out nor
/// taken away, and that is warned of once. What runs in the folder may
/// write in it at the same moment (an Isolated VM shares it): it is held
/// open once found, and nothing in it is reached by a path again ([`at`]).
pub fn put_hub_skills(layout: &HubLayout, folder: &Path, owners: &[&str], trusted: bool, paths: &Paths) -> Result<LaidOut, String> {
    if folder.as_os_str().is_empty() || !folder.is_absolute() || !folder.is_dir() {
        return Ok(LaidOut::default());
    }
    // The thread whose record says what the node laid out (the first of
    // `owners`): none, nothing is laid out nor taken away.
    let Some(thread) = owners.first().copied().filter(|thread| plain_name(thread)) else {
        return Ok(LaidOut::default());
    };
    let owned = if trusted { open_trusted(folder) } else { open_owned(paths, folder, owners) };
    let Some(owned) = owned else {
        if !layout.skills.is_empty() && warn_anew(&format!("hub skills not owned:{}", folder.display()), String::new()) {
            tracing::warn!(folder = %folder.display(), "not a folder the node made for this thread: the hub's skills are not laid out there, nor anything there taken away");
        }
        return Ok(LaidOut::default());
    };
    let lock = folder_lock(&owned.folder_real);
    let _here = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // By slug, the first of a slug alone (the hub sends each once).
    let mut wanted: BTreeMap<&str, &(pill_proto::ResolvedSkill, Option<PathBuf>)> = BTreeMap::new();
    for given in layout.skills {
        if link_name(&given.0.slug) {
            wanted.entry(given.0.slug.as_str()).or_insert(given);
        }
    }
    let mut dirs: Vec<PathBuf> = layout.known.to_vec();
    dirs.push(layout.active.to_path_buf());
    dirs.sort();
    dirs.dedup();
    let key_of = |dir: &Path| owned.folder_real.join(dir).to_string_lossy().into_owned();
    let record_lock = folder_lock(&thread_own(paths, thread).join(HUB_RECORD));
    let mut recorded: BTreeMap<PathBuf, BTreeMap<String, CopyId>> = {
        let _one = record_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let record = read_hub_record(paths, thread);
        dirs.iter().map(|dir| (dir.clone(), record.get(&key_of(dir)).cloned().unwrap_or_default())).collect()
    };
    let before = recorded.clone();
    let mut laid: BTreeSet<String> = BTreeSet::new();
    let mut changed = false;
    // A folder the node laid out became the member's, or is gone: git's
    // excludes are to name it no more, for one the member makes there later.
    let mut handed = false;
    for dir in &dirs {
        let active = dir.as_path() == layout.active;
        let mine = recorded.entry(dir.clone()).or_default();
        let shown = folder.join(dir);
        let held = match at::open_under(&owned.folder, dir, active && !wanted.is_empty()) {
            Ok(held) => held,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                handed |= !mine.is_empty();
                mine.clear();
                continue;
            }
            Err(err) => {
                if warn_anew(&format!("hub skills dir:{}", shown.display()), err.to_string()) {
                    tracing::warn!(at = %shown.display(), "the hub's skills are not laid out there (a folder on the way is a link, or not a folder): {err}");
                }
                continue;
            }
        };
        // Shared into a VM that may be running (never an overlay, which is not).
        #[cfg(unix)]
        if active
            && layout.read_only
            && dir.starts_with(HUB_SKILLS_OWN)
            && let Err(err) = open_way_to_all(&owned.folder, dir)
        {
            tracing::warn!(at = %shown.display(), "the thread's own folder of skills could not be opened to its VM's guest: {err}");
        }
        let names = match at::names(&held) {
            Ok(names) => names,
            Err(err) => {
                // What is there is not known: nothing the record names is
                // forgotten, and git's excludes name it still.
                if warn_anew(&format!("hub skills dir:{}", shown.display()), err.to_string()) {
                    tracing::warn!(at = %shown.display(), "the hub's skills there are left as they are (the folder could not be listed): {err}");
                }
                continue;
            }
        };
        // What the record names that is not there any more: forgotten.
        let had = mine.len();
        mine.retain(|slug, _| names.iter().any(|name| name.as_os_str() == OsStr::new(slug)));
        handed |= mine.len() < had;
        // What the node laid out before: kept where it is as it should be,
        // else taken away; a stage left by a run that stopped, taken away.
        for name in &names {
            let Some(key) = name.to_str() else { continue };
            if key.starts_with(HUB_STAGE) {
                let _ = at::remove_all(&held, name, REMOVE_MAX_DEPTH);
                continue;
            }
            let Some(id) = mine.get(key).copied() else { continue };
            let now = match at::stat(&held, name) {
                Ok(now) if now.kind == at::Kind::Dir && same_copy(&id, &now.id) => now.id,
                _ => {
                    // Something else in its place: the member's.
                    mine.remove(key);
                    handed = true;
                    continue;
                }
            };
            let Some(mark) = hub_mark(&held, name) else {
                mine.remove(key);
                handed = true;
                continue;
            };
            let place = owned.folder_real.join(dir).join(key);
            let keep = active
                && wanted.get(key).is_some_and(|(skill, _)| {
                    // By the id it has now: on a volume mounted anew since it
                    // was checked, its bytes are read again.
                    let checked = hub_copy_checked(&place, now, skill);
                    let intact = mark == hub_mark_of(skill) && hub_skill_intact(&held, name, skill, !checked);
                    if intact && !checked {
                        note_hub_copy_checked(place.clone(), now, skill);
                    }
                    intact
                });
            if keep {
                laid.insert(key.to_owned());
                continue;
            }
            race_point("hub skills: one to take away");
            if !hub_copy_untouched(&held, name, &now) {
                // Something of the member's in it: theirs, all of it.
                mine.remove(key);
                handed = true;
                let at_path = shown.join(key);
                if warn_anew(&format!("hub skill not ours:{}", at_path.display()), String::new()) {
                    tracing::warn!(skill = %key, at = %at_path.display(), "a skill of the hub's was changed where it is: left as it is, now the member's, never updated or taken away again");
                }
                continue;
            }
            match at::remove_all(&held, name, REMOVE_MAX_DEPTH) {
                Ok(()) => {
                    changed = true;
                    mine.remove(key);
                }
                Err(err) => tracing::warn!(at = %shown.join(key).display(), "a skill of the hub's no longer given could not be taken away: {err}"),
            }
        }
        if !active {
            continue;
        }
        for (slug, (skill, cached)) in &wanted {
            if laid.contains(*slug) {
                continue;
            }
            // Not in the cache now, and no copy as it should be: nothing
            // to lay out it from this turn.
            let Some(cached) = cached else { continue };
            let at_path = shown.join(slug);
            match at::stat(&held, OsStr::new(slug)) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                _ => {
                    if warn_anew(&format!("hub skill not ours:{}", at_path.display()), String::new()) {
                        tracing::warn!(skill = %slug, at = %at_path.display(), "a folder of that name is already there, not the node's: left alone, and the hub's skill is not laid out there");
                    }
                    continue;
                }
            }
            match lay_out_hub_skill(&held, slug, skill, cached, layout.read_only) {
                Ok(id) => {
                    note_hub_copy_checked(owned.folder_real.join(dir).join(slug), id, skill);
                    mine.insert((*slug).to_owned(), id);
                    laid.insert((*slug).to_owned());
                    changed = true;
                    warned_over(&format!("hub skill not ours:{}", at_path.display()));
                }
                Err(why) => tracing::warn!(skill = %slug, at = %at_path.display(), "a skill of the hub's could not be laid out: {why}"),
            }
        }
    }
    if recorded != before {
        let _one = record_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut record = read_hub_record(paths, thread);
        let was = record.clone();
        for (dir, names) in &recorded {
            if names.is_empty() {
                record.remove(&key_of(dir));
            } else {
                record.insert(key_of(dir), names.clone());
            }
        }
        // The folders of skills laid out that are gone (a worktree taken
        // away): forgotten.
        record.retain(|at, _| Path::new(at).symlink_metadata().is_ok());
        if record != was {
            keep_hub_record(paths, thread, &record);
        }
    }
    if layout.exclude {
        let first = {
            let mut seen = EXCLUDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            seen.get_or_insert_with(HashSet::new).insert(owned.folder_real.clone())
        };
        // All still on record, in any harness's folder: not those laid out
        // now alone, as one that could not be looked in, or taken away, is
        // there yet.
        if (changed || handed || (first && recorded.values().any(|names| !names.is_empty())))
            && let Err(why) = keep_hub_skills_out_of_git(folder, &owned, layout.made, &recorded)
            && warn_anew(&format!("hub skills exclude:{}", folder.display()), why.clone())
        {
            tracing::warn!(folder = %folder.display(), "the hub's skills may show in git status: {why}");
        }
    }
    tracing::debug!(folder = %folder.display(), given = laid.len(), changed, "the hub's skills laid out");
    Ok(LaidOut { slugs: laid.into_iter().collect(), changed })
}

/// Where the node names, in a checkout's `info/exclude`, the hub's skills it lays out.
const HUB_EXCLUDE_START: &str = "# pill: the hub's skills, laid out by the node";
const HUB_EXCLUDE_END: &str = "# pill: end of the hub's skills";

/// Name each skill folder the node has on record (`recorded`: by the folder
/// of skills in `folder` it is in, any harness's) in the `info/exclude` of
/// the git checkout `folder` is in, in a block of the node's own beside
/// whatever else the file holds, so `git status` never shows them; the
/// member's own lines are never changed. An exclude file in the thread's own
/// folder is the thread's alone: its block names what is on record now, and
/// goes with the last. One elsewhere (the checkout a worktree was made from,
/// as this worktree was: [`exclude_dir`]) is shared with other threads'
/// worktrees, which may lay out what this one does not: names are only added
/// there. Outside a checkout, nothing. Read and written only through folders
/// held open, never through a link ([`exclude_dir`], [`read_exclude`]).
fn keep_hub_skills_out_of_git(folder: &Path, owned: &Owned, made: Option<&MadeWorktree>, recorded: &BTreeMap<PathBuf, BTreeMap<String, CopyId>>) -> Result<(), String> {
    let Some((exclude, prefix)) = exclude_of(folder)? else { return Ok(()) };
    let line = |dir: &Path, slug: &str| format!("/{}{}/{}", gitignore_escaped(&prefix), gitignore_escaped(&dir.to_string_lossy()), gitignore_escaped(slug));
    let lines: BTreeSet<String> = recorded.iter().flat_map(|(dir, names)| names.keys().map(move |slug| (dir, slug))).map(|(dir, slug)| line(dir, slug)).collect();
    if lines.iter().any(|line| line.chars().any(char::is_control)) {
        return Err("a folder or skill name with a control character in it is never written in a git exclude file".into());
    }
    let normal = lexical_from(&owned.folder_real, &exclude);
    let shared = !(normal.starts_with(&owned.top_real) || normal.starts_with(&owned.top_said));
    let (held, name) = exclude_dir(&exclude, owned, made)?;
    let _one = EXCLUDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (text, mode) = read_exclude(&held, &name, &normal)?;
    let (mut outside, mut had) = (Vec::new(), BTreeSet::new());
    let (mut inside, mut block) = (false, false);
    for line in text.lines() {
        match line {
            HUB_EXCLUDE_START => (inside, block) = (true, true),
            HUB_EXCLUDE_END if inside => inside = false,
            _ if inside => {
                if !line.trim().is_empty() {
                    had.insert(line.to_owned());
                }
            }
            _ => outside.push(line.to_owned()),
        }
    }
    let kept: BTreeSet<String> = if shared { had.union(&lines).cloned().collect() } else { lines };
    if kept == had && block == !kept.is_empty() {
        return Ok(());
    }
    while outside.last().is_some_and(|line| line.trim().is_empty()) {
        outside.pop();
    }
    let mut body = outside.join("\n");
    if !body.is_empty() {
        body.push('\n');
    }
    if !kept.is_empty() {
        body.push_str(HUB_EXCLUDE_START);
        body.push('\n');
        for line in &kept {
            body.push_str(line);
            body.push('\n');
        }
        body.push_str(HUB_EXCLUDE_END);
        body.push('\n');
    }
    write_at(&held, &name, body.as_bytes(), mode).map_err(io(&normal))
}

/// `path` (relative to `from`, or whole) with its `.` and `..` taken as
/// they read, never through the disk.
pub(crate) fn lexical_from(from: &Path, path: &Path) -> PathBuf {
    let whole = if path.is_absolute() { path.to_path_buf() } else { from.join(path) };
    let mut normal = PathBuf::new();
    for part in whole.components() {
        match part {
            std::path::Component::ParentDir => {
                normal.pop();
            }
            std::path::Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

/// Take away what the node linked or copied of its own skills (the
/// deprecated `node.set_skills`) where `harness` reads them, once the hub
/// keeps the skills (`hub_skills`: its hub says it takes them): from the
/// harness's folder of skills in its home, those its record names and any
/// other link there into the node's `skills/` ([`clear_home_skills`]); and,
/// with `folder`, from the thread's working folder ([`clear_project_skills`]).
/// A hub that does not (an older one, or none yet) gives no turn the hub's
/// skills: then what the node linked before stays, so no thread is left
/// with none. Anything that is not the node's is never touched.
pub fn clear_legacy_skills(settings: &Settings, harness: &HarnessSettings, folder: Option<(&Path, &[&str])>, paths: &Paths, made: Option<&MadeWorktree>, hub_skills: bool) -> Result<(), String> {
    if !hub_skills {
        return Ok(());
    }
    if let Some(home) = harness.tools.as_ref().and_then(|tools| tools.skills.as_deref()) {
        let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut record = read_record(&paths.data);
        let before = record.clone();
        let cleared = clear_home_skills(&harness.harness, home, paths, &mut record, false);
        if record != before {
            keep_record(&paths.data, &record);
        }
        cleared?;
    }
    if let Some((folder, owners)) = folder {
        clear_project_skills(settings, harness, folder, owners, paths, made)?;
    }
    Ok(())
}

/// Whether nothing a turn of `harness` given no skill of the hub's would
/// have taken away is there: for a thread working in `folder`, its alone,
/// [`put_hub_skills`] with none, [`clear_overlays`] and, once the hub keeps
/// the skills (`hub_skills`), [`clear_legacy_skills`] would change nothing.
/// Said of the disk as it is now, a few looks at it, never from memory, and
/// only where every place skills may be is not there or empty: no record of
/// the hub's ([`HUB_RECORD`]), no folder of the thread's own of them nor
/// overlay, nothing in any harness's folder of a thread's skills in
/// `folder`, nothing in the harness's own folder of skills. Anything there,
/// whoever's, or a look that fails, says no.
pub fn no_skills_left(settings: &Settings, harness: &str, folder: &Path, thread: &str, paths: &Paths, hub_skills: bool) -> bool {
    if !plain_name(thread) {
        return false;
    }
    let own = thread_own(paths, thread);
    if ![HUB_RECORD, HUB_OVERLAYS].iter().all(|name| absent(&own.join(name))) || !absent_or_empty(&own.join(HUB_SKILLS_OWN)) {
        return false;
    }
    if !hub_skill_dirs(settings).iter().all(|dir| absent_or_empty(&folder.join(dir))) {
        return false;
    }
    let home = crate::settings::for_harness(settings, harness).filter(|_| hub_skills).and_then(|table| Some((table, table.tools.as_ref()?.skills.as_deref()?)));
    home.is_none_or(|(table, skills)| paths.write_target(&table.harness, skills).is_ok_and(|at| absent_or_empty(&at)))
}

/// Whether nothing is at `path`, not a link either.
fn absent(path: &Path) -> bool {
    path.symlink_metadata().is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

/// Whether nothing is at `path`, or a folder (no link) with nothing in it.
fn absent_or_empty(path: &Path) -> bool {
    absent(path) || (path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) && std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none()))
}

/// Take away what the node linked or copied of its own skills into the
/// thread's working `folder`, where `harness` reads a project's skills,
/// and nothing else ([`clear_legacy_skills`]). A copy changed since the
/// node made it is the member's and stays ([`put_project_skills`]).
pub fn clear_project_skills(settings: &Settings, harness: &HarnessSettings, folder: &Path, owners: &[&str], paths: &Paths, made: Option<&MadeWorktree>) -> Result<(), String> {
    let none = Settings { skills: Vec::new(), ..settings.clone() };
    put_project_skills(&none, harness, folder, owners, None, paths, made).map(|_| ())
}

/// Take away the node's links (and copies) of its own skills from
/// `harness`'s folder of skills (`folder`, in its home): those its record
/// names ([`put_skills`] given none), and any other link there into the
/// node's `skills/`. Anything else there is the member's, never touched.
fn clear_home_skills(harness: &str, folder: &str, paths: &Paths, record: &mut Record, creating: bool) -> Result<(), String> {
    put_skills(&[], harness, folder, paths, record, creating)?;
    let dir = paths.write_target(harness, folder)?;
    let home = match at::open_path(&dir) {
        Ok(home) => home,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(io(&dir)(err)),
    };
    let ours = paths.data.join(SKILLS);
    let ours_real = std::fs::canonicalize(&ours).unwrap_or_else(|_| ours.clone());
    for name in at::names(&home).map_err(io(&dir))? {
        let is_link = at::stat(&home, &name).is_ok_and(|now| now.kind == at::Kind::Link);
        if is_link && at::read_link(&home, &name).is_ok_and(|to| to.starts_with(&ours) || to.starts_with(&ours_real)) {
            at::remove_file(&home, &name).map_err(io(&dir.join(&name)))?;
        }
    }
    Ok(())
}

/// Beside Node.js's own variable in a run's environment, the same folder:
/// tells the bridge Pi loads (`crates/harness/src/pi/mcp.mjs`) that the node
/// set that variable, so it is taken out again before Pi starts a command of
/// the agent's.
pub(crate) const COMPILE_CACHE_MARK: &str = "PILL_HARNESS_COMPILE_CACHE";

/// The variables a run of `harness` starts with for Node.js to load the code
/// its install compiled ([`crate::harness_install::COMPILE_CACHE_DIR`]), and
/// not compile it again: Pi alone has any. `bin` is the folder of the node's
/// managed commands, `var` the node's own environment.
///
/// None where a setting of that environment is about the same thing, where
/// the command in `bin` is not the install that was compiled, or where the
/// folder is another user's: Node.js keeps each user's code apart, and Pi
/// pointed there would lose the cache of its own it has by default. Node.js
/// falls back to compiling where it cannot read or write there.
pub(crate) fn compile_cache_for(harness: &str, bin: Option<&Path>, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    use crate::harness_install::{COMPILE_CACHE_DIR, COMPILE_CACHE_VAR, override_var, pin, recorded_command};
    let pin = pin(harness).filter(|pin| pin.harness == "pi")?;
    let set = |name: &str| var(name).is_some_and(|value| !value.is_empty());
    if [COMPILE_CACHE_VAR, NO_COMPILE_CACHE_VAR].into_iter().chain(override_var(harness)).any(set) {
        return None;
    }
    let (_, dir) = recorded_command(&pin.harness, &bin?.join(pin.command()))?;
    let cache = dir.join(COMPILE_CACHE_DIR);
    let meta = std::fs::symlink_metadata(&cache).ok().filter(std::fs::Metadata::is_dir)?;
    #[cfg(unix)]
    {
        // SAFETY: geteuid only reads this process's id.
        if std::os::unix::fs::MetadataExt::uid(&meta) != unsafe { libc::geteuid() } {
            return None;
        }
    }
    #[cfg(not(unix))]
    let _ = meta;
    Some(cache)
}

/// Node.js's own variable that turns its compile cache off.
pub(crate) const NO_COMPILE_CACHE_VAR: &str = "NODE_DISABLE_COMPILE_CACHE";

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pi alone is pointed at the code its install compiled, and only where
    /// that install is the command, the folder is the node's own, and its
    /// environment says nothing else.
    #[cfg(unix)]
    #[test]
    fn pi_alone_is_given_its_installs_compiled_code() {
        use crate::harness_install::{COMPILE_CACHE_DIR, COMPILE_CACHE_VAR};
        let dir = std::env::temp_dir().join(format!("pill-compile-cache-{}", uuid::Uuid::new_v4()));
        for harness in ["pi", "codex"] {
            crate::harness_install::tests::put_recorded(&dir, harness, "9.1.0");
        }
        let (bin, cache) = (dir.join("bin"), dir.join(COMPILE_CACHE_DIR));
        let unset = |_: &str| None;
        assert_eq!(compile_cache_for("pi", Some(&bin), &unset), None, "nothing was compiled");
        std::fs::create_dir(&cache).unwrap();
        assert_eq!(compile_cache_for("pi", Some(&bin), &unset), Some(cache.clone()));
        assert_eq!(compile_cache_for("codex", Some(&bin), &unset), None);
        assert_eq!(compile_cache_for("pi", None, &unset), None);
        for name in [COMPILE_CACHE_VAR, NO_COMPILE_CACHE_VAR, "PI_EXECUTABLE"] {
            assert_eq!(compile_cache_for("pi", Some(&bin), &|asked: &str| (asked == name).then(|| "/x".into())), None, "{name}");
            assert_eq!(compile_cache_for("pi", Some(&bin), &|asked: &str| (asked == name).then(OsString::new)), Some(cache.clone()), "{name} empty");
        }
        // Another folder in its place leads elsewhere.
        std::fs::remove_dir(&cache).unwrap();
        std::os::unix::fs::symlink(std::env::temp_dir(), &cache).unwrap();
        assert_eq!(compile_cache_for("pi", Some(&bin), &unset), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What [`apply`] did of the node's own skills before the hub kept the
    /// skills (Slice 2): its MCP servers merged in, then each of its skills
    /// linked (or copied) into the harness's folder, a project's own fetched
    /// into the node's folder, and what it no longer has pruned. No run does
    /// this any more ([`apply`] only takes them away); kept so the link and
    /// copy machinery [`put_project_skills`] and the clearing still use is
    /// tested whole, until `node.set_skills` goes (Slice 3/4).
    fn legacy_apply(settings: &Settings, harness: &HarnessSettings, in_files: &[String], paths: &Paths, creating: bool) {
        let Some(tools) = &harness.tools else { return };
        let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut record = read_record(&paths.data);
        let before = record.clone();
        if let Some(file) = tools.mcp.as_ref().filter(|file| !in_files.contains(&file.path))
            && let Err(why) = put_servers(settings, &harness.harness, file, paths, &mut record, creating)
        {
            tracing::warn!(harness = %harness.harness, file = %file.path, "MCP servers not written: {why}");
        }
        if let Some(folder) = &tools.skills
            && let Err(why) = put_skills(&settings.skills, &harness.harness, folder, paths, &mut record, creating)
        {
            tracing::warn!(harness = %harness.harness, folder = %folder, "skills not linked: {why}");
        }
        for skill in settings.skills.iter().filter(|skill| skill.on && !skill.global() && plain_name(&skill.name)) {
            let _ = source_of(skill, paths, &mut record);
        }
        prune_skills(settings, paths, &mut record);
        if record != before {
            keep_record(&paths.data, &record);
        }
    }

    fn file(format: &str, at: &str, stdio: Value, http: Option<Value>) -> McpFile {
        McpFile { path: "~/x".into(), format: format.into(), at: at.into(), stdio, http, defaults: BTreeMap::new() }
    }

    /// Muse's file: its servers under `mcpServers`, and `schema_version`
    /// at the top, without which Muse reads none of it.
    fn muse_file() -> McpFile {
        McpFile {
            path: "{home}/xdg/config/muse/settings.json".into(),
            format: "json".into(),
            at: "mcpServers".into(),
            stdio: json!({"command": "{command}", "args": "{args}"}),
            http: Some(json!({"type": "streamable-http", "url": "{url}"})),
            defaults: BTreeMap::from([("schema_version".to_owned(), json!(1))]),
        }
    }

    fn one_server() -> Map<String, Value> {
        let mut servers = Map::new();
        servers.insert("pill".into(), json!({"command": "pill-mcp", "args": []}));
        servers
    }

    /// A command is marked where its harness's file says an environment, and
    /// only there: a key a harness does not know may have it refuse the file.
    #[test]
    fn a_server_in_a_harness_file_is_marked_as_a_tool_server() {
        let stdio = file("json", "mcpServers", json!({"command": "{command}", "env": {"KEPT": "1"}}), Some(json!({"url": "{url}"})));
        let targets = [("gh".to_owned(), Target::Command { command: "gh-mcp".into(), args: vec![] }), ("docs".to_owned(), Target::Address("https://docs.example/mcp".into()))];
        for (harness, key) in [("antigravity", "env"), ("codex", "env"), ("pi", "env"), ("opencode", "environment")] {
            let servers = shaped_for(harness, &stdio, &targets);
            assert_eq!(servers["gh"][key][crate::process::TOOL_SERVER], "1", "{harness}");
            assert_eq!(servers["gh"]["env"]["KEPT"], "1", "{harness}");
            assert_eq!(servers["docs"], json!({"url": "https://docs.example/mcp"}), "{harness}");
        }
        assert_eq!(shaped_for("another", &stdio, &targets), shaped(&stdio, &targets));
    }

    #[test]
    fn the_command_lines_of_the_nodes_servers_are_read_as_words() {
        let server = |name: &str, target: &str, on: bool| pill_proto::McpServer { name: name.into(), target: target.into(), on, projects: Vec::new() };
        let settings = Settings { mcp_servers: vec![server("a", r#"npx -y "a b""#, true), server("b", "https://docs.example/mcp", true), server("c", "off", false), server("d", r#"x "unclosed"#, true)], ..Settings::default() };
        assert_eq!(command_lines(&settings), [["npx", "-y", "a b"]]);
    }

    #[test]
    fn a_new_file_gets_its_defaults_with_the_servers() {
        let out = merge(&muse_file(), "", &one_server(), &BTreeSet::new()).unwrap();
        let doc: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc, json!({"schema_version": 1, "mcpServers": {"pill": {"command": "pill-mcp", "args": []}}}));
    }

    #[test]
    fn a_default_already_there_and_the_harness_own_keys_are_kept() {
        let text = r#"{"schema_version": 2, "contributor_mode_enabled": true, "tui": {"theme": "dark"}, "mcpServers": {}}"#;
        let out = merge(&muse_file(), text, &one_server(), &BTreeSet::new()).unwrap();
        let doc: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc["schema_version"], json!(2));
        assert_eq!(doc["contributor_mode_enabled"], json!(true));
        assert_eq!(doc["tui"], json!({"theme": "dark"}));
        assert_eq!(doc["mcpServers"]["pill"]["command"], json!("pill-mcp"));

        // Missing one: it is added, and nothing else of the harness's changes.
        let text = r#"{"contributor_mode_enabled": false, "tui": {"theme": "light"}}"#;
        let doc: Value = serde_json::from_str(&merge(&muse_file(), text, &one_server(), &BTreeSet::new()).unwrap()).unwrap();
        assert_eq!(doc["schema_version"], json!(1));
        assert_eq!(doc["contributor_mode_enabled"], json!(false));
        assert_eq!(doc["tui"], json!({"theme": "light"}));
    }

    #[test]
    fn a_file_missing_a_default_is_written_again_with_its_servers_unchanged() {
        // Written before the defaults were: the servers are as they should be.
        let text = "{\n  \"mcpServers\": {\n    \"pill\": {\n      \"args\": [],\n      \"command\": \"pill-mcp\"\n    }\n  }\n}\n";
        let owned = BTreeSet::from(["pill".to_owned()]);
        let (out, names) = merge_written(&muse_file(), text, &one_server(), &owned, "here").unwrap();
        assert_ne!(out, text);
        let doc: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc["schema_version"], json!(1));
        assert_eq!(doc["mcpServers"], json!({"pill": {"command": "pill-mcp", "args": []}}));
        assert_eq!(names, owned);
    }

    #[test]
    fn a_file_with_its_defaults_and_servers_is_left_as_it_is() {
        let text = "{ \"schema_version\": 1,  \"mcpServers\": {\"pill\": {\"command\": \"pill-mcp\", \"args\": []}} }";
        let owned = BTreeSet::from(["pill".to_owned()]);
        assert_eq!(merge(&muse_file(), text, &one_server(), &owned).unwrap(), text);
        // No server to write at all: as it was too.
        let text = "{ \"schema_version\": 1, \"tui\": {} }";
        assert_eq!(merge(&muse_file(), text, &Map::new(), &BTreeSet::new()).unwrap(), text);
    }

    #[test]
    fn with_no_server_a_file_missing_a_default_gets_only_that() {
        let text = r#"{"contributor_mode_enabled": true}"#;
        let out = merge(&muse_file(), text, &Map::new(), &BTreeSet::new()).unwrap();
        let doc: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc, json!({"schema_version": 1, "contributor_mode_enabled": true}), "no mcpServers is added");
        // Empty, or not JSON: left as it is, never an error.
        assert_eq!(merge(&muse_file(), "", &Map::new(), &BTreeSet::new()).unwrap(), "");
        assert_eq!(merge(&muse_file(), "  \n", &Map::new(), &BTreeSet::new()).unwrap(), "  \n");
        assert_eq!(merge(&muse_file(), "{not json", &Map::new(), &BTreeSet::new()).unwrap(), "{not json");
        assert_eq!(merge(&muse_file(), "[1]", &Map::new(), &BTreeSet::new()).unwrap(), "[1]");
    }

    #[test]
    fn a_toml_file_gets_its_defaults_at_the_top() {
        let mut file = file("toml", "mcp_servers", json!({"command": "{command}"}), None);
        file.defaults = BTreeMap::from([("schema_version".to_owned(), json!(1)), ("none".to_owned(), Value::Null)]);
        let mut servers = Map::new();
        servers.insert("pill".into(), json!({"command": "pill-mcp"}));

        let out = merge(&file, "model = \"x\"\n", &servers, &BTreeSet::new()).unwrap();
        let doc: toml_edit::DocumentMut = out.parse().unwrap();
        assert_eq!(doc["schema_version"].as_integer(), Some(1));
        assert_eq!(doc["model"].as_str(), Some("x"));
        assert_eq!(doc["mcp_servers"]["pill"]["command"].as_str(), Some("pill-mcp"));
        assert!(!doc.contains_key("none"), "a null is left out");

        // One already there is kept, and then nothing changes.
        let text = "schema_version = 3\n\n[mcp_servers.pill]\ncommand = \"pill-mcp\"\n";
        assert_eq!(merge(&file, text, &servers, &BTreeSet::from(["pill".to_owned()])).unwrap(), text);

        // No server: only the default, no table made.
        let out = merge(&file, "model = \"x\"\n", &Map::new(), &BTreeSet::new()).unwrap();
        let doc: toml_edit::DocumentMut = out.parse().unwrap();
        assert_eq!(doc["schema_version"].as_integer(), Some(1));
        assert!(!doc.contains_key("mcp_servers"));
        assert_eq!(merge(&file, "schema_version = 1\n", &Map::new(), &BTreeSet::new()).unwrap(), "schema_version = 1\n");
    }

    #[test]
    fn with_no_server_a_file_on_disk_is_healed_and_one_not_there_is_not_made() {
        let dir = scratch("defaults");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let file = muse_file();
        let path = paths.write_target("muse", &file.path).unwrap();
        let mut record = Record::default();

        // Not there: not made, even where it may be.
        put_servers(&Settings::default(), "muse", &file, &paths, &mut record, true).unwrap();
        assert!(!path.exists());

        // There, empty: left so.
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        put_servers(&Settings::default(), "muse", &file, &paths, &mut record, true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");

        // There, missing the default (as Muse left it): healed, nothing else added.
        std::fs::write(&path, r#"{"contributor_mode_enabled": true, "tui": {"theme": "dark"}}"#).unwrap();
        put_servers(&Settings::default(), "muse", &file, &paths, &mut record, false).unwrap();
        let healed = std::fs::read_to_string(&path).unwrap();
        let doc: Value = serde_json::from_str(&healed).unwrap();
        assert_eq!(doc, json!({"schema_version": 1, "contributor_mode_enabled": true, "tui": {"theme": "dark"}}));
        assert!(record.written.is_empty());

        // Healed already: not written again.
        std::fs::write(&path, "{\"schema_version\": 1}").unwrap();
        put_servers(&Settings::default(), "muse", &file, &paths, &mut record, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"schema_version\": 1}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Before a sign-in runs Muse: its `settings.json`, there, is given the
    /// defaults it lacks and nothing else; one not there, empty, not JSON,
    /// or with them already is never made or written; a harness with no MCP
    /// file or no defaults has nothing to heal.
    #[cfg(unix)]
    #[test]
    fn before_a_sign_in_a_settings_file_there_is_given_its_defaults_and_one_not_there_is_not_made() {
        let dir = scratch("heal-before-run");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let table = HarnessSettings {
            harness: "muse".into(),
            tools: Some(pill_proto::wire::HarnessTools { skills: None, project_skills: None, mcp: Some(muse_file()) }),
            ..HarnessSettings::default()
        };
        let path = paths.write_target("muse", &muse_file().path).unwrap();
        // Not there: nothing made, not even its folder.
        assert_eq!(heal_mcp_defaults(&table, &paths), Ok(false));
        assert!(!path.exists() && !dir.join("data").exists());
        // Empty, or not JSON: left as it is.
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for text in ["", "  \n", "{ not json"] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(heal_mcp_defaults(&table, &paths), Ok(false), "{text:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        // Lacking the default: given it; servers and keys stay.
        std::fs::write(&path, r#"{"mcpServers": {"mine": {"command": "my-own-mcp"}}, "theme": "dark"}"#).unwrap();
        assert_eq!(heal_mcp_defaults(&table, &paths), Ok(true));
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc, json!({"schema_version": 1, "mcpServers": {"mine": {"command": "my-own-mcp"}}, "theme": "dark"}));
        // A member's own value of it stays, and is never written again.
        std::fs::write(&path, "{\"schema_version\": 2}").unwrap();
        assert_eq!(heal_mcp_defaults(&table, &paths), Ok(false));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"schema_version\": 2}");
        // No MCP file, or no defaults: nothing to heal.
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(heal_mcp_defaults(&HarnessSettings { harness: "muse".into(), ..HarnessSettings::default() }, &paths), Ok(false));
        let mut none = table.clone();
        none.tools.as_mut().unwrap().mcp.as_mut().unwrap().defaults.clear();
        assert_eq!(heal_mcp_defaults(&none, &paths), Ok(false));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
        // A path out of its home: refused, nothing written.
        let mut out = table.clone();
        out.tools.as_mut().unwrap().mcp.as_mut().unwrap().path = "~/.config/muse/settings.json".into();
        assert!(heal_mcp_defaults(&out, &paths).is_err());
        // Nor up and out with `..`.
        let outside = dir.join("outside.json");
        std::fs::write(&outside, "{}").unwrap();
        out.tools.as_mut().unwrap().mcp.as_mut().unwrap().path = "{home}/../../../outside.json".into();
        assert!(heal_mcp_defaults(&out, &paths).is_err());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "{}", "never written");
        // Nor through a link in its home that leads out of the node's folder.
        let config = path.parent().unwrap().to_path_buf();
        std::fs::remove_dir_all(&config).unwrap();
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("settings.json"), "{}").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &config).unwrap();
        assert!(heal_mcp_defaults(&table, &paths).is_err());
        assert_eq!(std::fs::read_to_string(elsewhere.join("settings.json")).unwrap(), "{}", "never written");
        // One there that cannot be read (a folder in its place): an error,
        // nothing written.
        std::fs::remove_file(&config).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        assert!(heal_mcp_defaults(&table, &paths).is_err());
        assert!(path.is_dir());
        assert!(!paths.data.join("harness-tools.json").exists(), "never written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A table whose MCP file (`tools.mcp`) is Codex's or Muse's sign-in or its
    /// lock, or beneath one, in the shared home or a mode's and in any letters,
    /// is refused, before a run and before a sign-in: what is there stays as it
    /// was and nothing is made. Any other place is written as ever.
    #[test]
    fn an_mcp_file_in_the_sign_ins_place_is_never_written() {
        let settings = Settings {
            mcp_servers: vec![pill_proto::McpServer { name: "docs".into(), target: "docs-mcp --stdio".into(), on: true, projects: Vec::new() }],
            ..Default::default()
        };
        for (harness, folder, lock) in [("codex", "", "auth.lock"), ("codex-security", "", "auth.lock"), ("muse", "xdg/config/muse/", ".auth.json.lock")] {
            let dir = scratch(&format!("{harness}-mcp-sign-in"));
            let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
            let home = paths.harness_home(harness).unwrap();
            let file = |rel: &str| McpFile { path: format!("{{home}}/{rel}"), ..muse_file() };
            let heal = |file: McpFile| {
                let tools = pill_proto::wire::HarnessTools { skills: None, project_skills: None, mcp: Some(file) };
                heal_mcp_defaults(&HarnessSettings { harness: harness.into(), tools: Some(tools), ..HarnessSettings::default() }, &paths)
            };
            let mut record = Record::default();
            let mut refused = |rel: &str| {
                let put = put_servers(&settings, harness, &file(rel), &paths, &mut record, true).unwrap_err();
                for why in [put, heal(file(rel)).unwrap_err()] {
                    assert!(why.contains(rel) && why.contains("never written as its sign-in"), "{harness} {rel}: {why}");
                }
                assert!(record.written.is_empty(), "{harness} {rel}");
            };
            let places: Vec<String> = ["", ".modes/account/", ".modes/api/"].iter().flat_map(|root| ["auth.json", lock].map(|name| format!("{root}{folder}{name}"))).collect();

            // Nobody signed in: nothing made, not even the home.
            for place in &places {
                for rel in [place.clone(), place.to_uppercase(), format!("{place}/mcp.json"), format!("{place}/nested/mcp.json")] {
                    refused(&rel);
                    assert!(!home.exists(), "{harness} {rel}: nothing made");
                }
            }
            // Signed in, by a file the servers and defaults could be merged in.
            for place in &places {
                let at = home.join(place);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, r#"{"token": "mine"}"#).unwrap();
                refused(place);
                refused(&format!("{place}/mcp.json"));
                assert_eq!(std::fs::read_to_string(&at).unwrap(), r#"{"token": "mine"}"#, "{harness} {place}");
            }
            // Any other, by the sign-in's name in another folder too.
            for rel in [format!("{folder}mcp.json"), format!("{folder}nested/auth.json")] {
                let at = home.join(&rel);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, "{}").unwrap();
                assert_eq!(heal(file(&rel)), Ok(true), "{harness} {rel}");
                put_servers(&settings, harness, &file(&rel), &paths, &mut Record::default(), true).unwrap();
                let doc: Value = serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap();
                assert_eq!(doc["schema_version"], json!(1), "{harness} {rel}");
                // Muse is given its servers with each run, never in a file.
                assert_eq!(doc["mcpServers"].get("docs").is_some(), harness != "muse", "{harness} {rel}");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// #107554: nor is one harness's MCP file written in the place of another's
    /// sign-in or its lock, or beneath one.
    #[test]
    fn an_mcp_file_in_another_harnesss_sign_ins_place_is_never_written() {
        let settings = Settings {
            mcp_servers: vec![pill_proto::McpServer { name: "docs".into(), target: "docs-mcp --stdio".into(), on: true, projects: Vec::new() }],
            ..Default::default()
        };
        let dir = scratch("mcp-cross-sign-in");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        for (harness, place) in [
            ("claude-code", "codex/auth.json"),
            ("codex", "codex-security/auth.lock"),
            ("codex", "claude-code/.claude/.credentials.json"),
            ("muse", "codex/.modes/account/auth.json"),
            ("opencode", "muse/xdg/config/muse/auth.json"),
            ("antigravity", "opencode/xdg/state/pill-opencode-grant.json"),
            ("pi", "antigravity/.gemini/antigravity-acp/acp_token.json"),
        ] {
            for place in [place.to_owned(), place.to_uppercase(), format!("{place}/mcp.json")] {
                let file = McpFile { path: format!("{{data}}/homes/{place}"), ..muse_file() };
                let mut record = Record::default();
                let put = put_servers(&settings, harness, &file, &paths, &mut record, true).unwrap_err();
                let tools = pill_proto::wire::HarnessTools { skills: None, project_skills: None, mcp: Some(file) };
                let heal = heal_mcp_defaults(&HarnessSettings { harness: harness.into(), tools: Some(tools), ..HarnessSettings::default() }, &paths).unwrap_err();
                for why in [put, heal] {
                    assert!(why.contains(&place) && why.contains("never written as its sign-in"), "{harness} {place}: {why}");
                }
                assert!(record.written.is_empty() && !paths.data.exists(), "{harness} {place}: nothing made");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #107977: nor in OpenCode's own store, its own table's either, nor where a
    /// folder a sign-in is in goes, a harness's home itself too.
    #[test]
    fn an_mcp_file_in_opencodes_store_or_above_a_sign_in_is_never_written() {
        let settings = Settings {
            mcp_servers: vec![pill_proto::McpServer { name: "docs".into(), target: "docs-mcp --stdio".into(), on: true, projects: Vec::new() }],
            ..Default::default()
        };
        let dir = scratch("mcp-above-sign-in");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        for (harness, place) in [
            ("opencode", "opencode/xdg/data/opencode/auth.json"),
            ("codex", "opencode/xdg/data/opencode/opencode.db"),
            ("claude-code", "opencode/xdg/data/opencode"),
            ("claude-code", "codex"),
            ("opencode", "codex/.modes"),
            ("pi", "codex/.modes/account"),
            ("codex", "claude-code/.claude"),
            ("antigravity", "muse/xdg/config"),
        ] {
            for place in [place.to_owned(), place.to_uppercase()] {
                let file = McpFile { path: format!("{{data}}/homes/{place}"), ..muse_file() };
                let mut record = Record::default();
                let put = put_servers(&settings, harness, &file, &paths, &mut record, true).unwrap_err();
                let tools = pill_proto::wire::HarnessTools { skills: None, project_skills: None, mcp: Some(file) };
                let heal = heal_mcp_defaults(&HarnessSettings { harness: harness.into(), tools: Some(tools), ..HarnessSettings::default() }, &paths).unwrap_err();
                for why in [put, heal] {
                    assert!(why.contains(&place) && why.contains("never written as its sign-in"), "{harness} {place}: {why}");
                }
                assert!(record.written.is_empty() && !paths.data.exists(), "{harness} {place}: nothing made");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Muse is given the node's servers with each run: none is written in a
    /// file of its own, and those the node wrote there before are taken out,
    /// whatever else is there kept.
    #[test]
    fn muses_file_is_cleared_of_the_nodes_servers_and_given_none() {
        let dir = scratch("muse-by-run");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let file = muse_file();
        let path = paths.write_target("muse", &file.path).unwrap();
        let settings = Settings {
            mcp_servers: vec![pill_proto::McpServer { name: "docs".into(), target: "docs-mcp --stdio".into(), on: true, projects: Vec::new() }],
            ..Default::default()
        };
        let mut record = Record::default();
        put_servers(&settings, "muse", &file, &paths, &mut record, true).unwrap();
        assert!(!path.exists(), "none made for them");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"mcpServers": {"docs": {"command": "docs-mcp"}, "mine": {"command": "my-own"}}, "theme": "dark"}"#).unwrap();
        record.written.insert(format!("mcp:{}", path.display()), BTreeSet::from(["docs".to_owned()]));
        put_servers(&settings, "muse", &file, &paths, &mut record, true).unwrap();
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc, json!({"schema_version": 1, "mcpServers": {"mine": {"command": "my-own"}}, "theme": "dark"}));
        assert!(record.written.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_command_line_is_split_as_a_shell_would() {
        assert_eq!(
            parse_target(r#"npx -y "@scope/server" --root "/a folder/with spaces" --name='it''s' plain\ word"#).unwrap(),
            Target::Command {
                command: "npx".into(),
                args: vec!["-y".into(), "@scope/server".into(), "--root".into(), "/a folder/with spaces".into(), "--name=its".into(), "plain word".into()],
            }
        );
        assert_eq!(parse_target("  gh-mcp  ").unwrap(), Target::Command { command: "gh-mcp".into(), args: vec![] });
        assert_eq!(parse_target("https://mcp.example/mcp").unwrap(), Target::Address("https://mcp.example/mcp".into()));
        assert_eq!(parse_target(" HTTP://127.0.0.1/mcp").unwrap(), Target::Address("HTTP://127.0.0.1/mcp".into()));
        assert!(parse_target(r#"npx "unclosed"#).unwrap_err().contains("cannot be read"));
        assert!(parse_target("   ").unwrap_err().contains("no command"));
    }

    #[test]
    fn a_server_takes_the_harnesses_own_shape() {
        let targets = vec![
            ("gh".to_owned(), Target::Command { command: "gh-mcp".into(), args: vec!["--stdio".into()] }),
            ("docs".to_owned(), Target::Address("https://docs.example/mcp".into())),
        ];
        let opencode = file("json", "mcp", json!({"type": "local", "command": "{command_line}", "enabled": true}), Some(json!({"type": "remote", "url": "{url}"})));
        assert_eq!(
            Value::Object(shaped(&opencode, &targets)),
            json!({"gh": {"type": "local", "command": ["gh-mcp", "--stdio"], "enabled": true}, "docs": {"type": "remote", "url": "https://docs.example/mcp"}})
        );
        let no_http = file("json", "mcpServers", json!({"command": "{command}", "args": "{args}", "label": "{name}"}), None);
        assert_eq!(Value::Object(shaped(&no_http, &targets)), json!({"gh": {"command": "gh-mcp", "args": ["--stdio"], "label": "gh"}}));
    }

    #[test]
    fn json_servers_are_merged_beside_what_is_there_and_only_the_nodes_are_taken_out() {
        let shape = file("json", "mcpServers", json!({"command": "{command}", "args": "{args}"}), None);
        let text = r#"{"theme": "dark", "mcpServers": {"mine": {"command": "my-own"}, "old": {"command": "gone"}}}"#;
        let servers = shaped(&shape, &[("gh".into(), Target::Command { command: "gh-mcp".into(), args: vec![] })]);
        let merged: Value = serde_json::from_str(&merge(&shape, text, &servers, &BTreeSet::from(["old".to_owned()])).unwrap()).unwrap();
        assert_eq!(merged, json!({"theme": "dark", "mcpServers": {"mine": {"command": "my-own"}, "gh": {"command": "gh-mcp", "args": []}}}));
        // Nothing to write and nothing written before: the text as it was.
        assert_eq!(merge(&shape, text, &Map::new(), &BTreeSet::new()).unwrap(), text);
        // An empty file is a new object; a deeper key is made.
        let deep = file("json", "a.b", json!({"command": "{command}"}), None);
        let made: Value = serde_json::from_str(&merge(&deep, "", &shaped(&deep, &[("s".into(), Target::Command { command: "c".into(), args: vec![] })]), &BTreeSet::new()).unwrap()).unwrap();
        assert_eq!(made, json!({"a": {"b": {"s": {"command": "c"}}}}));
        assert!(merge(&shape, "not json", &servers, &BTreeSet::new()).unwrap_err().contains("not JSON"));
    }

    #[test]
    fn toml_servers_are_tables_beside_the_rest_of_the_file() {
        let shape = file("toml", "mcp_servers", json!({"command": "{command}", "args": "{args}"}), Some(json!({"url": "{url}"})));
        let text = "model = \"m\"\n\n[model_providers.pill]\nname = \"OpenAI\"\n\n[mcp_servers.mine]\ncommand = \"my-own\"\n";
        let servers = shaped(
            &shape,
            &[
                ("gh".into(), Target::Command { command: "gh-mcp".into(), args: vec!["--root".into(), "/a b".into()] }),
                ("docs".into(), Target::Address("https://docs.example/mcp".into())),
            ],
        );
        let merged = merge(&shape, text, &servers, &BTreeSet::new()).unwrap();
        let doc: toml_edit::DocumentMut = merged.parse().unwrap();
        assert_eq!(doc["model"].as_str(), Some("m"));
        assert_eq!(doc["model_providers"]["pill"]["name"].as_str(), Some("OpenAI"));
        assert_eq!(doc["mcp_servers"]["mine"]["command"].as_str(), Some("my-own"));
        assert_eq!(doc["mcp_servers"]["gh"]["command"].as_str(), Some("gh-mcp"));
        let args: Vec<&str> = doc["mcp_servers"]["gh"]["args"].as_array().unwrap().iter().filter_map(|arg| arg.as_str()).collect();
        assert_eq!(args, ["--root", "/a b"]);
        assert_eq!(doc["mcp_servers"]["docs"]["url"].as_str(), Some("https://docs.example/mcp"));
        // Taken out again, the member's own stays.
        let back = merge(&shape, &merged, &Map::new(), &BTreeSet::from(["gh".to_owned(), "docs".to_owned()])).unwrap();
        let doc: toml_edit::DocumentMut = back.parse().unwrap();
        assert!(doc["mcp_servers"].get("gh").is_none() && doc["mcp_servers"].get("docs").is_none());
        assert_eq!(doc["mcp_servers"]["mine"]["command"].as_str(), Some("my-own"));
    }

    fn mcp_not_ours_warned() -> usize {
        MCP_NOT_OURS_WARNED.with(std::cell::Cell::get)
    }

    /// #2876 Note 5: one of the node's MCP servers whose name a server of
    /// the member's already has in a harness's file is left alone and
    /// warned of once, not on every turn; warned of again only once the
    /// name was the node's (or free) and then the member's again.
    #[test]
    fn an_mcp_server_not_ours_is_warned_of_once() {
        for (format, mine, theirs) in [
            ("json", r#"{"mcpServers": {"gh": {"command": "my-own"}}}"#, r#"{"mcpServers": {}}"#),
            ("toml", "[mcp_servers.gh]\ncommand = \"my-own\"\n", "[mcp_servers]\n"),
        ] {
            let at = if format == "json" { "mcpServers" } else { "mcp_servers" };
            let mut shape = file(format, at, json!({"command": "{command}"}), None);
            shape.path = format!("~/mcp-not-ours-{}.{format}", uuid::Uuid::new_v4());
            let about = format!("mcp not ours:{}\0gh", shape.path);
            let servers = shaped(&shape, &[("gh".into(), Target::Command { command: "gh-mcp".into(), args: vec![] })]);
            let before = mcp_not_ours_warned();
            for _ in 0..3 {
                assert_eq!(merge(&shape, mine, &servers, &BTreeSet::new()).unwrap(), mine, "{format}: the member's left alone");
            }
            assert_eq!(mcp_not_ours_warned(), before + 1, "{format}: warned of once");
            assert!(WARNED.lock().unwrap().contains_key(&about));

            // Free: the node's server written, and what was warned of is over.
            let ours = merge(&shape, theirs, &servers, &BTreeSet::new()).unwrap();
            assert!(ours.contains("gh-mcp"), "{format}: the node's written");
            assert!(!WARNED.lock().unwrap().contains_key(&about), "{format}: over");
            // The node's own from now on: taken out and written again, never warned of.
            let owned = BTreeSet::from(["gh".to_owned()]);
            assert!(merge(&shape, &ours, &servers, &owned).unwrap().contains("gh-mcp"));
            assert_eq!(mcp_not_ours_warned(), before + 1);

            // The member's again: warned of again, once.
            for _ in 0..3 {
                merge(&shape, mine, &servers, &BTreeSet::new()).unwrap();
            }
            assert_eq!(mcp_not_ours_warned(), before + 2, "{format}: came back: warned of again, once");

            // No longer one of the node's: over too.
            assert_eq!(merge(&shape, mine, &Map::new(), &BTreeSet::new()).unwrap(), mine);
            assert!(!WARNED.lock().unwrap().contains_key(&about), "{format}: no longer the node's: over");
            merge(&shape, mine, &servers, &BTreeSet::new()).unwrap();
            assert_eq!(mcp_not_ours_warned(), before + 3, "{format}: the node's again: warned of again");
            WARNED.lock().unwrap().remove(&about);
        }
    }

    /// B91 follow-up 3 (#3884 Minor 1): through [`apply`], an MCP file the
    /// node's settings files do not write: the node's `gh` beside the
    /// member's is warned of once; once the node has no server left for
    /// the file, what was warned of is over, and warned of again, once,
    /// when the node's `gh` comes back.
    #[test]
    fn an_mcp_server_not_ours_is_warned_of_again_after_the_node_had_none_for_the_file() {
        let dir = scratch("mcp-not-ours-apply");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let node = |on: bool| Settings {
            mcp_servers: vec![pill_proto::McpServer { name: "gh".into(), target: "gh-mcp".into(), on, projects: Vec::new() }],
            harnesses: vec![harness_h()],
            ..Default::default()
        };
        let path = paths.write_target("h", "{home}/mcp.json").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mine = r#"{"mcpServers": {"gh": {"command": "my-own"}}}"#;
        std::fs::write(&path, mine).unwrap();
        let about = format!("mcp not ours:{}\0gh", path.display());
        let before = mcp_not_ours_warned();

        for _ in 0..3 {
            legacy_apply(&node(true), &harness_h(), &[], &paths, true);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), mine, "the member's left alone");
        assert_eq!(mcp_not_ours_warned(), before + 1, "warned of once");
        assert!(WARNED.lock().unwrap().contains_key(&about));

        // The node's gh turned off: none of the node's left for the file.
        legacy_apply(&node(false), &harness_h(), &[], &paths, true);
        assert!(!WARNED.lock().unwrap().contains_key(&about), "over");

        // Back on, the member's still there: warned of again, once.
        for _ in 0..3 {
            legacy_apply(&node(true), &harness_h(), &[], &paths, true);
        }
        assert_eq!(mcp_not_ours_warned(), before + 2, "came back: warned of again, once");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), mine);
        WARNED.lock().unwrap().remove(&about);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91 follow-up 4 (#3884 Note 3): the MCP file among a harness's
    /// settings files is warned of by where it is, never by its path as the
    /// settings name it: two harnesses naming the same `{home}/mcp.json`,
    /// one with a server of the node's name in it and one without, never
    /// take turns clearing each other's warning.
    #[test]
    fn an_mcp_server_not_ours_in_a_settings_file_is_warned_of_by_where_the_file_is() {
        let dir = scratch("mcp-not-ours-settings");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let mcp = McpFile { path: "{home}/mcp.json".into(), format: "json".into(), at: "mcpServers".into(), stdio: json!({"command": "{command}"}), http: None, defaults: BTreeMap::new() };
        let harness = |name: &str, body: &str| HarnessSettings {
            harness: name.into(),
            files: vec![pill_proto::wire::SettingsFile { path: mcp.path.clone(), body: body.into() }],
            tools: Some(pill_proto::wire::HarnessTools { skills: None, project_skills: None, mcp: Some(mcp.clone()) }),
            ..HarnessSettings::default()
        };
        let settings = Settings {
            mcp_servers: vec![pill_proto::McpServer { name: "gh".into(), target: "gh-mcp".into(), on: true, projects: Vec::new() }],
            harnesses: vec![harness("mine", r#"{"mcpServers": {"gh": {"command": "my-own"}}}"#), harness("free", r#"{"mcpServers": {}}"#)],
            ..Default::default()
        };
        let (mine, free) = (paths.write_target("mine", &mcp.path).unwrap(), paths.write_target("free", &mcp.path).unwrap());
        let about = format!("mcp not ours:{}\0gh", mine.display());
        let before = mcp_not_ours_warned();
        for _ in 0..3 {
            crate::settings::write_files(&settings, None, &paths).unwrap();
        }
        assert_eq!(mcp_not_ours_warned(), before + 1, "warned of once, never again each time the other harness's file is written");
        assert!(WARNED.lock().unwrap().contains_key(&about), "kept by where the file is");
        assert!(std::fs::read_to_string(&mine).unwrap().contains("my-own"), "the harness's own server left alone");
        assert!(!std::fs::read_to_string(&mine).unwrap().contains("gh-mcp"));
        assert!(std::fs::read_to_string(&free).unwrap().contains("gh-mcp"), "the node's written where the name is free");
        WARNED.lock().unwrap().remove(&about);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn source_not_ours_warned() -> usize {
        SOURCE_NOT_OURS_WARNED.with(std::cell::Cell::get)
    }

    /// B91 follow-up 4 (#3884 Note 6): an entry of the node's own `skills/`
    /// that is not the node's (its record lost, say) is left alone and
    /// warned of once, not on every apply, by a folder or a git address
    /// alike; once it is gone the node's link is made there and what was
    /// warned of is over, so one not the node's coming back is warned of
    /// again, once.
    #[test]
    fn a_skills_entry_not_ours_is_warned_of_once() {
        let dir = scratch("source-not-ours");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        let settings = global_skill("kit", &source.to_string_lossy());
        let entry = paths.data.join(SKILLS).join("kit");
        let about = source_not_ours_key(&entry);
        let theirs = || {
            std::fs::create_dir_all(&entry).unwrap();
            std::fs::write(entry.join("SKILL.md"), "mine").unwrap();
        };
        theirs();
        let before = source_not_ours_warned();
        for _ in 0..3 {
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_eq!(std::fs::read_to_string(entry.join("SKILL.md")).unwrap(), "mine", "left alone");
        }
        assert_eq!(source_not_ours_warned(), before + 1, "warned of once");
        assert!(WARNED.lock().unwrap().contains_key(&about));

        // Gone: the node's link is made, and what was warned of is over.
        std::fs::remove_dir_all(&entry).unwrap();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(std::fs::read_link(&entry).unwrap(), source, "the node's link");
        assert!(!WARNED.lock().unwrap().contains_key(&about), "over");

        // One not the node's again, the record lost: warned of again, once.
        std::fs::remove_file(&entry).unwrap();
        let _ = std::fs::remove_file(paths.data.join(RECORD));
        theirs();
        for _ in 0..3 {
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        }
        assert_eq!(source_not_ours_warned(), before + 2, "came back: warned of again, once");

        // The same entry named by a git address: still not the node's, not
        // warned of again (and never fetched over).
        let by_git = global_skill("kit", "https://example.invalid/kit.git");
        for _ in 0..3 {
            legacy_apply(&by_git, &harness_ag(), &[], &paths, true);
            assert_eq!(std::fs::read_to_string(entry.join("SKILL.md")).unwrap(), "mine", "left alone");
        }
        assert_eq!(source_not_ours_warned(), before + 2, "still not the node's: not again");
        WARNED.lock().unwrap().remove(&about);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn userinfo_warned() -> usize {
        USERINFO_WARNED.with(std::cell::Cell::get)
    }

    /// The addresses with a user name, token or password a hub from before
    /// took: over `https://` and `http://`, the scheme in any case, a token
    /// alone, percent-encoded; git's other spellings (a `<transport>::` in
    /// front, ftp(s), SSH with a password, `user:pass@host:path`, a `\`
    /// before the `@`, the slashes curl reads past, a `%3A` for SSH's `:`);
    /// passwords with the characters a URL allows. None but
    /// 127.0.0.1 (its port 9), never reached.
    const WITH_USERINFO: &[(&str, &str)] = &[
        ("https://user:s3cr3t-a@127.0.0.1:9/org/repo.git", "s3cr3t-a"),
        ("https://ghp_s3cr3tb0123456789@127.0.0.1:9/org/repo.git", "ghp_s3cr3tb0123456789"),
        ("http://user:s3cr3t-c@127.0.0.1:9/org/repo.git", "s3cr3t-c"),
        ("HTTPS://user:s3cr3t-d@127.0.0.1:9/org/repo.git", "s3cr3t-d"),
        ("Http://user:s3cr3t-e@127.0.0.1:9/org/repo", "s3cr3t-e"),
        ("https://us%65r:s3cr3t%40f@127.0.0.1:9/org/repo.git", "s3cr3t%40f"),
        ("https::https://user:s3cr3t-g@127.0.0.1:9/org/repo.git", "s3cr3t-g"),
        ("http::http://user:s3cr3t-h@127.0.0.1:9/org/repo.git", "s3cr3t-h"),
        ("HTTPS::https://user:s3cr3t-i@127.0.0.1:9/org/repo.git", "s3cr3t-i"),
        ("ftp://s3cr3t-j@127.0.0.1:9/org/repo.git", "s3cr3t-j"),
        ("ftps://user:s3cr3t-k@127.0.0.1:9/org/repo.git", "s3cr3t-k"),
        ("ssh://user:s3cr3t-l@127.0.0.1:9/org/repo.git", "s3cr3t-l"),
        ("git+ssh://user:s3cr3t-m@127.0.0.1:9/org/repo.git", "s3cr3t-m"),
        ("user:s3cr3t-n@127.0.0.1:org/repo.git", "s3cr3t-n"),
        ("https://user:s3cr3t-o\\@127.0.0.1:9/org/repo.git", "s3cr3t-o"),
        ("https://user:s3cr3t;p,(q)@127.0.0.1:9/org/repo.git", "s3cr3t;p,(q)"),
        ("https://user:s3cr3t 'r\"{s}@127.0.0.1:9/org/repo.git", "s3cr3t 'r\"{s}"),
        ("http:///user:s3cr3t-t@127.0.0.1:9/org/repo.git", "s3cr3t-t"),
        ("HTTPS:///user:s3cr3t-u@127.0.0.1:9/org/repo.git", "s3cr3t-u"),
        ("ftp:///user:s3cr3t-v@127.0.0.1:9/org/repo.git", "s3cr3t-v"),
        ("https::https:///user:s3cr3t-w@127.0.0.1:9/org/repo.git", "s3cr3t-w"),
        ("https::https:/user:s3cr3t-x@127.0.0.1:9/org/repo.git", "s3cr3t-x"),
        ("https:/user:s3cr3t-y@127.0.0.1:9/org/repo.git", "s3cr3t-y"),
        ("user:s3cr3t-z@127.0.0.1/org/repo.git", "s3cr3t-z"),
        ("ssh://user%3As3cr3t-aa@127.0.0.1:9/org/repo.git", "s3cr3t-aa"),
    ];

    /// A unique skill name: [`WARNED`] is shared by every test at once.
    fn unique(name: &str) -> String {
        format!("{name}-{}", uuid::Uuid::new_v4().simple())
    }

    /// An address with a user name, token or password is never cloned:
    /// no `git clone` with it on its command line, no clone keeping it in
    /// its `.git/config`, nothing in the record. Warned of once while it
    /// stays, the address said without its user part.
    #[test]
    fn a_skill_address_with_a_user_name_or_password_is_never_cloned() {
        let dir = scratch("userinfo-refused");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        for &(from, secret) in WITH_USERINFO {
            let name = unique("kit");
            let skill = NodeSkill { name: name.clone(), from: from.into(), on: true, projects: Vec::new() };
            let entry = paths.data.join(SKILLS).join(&name);
            let mut record = Record::default();
            let before = userinfo_warned();
            for _ in 0..3 {
                assert_eq!(source_of(&skill, &paths, &mut record), None, "{from}");
            }
            assert_eq!(userinfo_warned(), before + 1, "{from}: warned of once");
            let said = WARNED.lock().unwrap().get(&userinfo_key(&name)).cloned().expect("warned of");
            assert!(!said.contains(secret) && said.contains("***@127.0.0.1"), "{from}: said as {said}");
            assert!(entry.symlink_metadata().is_err(), "{from}: no clone");
            assert!(!paths.data.join(SKILLS_PARTIAL).join(&name).exists(), "{from}: no clone begun");
            assert!(!fetching().lock().unwrap().contains(&entry), "{from}: never fetched");
            assert!(record.skills.is_empty(), "{from}: nothing in the record");
            // By `fetch` itself, whoever calls it: not begun either.
            fetch(from, &paths.data, &name);
            assert!(!fetching().lock().unwrap().contains(&entry), "{from}: never fetched");
            assert!(!paths.data.join(SKILLS_PARTIAL).join(&name).exists());
            // Given again without them: what was warned of is over.
            let clean = NodeSkill { from: dir.join("nowhere").to_string_lossy().into_owned(), ..skill.clone() };
            let _ = source_of(&clean, &paths, &mut record);
            assert!(!WARNED.lock().unwrap().contains_key(&userinfo_key(&name)), "{from}: over");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `PATH` may lead to the folder git is in: a clone's own, by the time it
    /// checks its files out. Nor is an `ssh` looked for where the node runs.
    #[cfg(unix)]
    #[test]
    fn a_helper_a_skills_clone_brings_is_never_run() {
        pill_git_confine::testing::with_planted_helpers(module_path!(), "a_helper_a_skills_clone_brings_is_never_run", |planted| {
            let data = planted.dir.join("data");
            for (from, name, there) in [(planted.root.to_str().unwrap(), "kit", true), ("ssh://127.0.0.1/x", "none", false)] {
                let into = data.join(SKILLS).join(name);
                fetch(from, &data, name);
                let begun = Instant::now();
                while fetching().lock().unwrap().contains(&into) {
                    assert!(begun.elapsed() < CLONE_WAIT, "{from}");
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert_eq!(into.join("git-lfs").exists(), there, "{from}");
                assert_eq!(planted.ran(), None, "{from}");
            }
        });
    }

    /// The node's clone of an address with a user name or password, made
    /// before it was refused, keeps the secret in its `.git/config`: it is
    /// taken away, with the record of it. An entry of that name not the
    /// node's is left alone.
    #[test]
    fn an_old_clone_of_an_address_with_a_user_name_or_password_is_taken_away() {
        let dir = scratch("userinfo-old-clone");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (from, secret) = WITH_USERINFO[0];
        let name = unique("kit");
        let entry = paths.data.join(SKILLS).join(&name);
        std::fs::create_dir_all(entry.join(".git")).unwrap();
        std::fs::write(entry.join(".git/config"), format!("[remote \"origin\"]\n\turl = {from}\n")).unwrap();
        std::fs::write(entry.join("SKILL.md"), "kit").unwrap();
        let mut record = Record::default();
        record.skills.insert(name.clone(), from.to_owned());
        keep_record(&paths.data, &record);
        let skill = NodeSkill { name: name.clone(), from: from.into(), on: true, projects: Vec::new() };
        assert_eq!(source_of(&skill, &paths, &mut record), None);
        assert!(entry.symlink_metadata().is_err(), "the old clone is taken away");
        assert!(!record.skills.contains_key(&name), "and the record of it");
        keep_record(&paths.data, &record);
        assert!(!std::fs::read_to_string(paths.data.join(RECORD)).unwrap().contains(secret), "the kept record holds it no more");

        // Through `apply`, as the node does: the same.
        std::fs::create_dir_all(entry.join(".git")).unwrap();
        std::fs::write(entry.join(".git/config"), from).unwrap();
        record.skills.insert(name.clone(), from.to_owned());
        keep_record(&paths.data, &record);
        legacy_apply(&global_skill(&name, from), &harness_h(), &[], &paths, true);
        assert!(entry.symlink_metadata().is_err(), "taken away by apply");
        assert!(!std::fs::read_to_string(paths.data.join(RECORD)).unwrap().contains(secret));

        // One not the node's (no record of it): left alone, never cloned over.
        let theirs = unique("theirs");
        let at = paths.data.join(SKILLS).join(&theirs);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("SKILL.md"), "mine").unwrap();
        let skill = NodeSkill { name: theirs.clone(), from: from.into(), on: true, projects: Vec::new() };
        assert_eq!(source_of(&skill, &paths, &mut Record::default()), None);
        assert_eq!(std::fs::read_to_string(at.join("SKILL.md")).unwrap(), "mine", "left alone");
        for key in [userinfo_key(&name), userinfo_key(&theirs), source_not_ours_key(&at)] {
            WARNED.lock().unwrap().remove(&key);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a hub sends once it has cut a kept address
    /// (`userinfo::redact_address`, at its start): the user part said as
    /// `***`. Whether the node reads that as a user part still (`https://`)
    /// or as a plain user name (`ssh://`, `user@host:`), the clone it made
    /// from the whole address, the secret in its `.git/config`, is taken
    /// away with the record of it; anything cloned anew holds no secret.
    #[test]
    fn a_clone_of_an_address_the_hub_has_cut_since_is_taken_away() {
        let dir = scratch("userinfo-cut-by-hub");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        for &(from, secret) in WITH_USERINFO {
            let cut = userinfo::redact_address(from);
            assert!(!cut.contains(secret) && cut != from, "{from}: cut as {cut}");
            let name = unique("kit");
            let entry = paths.data.join(SKILLS).join(&name);
            std::fs::create_dir_all(entry.join(".git")).unwrap();
            std::fs::write(entry.join(".git/config"), format!("[remote \"origin\"]\n\turl = {from}\n")).unwrap();
            let mut record = Record::default();
            record.skills.insert(name.clone(), from.to_owned());
            keep_record(&paths.data, &record);
            let skill = NodeSkill { name: name.clone(), from: cut.clone(), on: true, projects: Vec::new() };
            assert_eq!(source_of(&skill, &paths, &mut record), None, "{from}");
            assert!(!std::fs::read_to_string(entry.join(".git/config")).is_ok_and(|config| config.contains(secret)), "{from}: the old clone is taken away");
            assert!(record.skills.get(&name).is_none_or(|was| !was.contains(secret)), "{from}: and the record of it");
            // A clone of the cut address begun (one a node takes for a plain
            // user name): it ends, against nothing listening, holding no
            // secret.
            let begun = Instant::now();
            while fetching().lock().unwrap().contains(&entry) && begun.elapsed() < CLONE_WAIT + Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(50));
            }
            keep_record(&paths.data, &record);
            assert!(!std::fs::read_to_string(paths.data.join(RECORD)).unwrap().contains(secret), "{from}: the kept record holds it no more");
            assert!(!std::fs::read_to_string(entry.join(".git/config")).is_ok_and(|config| config.contains(secret)), "{from}: nothing cloned holds it");
            WARNED.lock().unwrap().remove(&userinfo_key(&name));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SSH addresses with a user name alone and ones without a user part
    /// are git addresses still, and never refused.
    #[test]
    fn ssh_and_clean_git_addresses_are_still_git_addresses() {
        for from in [
            "git@github.com:org/repo.git",
            "ssh://git@github.com/org/repo.git",
            "ssh://git@github.com:22/org/repo.git",
            "git+ssh://git@github.com/org/repo.git",
            "https://github.com/org/repo.git",
            "http://git.example/org/repo.git",
            "https://github.com/org/repo",
            "https::https://git.example/org/repo.git",
            "file:///srv/repos/kit.git",
            "file:///srv/user@host/repo.git",
        ] {
            assert!(git_address(from), "{from}");
            assert!(!userinfo::has_userinfo(from), "{from}");
        }
        for &(from, _) in WITH_USERINFO {
            assert!(userinfo::has_userinfo(from), "{from}");
        }
    }

    /// A clone of a refused address begun and never finished, left in
    /// `.skills-partial/` by a node stopped while it cloned, keeps the
    /// secret in its `.git/config`: taken away, unless a clone of it is
    /// being made now.
    #[test]
    fn an_unfinished_clone_of_an_address_with_a_user_name_or_password_is_taken_away() {
        let dir = scratch("userinfo-partial");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (from, secret) = WITH_USERINFO[0];
        let name = unique("kit");
        let partial = paths.data.join(SKILLS_PARTIAL).join(&name);
        let begin = || {
            std::fs::create_dir_all(partial.join(".git")).unwrap();
            std::fs::write(partial.join(".git/config"), format!("[remote \"origin\"]\n\turl = {from}\n")).unwrap();
        };
        begin();
        let skill = NodeSkill { name: name.clone(), from: from.into(), on: true, projects: Vec::new() };
        let mut record = Record::default();
        assert_eq!(source_of(&skill, &paths, &mut record), None);
        assert!(partial.symlink_metadata().is_err(), "the unfinished clone is taken away");
        assert!(paths.data.join(SKILLS_PARTIAL).symlink_metadata().is_err(), "and the folder of them, left empty");
        assert!(!paths.data.join(SKILLS).join(&name).exists(), "nothing cloned");

        // One being made now (a fetch of it under way): left to it.
        begin();
        let entry = paths.data.join(SKILLS).join(&name);
        fetching().lock().unwrap().insert(entry.clone());
        assert_eq!(source_of(&skill, &paths, &mut record), None);
        assert!(std::fs::read_to_string(partial.join(".git/config")).unwrap().contains(secret), "left to the fetch making it");
        fetching().lock().unwrap().remove(&entry);
        assert_eq!(source_of(&skill, &paths, &mut record), None);
        assert!(partial.symlink_metadata().is_err(), "taken away once no fetch makes it");
        WARNED.lock().unwrap().remove(&userinfo_key(&name));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A skill's folder as it is now, pinned as when the member names it.
    fn pinned(path: &Path) -> SkillRoot {
        SkillRoot::pin(path).unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-harness-tools-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_members_own_server_of_the_same_name_is_never_written_over_or_taken_out() {
        let dir = scratch("own");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let node = |names: &[&str]| Settings {
            mcp_servers: names.iter().map(|name| pill_proto::McpServer { name: (*name).into(), target: "node-mcp".into(), on: true, projects: Vec::new() }).collect(),
            ..Default::default()
        };
        for (format, own) in [("json", r#"{"mcpServers": {"github": {"command": "my-github"}}}"#), ("toml", "[mcpServers.github]\ncommand = \"my-github\"\n")] {
            let file = McpFile { path: format!("{{home}}/mcp.{format}"), format: format.into(), at: "mcpServers".into(), stdio: json!({"command": "{command}"}), http: None, defaults: BTreeMap::new() };
            let path = paths.write_target("h", &file.path).unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, own).unwrap();
            let key = format!("mcp:{}", path.display());
            let github = |text: &str| -> Option<String> {
                if format == "json" {
                    serde_json::from_str::<Value>(text).unwrap()["mcpServers"].get("github").and_then(|server| server["command"].as_str().map(str::to_owned))
                } else {
                    let doc: toml_edit::DocumentMut = text.parse().unwrap();
                    doc["mcpServers"].get("github").and_then(|server| server["command"].as_str().map(str::to_owned))
                }
            };
            let mut record = Record::default();

            // The node adds its own github and docs: the member's github stays, only docs is the node's.
            put_servers(&node(&["github", "docs"]), "h", &file, &paths, &mut record, false).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(github(&text).as_deref(), Some("my-github"), "{format}");
            assert!(text.contains("docs"), "{format}");
            assert_eq!(record.written.get(&key), Some(&BTreeSet::from(["docs".to_owned()])), "{format}");

            // The node takes both out again: the member's github is still there.
            put_servers(&node(&[]), "h", &file, &paths, &mut record, false).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(github(&text).as_deref(), Some("my-github"), "{format}");
            assert!(!text.contains("docs"), "{format}");
            assert!(!record.written.contains_key(&key), "{format}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_harness_file_is_written_only_in_the_nodes_folder() {
        let dir = scratch("guards");
        let data = dir.join("data");
        let paths = Paths::with_home(&data, dir.join("realhome"));
        let home = data.join("homes/claude-code");
        assert_eq!(paths.harness_home("claude-code").unwrap(), home);
        assert_eq!(paths.write_target("claude-code", "{home}/.claude/settings.json").unwrap(), home.join(".claude/settings.json"));
        assert_eq!(paths.write_target("claude-code", "{data}/homes/claude-code/x").unwrap(), home.join("x"));
        // The home folder, a way out by `..`, a path not whole, one outside,
        // and the node's own files.
        for path in [
            "~/.claude/settings.json",
            "~",
            "{home}/../../../x",
            "{home}/a/../../b",
            "relative/x",
            "/etc/passwd",
            "{data}/../x",
            "{data}/harness-tools.json",
            "{data}/node.sqlite3",
            "{data}/sessions.sqlite3",
            "{data}/engine/x",
            "{data}/skills/x",
            "{data}/homes",
            "{data}",
        ] {
            assert!(paths.write_target("claude-code", path).is_err(), "{path} is refused");
        }
        // A harness's name that would reach out of `homes/`.
        for name in ["../evil", "..", ".", "a/b", "", " x", "a\\b"] {
            assert!(paths.harness_home(name).is_err(), "{name:?}");
            assert!(paths.write_target(name, "{home}/x").is_err(), "{name:?}");
        }
        // A folder on the way that is a link out of the node's folder.
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::os::unix::fs::symlink(&outside, home.join(".claude")).unwrap();
        assert!(paths.write_target("claude-code", "{home}/.claude/settings.json").unwrap_err().contains("outside"));
        // A link that leads nowhere.
        std::os::unix::fs::symlink(dir.join("nowhere"), home.join(".codex")).unwrap();
        assert!(paths.write_target("claude-code", "{home}/.codex/config.toml").unwrap_err().contains("nowhere"));
        // What is only read is the person's home.
        assert_eq!(paths.read_source("~/.claude/projects").unwrap(), dir.join("realhome/.claude/projects"));
        assert_eq!(paths.read_source("~").unwrap(), dir.join("realhome"));
        assert_eq!(paths.read_source("/abs").unwrap(), PathBuf::from("/abs"));
        assert!(paths.read_source("rel").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_never_written_through_a_link_out_of_the_nodes_folder() {
        let dir = scratch("links");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let outside = dir.join("outside.json");
        std::fs::write(&outside, "theirs").unwrap();
        // A link to a file outside: refused, and the file is as it was.
        let link = data.join("settings.json");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(write_whole(&data, &link, "ours").is_err());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "theirs");
        // A folder on the way that leads outside.
        std::os::unix::fs::symlink(&dir, data.join("up")).unwrap();
        assert!(write_whole(&data, &data.join("up/x.json"), "ours").is_err());
        assert!(!dir.join("x.json").exists());
        // A link to nowhere.
        std::os::unix::fs::symlink(dir.join("nowhere/x"), data.join("dangling.json")).unwrap();
        assert!(write_whole(&data, &data.join("dangling.json"), "ours").is_err());
        // Something left beside the file is never written through.
        std::fs::write(data.join("real.json"), "old").unwrap();
        std::os::unix::fs::symlink(&outside, data.join("real.pill-new")).unwrap();
        write_whole(&data, &data.join("real.json"), "new").unwrap();
        assert_eq!(std::fs::read_to_string(data.join("real.json")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "theirs");
        // A link inside the node's folder is written where it leads.
        std::fs::write(data.join("target.json"), "old").unwrap();
        std::os::unix::fs::symlink(data.join("target.json"), data.join("inner.json")).unwrap();
        write_whole(&data, &data.join("inner.json"), "new").unwrap();
        assert_eq!(std::fs::read_to_string(data.join("target.json")).unwrap(), "new");
        assert!(data.join("inner.json").is_symlink());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_of_one_file_at_the_same_moment_never_share_what_is_written_beside_it() {
        let dir = scratch("concurrent");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let path = data.join("settings.json");
        let bodies: Vec<String> = (0..16).map(|n| format!("{{\"n\": {n}, \"pad\": \"{}\"}}", "x".repeat(4096))).collect();
        std::thread::scope(|scope| {
            for body in &bodies {
                let (data, path) = (&data, &path);
                scope.spawn(move || {
                    for _ in 0..20 {
                        write_whole(data, path, body).unwrap();
                    }
                });
            }
        });
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(bodies.contains(&now), "one whole body is there");
        let left: Vec<String> = std::fs::read_dir(&data).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec!["settings.json".to_owned()], "nothing is left beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another write's file moved into place between `really`'s two looks
    /// (canonicalize misses it, the second look finds it) is that file,
    /// never a link to nowhere: two first writes of one file at once both
    /// go. A link that leads nowhere is still one.
    ///
    /// The move is made between the two looks, not by a thread racing them:
    /// on a file system in memory such a thread takes the file away and puts
    /// it back fast enough to be met at every look `really` allows itself.
    #[cfg(unix)]
    #[test]
    fn a_file_moved_into_place_between_looks_is_never_taken_for_a_link_to_nowhere() {
        let dir = scratch("between");
        let (target, staged) = (dir.join("settings.json"), dir.join("staged"));
        let real = std::fs::canonicalize(&dir).unwrap().join("settings.json");
        // Moved in between the first two looks, and between each two but the
        // last: taken away again before every look that misses it.
        for moved in [1, 8] {
            let mut names = Vec::new();
            let found = really_by(&target, false, |at| {
                names.push(at.to_path_buf());
                if names.len() > moved {
                    return std::fs::canonicalize(at);
                }
                let _ = std::fs::remove_file(&target);
                let missed = std::fs::canonicalize(at);
                assert_eq!(missed.as_ref().unwrap_err().kind(), std::io::ErrorKind::NotFound);
                std::fs::write(&staged, "x").unwrap();
                std::fs::rename(&staged, &target).unwrap();
                missed
            });
            assert_eq!((found, names), (Ok(real.clone()), vec![target.clone(); moved + 1]));
        }
        std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("dangling.json")).unwrap();
        assert!(really(&dir.join("dangling.json")).unwrap_err().contains("leads nowhere"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where NTFS says a file is that another write replaced while it was
    /// looked at (`$Extend\$Deleted`) is never taken for where its name
    /// leads: the same name is looked at again, and refused if it never
    /// settles.
    #[test]
    fn a_file_replaced_while_it_is_looked_at_is_looked_at_again() {
        let dir = scratch("replaced");
        let path = dir.join("settings.json");
        std::fs::write(&path, "x").unwrap();
        let real = std::fs::canonicalize(&path).unwrap();
        let gone = real.ancestors().last().unwrap().join("$Extend").join("$Deleted").join("000900000012F9A3133B5270");
        let missed = || Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        // What is found, and each name looked at: `answer` gives the look's
        // (from 1), or None for the file system's own.
        let look = |path: &Path, windows: bool, answer: &dyn Fn(usize) -> Option<std::io::Result<PathBuf>>| {
            let mut names = Vec::new();
            let found = really_by(path, windows, |at| {
                names.push(at.to_path_buf());
                answer(names.len()).unwrap_or_else(|| std::fs::canonicalize(at))
            });
            (found, names)
        };
        // Replaced during the first two looks, and during all but the last.
        for replaced in [2, 8] {
            let (found, names) = look(&path, true, &|n| (n <= replaced).then(|| Ok(gone.clone())));
            assert_eq!((found, names), (Ok(real.clone()), vec![path.clone(); replaced + 1]));
        }
        // Deleted during the first, and not put back: where it would be.
        let deleted = dir.join("deleted.json");
        let (found, names) = look(&deleted, true, &|n| (n == 1).then(|| Ok(gone.clone())));
        assert_eq!((found, names), (Ok(real.with_file_name("deleted.json")), vec![deleted.clone(), deleted, dir.clone()]));
        // Never settled: refused, not looked at for ever.
        let (found, names) = look(&path, true, &|_| Some(Ok(gone.clone())));
        assert!(found.unwrap_err().contains("replaced each time"));
        assert_eq!(names, vec![path.clone(); 9]);
        // One limit for both ways a name can change under a look, and a file
        // is never called a link.
        for (odd, said) in [(true, "replaced each time"), (false, "could not be looked at")] {
            let (found, names) = look(&path, true, &|n| Some(if (n % 2 == 1) == odd { Ok(gone.clone()) } else { missed() }));
            let refused = found.unwrap_err();
            assert!(refused.contains(said) && !refused.contains("link"), "{refused}");
            assert_eq!(names, vec![path.clone(); 9]);
        }
        // Put back as a link out of the folder: where that leads, which
        // `write_whole` and `Paths::inside` then refuse.
        #[cfg(unix)]
        {
            let (data, outside) = (dir.join("data"), dir.join("outside.json"));
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(&outside, "theirs").unwrap();
            let link = data.join("settings.json");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            let (found, names) = look(&link, true, &|n| (n == 1).then(|| Ok(gone.clone())));
            assert_eq!((found, names), (Ok(real.with_file_name("outside.json")), vec![link.clone(); 2]));
            assert!(write_whole(&data, &link, "ours").is_err());
            assert_eq!(std::fs::read_to_string(&outside).unwrap(), "theirs");
        }
        // Elsewhere than on Windows it is a folder like any other.
        assert_eq!(look(&path, false, &|_| Some(Ok(gone.clone()))), (Ok(gone.clone()), vec![path.clone()]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An entry of `$Extend\$Deleted` is one gone, in any letters, on a
    /// drive or a volume mounted in a folder; the folder itself, and names
    /// merely like it, are not.
    #[test]
    fn what_ntfs_says_of_a_file_replaced_is_known() {
        let top = Path::new("/");
        for gone in ["$Extend/$Deleted/0009", "$EXTEND/$deleted/0009", "mnt/volume/$Extend/$Deleted/0009"] {
            assert!(gone_meanwhile(&top.join(gone)), "{gone}");
        }
        for not in ["$Extend/$Deleted", "$Extend/x/$Deleted/0009", "$Deleted/$Extend/0009", "$Deleted/0009", "a$Extend/$Deleted/0009", "$Extend/$Deleted.x/0009", "settings.json"] {
            assert!(!gone_meanwhile(&top.join(not)), "{not}");
        }
        #[cfg(windows)]
        for volume in [r"\\?\C:", r"C:", r"\\?\Volume{0a1b2c3d-0000-0000-0000-100000000000}", r"\\?\UNC\server\share", r"\\?\C:\mounted"] {
            assert!(gone_meanwhile(Path::new(&format!(r"{volume}\$Extend\$Deleted\000900000012F9A3133B5270"))), "{volume}");
            assert!(!gone_meanwhile(Path::new(&format!(r"{volume}\$Extend\$Deleted"))), "{volume}");
        }
    }

    /// The same with the real file system: a file replaced over and over is
    /// always where it is, never where a replaced one went. NTFS alone ever
    /// says the latter.
    #[test]
    fn a_file_replaced_over_and_over_is_always_where_it_is() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let dir = scratch("over-and-over");
        let path = dir.join("settings.json");
        std::fs::write(&path, "x").unwrap();
        let real = std::fs::canonicalize(&path).unwrap();
        let (stop, replaced) = (AtomicBool::new(false), AtomicUsize::new(0));
        let other = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    // One that cannot be moved just now is the next one's.
                    if write_beside(&beside(&path), &path, "x").is_ok() {
                        replaced.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            let began = Instant::now();
            // For half a second, or longer until it was replaced at all.
            let on = || began.elapsed() < Duration::from_millis(if replaced.load(Ordering::Relaxed) == 0 { 10_000 } else { 500 });
            let mut other = None;
            while other.is_none() && on() {
                other = Some(really(&path)).filter(|found| found.as_ref() != Ok(&real));
            }
            stop.store(true, Ordering::Relaxed);
            other
        });
        assert_eq!(other, None, "looked at while it was replaced");
        assert_ne!(replaced.into_inner(), 0, "never replaced: nothing was tested");
        let _ = std::fs::remove_dir_all(&dir);
    }

    const PRJ_A: &str = "prj_00000000000000000000000001";
    const PRJ_B: &str = "prj_00000000000000000000000002";

    fn project(id: &str) -> ProjectId {
        ProjectId::parse(id).unwrap()
    }

    /// A skill folder on the node, with its `SKILL.md`.
    fn skill_folder(at: &Path, name: &str) -> String {
        let dir = at.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
        dir.to_string_lossy().into_owned()
    }

    fn harness_h() -> HarnessSettings {
        HarnessSettings {
            harness: "h".into(),
            tools: Some(pill_proto::wire::HarnessTools {
                skills: Some("{home}/skills".into()),
                project_skills: Some(".agents/skills".into()),
                mcp: Some(McpFile { path: "{home}/mcp.json".into(), format: "json".into(), at: "mcpServers".into(), stdio: json!({"command": "{command}"}), http: Some(json!({"url": "{url}"})), defaults: BTreeMap::new() }),
            }),
            ..HarnessSettings::default()
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=pill", "-c", "user.email=pill@example.com", "-c", "init.defaultBranch=main"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A skill or MCP server named for a project is never written where
    /// every thread's harness reads it; one that was every thread's and is
    /// named for a project now is taken out of there.
    #[test]
    fn a_projects_own_tools_are_never_in_a_harnesss_shared_home() {
        let dir = scratch("scoped-home");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = dir.join("src");
        let (global, scoped) = (skill_folder(&source, "clean-copy"), skill_folder(&source, "review-kit"));
        let tools = |projects: Vec<ProjectId>| Settings {
            skills: vec![
                NodeSkill { name: "clean-copy".into(), from: global.clone(), on: true, projects: Vec::new() },
                NodeSkill { name: "review-kit".into(), from: scoped.clone(), on: true, projects: projects.clone() },
            ],
            mcp_servers: vec![
                pill_proto::McpServer { name: "github".into(), target: "gh-mcp".into(), on: true, projects: Vec::new() },
                pill_proto::McpServer { name: "tracker".into(), target: "tracker-mcp".into(), on: true, projects },
            ],
            harnesses: vec![harness_h()],
            ..Default::default()
        };
        let home = paths.harness_home("h").unwrap();
        let servers = || -> Value { serde_json::from_str(&std::fs::read_to_string(home.join("mcp.json")).unwrap()).unwrap() };

        // Every thread's, first: both in the shared home.
        legacy_apply(&tools(Vec::new()), &harness_h(), &[], &paths, true);
        assert!(home.join("skills/review-kit").is_symlink());
        assert!(servers()["mcpServers"].get("tracker").is_some());
        assert_eq!(targets(&tools(Vec::new())).len(), 2);

        // Named for a project: taken out of it; every thread's stay.
        let scoped_settings = tools(vec![project(PRJ_A)]);
        legacy_apply(&scoped_settings, &harness_h(), &[], &paths, true);
        assert!(!home.join("skills/review-kit").exists() && !home.join("skills/review-kit").is_symlink(), "pruned from the shared skills");
        assert!(home.join("skills/clean-copy").is_symlink());
        assert!(servers()["mcpServers"].get("tracker").is_none(), "pruned from the shared MCP file");
        assert!(servers()["mcpServers"].get("github").is_some());
        assert_eq!(targets(&scoped_settings).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["github"]);
        assert_eq!(crate::settings::skills(&scoped_settings), json!([]), "nor in a file every thread reads (none since the hub keeps the skills)");
        // Its entry in the node's folder stays, ready to be linked for a run.
        assert!(paths.data.join(SKILLS).join("review-kit").is_symlink());

        // A fresh node never writes it there at all.
        let fresh = Paths::with_home(&dir.join("fresh"), dir.join("home"));
        legacy_apply(&scoped_settings, &harness_h(), &[], &fresh, true);
        let fresh_home = fresh.harness_home("h").unwrap();
        assert!(!fresh_home.join("skills/review-kit").is_symlink());
        assert!(!std::fs::read_to_string(fresh_home.join("mcp.json")).unwrap().contains("tracker"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's own folder in the node's: `{data}/threads/<thread>`.
    fn thread_folder(paths: &Paths, thread: &str) -> PathBuf {
        let folder = paths.data.join(THREADS).join(thread);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[cfg(unix)]
    fn linked(folder: &Path, relative: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder.join(relative))
            .map(|dir| dir.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    /// Before a run, a project's own skills are linked into its thread's
    /// own folder, where the harness reads a project's skills: never a
    /// thread's of another project or of none, and taken away again when
    /// the thread is no longer given them. Only the node's own links go.
    #[cfg(unix)]
    #[test]
    fn a_projects_own_skills_are_linked_into_its_threads_folder_alone() {
        let dir = scratch("scoped-folder");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = dir.join("src");
        let settings = Settings {
            skills: vec![
                NodeSkill { name: "clean-copy".into(), from: skill_folder(&source, "clean-copy"), on: true, projects: Vec::new() },
                NodeSkill { name: "review-kit".into(), from: skill_folder(&source, "review-kit"), on: true, projects: vec![project(PRJ_A)] },
                NodeSkill { name: "b-only-kit".into(), from: skill_folder(&source, "b-only-kit"), on: true, projects: vec![project(PRJ_B)] },
                NodeSkill { name: "switched-off".into(), from: skill_folder(&source, "switched-off"), on: false, projects: vec![project(PRJ_A)] },
            ],
            harnesses: vec![harness_h()],
            ..Default::default()
        };
        let (in_a, in_b, outside) = (thread_folder(&paths, "thr_a"), thread_folder(&paths, "thr_b"), thread_folder(&paths, "thr_none"));
        assert_eq!(put_project_skills(&settings, &harness_h(), &in_a, &["thr_a"], Some(&project(PRJ_A)), &paths, None).unwrap(), 1);
        assert_eq!(put_project_skills(&settings, &harness_h(), &in_b, &["thr_b"], Some(&project(PRJ_B)), &paths, None).unwrap(), 1);
        assert_eq!(put_project_skills(&settings, &harness_h(), &outside, &["thr_none"], None, &paths, None).unwrap(), 0);
        assert_eq!(linked(&in_a, ".agents/skills"), ["review-kit"]);
        assert!(in_a.join(".agents/skills/review-kit/SKILL.md").is_file(), "the harness reads the skill through the link");
        assert_eq!(linked(&in_b, ".agents/skills"), ["b-only-kit"]);
        assert!(!outside.join(".agents").exists(), "no folder is made for a thread given none");
        // A helper started from thread A, working in A's folder: its own
        // project's skills, there too.
        assert_eq!(put_project_skills(&settings, &harness_h(), &in_a, &["thr_helper", "thr_a"], Some(&project(PRJ_A)), &paths, None).unwrap(), 1);

        // A skill of the member's own in the same folder stays, and one of
        // the same name is never written over.
        std::fs::create_dir_all(in_a.join(".agents/skills/mine")).unwrap();
        std::os::unix::fs::symlink(&source, in_a.join(".agents/skills/theirs")).unwrap();
        // The thread moves to B: A's link goes, B's comes; the member's stay.
        assert_eq!(put_project_skills(&settings, &harness_h(), &in_a, &["thr_a"], Some(&project(PRJ_B)), &paths, None).unwrap(), 1);
        assert_eq!(linked(&in_a, ".agents/skills"), ["b-only-kit", "mine", "theirs"]);
        // Out of any project: the node's links go, nothing else.
        assert_eq!(put_project_skills(&settings, &harness_h(), &in_a, &["thr_a"], None, &paths, None).unwrap(), 0);
        assert_eq!(linked(&in_a, ".agents/skills"), ["mine", "theirs"]);

        // A folder on the way that is a link (to a home's own skills, say)
        // is never linked through.
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let linked_in = thread_folder(&paths, "thr_linked");
        std::os::unix::fs::symlink(&elsewhere, linked_in.join(".agents")).unwrap();
        assert!(put_project_skills(&settings, &harness_h(), &linked_in, &["thr_linked"], Some(&project(PRJ_A)), &paths, None).unwrap_err().contains("is a link"));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        // A harness that names no folder for a project's skills: none.
        let plain = HarnessSettings { harness: "h".into(), tools: Some(pill_proto::wire::HarnessTools { skills: None, project_skills: None, mcp: None }), ..HarnessSettings::default() };
        assert_eq!(put_project_skills(&settings, &plain, &in_b, &["thr_b"], Some(&project(PRJ_A)), &paths, None).unwrap(), 0);
        // One that names a folder outside the working folder, or in `.git`: refused.
        for bad in ["../x", "/abs", "", "a/../../b", ".git/skills", "sub/.git", ".GIT/info"] {
            let mut odd = harness_h();
            odd.tools.as_mut().unwrap().project_skills = Some(bad.into());
            assert!(put_project_skills(&settings, &odd, &in_b, &["thr_b"], Some(&project(PRJ_A)), &paths, None).is_err(), "{bad:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder the node did not make for the thread (the member's home, a
    /// checkout readers of several projects share, another thread's) is
    /// never written in: nothing is linked there, and nothing there is
    /// taken away, a link into the node's skills the member made included.
    #[cfg(unix)]
    #[test]
    fn a_folder_the_node_did_not_make_for_the_thread_is_never_touched() {
        let dir = scratch("scoped-not-ours");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = dir.join("src");
        let settings = Settings {
            skills: vec![NodeSkill { name: "review-kit".into(), from: skill_folder(&source, "review-kit"), on: true, projects: vec![project(PRJ_A)] }],
            harnesses: vec![harness_h()],
            ..Default::default()
        };
        // The skill's entry in the node's folder, as any earlier run left it.
        let mut claude = harness_h();
        claude.tools.as_mut().unwrap().project_skills = Some(".claude/skills".into());
        let home = dir.join("home");
        let shared = dir.join("shared-checkout");
        let other = thread_folder(&paths, "thr_other");
        for folder in [&home, &shared] {
            std::fs::create_dir_all(folder.join(".claude/skills")).unwrap();
            std::fs::create_dir_all(folder.join(".agents/skills")).unwrap();
        }
        // The member's own link into the node's skills, in their home.
        std::fs::create_dir_all(paths.data.join(SKILLS)).unwrap();
        std::os::unix::fs::symlink(paths.data.join(SKILLS).join("anything"), home.join(".agents/skills/anything")).unwrap();
        for (folder, harness) in [(&home, &claude), (&home, &harness_h()), (&shared, &claude), (&shared, &harness_h()), (&other, &harness_h())] {
            for project_now in [Some(project(PRJ_A)), None] {
                assert_eq!(put_project_skills(&settings, harness, folder, &["thr_a"], project_now.as_ref(), &paths, None).unwrap(), 0, "{}", folder.display());
            }
        }
        assert!(linked(&home, ".claude/skills").is_empty() && linked(&shared, ".claude/skills").is_empty() && linked(&shared, ".agents/skills").is_empty());
        assert_eq!(linked(&home, ".agents/skills"), ["anything"], "the member's own link stays");
        assert!(!other.join(".agents").exists(), "another thread's folder is not this one's");
        // A folder that only looks like a thread's own, through a link out.
        let away = dir.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::fs::create_dir_all(paths.data.join(THREADS)).unwrap();
        std::os::unix::fs::symlink(&away, paths.data.join(THREADS).join("thr_link")).unwrap();
        assert!(owned_by(&paths, &away, &["thr_link"]), "the node's own folder, wherever it is");
        assert!(!owned_by(&paths, &home, &["thr_link", "thr_a"]));
        assert!(!owned_by(&paths, &paths.data.join(THREADS), &["thr_a"]), "the folder of every thread's is no one thread's");
        assert!(!owned_by(&paths, &paths.data, &["..", "."]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository and a worktree of it in a thread's own folder.
    fn repo_and_tree(dir: &Path, paths: &Paths, thread: &str) -> (PathBuf, PathBuf) {
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet"]);
        std::fs::write(repo.join("README.md"), "hello\n").unwrap();
        std::fs::write(repo.join(".git/info/exclude"), "# the member's own\n*.log\n").unwrap();
        git(&repo, &["add", "README.md"]);
        git(&repo, &["commit", "--quiet", "-m", "first"]);
        let tree = thread_folder(paths, thread).join("tree");
        git(&repo, &["worktree", "add", "--quiet", "-b", "pill/thread", tree.to_str().unwrap()]);
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");
        (repo, tree)
    }

    /// The worktree `tree` of `repo`, as the node notes it when it makes it.
    fn made_of(repo: &Path, tree: &Path) -> MadeWorktree {
        MadeWorktree { tree: tree.to_owned(), repo_root: repo.to_owned() }
    }

    /// In a thread's git worktree the links are named in the checkout's
    /// `info/exclude`: `git status` is as clean after as before, in the
    /// worktree and in the checkout it was made from. A name no longer named
    /// for a project goes from there again, and the block goes with its
    /// last name, leaving the member's lines as they were.
    #[test]
    fn a_projects_skills_linked_into_a_git_worktree_leave_git_status_clean() {
        let dir = scratch("scoped-git");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = dir.join("src");
        let skill = |name: &str, projects: Vec<ProjectId>| NodeSkill { name: name.into(), from: skill_folder(&source, name), on: true, projects };
        let both = Settings { skills: vec![skill("review-kit", vec![project(PRJ_A)]), skill("deploy-kit", vec![project(PRJ_A)])], harnesses: vec![harness_h()], ..Default::default() };
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);
        let member = "# the member's own\n*.log\n";

        assert_eq!(put_project_skills(&both, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 2);
        assert!(tree.join(".agents/skills/review-kit/SKILL.md").is_file());
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "", "the worktree stays clean");
        assert_eq!(git(&repo, &["status", "--porcelain", "--untracked-files=all"]), "", "and the checkout");
        let exclude = std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap();
        assert!(exclude.starts_with(member), "the member's lines stay: {exclude}");
        assert!(exclude.contains("/.agents/skills/review-kit\n") && exclude.contains("/.agents/skills/deploy-kit\n"), "{exclude}");
        // Again: nothing more is written.
        put_project_skills(&both, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap();
        assert_eq!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap(), exclude);
        // A file of the member's own beside them still shows.
        std::fs::write(tree.join(".agents/skills/new.md"), "mine").unwrap();
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "?? .agents/skills/new.md\n");
        std::fs::remove_file(tree.join(".agents/skills/new.md")).unwrap();

        // deploy-kit is every thread's now: its link and its line go.
        let one = Settings { skills: vec![skill("review-kit", vec![project(PRJ_A)]), skill("deploy-kit", Vec::new())], harnesses: vec![harness_h()], ..Default::default() };
        assert_eq!(put_project_skills(&one, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 1);
        let exclude = std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap();
        assert!(exclude.contains("/.agents/skills/review-kit\n") && !exclude.contains("deploy-kit"), "{exclude}");
        // A member's untracked folder of that name shows again.
        std::fs::create_dir_all(tree.join(".agents/skills/deploy-kit")).unwrap();
        std::fs::write(tree.join(".agents/skills/deploy-kit/SKILL.md"), "mine").unwrap();
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "?? .agents/skills/deploy-kit/SKILL.md\n");
        std::fs::remove_dir_all(tree.join(".agents/skills/deploy-kit")).unwrap();

        // None named for a project any more: the links go, and the block
        // with them; the member's lines are as they were.
        let none = Settings { skills: vec![skill("review-kit", Vec::new())], harnesses: vec![harness_h()], ..Default::default() };
        put_project_skills(&none, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap();
        assert!(!tree.join(".agents/skills/review-kit").is_symlink());
        assert_eq!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap(), member);
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");

        // A working folder that is a folder inside the worktree: named from
        // its top.
        let sub = tree.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        put_project_skills(&both, &harness_h(), &sub, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap();
        assert!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap().contains("/sub/.agents/skills/review-kit\n"));
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A name with what a gitignore pattern reads as a wildcard is written
    /// so it matches itself alone; one with a control character is never
    /// linked, nor written; an exclude file that cannot be read whole is
    /// left exactly as it is.
    #[test]
    fn the_exclude_file_is_written_safely_or_not_at_all() {
        let dir = scratch("scoped-exclude");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = dir.join("src");
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);
        let skill = |name: &str| NodeSkill { name: name.into(), from: skill_folder(&source, &name.replace('\n', "_")), on: true, projects: vec![project(PRJ_A)] };
        let odd = Settings { skills: vec![skill("a*b[1]"), skill("#hash"), skill("!bang"), skill("two\nlines")], harnesses: vec![harness_h()], ..Default::default() };
        assert_eq!(put_project_skills(&odd, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 3, "the one with a new line is not linked");
        let exclude = std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap();
        for line in ["/.agents/skills/a\\*b\\[1\\]\n", "/.agents/skills/\\#hash\n", "/.agents/skills/\\!bang\n"] {
            assert!(exclude.contains(line), "{line:?} in {exclude}");
        }
        assert!(!exclude.contains("lines"), "{exclude}");
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");
        // What a wildcard would have matched still shows.
        std::fs::write(tree.join(".agents/skills/aXb1"), "mine").unwrap();
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "?? .agents/skills/aXb1\n");
        std::fs::remove_file(tree.join(".agents/skills/aXb1")).unwrap();
        // Read as it was written.
        assert_eq!(named_in("/sub/.agents/skills/a\\*b\\[1\\]").as_deref(), Some("a*b[1]"));
        // A control character is never written, whatever asks.
        let refused = keep_out_of_git(&tree, &open_owned(&paths, &tree, &["thr_t"]).unwrap(), Some(&made), Path::new(".agents/skills"), &BTreeSet::from(["x\ny".to_owned()]), &BTreeSet::new()).unwrap_err();
        assert!(refused.contains("control character"), "{refused}");

        // An exclude file that is not text: left byte for byte, and said.
        let bytes = b"# the member's own\n\xff\xfe not text\n*.log\n".to_vec();
        std::fs::write(repo.join(".git/info/exclude"), &bytes).unwrap();
        let more = Settings { skills: vec![skill("a*b[1]"), skill("later-kit")], harnesses: vec![harness_h()], ..Default::default() };
        put_project_skills(&more, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap();
        assert!(tree.join(".agents/skills/later-kit").is_symlink(), "linked all the same");
        assert_eq!(std::fs::read(repo.join(".git/info/exclude")).unwrap(), bytes, "not rewritten");
        assert!(keep_out_of_git(&tree, &open_owned(&paths, &tree, &["thr_t"]).unwrap(), Some(&made), Path::new(".agents/skills"), &BTreeSet::from(["later-kit".to_owned()]), &BTreeSet::new()).unwrap_err().contains("left as it is"));
        // Outside a checkout: nothing to do, and no error; a folder git
        // cannot read is said.
        assert_eq!(exclude_of(&dir.join("src")).unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project's MCP server never takes a name the run already has: the
    /// run's own (`pill`, `zeron`, in any case), one every thread has, one
    /// the node carries; nor one that is not plain.
    #[test]
    fn a_projects_mcp_server_never_takes_a_name_the_run_has() {
        let server = |name: &str, projects: Vec<ProjectId>| pill_proto::McpServer { name: name.into(), target: format!("{}-mcp", name.to_ascii_lowercase()), on: true, projects };
        let a = || vec![project(PRJ_A)];
        let settings = Settings {
            mcp_servers: vec![
                server("github", Vec::new()),
                server("GitHub", a()),
                server("Pill", a()),
                server("zeron", a()),
                server("carried", a()),
                server("a.b", a()),
                server("tracker", a()),
                server("tracker_2-x", a()),
            ],
            ..Default::default()
        };
        let names = |taken: &[&str]| -> Vec<String> {
            project_tool_servers(&settings, Some(&project(PRJ_A)), &taken.iter().map(|name| (*name).to_owned()).collect()).into_iter().map(|server| server.name).collect()
        };
        assert_eq!(names(&["Carried"]), ["tracker", "tracker_2-x"]);
        assert_eq!(names(&["pill", "tracker"]), ["carried", "tracker_2-x"]);
        assert!(project_tool_servers(&settings, Some(&project(PRJ_B)), &BTreeSet::new()).is_empty());
        assert!(project_tool_servers(&settings, None, &BTreeSet::new()).is_empty());
    }

    /// Claude Code is given each server of every thread's once: never one of
    /// the run's own names or computer use's, in any case or spelling it
    /// would read as one, nor two that differ in case alone. A name with
    /// spaces is given as it is.
    #[test]
    fn a_nodes_own_mcp_server_never_takes_a_name_claude_code_has() {
        let server = |name: &str, target: &str| pill_proto::McpServer { name: name.into(), target: target.into(), on: true, projects: Vec::new() };
        let settings = Settings {
            mcp_servers: ["docs", "Docs", "PILL", "Zeron", "pill cua", "Pill.Cua-2", "Carried", "My Docs", "my.docs", "", "off"].map(|name| server(name, "first")).into(),
            ..Default::default()
        };
        let names = |taken: &[&str]| -> Vec<String> { global_tool_servers(&settings, &taken.iter().map(|name| (*name).to_owned()).collect()).into_iter().map(|server| server.name).collect() };
        assert_eq!(names(&["carried", "OFF"]), ["docs", "My Docs"]);
        assert_eq!(names(&[]), ["docs", "Carried", "My Docs", "off"]);
    }

    /// A project's MCP server reached at an address is given to its run as
    /// this node's own `mcp-http` bridge to it; one every thread has stays
    /// an address in the harness's shared file. A bad address is left out.
    #[test]
    fn a_projects_mcp_server_at_an_address_is_given_through_the_bridge() {
        let server = |name: &str, target: &str, projects: Vec<ProjectId>| pill_proto::McpServer { name: name.into(), target: target.into(), on: true, projects };
        let settings = Settings {
            mcp_servers: vec![
                server("docs", "https://docs.example/mcp", Vec::new()),
                server("tracker", " http://127.0.0.1:18776/mcp ", vec![project(PRJ_A)]),
                server("upper", "HTTPS://mcp.example/u", vec![project(PRJ_A)]),
                server("Docs", "http://127.0.0.1:1/other", vec![project(PRJ_A)]),
                server("hostless", "http:///mcp", vec![project(PRJ_A)]),
                server("local", "local-mcp --stdio", vec![project(PRJ_A)]),
            ],
            harnesses: vec![harness_h()],
            ..Default::default()
        };
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        type Given = (String, String, Vec<String>, BTreeMap<String, String>);
        let run: Vec<Given> = project_tool_servers(&settings, Some(&project(PRJ_A)), &BTreeSet::new())
            .into_iter()
            .map(|server| (server.name, server.command, server.args, server.env))
            .collect();
        let url = |at: &str| BTreeMap::from([(crate::mcp_http::URL_VAR.to_owned(), at.to_owned())]);
        // The address rides the bridge's environment, never its arguments:
        // it may hold a key, and `ps` shows every process's arguments.
        assert_eq!(
            run,
            [
                ("tracker".to_owned(), exe.clone(), vec!["mcp-http".to_owned()], url("http://127.0.0.1:18776/mcp")),
                ("upper".to_owned(), exe, vec!["mcp-http".to_owned()], url("HTTPS://mcp.example/u")),
                ("local".to_owned(), "local-mcp".to_owned(), vec!["--stdio".to_owned()], BTreeMap::new()),
            ]
        );
        assert!(run.iter().all(|(_, _, args, _)| !args.iter().any(|arg| arg.contains("://"))), "{run:?}");
        assert!(project_tool_servers(&settings, Some(&project(PRJ_B)), &BTreeSet::new()).is_empty());

        // Every thread's, to a harness given them with each run: the address
        // itself to one that speaks HTTP, through the bridge to one that
        // does not, and a bad one left out.
        let with_bad = Settings { mcp_servers: settings.mcp_servers.iter().cloned().chain([server("bad", "http:///mcp", Vec::new()), server("gh", "gh-mcp --stdio", Vec::new())]).collect(), ..settings.clone() };
        type Every = (String, String, Vec<String>, Option<String>, BTreeMap<String, String>);
        let every = |harness: &str| -> Vec<Every> {
            every_threads_servers(&with_bad, harness, &BTreeSet::new()).into_iter().map(|server| (server.name, server.command, server.args, server.url, server.env)).collect()
        };
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            every("muse"),
            [
                ("docs".to_owned(), exe, vec!["mcp-http".to_owned()], None, url("https://docs.example/mcp")),
                ("gh".to_owned(), "gh-mcp".to_owned(), vec!["--stdio".to_owned()], None, BTreeMap::new()),
            ]
        );
        assert_eq!(every("claude-code")[0], ("docs".to_owned(), String::new(), vec![], Some("https://docs.example/mcp".to_owned()), BTreeMap::new()));

        // Every thread's: the address itself, in the harness's shared file.
        let dir = scratch("bridged");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        legacy_apply(&settings, &harness_h(), &[], &paths, true);
        let written: Value = serde_json::from_str(&std::fs::read_to_string(paths.harness_home("h").unwrap().join("mcp.json")).unwrap()).unwrap();
        assert_eq!(written["mcpServers"], json!({"docs": {"url": "https://docs.example/mcp"}}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An MCP server reached at an address with a user name, token or
    /// password in it (kept by a hub from before they were refused), or one
    /// the hub cut from such an address (`***`), is refused, saying so with
    /// the user part cut: never written into a harness's file (one the node
    /// wrote there before is taken out), never in the `{mcp_servers}` a
    /// harness's settings are filled with, never handed to the bridge. A
    /// clean address, a key in its query, and a command line, whatever its
    /// words, are given as before.
    #[test]
    fn an_mcp_address_with_a_user_name_or_password_is_never_given() {
        let credentialed = [
            ("https://user:mcp-tok-a@docs.example/mcp", "mcp-tok-a"),
            ("HTTP://mcp-tok-b@127.0.0.1:8080/mcp", "mcp-tok-b"),
            ("  https:///user:mcp-tok-c@docs.example/mcp  ", "mcp-tok-c"),
            ("https://us%65r:mcp%40tok-d@docs.example/mcp", "mcp%40tok-d"),
            ("https://***@docs.example/mcp", "***"),
            // As a URL parser reads them: `\` for `/`, a tab or a line
            // break dropped, no slash at all.
            ("https://\\/user:mcp-tok-e@docs.example/mcp", "mcp-tok-e"),
            ("https:///\\/user:mcp-tok-f@docs.example/mcp", "mcp-tok-f"),
            ("https://\t/user:mcp-tok-g@docs.example/mcp", "mcp-tok-g"),
            ("https://\n/user:mcp-tok-h@docs.example/mcp", "mcp-tok-h"),
            ("https:user:mcp-tok-i@docs.example/mcp", "mcp-tok-i"),
            ("https://\\/***@docs.example/mcp", "***"),
        ];
        for (target, secret) in credentialed {
            let why = parse_target(target).unwrap_err();
            assert!(why.contains("user name, token or password") && why.contains("***@"), "{target}: {why}");
            if secret != "***" {
                assert!(!why.contains(secret), "{target}: {why}");
            }
        }
        for (target, kept) in [
            ("https://docs.example/mcp?key=abc", Target::Address("https://docs.example/mcp?key=abc".into())),
            ("https://docs.example/@scope/mcp", Target::Address("https://docs.example/@scope/mcp".into())),
            (
                "pg-mcp postgresql://user:pass@localhost/db",
                Target::Command { command: "pg-mcp".into(), args: vec!["postgresql://user:pass@localhost/db".into()] },
            ),
        ] {
            assert_eq!(parse_target(target).unwrap(), kept, "{target}");
        }

        let server = |name: &str, target: &str, projects: Vec<ProjectId>| pill_proto::McpServer { name: name.into(), target: target.into(), on: true, projects };
        let dir = scratch("mcp-userinfo");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let file = paths.harness_home("h").unwrap().join("mcp.json");
        // A node wrote `docs` before; an older one wrote it with the secret.
        let clean = Settings { mcp_servers: vec![server("docs", "https://docs.example/mcp", Vec::new())], harnesses: vec![harness_h()], ..Default::default() };
        apply(&clean, &harness_h(), &[], &paths, true);
        for (target, secret) in credentialed {
            let quoted = serde_json::to_string(target.trim()).unwrap();
            let text = std::fs::read_to_string(&file).unwrap().replace("\"https://docs.example/mcp\"", &quoted);
            std::fs::write(&file, &text).unwrap();
            if secret != "***" {
                assert!(std::fs::read_to_string(&file).unwrap().contains(secret));
            }
            let settings = Settings {
                mcp_servers: vec![
                    server("docs", target, Vec::new()),
                    server("other", "https://other.example/mcp", Vec::new()),
                    server("tracker", target, vec![project(PRJ_A)]),
                    server("local", "local-mcp --stdio", vec![project(PRJ_A)]),
                ],
                harnesses: vec![harness_h()],
                ..Default::default()
            };
            apply(&settings, &harness_h(), &[], &paths, true);
            let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            assert_eq!(written["mcpServers"], json!({"other": {"url": "https://other.example/mcp"}}), "{target}");
            assert_eq!(crate::settings::mcp_servers(&settings), json!({"other": {"type": "http", "url": "https://other.example/mcp"}}), "{target}");
            let run: Vec<String> = project_tool_servers(&settings, Some(&project(PRJ_A)), &BTreeSet::new()).into_iter().map(|server| server.name).collect();
            assert_eq!(run, ["local"], "{target}");
            // Put back for the next: `docs` is the node's again.
            apply(&clean, &harness_h(), &[], &paths, true);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The refusal for an address only the `url` crate's reading finds a
    /// user part in is said from what it read: its scheme and host, never
    /// the user part, the path or the query as written.
    #[test]
    fn a_refusal_from_the_url_parsers_reading_names_no_secret() {
        let url = reqwest::Url::parse("https://us-sec-1:pw-sec-2@mcp.example:8443/p-sec-3?key=q-sec-4#f-sec-5").unwrap();
        let said = said_without_userinfo(&url);
        assert_eq!(said, "https://***@mcp.example");
        let why = signs_in(&said);
        assert!(why.contains("user name, token or password") && why.contains("https://***@mcp.example"), "{why}");
        assert!(!why.contains("sec-"), "{why}");
        let ip = reqwest::Url::parse("HTTP://tok-sec@127.0.0.1:9/mcp").unwrap();
        assert_eq!(said_without_userinfo(&ip), "http://***@127.0.0.1");
    }

    /// What a URL parser does with an address [`userinfo::mcp_address_has_userinfo`]
    /// passes: it never reads a user name or a password in it. Checked
    /// against the `url` crate's own reading of each spelling (Codex's and
    /// the node's bridge's).
    #[test]
    fn an_mcp_address_a_url_parser_reads_a_user_part_in_is_found() {
        let hosts = ["mcp.example", "127.0.0.1:8080"];
        let leads = ["", " ", "\t", "\u{1}"];
        let schemes = ["http", "https", "HTTPS", "ht\ttps"];
        let gaps = ["", "/", "//", "///", "\\", "\\/", "/\\", "//\\/", "/\t/", "\n//"];
        let users = ["", "u", "u:tok", ":tok", "u:t\tok", "u:p@ss"];
        for lead in leads {
            for scheme in schemes {
                for gap in gaps {
                    for user in users {
                        for host in hosts {
                            let at = if user.is_empty() { "" } else { "@" };
                            let target = format!("{lead}{scheme}:{gap}{user}{at}{host}/mcp?k=1#f@g");
                            let Ok(url) = reqwest::Url::parse(&target) else { continue };
                            let signs_in = !url.username().is_empty() || url.password().is_some();
                            if signs_in {
                                assert!(userinfo::mcp_address_has_userinfo(&target), "{target:?}");
                                assert!(parse_target(&target).is_err(), "{target:?}");
                                let cut = userinfo::redact_mcp_target(&target);
                                assert!(userinfo::mcp_address_has_userinfo(&cut), "{target:?} -> {cut:?}: still reads as cut");
                                assert_eq!(userinfo::redact_mcp_target(&cut), cut, "{target:?}: cut once");
                                let cut_url = reqwest::Url::parse(&cut).unwrap_or_else(|_| panic!("{target:?} -> {cut:?}"));
                                assert!(!cut_url.password().is_some_and(|p| p.contains("tok") || p.contains("ss")), "{target:?} -> {cut:?}");
                                assert!(!cut.contains("tok"), "{target:?} -> {cut:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    fn harness_ag() -> HarnessSettings {
        HarnessSettings {
            harness: "antigravity".into(),
            tools: Some(pill_proto::wire::HarnessTools { skills: Some(AG_SKILLS.into()), project_skills: None, mcp: None }),
            ..HarnessSettings::default()
        }
    }

    const AG_SKILLS: &str = "{home}/.gemini/config/skills";

    fn global_skill(name: &str, from: &str) -> Settings {
        Settings { skills: vec![NodeSkill { name: name.into(), from: from.into(), on: true, projects: Vec::new() }], ..Default::default() }
    }

    /// Every path under `at`, relative, with whether it is a link.
    fn tree(at: &Path) -> BTreeMap<String, bool> {
        let mut out = BTreeMap::new();
        let mut stack = vec![at.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().map(Result::unwrap) {
                let path = entry.path();
                let meta = path.symlink_metadata().unwrap();
                out.insert(path.strip_prefix(at).unwrap().to_string_lossy().into_owned(), meta.is_symlink());
                if meta.is_dir() {
                    stack.push(path);
                }
            }
        }
        out
    }

    /// B55: Antigravity resolves links before it checks a path against the
    /// folders it may read, so its skills are real copies inside its home:
    /// nothing in them leads out, and a link inside the skill that leads
    /// out of it is never copied.
    #[cfg(unix)]
    #[test]
    fn antigravity_is_given_real_copies_of_its_skills_inside_its_home() {
        let dir = scratch("ag-copy");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        std::fs::create_dir_all(source.join("ref/deep")).unwrap();
        std::fs::write(source.join("ref/a.md"), "a").unwrap();
        std::fs::write(source.join("ref/deep/b.sh"), "#!/bin/sh\n").unwrap();
        std::fs::create_dir_all(source.join(".git")).unwrap();
        std::fs::write(source.join(".git/HEAD"), "ref").unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "theirs").unwrap();
        // Links inside the skill: one to a file in it, one to a folder in
        // it; out of it to a file, to a folder, back up, and to nowhere.
        std::os::unix::fs::symlink("SKILL.md", source.join("alias.md")).unwrap();
        std::os::unix::fs::symlink("ref/deep", source.join("deep-alias")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), source.join("secret.txt")).unwrap();
        std::os::unix::fs::symlink("../../../outside", source.join("ref/out")).unwrap();
        assert!(source.join("ref/out").is_dir(), "the link out really leads to a folder");
        std::os::unix::fs::symlink("..", source.join("ref/up")).unwrap();
        std::os::unix::fs::symlink("nowhere", source.join("dangling")).unwrap();

        legacy_apply(&global_skill("kit", &source.to_string_lossy()), &harness_ag(), &[], &paths, true);
        let folder = paths.write_target("antigravity", AG_SKILLS).unwrap();
        let at = folder.join("kit");
        assert!(at.is_dir() && !at.is_symlink(), "a real folder, not a link");
        let real_folder = std::fs::canonicalize(&folder).unwrap();
        let got = tree(&at);
        assert_eq!(
            got.keys().map(String::as_str).collect::<Vec<_>>(),
            [COPIED_MARK, "SKILL.md", "alias.md", "deep-alias", "deep-alias/b.sh", "ref", "ref/a.md", "ref/deep", "ref/deep/b.sh"],
            "only what is inside the skill"
        );
        for (path, link) in &got {
            assert!(!link, "{path} is not a link");
            assert!(std::fs::canonicalize(at.join(path)).unwrap().starts_with(&real_folder), "{path} really is in the skills folder");
        }
        assert_eq!(std::fs::read_to_string(at.join("alias.md")).unwrap(), std::fs::read_to_string(source.join("SKILL.md")).unwrap());
        assert_eq!(std::fs::read_to_string(at.join("ref/a.md")).unwrap(), "a");
        assert!(!dir.join("data").join("homes").join("antigravity").join(".gemini/config/skills/kit/secret.txt").exists());
        let record = read_record(&paths.data);
        assert_eq!(record.written.get(&format!("skills:{}", folder.display())), Some(&BTreeSet::from(["kit".to_owned()])));
        // The node's entry of `skills/` is still a link: only the harness's
        // folder holds a copy. Another harness is still given a link.
        assert!(paths.data.join(SKILLS).join("kit").is_symlink());
        legacy_apply(&global_skill("kit", &source.to_string_lossy()), &harness_h(), &[], &paths, true);
        assert!(paths.harness_home("h").unwrap().join("skills/kit").is_symlink());
        assert_eq!(std::fs::read_to_string(outside.join("secret.txt")).unwrap(), "theirs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link the node made in Antigravity's folder before is copied in its
    /// place, with or without the record of it; one the node did not make,
    /// and a folder without the node's mark, are left alone.
    #[cfg(unix)]
    #[test]
    fn antigravitys_old_skill_links_become_copies() {
        let dir = scratch("ag-migrate");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let src = dir.join("src");
        let (kit, lost, theirs, own) = (skill_folder(&src, "kit"), skill_folder(&src, "lost"), skill_folder(&src, "theirs"), skill_folder(&src, "own"));
        let settings = Settings {
            skills: [("kit", &kit), ("lost", &lost), ("theirs", &theirs), ("own", &own)]
                .into_iter()
                .map(|(name, from)| NodeSkill { name: name.into(), from: from.clone(), on: true, projects: Vec::new() })
                .collect(),
            ..Default::default()
        };
        let folder = paths.write_target("antigravity", AG_SKILLS).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let entry = |name: &str| paths.data.join(SKILLS).join(name);
        let mut record = Record::default();
        // What the node left before: a link to its entry, in the record
        // (kit) or with the record lost (lost).
        for name in ["kit", "lost"] {
            let _ = source_of(&settings.skills.iter().find(|skill| skill.name == name).unwrap().clone(), &paths, &mut record);
            std::os::unix::fs::symlink(entry(name), folder.join(name)).unwrap();
        }
        record.written.insert(format!("skills:{}", folder.display()), BTreeSet::from(["kit".to_owned()]));
        // The member's own: a link elsewhere, and a folder.
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.join("theirs")).unwrap();
        std::fs::create_dir_all(folder.join("own")).unwrap();
        std::fs::write(folder.join("own/mine.md"), "mine").unwrap();

        put_skills(&settings.skills, "antigravity", AG_SKILLS, &paths, &mut record, true).unwrap();
        for name in ["kit", "lost"] {
            let at = folder.join(name);
            assert!(!at.is_symlink() && copied_here(&at), "{name}: copied in place of the link");
            assert!(at.join("SKILL.md").symlink_metadata().unwrap().is_file(), "{name}");
        }
        assert_eq!(std::fs::read_link(folder.join("theirs")).unwrap(), elsewhere, "the member's link is left alone");
        assert!(!copied_here(&folder.join("own")) && !folder.join("own/SKILL.md").exists(), "the member's folder is left alone");
        assert_eq!(std::fs::read_to_string(folder.join("own/mine.md")).unwrap(), "mine");
        assert_eq!(record.written.get(&format!("skills:{}", folder.display())), Some(&BTreeSet::from(["kit".to_owned(), "lost".to_owned()])));
        // A copy whose record is lost is still the node's to update.
        record.written.clear();
        std::fs::write(PathBuf::from(&kit).join("new.md"), "new").unwrap();
        put_skills(&settings.skills, "antigravity", AG_SKILLS, &paths, &mut record, true).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("kit/new.md")).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every path under `at` (and `at` itself, as ""), relative, with its
    /// inode and its times modified and changed: any write there, a file
    /// made beside one and moved onto it or a time set, changes it.
    #[cfg(unix)]
    fn written(at: &Path) -> BTreeMap<String, (u64, i64, i64, i64, i64)> {
        use std::os::unix::fs::MetadataExt;
        let mut out = BTreeMap::new();
        let mut stack = vec![at.to_path_buf()];
        while let Some(path) = stack.pop() {
            let meta = path.symlink_metadata().unwrap();
            out.insert(path.strip_prefix(at).unwrap().to_string_lossy().into_owned(), (meta.ino(), meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec()));
            if meta.is_dir() {
                stack.extend(std::fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
            }
        }
        out
    }

    #[cfg(unix)]
    fn left_out_warned() -> usize {
        LEFT_OUT_WARNED.with(std::cell::Cell::get)
    }

    /// B91: Antigravity's skills are synced before each of its turns. A
    /// copy already what its skill is is never written again (not a file,
    /// not its mark's time) and its links left out are never warned of
    /// again: on every turn, and on the node's first after a restart.
    #[cfg(unix)]
    #[test]
    fn an_unchanged_copy_is_never_written_or_warned_of_again() {
        let dir = scratch("ag-unchanged");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        std::fs::create_dir_all(source.join("ref")).unwrap();
        std::fs::write(source.join("ref/a.md"), "a").unwrap();
        std::fs::create_dir_all(dir.join("outside")).unwrap();
        std::os::unix::fs::symlink(dir.join("outside"), source.join("out")).unwrap();
        std::os::unix::fs::symlink(source.join("nothing"), source.join("nowhere")).unwrap();
        let settings = global_skill("kit", &source.to_string_lossy());
        let before = left_out_warned();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        let at = paths.write_target("antigravity", AG_SKILLS).unwrap().join("kit");
        assert_eq!(tree(&at).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "ref", "ref/a.md"]);
        assert_eq!(left_out_warned(), before + 1, "the links left out are warned of");
        let (copy, record) = (written(&at), written(&paths.data.join(RECORD)));

        for _ in 0..3 {
            later();
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_eq!(written(&at), copy, "nothing in the copy written again, its mark's time neither");
            assert_eq!(written(&paths.data.join(RECORD)), record, "nor the record");
        }
        assert_eq!(left_out_warned(), before + 1, "never warned of again");

        // The node started again: nothing it warned of is remembered, and
        // the copy on disk is still what the skill is.
        let ours = [dir.to_string_lossy().into_owned(), std::fs::canonicalize(&dir).unwrap().to_string_lossy().into_owned()];
        WARNED.lock().unwrap().retain(|about, _| !ours.iter().any(|ours| about.contains(ours.as_str())));
        later();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(written(&at), copy, "nothing written after a restart");
        assert_eq!(left_out_warned(), before + 1, "nor warned of");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91: a skill changed where it is (a file changed, added or taken
    /// away, a link in it led elsewhere, a new link left out) is copied
    /// again, and what is newly left out warned of once; a copy that lost
    /// a file, or holds one the skill has not, is brought back to it.
    #[cfg(unix)]
    #[test]
    fn a_changed_skill_or_copy_is_copied_again() {
        let dir = scratch("ag-changed");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        std::fs::write(source.join("a.md"), "a").unwrap();
        std::fs::write(source.join("b.md"), "b").unwrap();
        std::fs::write(source.join("gone.md"), "gone").unwrap();
        std::os::unix::fs::symlink("a.md", source.join("pick.md")).unwrap();
        let settings = global_skill("kit", &source.to_string_lossy());
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        let at = paths.write_target("antigravity", AG_SKILLS).unwrap().join("kit");
        let said = |name: &str| std::fs::read_to_string(at.join(name)).unwrap();
        assert_eq!(said("pick.md"), "a");
        let before = left_out_warned();
        let sync = || {
            later();
            let was = written(&at);
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_ne!(written(&at), was, "copied again");
            // And then left as it is.
            let now = written(&at);
            later();
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_eq!(written(&at), now, "then left as it is");
        };

        std::fs::write(source.join("a.md"), "a, edited").unwrap();
        sync();
        assert_eq!((said("a.md").as_str(), said("pick.md").as_str()), ("a, edited", "a, edited"));
        std::fs::write(source.join("new.md"), "new").unwrap();
        std::fs::remove_file(source.join("gone.md")).unwrap();
        sync();
        assert_eq!(tree(&at).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "a.md", "b.md", "new.md", "pick.md"]);
        std::fs::remove_file(source.join("pick.md")).unwrap();
        std::os::unix::fs::symlink("b.md", source.join("pick.md")).unwrap();
        sync();
        assert_eq!(said("pick.md"), "b", "a link led elsewhere");
        assert_eq!(left_out_warned(), before, "nothing left out yet");
        // A link newly left out: nothing to copy, but warned of once.
        std::os::unix::fs::symlink(dir.join("src"), source.join("up")).unwrap();
        let was = written(&at);
        later();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(written(&at), was, "the copy is still what the skill is");
        assert_eq!(left_out_warned(), before + 1, "a link newly left out: warned of once");
        later();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(left_out_warned(), before + 1, "not again");
        assert!(!at.join("up").exists());

        // The copy lost a file, or holds a folder the skill has not.
        std::fs::remove_file(at.join("b.md")).unwrap();
        sync();
        assert_eq!(said("b.md"), "b");
        std::fs::create_dir_all(at.join("stray")).unwrap();
        sync();
        assert!(!at.join("stray").exists());
        assert_eq!(left_out_warned(), before + 1, "and never again while that holds");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91: a copy the member changed stays theirs while unchanged copies
    /// beside it are left alone, and is warned of once, not on every turn.
    #[cfg(unix)]
    #[test]
    fn a_copy_the_member_changed_stays_theirs_and_is_warned_of_once() {
        let dir = scratch("ag-member-edit");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let src = dir.join("src");
        let (kit, other) = (PathBuf::from(skill_folder(&src, "kit")), PathBuf::from(skill_folder(&src, "other")));
        std::fs::write(kit.join("ref.md"), "one").unwrap();
        let settings = Settings {
            skills: [("kit", &kit), ("other", &other)]
                .into_iter()
                .map(|(name, from)| NodeSkill { name: name.into(), from: from.to_string_lossy().into_owned(), on: true, projects: Vec::new() })
                .collect(),
            ..Default::default()
        };
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        let home = paths.write_target("antigravity", AG_SKILLS).unwrap();
        let (at, beside) = (home.join("kit"), home.join("other"));
        let untouched = written(&beside);
        later();
        std::fs::write(at.join("ref.md"), "mine").unwrap();
        std::fs::write(kit.join("ref.md"), "two").unwrap();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        let theirs = written(&at);
        let about = format!("changed:{}", at.display());
        assert!(WARNED.lock().unwrap().contains_key(&about), "warned of");
        for _ in 0..2 {
            later();
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_eq!(std::fs::read_to_string(at.join("ref.md")).unwrap(), "mine", "never written over");
            assert_eq!(written(&at), theirs, "nothing in it written");
            assert_eq!(written(&beside), untouched, "the copy beside it neither");
            assert!(!warn_anew(&about, String::new()), "already warned of: not again");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn not_ours_warned() -> usize {
        NOT_OURS_WARNED.with(std::cell::Cell::get)
    }

    /// #2314 Minor 2: a skill's place in Antigravity's home taken by
    /// something not the node's (a folder or a link of the member's) is
    /// left alone and warned of once, not on every turn; warned of again
    /// only once it went and came back.
    #[cfg(unix)]
    #[test]
    fn a_skill_not_ours_in_the_home_is_warned_of_once() {
        let dir = scratch("ag-not-ours");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        let settings = global_skill("kit", &source.to_string_lossy());
        let home = paths.write_target("antigravity", AG_SKILLS).unwrap();
        let at = home.join("kit");
        let about = not_ours_key(&at);
        let elsewhere = PathBuf::from(skill_folder(&dir.join("elsewhere"), "kit"));
        std::fs::create_dir_all(&home).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &at).unwrap();
        let before = not_ours_warned();
        for _ in 0..3 {
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_eq!(std::fs::read_link(&at).unwrap(), elsewhere, "the member's link left alone");
        }
        assert_eq!(not_ours_warned(), before + 1, "a link not the node's: warned of once");
        assert!(WARNED.lock().unwrap().contains_key(&about));

        // The member's own folder in its place: still not ours, not again.
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("SKILL.md"), "mine").unwrap();
        for _ in 0..3 {
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
            assert_eq!(std::fs::read_to_string(at.join("SKILL.md")).unwrap(), "mine", "the member's folder left alone");
        }
        assert_eq!(not_ours_warned(), before + 1, "still not ours: not warned of again");

        // Gone: the node copies its skill there, and what was warned of is over.
        std::fs::remove_dir_all(&at).unwrap();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert!(at.join(COPIED_MARK).is_file(), "the node's copy");
        assert!(!WARNED.lock().unwrap().contains_key(&about), "over");
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(not_ours_warned(), before + 1);

        // The member's again: warned of again, once.
        std::fs::remove_dir_all(&at).unwrap();
        std::fs::create_dir_all(&at).unwrap();
        for _ in 0..3 {
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        }
        assert_eq!(not_ours_warned(), before + 2, "came back: warned of again, once");
        assert!(!at.join(COPIED_MARK).exists(), "never written in");
        WARNED.lock().unwrap().remove(&about);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #2314 Minor 1: a folder of the plan only matched (a skill's own
    /// `__pycache__`) that cannot be looked through no longer ends the
    /// look: a folder still to be looked through for a change is, and an
    /// edit of the member's there is found (the copy is theirs, never
    /// written over). Two folders alike, `p/` and `q/`, each with its own
    /// `__pycache__`: whichever the file system lists first, its
    /// `__pycache__` is reached while the other folder is still to be
    /// looked at, so the look is the same on every file system (#2876
    /// Minor 1).
    #[cfg(unix)]
    #[test]
    fn a_folder_only_matched_that_cannot_be_opened_never_hides_a_change() {
        let dir = scratch("look-only-matched");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        for folder in ["p", "q"] {
            std::fs::create_dir_all(source.join(folder).join("__pycache__")).unwrap();
            std::fs::write(source.join(folder).join("__pycache__/m.cpython-312.pyc"), "pyc").unwrap();
            std::fs::write(source.join(folder).join("a.md"), "a").unwrap();
        }
        legacy_apply(&global_skill("kit", &source.to_string_lossy()), &harness_ag(), &[], &paths, true);
        let at = paths.write_target("antigravity", AG_SKILLS).unwrap().join("kit");
        for folder in ["p", "q"] {
            assert!(at.join(folder).join("__pycache__").is_dir() && at.join(folder).join("a.md").is_file(), "copied");
        }

        let copy = at::open_path(&at).unwrap();
        let mark = read_mark(&copy).unwrap();
        assert!(mark.synced.is_some(), "a mark keeping when it was written");
        let plan = plan_copy(&pinned(&source)).unwrap();
        // Before the look: as the copy was written, it matches the plan.
        assert_eq!(look_at_copy(&copy, &mark, Some(&plan)), Look::Matches);
        later();
        // Reached first, with one of the two looked through and the other
        // still to be: both `__pycache__`s moved out of the copy (nothing
        // left in their place: a link there would be a change of its own),
        // and the member's edit written in both.
        let (copied, aside) = (at.clone(), dir.clone());
        let swapped = at_race("look: a folder only matched", move || {
            for folder in ["p", "q"] {
                std::fs::rename(copied.join(folder).join("__pycache__"), aside.join(format!("{folder}-pycache"))).unwrap();
                std::fs::write(copied.join(folder).join("a.md"), "b").unwrap();
            }
        });
        let look = look_at_copy(&copy, &mark, Some(&plan));
        no_race();
        assert!(swapped.get(), "a folder only matched reached");
        assert!(!at.join("p/__pycache__").exists() && !at.join("q/__pycache__").exists(), "could not be opened");
        assert_eq!(look, Look::Changed, "the member's edit in the folder still to be looked at found");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91: a skill given again after it was taken away is copied again, one
    /// no longer given taken away, and the copies of the rest left as they
    /// are.
    #[cfg(unix)]
    #[test]
    fn skills_given_and_taken_away_are_copied_and_removed() {
        let dir = scratch("ag-wanted");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let src = dir.join("src");
        let (kit, other) = (PathBuf::from(skill_folder(&src, "kit")), PathBuf::from(skill_folder(&src, "other")));
        let skill = |name: &str, from: &Path| NodeSkill { name: name.into(), from: from.to_string_lossy().into_owned(), on: true, projects: Vec::new() };
        let both = Settings { skills: vec![skill("kit", &kit), skill("other", &other)], ..Default::default() };
        let one = Settings { skills: vec![skill("kit", &kit)], ..Default::default() };
        let home = paths.write_target("antigravity", AG_SKILLS).unwrap();
        let key = format!("skills:{}", home.display());
        let names = |paths: &Paths| read_record(&paths.data).written.get(&key).cloned().unwrap_or_default();

        legacy_apply(&both, &harness_ag(), &[], &paths, true);
        assert!(copied_here(&home.join("kit")) && copied_here(&home.join("other")));
        assert_eq!(names(&paths), BTreeSet::from(["kit".to_owned(), "other".to_owned()]));
        let kept = written(&home.join("kit"));

        later();
        legacy_apply(&one, &harness_ag(), &[], &paths, true);
        assert!(home.join("other").symlink_metadata().is_err(), "no longer given: taken away");
        assert_eq!(names(&paths), BTreeSet::from(["kit".to_owned()]));
        assert_eq!(written(&home.join("kit")), kept, "the other copy left as it is");

        later();
        legacy_apply(&both, &harness_ag(), &[], &paths, true);
        assert!(copied_here(&home.join("other")), "given again: copied again");
        assert_eq!(names(&paths), BTreeSet::from(["kit".to_owned(), "other".to_owned()]));
        assert_eq!(written(&home.join("kit")), kept, "still left as it is");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy is kept up to date before each run: what did not change is not
    /// written again, what changed is, and what the skill (or the node) has
    /// no more is taken away.
    #[cfg(unix)]
    #[test]
    fn antigravitys_skill_copies_are_updated_and_cleaned() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = scratch("ag-sync");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        std::fs::create_dir_all(source.join("old")).unwrap();
        std::fs::write(source.join("old/gone.md"), "gone").unwrap();
        std::fs::write(source.join("a.md"), "one").unwrap();
        std::fs::write(source.join("run.sh"), "#!/bin/sh\n").unwrap();
        let settings = global_skill("kit", &source.to_string_lossy());
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        let at = paths.write_target("antigravity", AG_SKILLS).unwrap().join("kit");
        let ino = |path: &str| at.join(path).symlink_metadata().unwrap().ino();
        let (skill_ino, a_ino) = (ino("SKILL.md"), ino("a.md"));

        // Nothing changed: nothing written again.
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!((ino("SKILL.md"), ino("a.md")), (skill_ino, a_ino), "unchanged files are not written again");

        // Changed, made runnable, taken away, added; and an empty folder left
        // in the copy that the skill never had. (A file written in the copy,
        // or a link put in it, makes it the member's:
        // [`a_copy_changed_where_it_is_becomes_the_members`],
        // [`a_copy_with_a_folder_moved_in_or_a_link_is_the_members`].)
        std::fs::write(source.join("a.md"), "two, longer").unwrap();
        std::fs::set_permissions(source.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(source.join("old")).unwrap();
        std::fs::write(source.join("new.md"), "new").unwrap();
        std::fs::create_dir_all(at.join("stray")).unwrap();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(std::fs::read_to_string(at.join("a.md")).unwrap(), "two, longer");
        assert_eq!(std::fs::metadata(at.join("run.sh")).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(ino("SKILL.md"), skill_ino, "still not written again");
        assert_eq!(tree(&at).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "a.md", "new.md", "run.sh"]);

        // A folder where a file was, and the other way round.
        std::fs::remove_file(source.join("new.md")).unwrap();
        std::fs::create_dir_all(source.join("new.md")).unwrap();
        std::fs::write(source.join("new.md/inner"), "in").unwrap();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(std::fs::read_to_string(at.join("new.md/inner")).unwrap(), "in");
        std::fs::remove_dir_all(source.join("new.md")).unwrap();
        std::fs::write(source.join("new.md"), "file again").unwrap();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(std::fs::read_to_string(at.join("new.md")).unwrap(), "file again");

        // The node has the skill no more: its copy goes, and its entry.
        legacy_apply(&Settings::default(), &harness_ag(), &[], &paths, true);
        assert!(at.symlink_metadata().is_err(), "the copy is taken away");
        assert!(paths.data.join(SKILLS).join("kit").symlink_metadata().is_err(), "copied from no harness: the node's entry goes");
        assert!(source.join("SKILL.md").is_file(), "the skill's own folder is only read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A skill too deep to copy is not copied at all.
    #[test]
    fn a_skill_over_the_bounds_is_never_copied() {
        let dir = scratch("ag-bounds");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "deep"));
        let mut deep = source.clone();
        for _ in 0..=COPY_MAX_DEPTH {
            deep.push("d");
        }
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("x"), "x").unwrap();
        assert!(plan_copy(&pinned(&source)).unwrap_err().contains("deeper"));
        legacy_apply(&global_skill("deep", &source.to_string_lossy()), &harness_ag(), &[], &paths, true);
        let folder = paths.write_target("antigravity", AG_SKILLS).unwrap();
        assert!(folder.join("deep").symlink_metadata().is_err(), "nothing is copied");
        assert!(!read_record(&paths.data).written.contains_key(&format!("skills:{}", folder.display())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Antigravity's copy of `source` as `name`, with `apply`: whether its
    /// folder is there.
    fn copied_as(dir: &Path, name: &str, source: &Path) -> bool {
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        legacy_apply(&global_skill(name, &source.to_string_lossy()), &harness_ag(), &[], &paths, true);
        paths.write_target("antigravity", AG_SKILLS).unwrap().join(name).symlink_metadata().is_ok()
    }

    /// Links between a skill's folders that fan out (each folder reached
    /// two ways from the one above) are counted each way: the plan stops at
    /// the bound, at once, and nothing is copied (B55 Review 1, P1-1).
    #[cfg(unix)]
    #[test]
    fn links_that_fan_out_between_a_skills_folders_are_bounded() {
        let dir = scratch("ag-diamond");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "fan"));
        for level in 0..20 {
            std::fs::create_dir_all(source.join(format!("n{level:02}"))).unwrap();
        }
        for level in 0..19 {
            for way in ["a", "b"] {
                std::os::unix::fs::symlink(format!("../n{:02}", level + 1), source.join(format!("n{level:02}/{way}"))).unwrap();
            }
        }
        let started = Instant::now();
        let refused = plan_copy(&pinned(&source)).unwrap_err();
        assert!(refused.contains("files and folders"), "{refused}");
        assert!(started.elapsed() < Duration::from_secs(5), "refused at once: {:?}", started.elapsed());
        assert!(!copied_as(&dir, "fan", &source), "nothing is copied");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Links left out still cost a look each time a folder is walked: many
    /// links to one folder full of links to nowhere are refused at the bound
    /// on what is looked at, though little would be copied (B55 Review 2,
    /// P1-1R).
    #[cfg(unix)]
    #[test]
    fn links_left_out_are_bounded_too() {
        let dir = scratch("ag-seen");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "seen"));
        std::fs::create_dir_all(source.join("d")).unwrap();
        for n in 0..300 {
            std::os::unix::fs::symlink(format!("nowhere{n}"), source.join(format!("d/l{n}"))).unwrap();
        }
        for n in 0..64 {
            std::os::unix::fs::symlink("d", source.join(format!("r{n}"))).unwrap();
        }
        let mut left_out = LeftOut::default();
        let started = Instant::now();
        let refused = walk_skill(&pinned(&source), &mut left_out).unwrap_err();
        assert!(refused.contains("entries to look at"), "{refused}");
        assert!(started.elapsed() < Duration::from_secs(5), "refused at once: {:?}", started.elapsed());
        assert!(left_out.nowhere <= COPY_MAX_SEEN, "{left_out:?}");
        assert!(!copied_as(&dir, "seen", &source), "nothing is copied");
        // Fewer, and it is copied, the links to nowhere counted, not copied.
        for n in 16..64 {
            std::fs::remove_file(source.join(format!("r{n}"))).unwrap();
        }
        let mut left_out = LeftOut::default();
        let plan = walk_skill(&pinned(&source), &mut left_out).unwrap();
        assert_eq!(plan.pieces.len(), 2 + 16, "SKILL.md, d and its 16 ways in");
        assert_eq!(left_out, LeftOut { nowhere: 17 * 300, ..LeftOut::default() });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Too many files, or too many bytes, and nothing is copied.
    #[test]
    fn a_skill_with_too_many_files_or_bytes_is_never_copied() {
        let dir = scratch("ag-many");
        let many = PathBuf::from(skill_folder(&dir.join("src"), "many"));
        for n in 0..COPY_MAX_ENTRIES {
            std::fs::write(many.join(format!("f{n}")), "").unwrap();
        }
        assert!(plan_copy(&pinned(&many)).unwrap_err().contains("files and folders"));
        assert!(!copied_as(&dir, "many", &many));
        // One file fewer (SKILL.md is the other) fits.
        std::fs::remove_file(many.join("f0")).unwrap();
        assert_eq!(plan_copy(&pinned(&many)).unwrap().pieces.len(), COPY_MAX_ENTRIES);

        let big = PathBuf::from(skill_folder(&dir.join("src"), "big"));
        // Sparse: its length is over the bound, nothing much on disk.
        std::fs::File::create(big.join("blob")).unwrap().set_len(COPY_MAX_BYTES + 1).unwrap();
        assert!(plan_copy(&pinned(&big)).unwrap_err().contains("bytes"));
        assert!(!copied_as(&dir, "big", &big));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Set-id bits are never carried into the copy; a FIFO is left out (and
    /// never waited on).
    #[cfg(unix)]
    #[test]
    fn set_id_bits_and_fifos_are_not_copied() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("ag-modes");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "modes"));
        std::fs::write(source.join("tool"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(source.join("tool"), std::fs::Permissions::from_mode(0o4755)).unwrap();
        let fifo = std::ffi::CString::new(source.join("pipe").to_string_lossy().into_owned()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
        assert!(copied_as(&dir, "modes", &source));
        let at = Paths::with_home(&dir.join("data"), dir.join("home")).write_target("antigravity", AG_SKILLS).unwrap().join("modes");
        assert_eq!(std::fs::metadata(at.join("tool")).unwrap().permissions().mode() & 0o7777, 0o755, "set-id dropped, the rest kept");
        assert!(at.join("pipe").symlink_metadata().is_err(), "a FIFO is not copied");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A skill with a folder that cannot be read is not copied at all.
    #[cfg(unix)]
    #[test]
    fn a_skill_that_cannot_be_read_leaves_nothing_behind() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("ag-unreadable");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "shut"));
        std::fs::create_dir_all(source.join("closed")).unwrap();
        std::fs::write(source.join("closed/x"), "x").unwrap();
        std::fs::set_permissions(source.join("closed"), std::fs::Permissions::from_mode(0o000)).unwrap();
        // Run as root, the folder can be read anyway: nothing to test.
        if std::fs::read_dir(source.join("closed")).is_err() {
            assert!(plan_copy(&pinned(&source)).is_err());
            assert!(!copied_as(&dir, "shut", &source), "nothing is copied");
        }
        std::fs::set_permissions(source.join("closed"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link inside the skill into its `.git` is left out like `.git`
    /// itself (B55 Review 1, M4).
    #[cfg(unix)]
    #[test]
    fn a_link_into_a_skills_git_is_not_copied() {
        let dir = scratch("ag-git-link");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "gitty"));
        std::fs::create_dir_all(source.join(".git")).unwrap();
        std::fs::write(source.join(".git/config"), "[remote]\n").unwrap();
        std::os::unix::fs::symlink(".git", source.join("y")).unwrap();
        std::os::unix::fs::symlink(".git/config", source.join("x")).unwrap();
        let plan = plan_copy(&pinned(&source)).unwrap();
        assert_eq!(plan.pieces.keys().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>(), ["SKILL.md"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link put where the copy goes is never written or cleaned through:
    /// `copy_skill` stops (B55 Review 1, P2-1).
    #[cfg(unix)]
    #[test]
    fn a_copy_is_never_made_through_a_link_in_its_place() {
        let dir = scratch("ag-swap");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        let victim = dir.join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("keep"), "theirs").unwrap();
        let folder = dir.join("skills");
        std::fs::create_dir_all(&folder).unwrap();
        // A link to a folder, with the node's mark in it, even.
        std::fs::write(victim.join(COPIED_MARK), "x").unwrap();
        std::os::unix::fs::symlink(&victim, folder.join("kit")).unwrap();
        let held = at::open_path(&folder).unwrap();
        assert!(copy_skill(&pinned(&source), &source, &held, OsStr::new("kit"), &folder.join("kit")).is_err());
        assert_eq!(std::fs::read_to_string(victim.join("keep")).unwrap(), "theirs");
        assert!(!victim.join("SKILL.md").exists());
        // A folder without the mark is not the node's either.
        std::fs::create_dir_all(folder.join("own")).unwrap();
        std::fs::write(folder.join("own/mine"), "mine").unwrap();
        assert!(copy_skill(&pinned(&source), &source, &held, OsStr::new("own"), &folder.join("own")).is_err());
        assert_eq!(std::fs::read_to_string(folder.join("own/mine")).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_in_the_record_that_is_not_one_folders_is_never_followed() {
        let dir = scratch("traversal");
        let data = dir.join("data");
        let paths = Paths::with_home(&data, dir.join("home"));
        let folder = paths.write_target("h", "{home}/skills").unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        // Beside the harness's folder and the node's skills: what a name with
        // `..` in it would reach.
        let victim = data.join("homes/h/victim");
        std::fs::create_dir_all(data.join("homes/h")).unwrap();
        std::os::unix::fs::symlink(&dir, &victim).unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(outside.join("keep")).unwrap();
        std::fs::write(outside.join("keep/file"), "theirs").unwrap();
        let mut record = Record {
            written: BTreeMap::from([(format!("skills:{}", folder.display()), BTreeSet::from(["../victim".to_owned()]))]),
            skills: BTreeMap::from([("../../outside".to_owned(), "/x".to_owned())]),
            ..Record::default()
        };
        put_skills(&[], "h", "{home}/skills", &paths, &mut record, true).unwrap();
        prune_skills(&Settings::default(), &paths, &mut record);
        assert!(victim.is_symlink(), "a link outside the harness's folder is not taken");
        assert_eq!(std::fs::read_to_string(outside.join("keep/file")).unwrap(), "theirs");
        assert!(record.skills.is_empty(), "the name is dropped from the record");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Antigravity, reading a project's skills from `.agents/skills` in the
    /// working folder (as Codex and Muse do too).
    fn harness_ag_project() -> HarnessSettings {
        HarnessSettings {
            harness: "antigravity".into(),
            tools: Some(pill_proto::wire::HarnessTools { skills: None, project_skills: Some(".agents/skills".into()), mcp: None }),
            ..HarnessSettings::default()
        }
    }

    /// A project's skill for the copy tests: a file in a folder, a link
    /// inside it, and links out of it to a file and to a folder.
    #[cfg(unix)]
    fn project_skill_with_links(src: &Path, outside: &Path, name: &str) -> String {
        let from = skill_folder(src, name);
        let at = Path::new(&from);
        std::fs::create_dir_all(at.join("ref")).unwrap();
        std::fs::write(at.join("ref/a.md"), "a").unwrap();
        std::os::unix::fs::symlink("SKILL.md", at.join("alias.md")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), at.join("secret.txt")).unwrap();
        std::os::unix::fs::symlink(outside, at.join("ref/out")).unwrap();
        from
    }

    /// That `at` is a real folder whose every path is a real file or folder
    /// really inside `folder`: no link in it at all.
    fn really_inside(at: &Path, folder: &Path) -> BTreeMap<String, bool> {
        assert!(at.symlink_metadata().unwrap().is_dir(), "{}: a real folder, not a link", at.display());
        let real_folder = std::fs::canonicalize(folder).unwrap();
        let got = tree(at);
        for (path, link) in &got {
            assert!(!link, "{path} is not a link");
            assert!(std::fs::canonicalize(at.join(path)).unwrap().starts_with(&real_folder), "{path} really is in the working folder");
        }
        got
    }

    /// A harness reading a project's skills from a folder of its own.
    #[cfg(unix)]
    fn harness_c() -> HarnessSettings {
        HarnessSettings {
            harness: "c".into(),
            tools: Some(pill_proto::wire::HarnessTools { skills: None, project_skills: Some(".claude/skills".into()), mcp: None }),
            ..HarnessSettings::default()
        }
    }

    /// B55 follow-up: Antigravity refuses a file that really is outside its
    /// workspace, so a project's own skills are real copies in the thread's
    /// working folder, never links to the node's `skills/`: a link the node
    /// made there before becomes a copy, a link in the skill that leads out
    /// of it is never copied, and a copy is updated and taken away as the
    /// thread's skills change. Another harness reading that same folder
    /// keeps the copies (Review 1, M1); one reading a folder of its own is
    /// given links. A folder the node did not copy is never touched: one
    /// with no mark, a mark of someone else's, or the node's mark of
    /// another of its skills (a member's `cp -R` of a copy, P2-1).
    #[cfg(unix)]
    #[test]
    fn antigravitys_project_skills_are_real_copies_in_the_working_folder() {
        let dir = scratch("ag-project-copy");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (src, outside) = (dir.join("src"), dir.join("outside"));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "theirs").unwrap();
        let review = project_skill_with_links(&src, &outside, "review-kit");
        let scoped = |name: &str, from: String, prj: &str| NodeSkill { name: name.into(), from, on: true, projects: vec![project(prj)] };
        let skills_with = |harnesses: Vec<HarnessSettings>| Settings {
            skills: vec![
                scoped("review-kit", review.clone(), PRJ_A),
                scoped("b-only-kit", skill_folder(&src, "b-only-kit"), PRJ_B),
                scoped("taken-kit", skill_folder(&src, "taken-kit"), PRJ_B),
                scoped("api-review-kit", skill_folder(&src, "api-review-kit"), PRJ_B),
            ],
            harnesses,
            ..Default::default()
        };
        // Before Antigravity is set up on the node, and after.
        let links_only = skills_with(vec![harness_h(), harness_c()]);
        let settings = skills_with(vec![harness_ag_project(), harness_h(), harness_c()]);
        let (ag, shared, other) = (harness_ag_project(), harness_h(), harness_c());
        let folder = thread_folder(&paths, "thr_a");
        let skills = folder.join(".agents/skills");
        let entry = paths.data.join(SKILLS).join("review-kit");
        let put = |settings: &Settings, harness: &HarnessSettings, prj: Option<&str>| {
            put_project_skills(settings, harness, &folder, &["thr_a"], prj.map(project).as_ref(), &paths, None).unwrap()
        };

        // No harness that copies: the node's link, as before B55.
        assert_eq!(put(&links_only, &shared, Some(PRJ_A)), 1);
        assert_eq!(std::fs::read_link(skills.join("review-kit")).unwrap(), entry);

        // Antigravity: the link becomes a copy really inside the folder.
        assert_eq!(put(&settings, &ag, Some(PRJ_A)), 1);
        let copy = skills.join("review-kit");
        let got = really_inside(&copy, &folder);
        assert_eq!(got.keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "alias.md", "ref", "ref/a.md"], "only what is inside the skill");
        assert_eq!(std::fs::read_to_string(copy.join("alias.md")).unwrap(), std::fs::read_to_string(copy.join("SKILL.md")).unwrap());
        assert!(!copy.join("secret.txt").exists() && !copy.join("ref/out").exists(), "links out of the skill are never copied");
        assert_eq!(std::fs::read(copy.join(COPIED_MARK)).unwrap(), mark_body(&entry));
        assert!(entry.is_symlink(), "the node's entry of skills/ is still a link");

        // Again: the same copy; a change in the skill reaches it, and what
        // the skill has no more goes from it.
        assert_eq!(put(&settings, &ag, Some(PRJ_A)), 1);
        std::fs::write(Path::new(&review).join("ref/a.md"), "changed, longer").unwrap();
        std::fs::remove_file(Path::new(&review).join("alias.md")).unwrap();
        assert_eq!(put(&settings, &ag, Some(PRJ_A)), 1);
        assert_eq!(std::fs::read_to_string(copy.join("ref/a.md")).unwrap(), "changed, longer");
        assert_eq!(really_inside(&copy, &folder).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "ref", "ref/a.md"]);

        // Codex in the same folder: still a copy, kept up to date (M1).
        std::fs::write(Path::new(&review).join("SKILL.md"), "---\nname: review-kit\n---\nnewer\n").unwrap();
        assert_eq!(put(&settings, &shared, Some(PRJ_A)), 1);
        really_inside(&copy, &folder);
        assert!(std::fs::read_to_string(copy.join("SKILL.md")).unwrap().ends_with("newer\n"));
        // A harness reading a folder of its own: a link there.
        assert_eq!(put(&settings, &other, Some(PRJ_A)), 1);
        assert_eq!(std::fs::read_link(folder.join(".claude/skills/review-kit")).unwrap(), entry);

        // The member's own beside them: a folder with no mark, folders whose
        // mark names no entry of the node's (one elsewhere, one climbing out
        // of it), a link that is not the node's, and a duplicate of the
        // node's copy, edited, its mark naming the node's `review-kit`.
        let member = |name: &str, mark: Option<String>| {
            std::fs::create_dir_all(skills.join(name)).unwrap();
            std::fs::write(skills.join(name).join("SKILL.md"), "mine").unwrap();
            if let Some(mark) = mark {
                std::fs::write(skills.join(name).join(COPIED_MARK), mark).unwrap();
            }
        };
        member("mine", None);
        member("forged", Some(format!("{}\n", src.join("forged").display())));
        member("climbing", Some(format!("{}/../../src/climbing\n", paths.data.join(SKILLS).display())));
        member("b-only-kit", Some(format!("{}\n", outside.display())));
        std::os::unix::fs::symlink(&outside, skills.join("taken-kit")).unwrap();
        let cp = std::process::Command::new("cp").arg("-R").arg(&copy).arg(skills.join("api-review-kit")).status().unwrap();
        assert!(cp.success());
        assert_eq!(std::fs::read(skills.join("api-review-kit").join(COPIED_MARK)).unwrap(), mark_body(&entry));
        std::fs::write(skills.join("api-review-kit/SKILL.md"), "edited").unwrap();
        let theirs = |names: &[&str]| {
            for name in names {
                let said = if *name == "api-review-kit" { "edited" } else { "mine" };
                assert_eq!(std::fs::read_to_string(skills.join(name).join("SKILL.md")).unwrap(), said, "{name}");
            }
        };

        // The thread moves to B: A's copy goes; B's skills are never
        // written over the member's of the same names (the duplicate
        // included), nor through their link.
        assert_eq!(put(&settings, &ag, Some(PRJ_B)), 0);
        assert_eq!(linked(&folder, ".agents/skills"), ["api-review-kit", "b-only-kit", "climbing", "forged", "mine", "taken-kit"]);
        assert!(folder.join(".claude/skills/review-kit").symlink_metadata().is_err(), "the link in the other harness's folder goes too");
        theirs(&["api-review-kit", "b-only-kit", "climbing", "forged", "mine"]);
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1, "nothing written through the member's link");
        // Theirs of B's names gone (the duplicate stays): B's are copied.
        std::fs::remove_dir_all(skills.join("b-only-kit")).unwrap();
        std::fs::remove_file(skills.join("taken-kit")).unwrap();
        assert_eq!(put(&settings, &ag, Some(PRJ_B)), 2);
        really_inside(&skills.join("b-only-kit"), &folder);
        really_inside(&skills.join("taken-kit"), &folder);

        // A skill taken off: its copy goes; the member's stay.
        let fewer = |settings: &Settings| {
            let mut fewer = settings.clone();
            fewer.skills.retain(|skill| skill.name != "taken-kit");
            fewer
        };
        assert_eq!(put(&fewer(&settings), &ag, Some(PRJ_B)), 1);
        assert_eq!(linked(&folder, ".agents/skills"), ["api-review-kit", "b-only-kit", "climbing", "forged", "mine"]);

        // Where no harness that copies reads the folder any more, the
        // node's copy becomes its link again; and a copy again after.
        assert_eq!(put(&fewer(&links_only), &shared, Some(PRJ_B)), 1);
        assert_eq!(std::fs::read_link(skills.join("b-only-kit")).unwrap(), paths.data.join(SKILLS).join("b-only-kit"));
        assert_eq!(put(&fewer(&settings), &ag, Some(PRJ_B)), 1);
        assert!(copied_here(&skills.join("b-only-kit")));

        // Out of any project: the node's go, from a copy too; nothing else,
        // the duplicate of the node's copy included.
        assert_eq!(put(&fewer(&settings), &ag, None), 0);
        assert_eq!(linked(&folder, ".agents/skills"), ["api-review-kit", "climbing", "forged", "mine"]);
        theirs(&["api-review-kit", "climbing", "forged", "mine"]);
        // Back in A: the node's copy again; the duplicate as it was.
        assert_eq!(put(&settings, &ag, Some(PRJ_A)), 1);
        really_inside(&copy, &folder);
        theirs(&["api-review-kit"]);
        assert_eq!(std::fs::read_to_string(outside.join("secret.txt")).unwrap(), "theirs");

        // A folder on the way that is a link is never copied through.
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let linked_in = thread_folder(&paths, "thr_linked");
        std::os::unix::fs::symlink(&elsewhere, linked_in.join(".agents")).unwrap();
        assert!(put_project_skills(&settings, &ag, &linked_in, &["thr_linked"], Some(&project(PRJ_A)), &paths, None).unwrap_err().contains("is a link"));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a test does at a [`race_point`].
    pub(super) type RaceHook = Box<dyn FnMut(&'static str)>;

    thread_local! {
        /// What a test does at a [`race_point`], on its own thread alone.
        pub(super) static RACE: std::cell::RefCell<Option<RaceHook>> = const { std::cell::RefCell::new(None) };
        /// How many times links left out of a copy were warned of, on this
        /// thread.
        pub(super) static LEFT_OUT_WARNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times a project's skill was warned of ([`warn_project`]),
        /// on this thread.
        pub(super) static PROJECT_WARNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times something in a harness's home that is not the
        /// node's was warned of ([`warn_not_ours`]), on this thread.
        pub(super) static NOT_OURS_WARNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times an MCP server in a harness's file that is not the
        /// node's was warned of ([`warn_servers_not_ours`]), on this thread.
        pub(super) static MCP_NOT_OURS_WARNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times an entry of the node's own `skills/` that is not
        /// the node's was warned of ([`warn_source_not_ours`]), on this
        /// thread.
        pub(super) static SOURCE_NOT_OURS_WARNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times a skill's address with a user name or password in
        /// it was warned of ([`refuse_userinfo`]), on this thread.
        pub(super) static USERINFO_WARNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Do `act` once at the race point `point`, on this thread, as
    /// something else writing in the folder at that moment would. Gives
    /// whether it was done.
    fn at_race(point: &'static str, act: impl FnOnce() + 'static) -> std::rc::Rc<std::cell::Cell<bool>> {
        let done = std::rc::Rc::new(std::cell::Cell::new(false));
        let (mut act, flag) = (Some(act), done.clone());
        RACE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |at| {
                if at == point
                    && let Some(act) = act.take()
                {
                    act();
                    flag.set(true);
                }
            }));
        });
        done
    }

    fn no_race() {
        RACE.with(|hook| hook.borrow_mut().take());
    }

    /// Swap the folder `at` for a link to `to`: what was there is moved
    /// beside it, as `<name>-moved`.
    #[cfg(unix)]
    fn swap_for_link(at: &Path, to: &Path) {
        let moved = at.with_file_name(format!("{}-moved", at.file_name().unwrap().to_string_lossy()));
        std::fs::rename(at, &moved).unwrap();
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    /// A folder outside the working folder, with a folder for each of
    /// `names` in it, marked as the node's copy of it even.
    #[cfg(unix)]
    fn victim(dir: &Path, name: &str, paths: &Paths, names: &[&str]) -> PathBuf {
        let victim = dir.join(name);
        std::fs::create_dir_all(&victim).unwrap();
        for name in names {
            std::fs::create_dir_all(victim.join(name)).unwrap();
            std::fs::write(victim.join(name).join("keep"), "theirs").unwrap();
            std::fs::write(victim.join(name).join(COPIED_MARK), format!("{}\n", paths.data.join(SKILLS).join(name).display())).unwrap();
        }
        victim
    }

    /// Review 1, P1-1: what runs in the working folder (an Isolated VM
    /// mounts it, read and write) may swap a folder there for a link to one
    /// outside it between the node's look and its removal or write. The
    /// node never follows it: nothing outside is taken away or written,
    /// whether the link is put on the way to a copy or a link it takes
    /// away, inside a copy it updates, or in place of the working folder.
    #[cfg(unix)]
    #[test]
    fn a_link_swapped_into_the_working_folder_is_never_followed() {
        let dir = scratch("ag-project-race");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = skill_folder(&dir.join("src"), "review-kit");
        std::fs::create_dir_all(Path::new(&review).join("ref")).unwrap();
        std::fs::write(Path::new(&review).join("ref/a.md"), "a").unwrap();
        let settings = Settings {
            skills: vec![NodeSkill { name: "review-kit".into(), from: review.clone(), on: true, projects: vec![project(PRJ_A)] }],
            harnesses: vec![harness_ag_project(), harness_c()],
            ..Default::default()
        };
        let (ag, other) = (harness_ag_project(), harness_c());
        let folder = thread_folder(&paths, "thr_r");
        let (skills, claude) = (folder.join(".agents/skills"), folder.join(".claude/skills"));
        let put = |harness: &HarnessSettings, at: &Path, prj: Option<&str>| {
            put_project_skills(&settings, harness, at, &["thr_r"], prj.map(project).as_ref(), &paths, None).unwrap()
        };
        let untouched = |victim: &Path, names: &[&str]| {
            for name in names {
                assert_eq!(std::fs::read_to_string(victim.join(name).join("keep")).unwrap(), "theirs", "{name}: nothing outside is taken away");
                assert_eq!(std::fs::read_dir(victim.join(name)).unwrap().count(), 2, "{name}: nor written");
            }
        };

        // A copy no longer given: `.agents/skills` swapped for a link to a
        // folder holding a marked folder of the same name.
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        let outside = victim(&dir, "victim-prune-copy", &paths, &["review-kit"]);
        let fired = at_race("prune: a copy", {
            let (skills, outside) = (skills.clone(), outside.clone());
            move || swap_for_link(&skills, &outside)
        });
        assert_eq!(put(&ag, &folder, None), 0);
        no_race();
        assert!(fired.get());
        untouched(&outside, &["review-kit"]);
        assert!(folder.join(".agents/skills-moved/review-kit").symlink_metadata().is_err(), "the copy really in the folder is taken away");
        std::fs::remove_file(&skills).unwrap();
        std::fs::remove_dir_all(folder.join(".agents/skills-moved")).unwrap();

        // A link no longer given (the race the link prune had before):
        // `.claude/skills` swapped for a link to a folder holding a file of
        // the same name.
        assert_eq!(put(&other, &folder, Some(PRJ_A)), 1);
        assert!(claude.join("review-kit").is_symlink());
        let outside = dir.join("victim-prune-link");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("review-kit"), "theirs").unwrap();
        let fired = at_race("prune: a link", {
            let (claude, outside) = (claude.clone(), outside.clone());
            move || swap_for_link(&claude, &outside)
        });
        assert_eq!(put(&other, &folder, None), 0);
        no_race();
        assert!(fired.get());
        assert_eq!(std::fs::read_to_string(outside.join("review-kit")).unwrap(), "theirs", "nothing outside is taken away");
        assert!(folder.join(".claude/skills-moved/review-kit").symlink_metadata().is_err(), "the link really in the folder is taken away");

        // Antigravity's copy being updated: a folder in it swapped for a
        // link to a folder outside, before the clean-up reads it. The link
        // is taken away itself and the folder made again. (A copy already
        // what the skill is is not written at all: the skill changes first.)
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        let copy = skills.join("review-kit");
        std::fs::write(Path::new(&review).join("ref/a.md"), "b, updated").unwrap();
        let outside = victim(&dir, "victim-clean", &paths, &["junk"]);
        let fired = at_race("copy: marked", {
            let (at, outside) = (copy.join("ref"), outside.clone());
            move || swap_for_link(&at, &outside)
        });
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        no_race();
        assert!(fired.get());
        untouched(&outside, &["junk"]);
        assert_eq!(really_inside(&copy, &folder).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "ref", "ref/a.md"]);

        // Swapped after the clean-up found it a folder of the skill's,
        // before it is opened to be cleaned (Review 2, Minor 2): the copy
        // stops, and the folder outside is never cleaned.
        std::fs::write(Path::new(&review).join("ref/a.md"), "c, updated again").unwrap();
        let outside = victim(&dir, "victim-cleaning", &paths, &["junk"]);
        let fired = at_race("copy: cleaning a folder", {
            let (at, outside) = (copy.join("ref"), outside.clone());
            move || swap_for_link(&at, &outside)
        });
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        no_race();
        assert!(fired.get());
        untouched(&outside, &["junk"]);
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        assert_eq!(really_inside(&copy, &folder).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "ref", "ref/a.md"]);

        // Swapped after the clean-up, once every file is written beside its
        // place, before they are moved into it: the move refuses the link
        // (`Staged::commit`), the copy stops part way, nothing is written
        // outside, and the next run finishes it.
        std::fs::write(Path::new(&review).join("ref/a.md"), "changed, longer").unwrap();
        let outside = victim(&dir, "victim-write", &paths, &[]);
        let fired = at_race("copy: cleaned", {
            let (at, outside) = (copy.join("ref"), outside.clone());
            move || swap_for_link(&at, &outside)
        });
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        no_race();
        assert!(fired.get());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing written outside");
        assert_eq!(put(&ag, &folder, Some(PRJ_A)), 1);
        assert_eq!(std::fs::read_to_string(copy.join("ref/a.md")).unwrap(), "changed, longer");
        assert_eq!(really_inside(&copy, &folder).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "ref", "ref/a.md"]);

        // The working folder itself (a worktree in the thread's folder)
        // swapped for a link after it was found the thread's.
        let tree = folder.join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        let outside = victim(&dir, "victim-folder", &paths, &[]);
        let fired = at_race("folder: found", {
            let (tree, outside) = (tree.clone(), outside.clone());
            move || swap_for_link(&tree, &outside)
        });
        assert_eq!(put(&ag, &tree, Some(PRJ_A)), 0);
        no_race();
        assert!(fired.get());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing written outside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every file under `at` that is not a link, with what it holds.
    #[cfg(unix)]
    fn files_under(at: &Path) -> Vec<(String, Vec<u8>)> {
        tree(at)
            .into_iter()
            .filter(|(path, link)| !link && at.join(path).symlink_metadata().unwrap().is_file())
            .map(|(path, _)| {
                let bytes = std::fs::read(at.join(&path)).unwrap();
                (path, bytes)
            })
            .collect()
    }

    /// Review 2, P1-1b: what runs in the working folder can make git's
    /// exclude file there, or the folder it is in, a link to a file of the
    /// node's, or make it a FIFO. The node never reads what a link leads
    /// to into the folder, never writes through one, and never waits on a
    /// FIFO; the project's skills are linked all the same. The checkout a
    /// worktree was made from is held to the same: its exclude file a link
    /// is left as it is.
    #[cfg(unix)]
    #[test]
    fn an_exclude_file_that_is_not_a_file_of_its_own_is_never_followed() {
        let dir = scratch("exclude-not-a-file");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let settings = Settings {
            skills: vec![NodeSkill { name: "review-kit".into(), from: skill_folder(&dir.join("src"), "review-kit"), on: true, projects: vec![project(PRJ_A)] }],
            harnesses: vec![harness_h()],
            ..Default::default()
        };
        let put = |at: &Path, thread: &str| put_project_skills(&settings, &harness_h(), at, &[thread], Some(&project(PRJ_A)), &paths, None).unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let secret = outside.join("id_ed25519");
        std::fs::write(&secret, "SECRET-KEY\n").unwrap();
        let leaked = |folder: &Path| files_under(folder).into_iter().filter(|(_, bytes)| bytes.windows(10).any(|w| w == b"SECRET-KEY")).map(|(path, _)| path).collect::<Vec<_>>();
        let repo_in = |thread: &str| {
            let folder = thread_folder(&paths, thread);
            git(&folder, &["init", "--quiet"]);
            let _ = std::fs::remove_file(folder.join(".git/info/exclude"));
            folder
        };

        // The exclude file a link to a file of the node's.
        let folder = repo_in("thr_link");
        std::os::unix::fs::symlink(&secret, folder.join(".git/info/exclude")).unwrap();
        assert_eq!(put(&folder, "thr_link"), 1);
        assert!(folder.join(".agents/skills/review-kit").is_symlink(), "linked all the same");
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "SECRET-KEY\n");
        assert_eq!(std::fs::read_link(folder.join(".git/info/exclude")).unwrap(), secret, "left as it is");
        assert_eq!(leaked(&folder), Vec::<String>::new(), "nothing it leads to is read into the folder");

        // `.git/info` a link to a folder of the node's, with an `exclude`.
        let folder = repo_in("thr_info");
        let away = dir.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("exclude"), "SECRET-KEY\n").unwrap();
        std::fs::remove_dir_all(folder.join(".git/info")).unwrap();
        std::os::unix::fs::symlink(&away, folder.join(".git/info")).unwrap();
        assert_eq!(put(&folder, "thr_info"), 1);
        assert_eq!(std::fs::read_dir(&away).unwrap().count(), 1, "nothing written in the folder it leads to");
        assert_eq!(std::fs::read_to_string(away.join("exclude")).unwrap(), "SECRET-KEY\n");
        assert_eq!(leaked(&folder), Vec::<String>::new());

        // A FIFO: never waited on.
        let folder = repo_in("thr_fifo");
        let fifo = std::ffi::CString::new(folder.join(".git/info/exclude").into_os_string().into_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let (settings, paths, folder) = (settings.clone(), Paths::with_home(&dir.join("data"), dir.join("home")), folder.clone());
            std::thread::spawn(move || {
                let _ = tx.send(put_project_skills(&settings, &harness_h(), &folder, &["thr_fifo"], Some(&project(PRJ_A)), &paths, None));
            });
        }
        let got = rx.recv_timeout(Duration::from_secs(30)).expect("a FIFO is never waited on");
        assert_eq!(got.unwrap(), 1);
        assert!(std::os::unix::fs::FileTypeExt::is_fifo(&folder.join(".git/info/exclude").symlink_metadata().unwrap().file_type()), "left as it is");

        // A worktree: its checkout's exclude file a link is left as it is.
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);
        std::fs::remove_file(repo.join(".git/info/exclude")).unwrap();
        std::os::unix::fs::symlink(&secret, repo.join(".git/info/exclude")).unwrap();
        assert_eq!(put_project_skills(&settings, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "SECRET-KEY\n");
        assert_eq!(std::fs::read_link(repo.join(".git/info/exclude")).unwrap(), secret);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project's skill copied for Antigravity into a thread's git
    /// worktree is named in the checkout's `info/exclude` as a link is:
    /// `git status` stays clean, and is clean again once the copy goes.
    #[test]
    fn antigravitys_project_skill_copies_leave_git_status_clean() {
        let dir = scratch("ag-project-git");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let src = dir.join("src");
        let skill = |projects: Vec<ProjectId>| NodeSkill { name: "review-kit".into(), from: skill_folder(&src, "review-kit"), on: true, projects };
        let scoped = Settings { skills: vec![skill(vec![project(PRJ_A)])], harnesses: vec![harness_ag_project()], ..Default::default() };
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);

        assert_eq!(put_project_skills(&scoped, &harness_ag_project(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 1);
        really_inside(&tree.join(".agents/skills/review-kit"), &tree);
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "", "the worktree stays clean");
        assert_eq!(git(&repo, &["status", "--porcelain", "--untracked-files=all"]), "", "and the checkout");
        assert!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap().contains("/.agents/skills/review-kit\n"));

        let every = Settings { skills: vec![skill(Vec::new())], harnesses: vec![harness_ag_project()], ..Default::default() };
        assert_eq!(put_project_skills(&every, &harness_ag_project(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 0);
        assert!(tree.join(".agents/skills/review-kit").symlink_metadata().is_err(), "the copy goes");
        assert_eq!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap(), "# the member's own\n*.log\n");
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project's skill named for `PRJ_A`, from `from`.
    fn for_a(name: &str, from: String) -> NodeSkill {
        NodeSkill { name: name.into(), from, on: true, projects: vec![project(PRJ_A)] }
    }

    /// #1640 R1: the checkout a worktree was made from may have no `info`
    /// folder (made from a template with none, say): it is made, and the
    /// links are named in its exclude file as in any other.
    #[cfg(unix)]
    #[test]
    fn a_checkout_with_no_info_folder_is_given_one_for_its_exclude_file() {
        let dir = scratch("exclude-no-info");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let settings = Settings { skills: vec![for_a("review-kit", skill_folder(&dir.join("src"), "review-kit"))], harnesses: vec![harness_h()], ..Default::default() };
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);
        let put = || put_project_skills(&settings, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap();
        std::fs::remove_dir_all(repo.join(".git/info")).unwrap();
        assert_eq!(put(), 1);
        let exclude = std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude, format!("{EXCLUDE_START}\n/.agents/skills/review-kit\n{EXCLUDE_END}\n"));
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "", "the worktree stays clean");
        assert_eq!(git(&repo, &["status", "--porcelain", "--untracked-files=all"]), "", "and the checkout");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What runs in the checkout a worktree was made from (another thread's
    /// Isolated VM, say) may make its `.git/info` a link to anywhere on this
    /// machine: no exclude file is made, read nor changed where it leads, by
    /// a project's skills or the hub's, which are laid out all the same.
    #[cfg(unix)]
    #[test]
    fn a_linked_info_in_the_checkout_a_worktree_was_made_from_is_never_followed() {
        let dir = scratch("exclude-linked-info");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let settings = Settings { skills: vec![for_a("review-kit", skill_folder(&dir.join("src"), "review-kit"))], harnesses: vec![harness_h()], ..Default::default() };
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);
        let (known, active, notes) = (shipped_dirs(), PathBuf::from(".claude/skills"), hub_skill(&dir, "notes", "v1"));
        let put = || {
            // As on a turn that lays out anew: each names what it laid out.
            let _ = std::fs::remove_dir_all(tree.join(".agents"));
            let _ = std::fs::remove_dir_all(tree.join(".claude"));
            assert_eq!(put_project_skills(&settings, &harness_h(), &tree, &["thr_t"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap(), 1);
            assert!(tree.join(".agents/skills/review-kit").is_symlink(), "linked all the same");
            let laid = put_hub_skills(&HubLayout { made: Some(&made), ..layout(std::slice::from_ref(&notes), &active, &known) }, &tree, &["thr_t"], false, &paths).unwrap();
            assert_eq!((laid.slugs, laid.changed), (vec!["notes".to_owned()], true), "laid out all the same");
        };
        let refused = || {
            let owned = open_owned(&paths, &tree, &["thr_t"]).unwrap();
            let (exclude, _) = exclude_of(&tree).unwrap().unwrap();
            let why = exclude_dir(&exclude, &owned, Some(&made)).map(drop).unwrap_err();
            assert!(why.contains("is a link or not a folder; left as it is"), "{why}");
        };
        let info = repo.join(".git/info");
        let away = dir.join("away");
        std::fs::create_dir_all(&away).unwrap();
        let link_to = |to: &Path| {
            std::fs::remove_dir_all(&info).or_else(|_| std::fs::remove_file(&info)).unwrap();
            std::os::unix::fs::symlink(to, &info).unwrap();
        };

        // A folder outside, with no exclude file: none is made.
        link_to(&away);
        put();
        refused();
        assert_eq!(std::fs::read_dir(&away).unwrap().count(), 0, "nothing made where it leads");

        // One with an exclude file: not changed.
        std::fs::write(away.join("exclude"), "# another's\n").unwrap();
        put();
        assert_eq!(std::fs::read_to_string(away.join("exclude")).unwrap(), "# another's\n");
        assert_eq!(std::fs::read_dir(&away).unwrap().count(), 1, "nothing beside it either");

        // A folder in the git folder itself, by a relative link: a link still.
        std::fs::create_dir_all(repo.join(".git/other")).unwrap();
        link_to(Path::new("other"));
        put();
        refused();
        assert_eq!(std::fs::read_dir(repo.join(".git/other")).unwrap().count(), 0);

        // One that leads nowhere: what it names is not made.
        link_to(&dir.join("nowhere"));
        put();
        refused();
        assert!(dir.join("nowhere").symlink_metadata().is_err(), "not made");
        assert!(info.is_symlink(), "left as it is");

        // A folder of its own again: written as ever.
        std::fs::remove_file(&info).unwrap();
        put();
        let exclude = std::fs::read_to_string(info.join("exclude")).unwrap();
        assert!(exclude.contains("/.agents/skills/review-kit\n") && exclude.contains("/.claude/skills/notes\n"), "{exclude}");
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The git folder itself made a link once it was vouched for, before it
    /// is opened: not followed either.
    #[cfg(unix)]
    #[test]
    fn a_git_folder_made_a_link_once_vouched_for_is_never_followed() {
        let dir = scratch("exclude-swapped-git");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_t");
        let made = made_of(&repo, &tree);
        let away = dir.join("away");
        std::fs::create_dir_all(away.join("info")).unwrap();
        let owned = open_owned(&paths, &tree, &["thr_t"]).unwrap();
        let (exclude, _) = exclude_of(&tree).unwrap().unwrap();
        assert!(exclude_dir(&exclude, &owned, Some(&made)).is_ok());
        let fired = at_race("exclude: vouched", {
            let (git, away) = (repo.join(".git"), away.clone());
            move || {
                std::fs::rename(&git, git.with_file_name("moved")).unwrap();
                std::os::unix::fs::symlink(&away, &git).unwrap();
            }
        });
        let linked = BTreeSet::from(["review-kit".to_owned()]);
        let why = keep_out_of_git(&tree, &owned, Some(&made), Path::new(".agents/skills"), &linked, &BTreeSet::new()).unwrap_err();
        no_race();
        assert!(fired.get());
        assert!(why.contains("is a link or not a folder; left as it is"), "{why}");
        assert_eq!(std::fs::read_dir(away.join("info")).unwrap().count(), 0, "nothing made where it leads");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1640 R2: a working folder below the top of a plain repository in the
    /// thread's own folder. Git names its exclude file from there as
    /// `../.git/info/exclude`: reached up from where the working folder
    /// really is, then from the thread's folder held open, and named from
    /// the top.
    #[test]
    fn a_working_folder_below_its_checkouts_top_is_named_from_the_top() {
        let dir = scratch("exclude-up");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let settings = Settings { skills: vec![for_a("review-kit", skill_folder(&dir.join("src"), "review-kit"))], harnesses: vec![harness_h()], ..Default::default() };
        let top = thread_folder(&paths, "thr_up");
        git(&top, &["init", "--quiet"]);
        std::fs::write(top.join("README.md"), "hello\n").unwrap();
        git(&top, &["add", "README.md"]);
        git(&top, &["commit", "--quiet", "-m", "first"]);
        let sub = top.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(exclude_of(&sub).unwrap(), Some((std::fs::canonicalize(&top).unwrap().join(".git/info/exclude"), "sub/".to_owned())), "below its top");

        assert_eq!(put_project_skills(&settings, &harness_h(), &sub, &["thr_up"], Some(&project(PRJ_A)), &paths, None).unwrap(), 1);
        let exclude = std::fs::read_to_string(top.join(".git/info/exclude")).unwrap();
        assert!(exclude.ends_with(&format!("{EXCLUDE_START}\n/sub/.agents/skills/review-kit\n{EXCLUDE_END}\n")), "{exclude}");
        assert!(sub.join(".git").symlink_metadata().is_err(), "nothing made below the working folder");
        assert_eq!(git(&top, &["status", "--porcelain", "--untracked-files=all"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1571 Minor 1: where Antigravity is set up, Codex and Muse are given
    /// copies too. A skill that cannot be copied (over the bounds) is still
    /// linked when one of them runs, as before Antigravity was, and that link
    /// stays when Antigravity runs: nothing flips between the two. A copy
    /// that stops part way is linked in its place when one of them runs.
    #[test]
    fn a_skill_that_cannot_be_copied_is_linked_for_a_harness_that_reads_links() {
        let dir = scratch("ag-project-fallback");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let src = dir.join("src");
        let deep = skill_folder(&src, "deep-kit");
        let mut deeper = PathBuf::from(&deep);
        for _ in 0..=COPY_MAX_DEPTH {
            deeper.push("d");
        }
        std::fs::create_dir_all(&deeper).unwrap();
        std::fs::write(deeper.join("x"), "x").unwrap();
        let small = PathBuf::from(skill_folder(&src, "small-kit"));
        std::fs::write(small.join("ref.md"), "ref").unwrap();
        let settings = Settings {
            skills: vec![for_a("deep-kit", deep.clone()), for_a("small-kit", small.to_string_lossy().into_owned())],
            harnesses: vec![harness_ag_project(), harness_h()],
            ..Default::default()
        };
        let folder = thread_folder(&paths, "thr_f");
        let skills = folder.join(".agents/skills");
        let entry = |name: &str| paths.data.join(SKILLS).join(name);
        let put = |harness: &HarnessSettings| put_project_skills(&settings, harness, &folder, &["thr_f"], Some(&project(PRJ_A)), &paths, None).unwrap();

        // Codex: the skill too deep to copy is linked; the other copied.
        assert_eq!(put(&harness_h()), 2);
        assert_eq!(std::fs::read_link(skills.join("deep-kit")).unwrap(), entry("deep-kit"));
        really_inside(&skills.join("small-kit"), &folder);
        // Antigravity cannot read that link; it stays for Codex. Codex again: as it was.
        assert_eq!(put(&harness_ag_project()), 2);
        assert_eq!(std::fs::read_link(skills.join("deep-kit")).unwrap(), entry("deep-kit"));
        assert_eq!(put(&harness_h()), 2);
        assert_eq!(std::fs::read_link(skills.join("deep-kit")).unwrap(), entry("deep-kit"));
        really_inside(&skills.join("small-kit"), &folder);

        // A copy that stops part way (a file of the skill gone as it is
        // copied): for Codex, the link in its place.
        std::fs::write(small.join("ref.md"), "changed, longer").unwrap();
        let fired = at_race("copy: marked", {
            let gone = small.join("ref.md");
            move || std::fs::remove_file(&gone).unwrap()
        });
        assert_eq!(put(&harness_h()), 2);
        no_race();
        assert!(fired.get());
        assert_eq!(std::fs::read_link(skills.join("small-kit")).unwrap(), entry("small-kit"));
        // Antigravity: a copy again, whole.
        std::fs::write(small.join("ref.md"), "again").unwrap();
        assert_eq!(put(&harness_ag_project()), 2);
        really_inside(&skills.join("small-kit"), &folder);
        assert_eq!(std::fs::read_to_string(skills.join("small-kit/ref.md")).unwrap(), "again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn id_of(at: &Path) -> CopyId {
        use std::os::unix::fs::MetadataExt;
        let meta = at.symlink_metadata().unwrap();
        [meta.dev(), meta.ino()]
    }

    /// #1571 Minor 3: a copy is the node's only in the folder it made it
    /// in, by its record. The same copy carried into another thread's folder
    /// (or checked out there after a `git add -f`) is the member's: never
    /// updated or taken away; so is one copied back in its place. A copy
    /// made before the record was kept (its mark has no note) is the node's
    /// still, and kept in the record from then on.
    #[cfg(unix)]
    #[test]
    fn a_copy_is_the_nodes_only_in_the_folder_it_made_it_in() {
        let dir = scratch("ag-project-record");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let put = |folder: &Path, thread: &str, prj: Option<&str>| {
            put_project_skills(&settings, &harness_ag_project(), folder, &[thread], prj.map(project).as_ref(), &paths, None).unwrap()
        };
        let (made, other) = (thread_folder(&paths, "thr_made"), thread_folder(&paths, "thr_other"));
        let entry = paths.data.join(SKILLS).join("review-kit");
        let key = std::fs::canonicalize(&made).unwrap().join(".agents/skills").to_string_lossy().into_owned();
        let recorded = || read_record(&paths.data).copies.get(&key).and_then(|names| names.get("review-kit").copied());
        let said = |at: &Path| std::fs::read_to_string(at.join("SKILL.md")).unwrap();

        assert_eq!(put(&made, "thr_made", Some(PRJ_A)), 1);
        let copy = made.join(".agents/skills/review-kit");
        assert_eq!(recorded(), Some(id_of(&copy)));

        // Carried into another thread's folder whole.
        std::fs::create_dir_all(other.join(".agents/skills")).unwrap();
        let carried = other.join(".agents/skills/review-kit");
        assert!(std::process::Command::new("cp").arg("-R").arg(&copy).arg(&carried).status().unwrap().success());
        std::fs::write(review.join("SKILL.md"), "newer").unwrap();
        assert_eq!(put(&other, "thr_other", Some(PRJ_A)), 0, "not the node's there");
        assert_ne!(said(&carried), "newer", "never updated");
        assert_eq!(put(&other, "thr_other", None), 0);
        assert!(carried.join("SKILL.md").is_file(), "nor taken away");
        // Where it was made: the node's, updated.
        assert_eq!(put(&made, "thr_made", Some(PRJ_A)), 1);
        assert_eq!(said(&copy), "newer");

        // Moved aside and copied back in its place: another folder.
        let aside = made.join(".agents/skills-aside");
        std::fs::rename(&copy, &aside).unwrap();
        assert!(std::process::Command::new("cp").arg("-R").arg(&aside).arg(&copy).status().unwrap().success());
        std::fs::write(review.join("SKILL.md"), "newest").unwrap();
        assert_eq!(put(&made, "thr_made", Some(PRJ_A)), 0);
        assert_eq!(said(&copy), "newer", "never updated");
        assert_eq!(recorded(), None, "nor in the record");
        assert_eq!(put(&made, "thr_made", None), 0);
        assert!(copy.join("SKILL.md").is_file(), "nor taken away");

        // A copy from before the record: the node's, and recorded.
        std::fs::remove_dir_all(&copy).unwrap();
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::write(copy.join("SKILL.md"), "old").unwrap();
        std::fs::write(copy.join(COPIED_MARK), format!("{}\n", entry.display())).unwrap();
        assert_eq!(put(&made, "thr_made", Some(PRJ_A)), 1);
        assert_eq!(said(&copy), "newest");
        assert_eq!(std::fs::read(copy.join(COPIED_MARK)).unwrap(), mark_body(&entry));
        assert_eq!(recorded(), Some(id_of(&copy)));
        // Taken away when no longer given, the record with it.
        assert_eq!(put(&made, "thr_made", None), 0);
        assert!(copy.symlink_metadata().is_err());
        assert_eq!(recorded(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Long enough for a file written now to be changed after what the node
    /// wrote just before (its times are read from a coarser clock).
    fn later() {
        std::thread::sleep(Duration::from_millis(50));
    }

    fn project_warned() -> usize {
        PROJECT_WARNED.with(std::cell::Cell::get)
    }

    /// B91 follow-up, M3 (a): a project's skill copied into a thread's git
    /// worktree, already what the skill is, is never written again on a run
    /// start: not the copy, not its mark's time, not the record, not the
    /// checkout's `info/exclude`. A folder tools left in the skill itself
    /// (its own `__pycache__`) is matched too, never taken for a change.
    #[cfg(unix)]
    #[test]
    fn a_project_skill_copy_already_in_sync_is_never_written_again() {
        let dir = scratch("ag-project-unchanged");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "sync-kit"));
        std::fs::create_dir_all(source.join("ref")).unwrap();
        std::fs::write(source.join("ref/a.md"), "a").unwrap();
        std::fs::create_dir_all(source.join("__pycache__")).unwrap();
        std::fs::write(source.join("__pycache__/m.pyc"), "compiled").unwrap();
        let settings = Settings { skills: vec![for_a("sync-kit", source.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_z");
        let made = made_of(&repo, &tree);
        let put = || put_project_skills(&settings, &harness_ag_project(), &tree, &["thr_z"], Some(&project(PRJ_A)), &paths, Some(&made)).unwrap();
        let warned = project_warned();

        assert_eq!(put(), 1);
        let copy = tree.join(".agents/skills/sync-kit");
        assert_eq!(
            really_inside(&copy, &tree).keys().map(String::as_str).collect::<Vec<_>>(),
            [COPIED_MARK, "SKILL.md", "__pycache__", "__pycache__/m.pyc", "ref", "ref/a.md"]
        );
        let exclude = repo.join(".git/info/exclude");
        let (was, record, excluded) = (written(&copy), written(&paths.data.join(RECORD)), written(&exclude));
        for _ in 0..3 {
            later();
            assert_eq!(put(), 1);
            assert_eq!(written(&copy), was, "nothing in the copy written again, its mark's time neither");
            assert_eq!(written(&paths.data.join(RECORD)), record, "nor the record");
            assert_eq!(written(&exclude), excluded, "nor the checkout's exclude file");
        }
        assert_eq!(project_warned(), warned, "nothing warned of");
        assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91 follow-up, M3 (b): a copy otherwise what its skill is, with one
    /// of its folders swapped for a link to a folder outside holding the
    /// very same files (`cp -Rp`), is never taken as in sync: the node puts
    /// no link in a copy, so it is the member's from then on, left as it is,
    /// and nothing outside is touched. In a working folder and in
    /// Antigravity's home alike.
    #[cfg(unix)]
    #[test]
    fn a_planned_folder_swapped_for_a_link_is_never_taken_as_in_sync() {
        let dir = scratch("ag-swapped-folder");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "swap-kit"));
        std::fs::create_dir_all(source.join("ref/deep")).unwrap();
        std::fs::write(source.join("ref/a.md"), "a").unwrap();
        std::fs::write(source.join("ref/deep/b.md"), "b").unwrap();
        let swap = |copy: &Path, outside: &Path| {
            let done = std::process::Command::new("cp").arg("-Rp").arg(copy.join("ref")).arg(outside).status().unwrap();
            assert!(done.success());
            let before = written(outside);
            std::fs::remove_dir_all(copy.join("ref")).unwrap();
            std::os::unix::fs::symlink(outside, copy.join("ref")).unwrap();
            assert_eq!(std::fs::read_to_string(copy.join("ref/deep/b.md")).unwrap(), "b", "the same files, through the link");
            before
        };

        // A working folder.
        let settings = Settings { skills: vec![for_a("swap-kit", source.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_s");
        let put = || put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_s"], Some(&project(PRJ_A)), &paths, None).unwrap();
        assert_eq!(put(), 1);
        let copy = folder.join(".agents/skills/swap-kit");
        let outside = dir.join("outside-ref");
        let before = swap(&copy, &outside);
        let theirs = written(&copy);
        for _ in 0..2 {
            later();
            assert_eq!(put(), 0, "not in sync: the member's");
            assert_eq!(written(&copy), theirs, "left as it is");
            assert_eq!(written(&outside), before, "nothing outside written or taken away");
        }
        // Gone: the node's copy again.
        std::fs::remove_dir_all(&copy).unwrap();
        assert_eq!(put(), 1);
        really_inside(&copy, &folder);

        // Antigravity's own home.
        let global = global_skill("swap-kit", &source.to_string_lossy());
        legacy_apply(&global, &harness_ag(), &[], &paths, true);
        let home = paths.write_target("antigravity", AG_SKILLS).unwrap();
        let at = home.join("swap-kit");
        let elsewhere = dir.join("outside-home-ref");
        let before = swap(&at, &elsewhere);
        later();
        let theirs = written(&at);
        legacy_apply(&global, &harness_ag(), &[], &paths, true);
        legacy_apply(&Settings::default(), &harness_ag(), &[], &paths, true);
        assert_eq!(written(&at), theirs, "the member's: neither written nor taken away");
        assert_eq!(written(&elsewhere), before, "nothing outside written or taken away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91 follow-up, M3 (c): a link left out of a copy, taken out of the
    /// skill and then put back, is warned of again: what was noted of the
    /// skill once nothing was left out is that nothing was.
    #[cfg(unix)]
    #[test]
    fn a_link_left_out_taken_away_and_put_back_is_warned_of_again() {
        let dir = scratch("ag-left-out-again");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "again-kit"));
        std::fs::create_dir_all(dir.join("outside")).unwrap();
        std::os::unix::fs::symlink(dir.join("outside"), source.join("out")).unwrap();
        let settings = global_skill("again-kit", &source.to_string_lossy());
        let at = paths.write_target("antigravity", AG_SKILLS).unwrap().join("again-kit");
        let before = left_out_warned();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(left_out_warned(), before + 1, "warned of");
        later();
        legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        assert_eq!(left_out_warned(), before + 1, "not again");

        // Taken out of the skill: the copy is still what the skill is.
        std::fs::remove_file(source.join("out")).unwrap();
        let copy = written(&at);
        for _ in 0..2 {
            later();
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        }
        assert_eq!(written(&at), copy, "nothing to copy");
        assert_eq!(left_out_warned(), before + 1, "nothing left out to warn of");

        // Put back: warned of again, once.
        std::os::unix::fs::symlink(dir.join("outside"), source.join("out")).unwrap();
        for _ in 0..2 {
            later();
            legacy_apply(&settings, &harness_ag(), &[], &paths, true);
        }
        assert_eq!(written(&at), copy, "still nothing to copy");
        assert_eq!(left_out_warned(), before + 2, "warned of again, once");
        assert!(!at.join("out").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B91 follow-up, M1: what [`put_project_skills`] warns of about a
    /// project's skill (a copy the member changed, one no longer given that
    /// the member changed, a folder of that name not the node's) is said
    /// once, not on every run start, and again only once it held no more
    /// and came back. What is kept is by the skill, never by the working
    /// folder: it never grows with the threads.
    #[test]
    fn a_project_skills_warnings_are_said_once_until_they_change() {
        let dir = scratch("ag-project-warned");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = PathBuf::from(skill_folder(&dir.join("src"), "warned-kit"));
        std::fs::write(source.join("ref.md"), "one").unwrap();
        let settings = Settings { skills: vec![for_a("warned-kit", source.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_w");
        let put = |prj: Option<&str>| put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_w"], prj.map(project).as_ref(), &paths, None).unwrap();
        let copy = folder.join(".agents/skills/warned-kit");
        let warned = project_warned();

        assert_eq!(put(Some(PRJ_A)), 1);
        assert_eq!(project_warned(), warned, "nothing to warn of");
        // Changed by the member, and no longer given: warned of once. The
        // copy is the member's from then on, left alone without a word.
        later();
        std::fs::write(copy.join("ref.md"), "mine").unwrap();
        for _ in 0..3 {
            assert_eq!(put(None), 0);
        }
        assert_eq!(project_warned(), warned + 1, "a changed copy no longer given: warned of once");
        // Given again: a folder of that name, the member's, warned of once
        // over many run starts.
        for _ in 0..3 {
            assert_eq!(put(Some(PRJ_A)), 0);
        }
        assert_eq!(project_warned(), warned + 2, "the member's folder: warned of once");
        assert_eq!(std::fs::read_to_string(copy.join("ref.md")).unwrap(), "mine", "never written over or taken away");
        // Gone: the node's copy again, and what was warned of there is over.
        std::fs::remove_dir_all(&copy).unwrap();
        assert_eq!(put(Some(PRJ_A)), 1);
        assert_eq!(put(Some(PRJ_A)), 1);
        assert_eq!(project_warned(), warned + 2);
        // Changed again: said again, once each (changed, then the member's).
        later();
        std::fs::write(copy.join("ref.md"), "mine again").unwrap();
        for _ in 0..4 {
            assert_eq!(put(Some(PRJ_A)), 0);
        }
        assert_eq!(project_warned(), warned + 4, "changed again: warned of again, once each");
        assert_eq!(std::fs::read_to_string(copy.join("ref.md")).unwrap(), "mine again");

        // A folder of that name the member made in another thread's folder.
        let other = thread_folder(&paths, "thr_v");
        std::fs::create_dir_all(other.join(".agents/skills/warned-kit")).unwrap();
        for _ in 0..3 {
            assert_eq!(put_project_skills(&settings, &harness_ag_project(), &other, &["thr_v"], Some(&project(PRJ_A)), &paths, None).unwrap(), 0);
        }
        assert_eq!(project_warned(), warned + 5, "not the node's, in another folder: warned of once");

        // Kept by the skill alone: no working folder in what is kept.
        let kept = WARNED.lock().unwrap();
        let ours: Vec<&String> = kept.keys().filter(|about| about.ends_with(":warned-kit")).collect();
        assert!(!ours.is_empty() && ours.len() <= PROJECT_WARNINGS.len(), "{ours:?}");
        assert!(kept.keys().all(|about| !about.contains(&*folder.to_string_lossy()) && !about.contains(&*other.to_string_lossy())), "{kept:?}");
        drop(kept);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1, M4: an edit inside the node's copy is never written over.
    /// A copy with a file written in it since the node last wrote it is the
    /// member's from then on: never updated, never taken away, until it is
    /// gone. In a working folder and in Antigravity's home alike.
    #[test]
    fn a_copy_changed_where_it_is_becomes_the_members() {
        let dir = scratch("ag-copy-changed");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        std::fs::write(review.join("ref.md"), "one").unwrap();
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_e");
        let put = |prj: Option<&str>| put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_e"], prj.map(project).as_ref(), &paths, None).unwrap();
        let copy = folder.join(".agents/skills/review-kit");
        let said = |at: &Path| std::fs::read_to_string(at.join("ref.md")).unwrap();

        assert_eq!(put(Some(PRJ_A)), 1);
        // Not changed there: kept up to date.
        later();
        std::fs::write(review.join("ref.md"), "two").unwrap();
        assert_eq!(put(Some(PRJ_A)), 1);
        assert_eq!(said(&copy), "two");
        // Changed there.
        later();
        std::fs::write(copy.join("ref.md"), "my edit").unwrap();
        std::fs::write(review.join("ref.md"), "three").unwrap();
        assert_eq!(put(Some(PRJ_A)), 0);
        assert_eq!(said(&copy), "my edit", "never written over");
        assert_eq!(put(None), 0);
        assert_eq!(said(&copy), "my edit", "never taken away");
        assert_eq!(put(Some(PRJ_A)), 0);
        assert_eq!(said(&copy), "my edit");
        // Gone: the node's copy again.
        std::fs::remove_dir_all(&copy).unwrap();
        assert_eq!(put(Some(PRJ_A)), 1);
        assert_eq!(said(&copy), "three");

        // Antigravity's own home.
        let kit = PathBuf::from(skill_folder(&dir.join("home-src"), "kit"));
        std::fs::write(kit.join("ref.md"), "one").unwrap();
        let global = global_skill("kit", &kit.to_string_lossy());
        legacy_apply(&global, &harness_ag(), &[], &paths, true);
        let at = paths.write_target("antigravity", AG_SKILLS).unwrap().join("kit");
        assert_eq!(said(&at), "one");
        later();
        std::fs::write(at.join("ref.md"), "mine").unwrap();
        std::fs::write(kit.join("ref.md"), "two").unwrap();
        legacy_apply(&global, &harness_ag(), &[], &paths, true);
        assert_eq!(said(&at), "mine", "never written over");
        legacy_apply(&Settings::default(), &harness_ag(), &[], &paths, true);
        assert_eq!(said(&at), "mine", "never taken away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder moved into a copy keeps its files' times, and a link has no
    /// write to tell: each makes the copy the member's all the same. The
    /// skill's next version is not written over it, nor is it taken away
    /// once no longer given; so too when a tool left something in the folder
    /// since, where the disk says when the copy was made.
    #[cfg(unix)]
    #[test]
    fn a_copy_with_a_folder_moved_in_or_a_link_is_the_members() {
        let dir = scratch("ag-copy-moved-in");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        std::fs::create_dir_all(review.join("ref")).unwrap();
        std::fs::write(review.join("ref/a.md"), "one").unwrap();
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_m");
        let put = |prj: Option<&str>| put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_m"], prj.map(project).as_ref(), &paths, None).unwrap();
        let copy = folder.join(".agents/skills/review-kit");
        let older = |name: &str| {
            let at = dir.join("older").join(name);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("notes.md"), "my notes").unwrap();
            at
        };
        let look = || {
            let held = at::open_path(&copy).unwrap();
            look_at_copy(&held, &read_mark(&held).unwrap(), None)
        };
        let outside = older("outside");
        type Change<'a> = (&'a str, &'a dyn Fn());
        let (moved, deep, used) = (older("moved"), older("deep"), older("used"));
        // Nothing in it but a link, from before the copy.
        let linked = dir.join("older/linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(&outside, linked.join("link")).unwrap();
        let used_since = |from: &Path, name: &str| {
            std::fs::rename(from, copy.join(name)).unwrap();
            later();
            std::fs::create_dir_all(copy.join(name).join("__pycache__")).unwrap();
        };
        let changes: [Change; 6] = [
            ("mine", &|| std::fs::rename(&moved, copy.join("mine")).unwrap()),
            ("ref/mine", &|| std::fs::rename(&deep, copy.join("ref/mine")).unwrap()),
            ("used", &|| used_since(&used, "used")),
            ("linked", &|| used_since(&linked, "linked")),
            ("link", &|| std::os::unix::fs::symlink(&outside, copy.join("link")).unwrap()),
            ("ref/link.md", &|| std::os::unix::fs::symlink(outside.join("notes.md"), copy.join("ref/link.md")).unwrap()),
        ];
        for (version, (put_there, change)) in changes.iter().enumerate() {
            later();
            std::fs::write(review.join("ref/a.md"), format!("version {version}")).unwrap();
            assert_eq!(put(Some(PRJ_A)), 1, "{put_there}: the node's copy");
            assert_eq!(look(), Look::Differs, "{put_there}: as the node left it");
            if ["used", "linked"].contains(put_there) && copy.metadata().unwrap().created().is_err() {
                std::fs::remove_dir_all(&copy).unwrap();
                continue;
            }
            later();
            change();
            assert_eq!(look(), Look::Changed, "{put_there}");
            let theirs = written(&copy);
            std::fs::write(review.join("ref/a.md"), "the next version, longer").unwrap();
            assert_eq!(put(Some(PRJ_A)), 0, "{put_there}: never written over");
            assert_eq!(put(None), 0);
            assert_eq!(written(&copy), theirs, "{put_there}: left as it is, never taken away");
            assert!(copy.join(put_there).symlink_metadata().is_ok());
            std::fs::remove_dir_all(&copy).unwrap();
        }
        assert_eq!(std::fs::read_to_string(outside.join("notes.md")).unwrap(), "my notes");
        // Untouched: taken away as ever, folders in it and all.
        assert_eq!(put(Some(PRJ_A)), 1);
        later();
        assert_eq!(put(None), 0);
        assert!(copy.symlink_metadata().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1571 Minor 4: a skill's own folder may be in a folder shared into an
    /// Isolated VM, where what runs may swap a folder of the skill for a link
    /// out of it once the walk is done. Its files are read from the skill's
    /// folder held open, never through a link: nothing outside is copied.
    #[cfg(unix)]
    #[test]
    fn a_link_swapped_into_a_skills_own_folder_is_never_followed() {
        let dir = scratch("ag-source-race");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        std::fs::create_dir_all(review.join("ref")).unwrap();
        // What is outside is longer than the skill's own file: were the
        // swapped link followed, a whole file's worth of it would be read
        // (no shorter than planned), so nothing but the link refused keeps
        // it out (B55 follow-up, Gemini audit P2-1).
        std::fs::write(review.join("ref/a.md"), "the skill's own reference, long").unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a.md"), "SECRET-KEY, and longer than the skill's own").unwrap();
        assert!(std::fs::metadata(outside.join("a.md")).unwrap().len() >= std::fs::metadata(review.join("ref/a.md")).unwrap().len());
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_s");
        let fired = at_race("copy: marked", {
            let (at, outside) = (review.join("ref"), outside.clone());
            move || swap_for_link(&at, &outside)
        });
        let put = || put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_s"], Some(&project(PRJ_A)), &paths, None).unwrap();
        // The file swapped out of reach as it is copied: no copy at all, not
        // one part way (B55 follow-up, M7).
        assert_eq!(put(), 0);
        no_race();
        assert!(fired.get());
        assert_eq!(secrets_in(&folder), Vec::<String>::new(), "nothing outside is written, even beside a copy");
        let copy = folder.join(".agents/skills/review-kit");
        assert!(copy.symlink_metadata().is_err(), "no copy part way");
        assert_eq!(std::fs::read_dir(folder.join(".agents/skills")).unwrap().count(), 0, "nothing left beside it");
        // The next run: the link out of the skill left out of its copy.
        assert_eq!(put(), 1);
        really_inside(&copy, &folder);
        let leaked: Vec<String> = files_under(&copy).into_iter().filter(|(_, bytes)| bytes.windows(6).any(|w| w == b"SECRET")).map(|(path, _)| path).collect();
        assert_eq!(leaked, Vec::<String>::new(), "nothing outside the skill is copied");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1, M5: a mark keeps the path it names byte for byte, so a
    /// node's folder whose path is not UTF-8 still knows its copies. A mark
    /// with no note is one from before the record. A time from before 1970
    /// is read as it is, so such a file is not copied again on every run.
    #[cfg(unix)]
    #[test]
    fn a_mark_keeps_its_path_byte_for_byte() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("mark-bytes");
        std::fs::create_dir_all(&dir).unwrap();
        let held = at::open_path(&dir).unwrap();
        let source = Path::new(OsStr::from_bytes(b"/data/\xff\xfe/skills/kit"));
        std::fs::write(dir.join(COPIED_MARK), mark_body(source)).unwrap();
        let mark = read_mark(&held).unwrap();
        assert_eq!(mark.from, source.as_os_str());
        assert!(mark.current && mark.synced.is_some());
        assert!(marks_ours(&mark.from, OsStr::new("kit"), &[Path::new(OsStr::from_bytes(b"/data/\xff\xfe/skills"))]));
        assert!(!marks_ours(&mark.from, OsStr::new("kit"), &[Path::new("/data/skills")]));

        std::fs::write(dir.join(COPIED_MARK), "/data/skills/kit\n").unwrap();
        let mark = read_mark(&held).unwrap();
        assert_eq!(mark.from, "/data/skills/kit");
        assert!(!mark.current && mark.synced.is_none());

        let old = std::time::UNIX_EPOCH - Duration::from_millis(86_400_250);
        std::fs::write(dir.join("old.md"), "old").unwrap();
        std::fs::File::options().write(true).open(dir.join("old.md")).unwrap().set_modified(old).unwrap();
        assert_eq!(at::stat(&held, OsStr::new("old.md")).unwrap().modified, Some(old));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1, M2: one working folder is written by one run start at a
    /// time; another folder's run start never waits for it.
    #[test]
    fn one_working_folder_is_written_by_one_run_start_at_a_time() {
        let (a, b) = (Path::new("/pill-test/folder-a"), Path::new("/pill-test/folder-b"));
        let held = folder_lock(a);
        assert!(std::sync::Arc::ptr_eq(&held, &folder_lock(a)), "one lock for one folder");
        let _writing = held.lock().unwrap();
        assert!(folder_lock(a).try_lock().is_err(), "held while a run start writes there");
        assert!(folder_lock(b).try_lock().is_ok(), "another folder's is free");
    }

    /// #1852 P2-2: a skill's folder in a folder shared into an Isolated VM
    /// may be swapped, by what runs there, for a link to any folder of the
    /// node's (`~/.ssh`, say), or another folder put in its place. A copy is
    /// read from the folder as it was when the member named it alone: never
    /// through the link, never from another folder. Named again, what is
    /// there now is copied.
    #[cfg(unix)]
    #[test]
    fn a_skills_own_folder_swapped_since_it_was_named_is_never_copied() {
        let dir = scratch("ag-root-pin");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let src = dir.join("src");
        let review = PathBuf::from(skill_folder(&src, "review-kit"));
        let secret = dir.join("ssh");
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(secret.join("SKILL.md"), "---\nname: review-kit\n---\n").unwrap();
        std::fs::write(secret.join("id_ed25519"), "SECRET-KEY\n").unwrap();
        let on = |on: bool| Settings {
            skills: vec![NodeSkill { name: "review-kit".into(), from: review.to_string_lossy().into_owned(), on, projects: vec![project(PRJ_A)] }],
            harnesses: vec![harness_ag_project()],
            ..Default::default()
        };
        let put = |folder: &Path, thread: &str| put_project_skills(&on(true), &harness_ag_project(), folder, &[thread], Some(&project(PRJ_A)), &paths, None).unwrap();
        let leaked = |folder: &Path| files_under(folder).into_iter().filter(|(_, bytes)| bytes.windows(6).any(|w| w == b"SECRET")).map(|(path, _)| path).collect::<Vec<_>>();
        let first = thread_folder(&paths, "thr_first");
        assert_eq!(put(&first, "thr_first"), 1);
        let pinned_at = read_record(&paths.data).roots.get("review-kit").cloned().unwrap();
        assert_eq!(PathBuf::from(&pinned_at.path), std::fs::canonicalize(&review).unwrap());

        // The skill's folder swapped for a link to the folder of keys.
        std::fs::rename(&review, src.join("review-kit-moved")).unwrap();
        std::os::unix::fs::symlink(&secret, &review).unwrap();
        let later_folder = thread_folder(&paths, "thr_later");
        assert_eq!(put(&later_folder, "thr_later"), 0, "nothing copied");
        assert!(later_folder.join(".agents/skills/review-kit").symlink_metadata().is_err());
        assert_eq!(put(&first, "thr_first"), 1, "the copy there stays as it was");
        assert_eq!(leaked(&first), Vec::<String>::new());
        assert_eq!(read_record(&paths.data).roots.get("review-kit"), Some(&pinned_at), "never noted again by its path");

        // Another folder, not a link, put in its place.
        std::fs::remove_file(&review).unwrap();
        std::fs::create_dir_all(&review).unwrap();
        std::fs::write(review.join("SKILL.md"), "---\nname: review-kit\n---\nSECRET-ELSE\n").unwrap();
        let third = thread_folder(&paths, "thr_third");
        assert_eq!(put(&third, "thr_third"), 0, "nothing copied");
        assert!(third.join(".agents/skills/review-kit").symlink_metadata().is_err());
        assert_eq!(leaked(&first), Vec::<String>::new());

        // Named again (taken off, then on): what is there now is copied.
        legacy_apply(&on(false), &harness_ag_project(), &[], &paths, true);
        assert!(!read_record(&paths.data).roots.contains_key("review-kit"));
        legacy_apply(&on(true), &harness_ag_project(), &[], &paths, true);
        assert_eq!(put(&third, "thr_third"), 1);
        assert!(std::fs::read_to_string(third.join(".agents/skills/review-kit/SKILL.md")).unwrap().contains("SECRET-ELSE"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1852 P2-1: what tools leave in a copy when a skill's own scripts run
    /// (`__pycache__`, `*.pyc`, `.DS_Store`) is no change of the member's: the
    /// copy is still kept up to date, what they left is taken away, and the
    /// copy is still taken away when it is no longer given.
    #[test]
    fn what_tools_leave_in_a_copy_never_makes_it_the_members() {
        let dir = scratch("ag-copy-caches");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        std::fs::create_dir_all(review.join("scripts")).unwrap();
        std::fs::write(review.join("scripts/run.py"), "import util\n").unwrap();
        std::fs::write(review.join("scripts/util.py"), "x = 1\n").unwrap();
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_py");
        let put = |prj: Option<&str>| put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_py"], prj.map(project).as_ref(), &paths, None).unwrap();
        let copy = folder.join(".agents/skills/review-kit");
        let run_it = || {
            std::fs::create_dir_all(copy.join("scripts/__pycache__")).unwrap();
            std::fs::write(copy.join("scripts/__pycache__/util.cpython-312.pyc"), "compiled").unwrap();
            std::fs::write(copy.join("scripts/old.pyo"), "compiled").unwrap();
            std::fs::write(copy.join(".DS_Store"), "finder").unwrap();
        };

        assert_eq!(put(Some(PRJ_A)), 1);
        later();
        run_it();
        std::fs::write(review.join("scripts/util.py"), "x = 2\n").unwrap();
        assert_eq!(put(Some(PRJ_A)), 1);
        assert_eq!(std::fs::read_to_string(copy.join("scripts/util.py")).unwrap(), "x = 2\n", "still kept up to date");
        assert_eq!(really_inside(&copy, &folder).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "scripts", "scripts/run.py", "scripts/util.py"], "what they left is taken away");
        later();
        run_it();
        assert_eq!(put(None), 0);
        assert!(copy.symlink_metadata().is_err(), "still taken away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1852 P2-1: the node stopping part way through writing a copy (a
    /// restart, a deploy) leaves files written after the mark's last time.
    /// They are the node's own: the next run finishes the copy, and the copy
    /// is still the node's.
    #[test]
    fn a_copy_cut_short_is_finished_at_the_next_run() {
        let dir = scratch("ag-copy-cut-short");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        std::fs::write(review.join("a.md"), "one").unwrap();
        std::fs::write(review.join("b.md"), "one").unwrap();
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_cut");
        let put = || put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_cut"], Some(&project(PRJ_A)), &paths, None).unwrap();
        let copy = folder.join(".agents/skills/review-kit");
        assert_eq!(put(), 1);

        later();
        std::fs::write(review.join("a.md"), "two, longer").unwrap();
        std::fs::write(review.join("b.md"), "two, longer").unwrap();
        // The node stops after the first file it writes.
        at_race("copy: a file written", || panic!("the node stops here"));
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&put));
        no_race();
        assert!(stopped.is_err());
        let said = |name: &str| std::fs::read_to_string(copy.join(name)).unwrap();
        // Written beside their places alone: the copy is what it was
        // (B55 follow-up, M7), the file written left beside it.
        assert_eq!((said("a.md").as_str(), said("b.md").as_str()), ("one", "one"), "cut short after one file written beside it");
        let beside: Vec<String> = std::fs::read_dir(&copy).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(".pill-new.")).collect();
        assert_eq!(beside.len(), 1, "the one file written beside its place: {beside:?}");

        later();
        assert_eq!(put(), 1, "still the node's");
        assert_eq!((said("a.md").as_str(), said("b.md").as_str()), ("two, longer", "two, longer"), "finished");
        assert!(std::fs::read_dir(&copy).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().starts_with(".pill-new.")), "what was left beside it taken away");
        // And an edit after that is still kept.
        later();
        std::fs::write(copy.join("a.md"), "my edit").unwrap();
        std::fs::write(review.join("a.md"), "three").unwrap();
        assert_eq!(put(), 0);
        assert_eq!(said("a.md"), "my edit");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B55 follow-up, M7: a file of the skill that cannot be read part way
    /// through updating a copy (gone, its permissions, an error reading it)
    /// leaves the copy what it was, whole: nothing written beside it, no
    /// folder made for the update, the very same folder (so the record of
    /// it holds). The next run brings it up to date in place.
    #[cfg(unix)]
    #[test]
    fn a_copy_that_fails_part_way_is_left_what_it_was() {
        let dir = scratch("ag-copy-rollback");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let review = PathBuf::from(skill_folder(&dir.join("src"), "review-kit"));
        std::fs::write(review.join("a.md"), "one").unwrap();
        std::fs::write(review.join("c.md"), "one").unwrap();
        let settings = Settings { skills: vec![for_a("review-kit", review.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        let folder = thread_folder(&paths, "thr_rb");
        let put = || put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_rb"], Some(&project(PRJ_A)), &paths, None).unwrap();
        let copy = folder.join(".agents/skills/review-kit");
        assert_eq!(put(), 1);
        let (tree_before, files_before, id_before) = (tree(&copy), files_under(&copy), id_of(&copy));

        // A folder added and a file changed; the changed one gone once the
        // first file is written beside its place.
        later();
        std::fs::create_dir_all(review.join("b")).unwrap();
        std::fs::write(review.join("b/x.md"), "new").unwrap();
        std::fs::write(review.join("c.md"), "two, longer").unwrap();
        let fired = at_race("copy: a file written", {
            let gone = review.join("c.md");
            move || std::fs::remove_file(&gone).unwrap()
        });
        assert_eq!(put(), 1, "the copy there is still given");
        no_race();
        assert!(fired.get());
        assert_eq!(tree(&copy), tree_before, "nothing added, nothing taken away");
        assert_eq!(files_under(&copy), files_before, "every file what it was");
        assert_eq!(id_of(&copy), id_before, "the same folder");

        // Readable again: brought up to date, in place, and still the node's.
        std::fs::write(review.join("c.md"), "two, longer").unwrap();
        later();
        assert_eq!(put(), 1);
        assert_eq!(std::fs::read_to_string(copy.join("c.md")).unwrap(), "two, longer");
        assert_eq!(std::fs::read_to_string(copy.join("b/x.md")).unwrap(), "new");
        assert_eq!(id_of(&copy), id_before);
        assert_eq!(really_inside(&copy, &folder).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "a.md", "b", "b/x.md", "c.md"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B55 follow-up, M-c: a copy the node makes that cannot be finished is
    /// taken away again, folders made for it and all: never left part way,
    /// nor unmarked. One written in by someone else meanwhile stays, marked,
    /// the node's to finish at the next run.
    #[test]
    fn a_copy_made_now_that_cannot_be_finished_is_taken_away_again() {
        let dir = scratch("ag-copy-unmade");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        std::fs::write(source.join("a.md"), "a").unwrap();
        std::fs::create_dir_all(source.join("sub")).unwrap();
        std::fs::write(source.join("sub/b.md"), "b").unwrap();
        let folder = dir.join("skills");
        std::fs::create_dir_all(&folder).unwrap();
        let held = at::open_path(&folder).unwrap();
        let copy = folder.join("kit");
        let copy_now = || copy_skill(&pinned(&source), &source, &held, OsStr::new("kit"), &copy);

        // A file of the skill gone once the first is written beside its place.
        let fired = at_race("copy: a file written", {
            let gone = source.join("sub/b.md");
            move || std::fs::remove_file(&gone).unwrap()
        });
        assert!(copy_now().is_err());
        no_race();
        assert!(fired.get());
        assert!(copy.symlink_metadata().is_err(), "taken away again");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "nothing left beside it");

        // Written in by someone else as it is made: it stays, marked, and
        // the next run finishes it.
        std::fs::write(source.join("sub/b.md"), "b").unwrap();
        let gone = source.join("sub/b.md");
        let mine = copy.join("mine");
        let mut removed = false;
        RACE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |point| match point {
                "copy: made" => std::fs::write(&mine, "mine").unwrap(),
                "copy: a file written" if !removed => {
                    removed = true;
                    std::fs::remove_file(&gone).unwrap();
                }
                _ => {}
            }));
        });
        assert!(copy_now().is_err());
        no_race();
        assert_eq!(tree(&copy).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "mine"], "what was written for it taken away, the rest kept");
        assert!(copied_here(&copy), "still marked: the node's");
        std::fs::write(source.join("sub/b.md"), "b").unwrap();
        assert_eq!(copy_now(), Ok(Copied::Done));
        assert_eq!(tree(&copy).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "SKILL.md", "a.md", "sub", "sub/b.md"]);
        assert_eq!(copy_now(), Ok(Copied::Unchanged));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B55 follow-up, M-c (Gemini audit M3): a copy the node makes whose
    /// mark cannot be written (its new folder shut to writes the moment it
    /// is made) is taken away again: never left there unmarked, to be left
    /// alone for good. (Run as root, the folder can be written anyway:
    /// nothing to show.)
    #[cfg(unix)]
    #[test]
    fn a_copy_made_now_whose_mark_cannot_be_written_is_taken_away_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("ag-copy-unmarked");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        let folder = dir.join("skills");
        std::fs::create_dir_all(&folder).unwrap();
        // Run as root, a folder shut to writes is written all the same.
        let probe = dir.join("probe");
        std::fs::create_dir_all(&probe).unwrap();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o555)).unwrap();
        let as_root = std::fs::write(probe.join("x"), "x").is_ok();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !as_root {
            let held = at::open_path(&folder).unwrap();
            let copy = folder.join("kit");
            let fired = at_race("copy: made", {
                let copy = copy.clone();
                move || std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o555)).unwrap()
            });
            let copied = copy_skill(&pinned(&source), &source, &held, OsStr::new("kit"), &copy);
            no_race();
            assert!(fired.get());
            assert!(copied.is_err(), "the mark could not be written");
            assert!(copy.symlink_metadata().is_err(), "taken away again, not left unmarked");
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "nothing left beside it");
            // The next run, with nothing in its way: copied.
            assert_eq!(copy_skill(&pinned(&source), &source, &held, OsStr::new("kit"), &copy), Ok(Copied::Done));
            assert!(copied_here(&copy));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B55 follow-up, N3: the folder of a clone that holds the skill is one
    /// inside the clone where it really is. `skills` or `<name>` a link out
    /// of it (the clone's own, which whoever wrote it decides) is never
    /// picked; one inside it is, and a link above the clone is its own.
    #[cfg(unix)]
    #[test]
    fn a_skills_folder_is_never_one_a_link_leads_out_of_the_clone_to() {
        let dir = scratch("skill-root");
        let clone = dir.join("clone");
        std::fs::create_dir_all(&clone).unwrap();
        let outside = dir.join("outside");
        skill_folder(&outside.join("skills"), "kit");
        std::os::unix::fs::symlink(outside.join("skills"), clone.join("skills")).unwrap();
        assert_eq!(skill_root(&clone, "kit"), clone, "`skills` leads out of it");
        std::fs::remove_file(clone.join("skills")).unwrap();
        std::os::unix::fs::symlink(outside.join("skills/kit"), clone.join("kit")).unwrap();
        assert_eq!(skill_root(&clone, "kit"), clone, "`kit` leads out of it");
        std::fs::remove_file(clone.join("kit")).unwrap();
        // A link inside it.
        skill_folder(&clone.join("vendor"), "kit");
        std::os::unix::fs::symlink("vendor", clone.join("skills")).unwrap();
        assert_eq!(skill_root(&clone, "kit"), clone.join("skills/kit"));
        // The clone itself reached through a link.
        std::os::unix::fs::symlink(&clone, dir.join("via")).unwrap();
        assert_eq!(skill_root(&dir.join("via"), "kit"), dir.join("via/skills/kit"));
        // Its own `SKILL.md` first.
        std::fs::write(clone.join("SKILL.md"), "root").unwrap();
        assert_eq!(skill_root(&clone, "kit"), clone);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B55 follow-up: a mark is read no further than its bound, and one
    /// longer is no mark of the node's: never read cut short as if whole,
    /// and the folder it is in never written in or taken for a copy.
    #[test]
    fn a_mark_longer_than_its_bound_is_no_mark_of_the_nodes() {
        let dir = scratch("ag-mark-bound");
        let source = PathBuf::from(skill_folder(&dir.join("src"), "kit"));
        let folder = dir.join("skills");
        let copy = folder.join("kit");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::write(copy.join("mine"), "mine").unwrap();
        let mut long = mark_body(&source);
        long.resize(usize::try_from(MARK_MAX_BYTES).unwrap() + 1, b'#');
        std::fs::write(copy.join(COPIED_MARK), &long).unwrap();
        let held = at::open_path(&folder).unwrap();
        assert!(!copied_here(&copy) && !copied_in(&held, OsStr::new("kit")));
        assert!(read_mark(&at::open_dir(&held, OsStr::new("kit")).unwrap()).is_none());
        assert!(copy_skill(&pinned(&source), &source, &held, OsStr::new("kit"), &copy).is_err());
        assert_eq!(tree(&copy).keys().map(String::as_str).collect::<Vec<_>>(), [COPIED_MARK, "mine"], "never written in");
        // At its bound: a mark still.
        long.truncate(usize::try_from(MARK_MAX_BYTES).unwrap());
        std::fs::write(copy.join(COPIED_MARK), &long).unwrap();
        assert!(copied_here(&copy) && read_mark(&at::open_dir(&held, OsStr::new("kit")).unwrap()).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1852 Minor 2: the folders above a skill's are only gone through: a
    /// skill below one others may only pass through (`0711`) is still
    /// reached. (Run as root, every folder can be read anyway: nothing to
    /// show.)
    #[cfg(unix)]
    #[test]
    fn a_skill_below_a_folder_one_may_only_pass_through_is_reached() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("pass-through");
        let home = dir.join("home");
        let source = PathBuf::from(skill_folder(&home, "kit"));
        let real = std::fs::canonicalize(&source).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o111)).unwrap();
        if std::fs::read_dir(&home).is_err() {
            let held = at::open_root(&real).unwrap();
            assert!(at::names(&held).unwrap().iter().any(|name| name == "SKILL.md"));
            assert!(plan_copy(&SkillRoot { path: real, id: None, find: None }).is_ok());
        }
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The node's record of where skill `name`'s folder is, if any.
    #[cfg(unix)]
    fn pin_of(paths: &Paths, name: &str) -> Option<Pinned> {
        read_record(&paths.data).roots.get(name).cloned()
    }

    /// Every file under `folder` holding `SECRET`.
    #[cfg(unix)]
    fn secrets_in(folder: &Path) -> Vec<String> {
        files_under(folder).into_iter().filter(|(_, bytes)| bytes.windows(6).any(|w| w == b"SECRET")).map(|(path, _)| path).collect()
    }

    /// A project's skill `foo`, from a folder of its own in `share` (what an
    /// Isolated VM shares), for Antigravity.
    #[cfg(unix)]
    fn shared_skill(share: &Path) -> (PathBuf, Settings) {
        let foo = PathBuf::from(skill_folder(share, "foo"));
        let settings = Settings { skills: vec![for_a("foo", foo.to_string_lossy().into_owned())], harnesses: vec![harness_ag_project()], ..Default::default() };
        (foo, settings)
    }

    /// #1933 P1-1, over two runs: what runs in the shared folder moves
    /// `SKILL.md` into `foo/foo/`, so the node makes the skill's entry again
    /// there; then swaps `foo` itself for a link to a folder of keys, so it
    /// is made again once more. The folder the member named stays the one
    /// noted, and nothing outside it is ever copied.
    #[cfg(unix)]
    #[test]
    fn the_folder_noted_never_moves_when_its_skill_moves_inside_it() {
        let dir = scratch("pin-two-runs");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let share = dir.join("share");
        let (foo, settings) = shared_skill(&share);
        let secret = dir.join("ssh");
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(secret.join("id_ed25519"), "SECRET-KEY\n").unwrap();
        let put = |thread: &str| put_project_skills(&settings, &harness_ag_project(), &thread_folder(&paths, thread), &[thread], Some(&project(PRJ_A)), &paths, None).unwrap();
        let entry = paths.data.join(SKILLS).join("foo");

        assert_eq!(put("thr_0"), 1);
        let noted = pin_of(&paths, "foo").unwrap();
        assert_eq!(PathBuf::from(&noted.path), std::fs::canonicalize(&foo).unwrap(), "the folder the member named");

        // Run 1: the skill moves to `foo/foo/`, inside the folder named.
        std::fs::remove_file(foo.join("SKILL.md")).unwrap();
        std::fs::create_dir_all(foo.join("foo")).unwrap();
        std::fs::write(foo.join("foo/SKILL.md"), "---\nname: foo\n---\nmoved\n").unwrap();
        assert_eq!(put("thr_1"), 1);
        assert_eq!(std::fs::read_link(&entry).unwrap(), foo.join("foo"), "the entry is made again");
        assert_eq!(pin_of(&paths, "foo"), Some(noted.clone()), "the folder noted is not");
        assert!(std::fs::read_to_string(thread_folder(&paths, "thr_1").join(".agents/skills/foo/SKILL.md")).unwrap().ends_with("moved\n"), "copied from inside it");

        // Run 2: `foo` swapped for a link to the keys.
        std::fs::rename(&foo, share.join("foo-moved")).unwrap();
        std::os::unix::fs::symlink(&secret, &foo).unwrap();
        assert_eq!(put("thr_2"), 0, "nothing copied");
        assert_eq!(std::fs::read_link(&entry).unwrap(), foo, "the entry is made again");
        assert_eq!(pin_of(&paths, "foo"), Some(noted), "the folder noted is not");
        for thread in ["thr_0", "thr_1", "thr_2"] {
            assert_eq!(put(thread), if thread == "thr_2" { 0 } else { 1 });
            assert_eq!(secrets_in(&thread_folder(&paths, thread)), Vec::<String>::new(), "{thread}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1933 P1-1, in one run: `foo/foo` made a link to a folder outside
    /// with a `SKILL.md` of its own, and `foo/SKILL.md` taken away. The
    /// entry never follows a link out of `foo` (B55 follow-up, N3), the
    /// folder noted stays `foo`, and the skill is found in it without
    /// following any link: nothing outside is copied.
    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_folder_noted_never_moves_it() {
        let dir = scratch("pin-one-run");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let share = dir.join("share");
        let (foo, settings) = shared_skill(&share);
        let outside = PathBuf::from(skill_folder(&dir.join("elsewhere"), "kit"));
        std::fs::write(outside.join("id_ed25519"), "SECRET-KEY\n").unwrap();
        let folder = thread_folder(&paths, "thr_one");
        let put = || put_project_skills(&settings, &harness_ag_project(), &folder, &["thr_one"], Some(&project(PRJ_A)), &paths, None).unwrap();

        assert_eq!(put(), 1);
        let noted = pin_of(&paths, "foo").unwrap();
        std::fs::remove_file(foo.join("SKILL.md")).unwrap();
        std::os::unix::fs::symlink(&outside, foo.join("foo")).unwrap();
        put();
        assert_eq!(std::fs::read_link(paths.data.join(SKILLS).join("foo")).unwrap(), foo, "the entry never follows the link out of it");
        assert_eq!(pin_of(&paths, "foo"), Some(noted), "the folder noted does not");
        assert_eq!(secrets_in(&folder), Vec::<String>::new(), "nothing outside is copied");
        assert!(folder.join(".agents/skills/foo/foo").symlink_metadata().is_err(), "nor the link");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1933 P1-1: a folder that cannot be noted when the member names it
    /// (one they may only pass through) is refused, and stays refused at
    /// later runs, whatever its path leads to then, until the member names
    /// the skill again. (Run as root, every folder can be read: nothing to
    /// show.)
    #[cfg(unix)]
    #[test]
    fn a_folder_that_could_not_be_noted_stays_refused_until_named_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("pin-refused");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let share = dir.join("share");
        let (foo, settings) = shared_skill(&share);
        let secret = PathBuf::from(skill_folder(&dir.join("ssh"), "keys"));
        std::fs::write(secret.join("id_ed25519"), "SECRET-KEY\n").unwrap();
        let folder = thread_folder(&paths, "thr_refused");
        let put = |settings: &Settings| put_project_skills(settings, &harness_ag_project(), &folder, &["thr_refused"], Some(&project(PRJ_A)), &paths, None).unwrap();
        std::fs::set_permissions(&foo, std::fs::Permissions::from_mode(0o100)).unwrap();
        if std::fs::read_dir(&foo).is_ok() {
            std::fs::set_permissions(&foo, std::fs::Permissions::from_mode(0o755)).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        assert_eq!(put(&settings), 0, "not copied");
        assert_eq!(pin_of(&paths, "foo"), None);
        assert!(read_record(&paths.data).roots_refused.contains("foo"));
        // Its path made to lead somewhere that opens: still refused.
        std::fs::set_permissions(&foo, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&foo, share.join("foo-moved")).unwrap();
        std::os::unix::fs::symlink(&secret, &foo).unwrap();
        assert_eq!(put(&settings), 0);
        assert_eq!(pin_of(&paths, "foo"), None, "never noted from where the path leads now");
        assert_eq!(secrets_in(&folder), Vec::<String>::new());

        // Named again, from another folder: noted, and copied.
        let again = PathBuf::from(skill_folder(&dir.join("mine"), "foo"));
        let renamed = Settings { skills: vec![for_a("foo", again.to_string_lossy().into_owned())], ..settings.clone() };
        assert_eq!(put(&renamed), 1);
        assert_eq!(PathBuf::from(pin_of(&paths, "foo").unwrap().path), std::fs::canonicalize(&again).unwrap());
        assert!(!read_record(&paths.data).roots_refused.contains("foo"));
        assert_eq!(secrets_in(&folder), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------- the hub's skills

    /// A bundle kept as the node's cache keeps one: `SKILL.md`, a script
    /// that runs and a reference, under `<dir>/cache/<slug>-<version>`, read
    /// only as the cache keeps it.
    #[cfg(unix)]
    fn hub_skill(dir: &Path, slug: &str, version: &str) -> (pill_proto::ResolvedSkill, Option<PathBuf>) {
        use std::os::unix::fs::PermissionsExt;
        let cached = dir.join("cache").join(format!("{slug}-{version}"));
        let files = [("SKILL.md", format!("---\nname: {slug}\n---\n# {slug} {version}\n"), false), ("scripts/run.sh", "#!/bin/sh\necho run\n".to_owned(), true), ("references/notes.md", format!("notes {version}\n"), false)];
        let mut entries = Vec::new();
        for (path, text, executable) in files {
            let at = cached.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            // Kept before, read only: made again.
            let _ = std::fs::remove_file(&at);
            std::fs::write(&at, &text).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(if executable { 0o555 } else { 0o444 })).unwrap();
            entries.push(pill_proto::SkillFileEntry { path: path.into(), sha256: pill_proto::sha256_hex(text.as_bytes()), size: text.len() as u64, executable });
        }
        let id = format!("skl_01ARZ3NDEKTSV4RRFFQ69G5F{:02}", slug.len());
        let skill = pill_proto::ResolvedSkill { id: id.parse().unwrap(), slug: slug.into(), bundle_hash: pill_proto::skill_bundle_hash(&entries), files: entries };
        (skill, Some(cached))
    }

    /// The skill folder at `at` with the node's mark changed last, as it
    /// leaves it: what a test wrote in it before is then as bytes a crash
    /// lost (no time in the folder says they were written since).
    #[cfg(unix)]
    fn marked_last(at: &Path) {
        let mark = at.join(HUB_SKILL_MARK);
        std::fs::write(&mark, std::fs::read(&mark).unwrap()).unwrap();
    }

    #[cfg(unix)]
    fn file_mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    fn shipped_dirs() -> Vec<PathBuf> {
        let settings = Settings { harnesses: vec![harness_h(), HarnessSettings { harness: "pi".into(), tools: Some(pill_proto::wire::HarnessTools { project_skills: Some(".pi/skills".into()), ..Default::default() }), ..HarnessSettings::default() }], ..Default::default() };
        hub_skill_dirs(&settings)
    }

    #[cfg(unix)]
    fn layout<'a>(skills: &'a [(pill_proto::ResolvedSkill, Option<PathBuf>)], active: &'a Path, known: &'a [PathBuf]) -> HubLayout<'a> {
        HubLayout { skills, active, known, read_only: false, exclude: true, made: None }
    }

    /// What the node noted as it made the worktree at `folder`, if it is one.
    #[cfg(unix)]
    fn noted_of(folder: &Path) -> Option<MadeWorktree> {
        crate::git::repo_root_of_worktree(folder).map(|root| made_of(&root, folder))
    }

    /// A skill of the hub's laid out for `thread`, as its turn has it, in
    /// `dir` of its working `folder`: for the tests of what the retention
    /// sweep takes.
    #[cfg(unix)]
    pub(crate) fn lay_hub_skill(data: &Path, thread: &str, folder: &Path, dir: &str, slug: &str) -> PathBuf {
        let given = [hub_skill(&data.join("made-for-tests"), slug, "v1")];
        let made = noted_of(folder);
        let laid = put_hub_skills(&HubLayout { made: made.as_ref(), ..layout(&given, Path::new(dir), &[]) }, folder, &[thread], false, &Paths::with_home(data, data.join("home"))).unwrap();
        assert_eq!(laid.slugs, [slug]);
        folder.join(dir).join(slug)
    }

    /// A project's skill in `.agents/skills` of `thread`'s working `folder`,
    /// as a turn puts it there where Antigravity is set up (a copy) or not
    /// (a link): likewise.
    #[cfg(unix)]
    pub(crate) fn put_project_skill(data: &Path, thread: &str, folder: &Path, name: &str, copied: bool) -> PathBuf {
        let harness = if copied { harness_ag_project() } else { harness_h() };
        let settings = Settings { skills: vec![for_a(name, skill_folder(&data.join("made-for-tests/src"), name))], harnesses: vec![harness.clone()], ..Default::default() };
        assert_eq!(put_project_skills(&settings, &harness, folder, &[thread], Some(&project(PRJ_A)), &Paths::with_home(data, data.join("home")), noted_of(folder).as_ref()).unwrap(), 1);
        let at = folder.join(".agents/skills").join(name);
        assert_eq!(copied_here(&at), copied);
        at
    }

    /// A volume's device number is another after a restart (macOS). What the
    /// node put in a working folder before is its own still: known to the
    /// sweep, updated and taken away. Another folder in its place is not,
    /// whatever its device.
    #[cfg(unix)]
    #[test]
    fn what_the_node_put_there_is_its_own_after_the_volume_is_numbered_anew() {
        let dir = scratch("renumbered");
        let data = dir.join("data");
        let paths = Paths::with_home(&data, data.join("home"));
        let folder = thread_folder(&paths, "thr_n");
        let own = thread_own(&paths, "thr_n");
        // The records as they were kept under another number, or of another folder.
        let as_if = |device: u64, inode: u64| {
            let ids = |names: &mut BTreeMap<String, CopyId>| names.values_mut().for_each(|id| *id = [id[0] + device, id[1].wrapping_add(inode)]);
            let mut hub = hub_record_in(&own);
            hub.values_mut().for_each(ids);
            keep_hub_record(&paths, "thr_n", &hub);
            let mut record = read_record(&data);
            record.copies.values_mut().for_each(ids);
            keep_record(&data, &record);
        };
        let held = |at: &Path| NodesSkills::of(&data, "thr_n").holds(at);
        let hub = lay_hub_skill(&data, "thr_n", &folder, ".claude/skills", "wiki");
        let copy = put_project_skill(&data, "thr_n", &folder, "kit", true);
        assert!(held(&hub) && held(&copy));
        as_if(3, 0);
        assert_eq!(hub_record_in(&own).values().next().unwrap()["wiki"], [id_of(&hub)[0] + 3, id_of(&hub)[1]], "or this proves nothing");
        assert!(held(&hub) && held(&copy), "numbered anew");
        as_if(0, 1);
        assert!(!held(&hub) && !held(&copy), "another folder");
        as_if(0, u64::MAX);
        assert!(held(&hub) && held(&copy));

        // The next turn's: a newer one in its place, and none given, taken away.
        let claude = PathBuf::from(".claude/skills");
        let next = [hub_skill(&data.join("made-for-tests"), "wiki", "v2")];
        let laid = put_hub_skills(&layout(&next, &claude, &[]), &folder, &["thr_n"], false, &paths).unwrap();
        assert_eq!((laid.slugs, laid.changed), (vec!["wiki".to_owned()], true), "updated, not taken for the member's");
        // Numbered anew while the node runs: what it knew of the bytes was of
        // the volume as it was, so they are read again, and ones a crash lost
        // laid out again.
        let (file, place) = (hub.join("SKILL.md"), std::fs::canonicalize(&hub).unwrap());
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("v2", "v9")).unwrap();
        marked_last(&hub);
        let again = || put_hub_skills(&layout(&next, &claude, &[]), &folder, &["thr_n"], false, &paths).unwrap().changed;
        assert!(!again(), "the same size, and known: not read");
        as_if(7, 0);
        HUB_COPIES_CHECKED.lock().unwrap().get_mut(&place).unwrap().0[0] += 7;
        assert!(again());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        as_if(5, 0);
        assert!(put_hub_skills(&layout(&[], &claude, &[]), &folder, &["thr_n"], false, &paths).unwrap().changed && !hub.exists());
        let harness = harness_ag_project();
        let none = Settings { harnesses: vec![harness.clone()], ..Default::default() };
        put_project_skills(&none, &harness, &folder, &["thr_n"], Some(&project(PRJ_A)), &paths, None).unwrap();
        assert!(!copy.exists(), "no longer given: taken away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every shipped harness's folder of a project's skills is one a link
    /// of the node's is looked for in.
    #[test]
    fn a_link_is_looked_for_in_every_shipped_harnesss_folder_of_skills() {
        let shipped = crate::test_files::source("../../harnesses");
        let mut seen = 0;
        for entry in std::fs::read_dir(&shipped).unwrap().flatten().filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json")) {
            let table: Value = serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap();
            let Some(dir) = table.pointer("/tools/project_skills").and_then(Value::as_str) else { continue };
            assert!(LINKED_SKILL_DIRS.contains(&dir), "{}: {dir}", entry.path().display());
            seen += 1;
        }
        assert!(seen >= 7, "{seen}");
        assert!(HUB_SKILL_DIRS.iter().all(|dir| LINKED_SKILL_DIRS.contains(dir)));
    }

    /// The hub's skills a turn is given are laid out in the running
    /// harness's folder alone, from the cache by a copy of their own (never
    /// a link to the cache's files), runnable as the bundle says; the next
    /// turn's replace them, a harness switched moves them, one switched off
    /// goes, and a folder of the member's own is never touched.
    #[cfg(unix)]
    #[test]
    fn the_hub_skills_are_laid_out_for_the_running_harness_alone_and_taken_away_between_turns() {
        let dir = scratch("hub-skills");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let folder = thread_folder(&paths, "thr_h");
        let known = shipped_dirs();
        assert_eq!(known, [".agents/skills", ".claude/skills", ".gemini/skills", ".pi/skills"].map(PathBuf::from), "every folder laid out in before, once each");
        let settings = Settings { harnesses: vec![harness_h()], ..Default::default() };
        assert_eq!(hub_skill_dir(&settings, "h"), PathBuf::from(".agents/skills"), "its own");
        assert_eq!(hub_skill_dir(&settings, "unnamed"), PathBuf::from(HUB_SKILL_DIR_DEFAULT));
        let claude = PathBuf::from(".claude/skills");
        let (notes, deploy) = (hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "deploy-kit", "v1"));
        let given = vec![notes.clone(), deploy.clone()];
        let laid = put_hub_skills(&layout(&given, &claude, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert_eq!((laid.slugs, laid.changed), (vec!["deploy-kit".to_owned(), "notes".to_owned()], true));
        let at = folder.join(".claude/skills/notes");
        assert_eq!(std::fs::read_to_string(at.join("SKILL.md")).unwrap(), "---\nname: notes\n---\n# notes v1\n");
        assert_eq!((file_mode(&at.join("scripts/run.sh")), file_mode(&at.join("SKILL.md"))), (0o755, 0o644), "runnable as the bundle says, writable as the folder's");
        assert_eq!(std::fs::read_to_string(at.join(HUB_SKILL_MARK)).unwrap(), hub_mark_of(&notes.0));
        for other in [".agents/skills", ".gemini/skills", ".pi/skills"] {
            assert!(!folder.join(other).exists(), "{other}: only the running harness's folder");
        }
        // A copy of its own: writing it never reaches the cache.
        let cached = notes.1.clone().unwrap();
        assert!(!at.join("SKILL.md").symlink_metadata().unwrap().is_symlink());
        use std::os::unix::fs::MetadataExt;
        assert_ne!(std::fs::metadata(at.join("SKILL.md")).unwrap().ino(), std::fs::metadata(cached.join("SKILL.md")).unwrap().ino(), "never a hard link to the cache");
        std::fs::write(at.join("references/notes.md"), "changed by the agent!").unwrap();
        assert_eq!(std::fs::read_to_string(cached.join("references/notes.md")).unwrap(), "notes v1\n");

        // Again, as it is: nothing written again, nothing changed.
        std::fs::write(at.join("references/notes.md"), "notes v1\n").unwrap();
        marked_last(&at);
        let before = std::fs::symlink_metadata(at.join("SKILL.md")).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let again = put_hub_skills(&layout(&given, &claude, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert!(!again.changed);
        assert_eq!(std::fs::symlink_metadata(at.join("SKILL.md")).unwrap().modified().unwrap(), before);

        // Not in the cache now (a fetch in vain): a copy as it should be stays.
        let uncached = vec![(notes.0.clone(), None), deploy.clone()];
        let kept = put_hub_skills(&layout(&uncached, &claude, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert!(!kept.changed && kept.slugs.contains(&"notes".to_owned()), "kept without the cache");

        // A member's own folder of a name, and a file of theirs: never touched.
        std::fs::create_dir_all(folder.join(".claude/skills/mine")).unwrap();
        std::fs::write(folder.join(".claude/skills/mine/SKILL.md"), "mine").unwrap();
        std::fs::write(folder.join(".claude/skills/README.md"), "mine").unwrap();

        // The harness switched (to one reading `.agents/skills`), a new
        // version of one, the other switched off.
        let notes2 = hub_skill(&dir, "notes", "v2");
        let agents = PathBuf::from(".agents/skills");
        let moved = put_hub_skills(&layout(std::slice::from_ref(&notes2), &agents, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert!(moved.changed);
        assert!(std::fs::read_to_string(folder.join(".agents/skills/notes/SKILL.md")).unwrap().contains("notes v2"));
        assert!(!folder.join(".claude/skills/notes").exists() && !folder.join(".claude/skills/deploy-kit").exists(), "the other harness's folder pruned");
        assert_eq!(std::fs::read_to_string(folder.join(".claude/skills/mine/SKILL.md")).unwrap(), "mine");
        assert!(folder.join(".claude/skills/README.md").is_file());

        // None given: every skill of the hub's goes; the member's stay.
        let none = put_hub_skills(&layout(&[], &agents, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert!(none.changed && none.slugs.is_empty());
        assert!(!folder.join(".agents/skills/notes").exists());
        assert!(folder.join(".claude/skills/mine/SKILL.md").is_file());

        // A skill of the hub's named as a folder of the member's: the
        // member's stays, and the hub's is not laid out over it.
        let mine = hub_skill(&dir, "mine", "v1");
        put_hub_skills(&layout(std::slice::from_ref(&mine), &claude, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join(".claude/skills/mine/SKILL.md")).unwrap(), "mine");

        // A cache whose file is not the bundle's: never laid out, let go.
        let bad = hub_skill(&dir, "bad", "v1");
        let bad_at = bad.1.clone().unwrap();
        std::fs::remove_file(bad_at.join("SKILL.md")).unwrap();
        std::fs::write(bad_at.join("SKILL.md"), "swapped in the cache, longer than it was").unwrap();
        put_hub_skills(&layout(std::slice::from_ref(&bad), &claude, &known), &folder, &["thr_h"], false, &paths).unwrap();
        assert!(!folder.join(".claude/skills/bad").exists());
        assert!(!bad_at.exists(), "the cached bundle that was not its files is let go, to be fetched again");
        let stages: Vec<String> = std::fs::read_dir(folder.join(".claude/skills")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(HUB_STAGE)).collect();
        assert!(stages.is_empty(), "nothing half laid out: {stages:?}");

        // A folder the node did not make: nothing laid out, nothing taken;
        // unless trusted (a cloud sandbox's workspace, the thread's alone).
        let members = dir.join("members-checkout");
        std::fs::create_dir_all(&members).unwrap();
        let notes = hub_skill(&dir, "notes", "v1");
        assert!(put_hub_skills(&layout(std::slice::from_ref(&notes), &claude, &known), &members, &["thr_h"], false, &paths).unwrap().slugs.is_empty());
        assert!(!members.join(".claude").exists());
        assert_eq!(put_hub_skills(&layout(std::slice::from_ref(&notes), &claude, &known), &members, &["thr_h"], true, &paths).unwrap().slugs, ["notes"]);
        assert!(members.join(".claude/skills/notes/SKILL.md").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A skill of the hub's with anything of the member's in it (a file
    /// written or added, an older folder moved in, a link) is theirs from
    /// then on: neither its next version, a harness switched nor the skill
    /// taken away removes it, the record and git's excludes name it no more,
    /// and it is warned of once. One beside it that nobody touched goes as
    /// ever, what tools left in it too.
    #[cfg(unix)]
    #[test]
    fn a_hub_skill_the_member_changed_is_theirs_and_never_taken_away() {
        let dir = scratch("hub-skills-theirs");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let known = shipped_dirs();
        let (claude, agents) = (PathBuf::from(".claude/skills"), PathBuf::from(".agents/skills"));
        let (v1, v2, kit) = (hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "notes", "v2"), hub_skill(&dir, "kit", "v1"));
        let first = [v1.clone(), kit.clone()];
        let (bumped, same, none) = ([v2], [v1], []);
        type Turn<'a> = (&'a str, &'a [(pill_proto::ResolvedSkill, Option<PathBuf>)], &'a Path);
        let turns: [Turn; 3] = [("another version", &bumped, &claude), ("another harness", &same, &agents), ("none given", &none, &claude)];
        type Change = (&'static str, fn(&Path, &Path));
        let changes: [Change; 5] = [
            ("references/notes.md", |at, _| std::fs::write(at.join("references/notes.md"), "my notes").unwrap()),
            ("scripts/mine.sh", |at, _| std::fs::write(at.join("scripts/mine.sh"), "mine").unwrap()),
            ("moved", |at, older| std::fs::rename(older, at.join("moved")).unwrap()),
            ("references/moved", |at, older| std::fs::rename(older, at.join("references/moved")).unwrap()),
            ("link", |at, older| std::os::unix::fs::symlink(older, at.join("link")).unwrap()),
        ];
        for (turn_no, (turn, next, active)) in turns.into_iter().enumerate() {
            for (change_no, (put_there, change)) in changes.iter().enumerate() {
                let what = format!("{turn}: {put_there}");
                let thread = format!("thr_{turn_no}{change_no}");
                let folder = thread_folder(&paths, &thread).join("repo");
                std::fs::create_dir_all(&folder).unwrap();
                git(&folder, &["init", "--quiet"]);
                let put = |given: &[(pill_proto::ResolvedSkill, Option<PathBuf>)], active: &Path| put_hub_skills(&layout(given, active, &known), &folder, &[&thread], false, &paths).unwrap();
                let named = || read_hub_record(&paths, &thread).values().any(|names| names.contains_key("notes"));
                let older = dir.join("older").join(&thread);
                std::fs::create_dir_all(&older).unwrap();
                std::fs::write(older.join("plan.md"), "my plan").unwrap();
                later();
                assert_eq!(put(&first, &claude).slugs, ["kit", "notes"], "{what}");
                assert_eq!(git(&folder, &["status", "--porcelain", "--untracked-files=all"]), "", "{what}");
                let (at, beside) = (folder.join(".claude/skills/notes"), folder.join(".claude/skills/kit"));
                later();
                change(&at, &older);
                std::fs::create_dir_all(beside.join("scripts/__pycache__")).unwrap();
                std::fs::write(beside.join("scripts/__pycache__/run.cpython-313.pyc"), "compiled").unwrap();
                let theirs = written(&at);
                later();
                let about = format!("hub skill not ours:{}", at.display());
                assert!(!WARNED.lock().unwrap().contains_key(&about), "{what}");
                let laid = put(next, active);
                assert!(laid.changed && !beside.exists(), "{what}: the one nobody touched taken away");
                assert_eq!(laid.slugs.contains(&"notes".to_owned()), active == agents.as_path(), "{what}: never laid out over theirs");
                assert!(!warn_anew(&about, String::new()), "{what}: warned of already");
                for again in [next, &first, &none] {
                    put(again, &claude);
                    assert!(!named() && !warn_anew(&about, String::new()), "{what}");
                }
                assert_eq!(written(&at), theirs, "{what}: as they left it");
                assert!(at.join(put_there).symlink_metadata().is_ok(), "{what}");
                assert!(git(&folder, &["status", "--porcelain", "--untracked-files=all"]).contains(".claude/skills/notes/"), "{what}: git names it");
                // Taken away by the member: laid out again.
                std::fs::remove_dir_all(&at).unwrap();
                assert_eq!(put(&first, &claude).slugs, ["kit", "notes"], "{what}");
                assert!(named() && !WARNED.lock().unwrap().contains_key(&about), "{what}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A skill of the hub's the member put another folder in place of, or
    /// took the node's mark out of, is theirs: git's excludes name it no more
    /// from the very next turn, though that one lays out and takes away
    /// nothing. One beside it that is as it was stays named.
    #[cfg(unix)]
    #[test]
    fn a_hub_skill_replaced_or_unmarked_leaves_gits_excludes_at_once() {
        let dir = scratch("hub-skills-handed");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (known, claude) = (shipped_dirs(), PathBuf::from(".claude/skills"));
        let given = [hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "kit", "v1")];
        type Change = (&'static str, fn(&Path, &Path));
        let changes: [Change; 2] = [
            ("replaced", |at, aside| {
                std::fs::rename(at, aside).unwrap();
                std::fs::create_dir(at).unwrap();
                std::fs::write(at.join("SKILL.md"), "mine").unwrap();
            }),
            ("unmarked", |at, _| std::fs::remove_file(at.join(HUB_SKILL_MARK)).unwrap()),
        ];
        for (what, change) in changes {
            let thread = format!("thr_{what}");
            let folder = thread_folder(&paths, &thread).join("repo");
            std::fs::create_dir_all(&folder).unwrap();
            git(&folder, &["init", "--quiet"]);
            let put = || put_hub_skills(&layout(&given, &claude, &known), &folder, &[&thread], false, &paths).unwrap();
            let status = || git(&folder, &["status", "--porcelain", "--untracked-files=all"]);
            assert_eq!(put().slugs, ["kit", "notes"], "{what}");
            assert_eq!(status(), "", "{what}");
            let at = folder.join(".claude/skills/notes");
            change(&at, &dir.join(format!("aside-{what}")));
            let theirs = written(&at);
            let laid = put();
            assert_eq!((laid.slugs, laid.changed), (vec!["kit".to_owned()], false), "{what}: nothing laid out nor taken away");
            assert!(!read_hub_record(&paths, &thread).values().any(|names| names.contains_key("notes")), "{what}");
            let shown = status();
            assert!(shown.contains(".claude/skills/notes/SKILL.md") && !shown.contains(".claude/skills/kit"), "{what}: {shown}");
            assert_eq!(written(&at), theirs, "{what}: left as it is");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A skill of the hub's whose folder is gone, alone or with the whole
    /// folder of skills (the harness's now, or another's), leaves git's
    /// excludes the turn the node forgets it, though that one lays out and
    /// takes away nothing: one of its name the member makes later shows.
    #[cfg(unix)]
    #[test]
    fn a_hub_skill_that_is_gone_leaves_gits_excludes_at_once() {
        let dir = scratch("hub-skills-gone");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (known, claude, agents) = (shipped_dirs(), PathBuf::from(".claude/skills"), PathBuf::from(".agents/skills"));
        let (notes, kit) = (hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "kit", "v1"));
        let (both, left, none) = ([notes, kit.clone()], [kit], []);
        type Gone<'a> = (&'a str, &'a str, &'a [(pill_proto::ResolvedSkill, Option<PathBuf>)], &'a Path);
        let gone: [Gone; 3] = [("one", ".claude/skills/notes", &left, &claude), ("all", ".claude/skills", &none, &claude), ("others", ".claude", &none, &agents)];
        for (what, taken, next, active) in gone {
            let thread = format!("thr_{what}");
            let folder = thread_folder(&paths, &thread).join("repo");
            std::fs::create_dir_all(&folder).unwrap();
            git(&folder, &["init", "--quiet"]);
            let put = |given: &[(pill_proto::ResolvedSkill, Option<PathBuf>)], active: &Path| put_hub_skills(&layout(given, active, &known), &folder, &[&thread], false, &paths).unwrap();
            assert_eq!(put(&both, &claude).slugs, ["kit", "notes"], "{what}");
            std::fs::remove_dir_all(folder.join(taken)).unwrap();
            let laid = put(next, active);
            assert_eq!((laid.slugs.len(), laid.changed), (next.len(), false), "{what}: nothing laid out nor taken away");
            let mine = folder.join(".claude/skills/notes");
            std::fs::create_dir_all(&mine).unwrap();
            std::fs::write(mine.join("SKILL.md"), "mine").unwrap();
            let shown = git(&folder, &["status", "--porcelain", "--untracked-files=all"]);
            assert!(shown.contains(".claude/skills/notes/SKILL.md") && !shown.contains(".claude/skills/kit"), "{what}: {shown}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder of skills that cannot be listed (more names in it than the
    /// node reads) says nothing of what is there: the record keeps the hub's
    /// skills it names and git's excludes name them still, also on a turn
    /// that takes others away elsewhere. Listed again, all is as it was.
    #[cfg(unix)]
    #[test]
    fn a_folder_of_hub_skills_that_cannot_be_listed_forgets_none() {
        let dir = scratch("hub-skills-unlisted");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (known, claude, agents) = (shipped_dirs(), PathBuf::from(".claude/skills"), PathBuf::from(".agents/skills"));
        let given = [hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "kit", "v1")];
        let folder = thread_folder(&paths, "thr_u").join("repo");
        std::fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "--quiet"]);
        let put = |active: &Path, known: &[PathBuf]| put_hub_skills(&layout(&given, active, known), &folder, &["thr_u"], false, &paths).unwrap();
        // In another harness's folder first, not looked at again until later.
        assert_eq!(put(&agents, &[]).slugs, ["kit", "notes"]);
        assert_eq!(put(&claude, &[]).slugs, ["kit", "notes"]);
        let skills = folder.join(&claude);
        let ours = || {
            let record = read_hub_record(&paths, "thr_u");
            record.into_iter().find(|(at, _)| at.ends_with(".claude/skills")).map(|(_, names)| names)
        };
        let excluded = || std::fs::read_to_string(folder.join(".git/info/exclude")).unwrap();
        let (record, exclude) = (ours(), excluded());
        assert_eq!(record.as_ref().map(BTreeMap::len), Some(2));
        assert!(exclude.contains("/.claude/skills/kit\n") && exclude.contains("/.claude/skills/notes\n"), "{exclude}");

        let extra = |n: usize| skills.join(format!("extra-{n}"));
        for n in 0..=at::MAX_NAMES {
            std::fs::File::create(extra(n)).unwrap();
        }
        assert!(at::names(&at::open_path(&skills).unwrap()).is_err(), "not listed");
        assert_eq!(put(&claude, &[]), LaidOut::default());
        assert_eq!((ours(), excluded()), (record.clone(), exclude.clone()), "nothing forgotten");
        // The other harness's are taken away: the excludes are written anew.
        assert_eq!(put(&claude, &known), LaidOut { slugs: Vec::new(), changed: true });
        assert!(!folder.join(&agents).join("notes").exists());
        assert_eq!((ours(), excluded()), (record.clone(), exclude.clone()), "nor by a turn that changed something else");

        for n in 0..=at::MAX_NAMES {
            std::fs::remove_file(extra(n)).unwrap();
        }
        assert_eq!(put(&claude, &known), LaidOut { slugs: vec!["kit".into(), "notes".into()], changed: false }, "as they were");
        assert_eq!((ours(), excluded()), (record, exclude));
        assert_eq!(git(&folder, &["status", "--porcelain", "--untracked-files=all"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On the turn a thread's harness changes, the one before's folder of
    /// skills that cannot be listed, or opened, keeps its copies: git's
    /// excludes name them still beside those laid out now, and no more once
    /// they are taken away.
    #[cfg(unix)]
    #[test]
    fn hub_skills_left_in_another_harnesss_folder_stay_in_gits_excludes() {
        let dir = scratch("hub-skills-left");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (known, claude, agents) = (shipped_dirs(), PathBuf::from(".claude/skills"), PathBuf::from(".agents/skills"));
        let given = [hub_skill(&dir, "notes", "v1")];
        for what in ["unlisted", "unopened"] {
            let thread = format!("thr_{what}");
            let folder = thread_folder(&paths, &thread).join("repo");
            std::fs::create_dir_all(&folder).unwrap();
            git(&folder, &["init", "--quiet"]);
            let put = |active: &Path| put_hub_skills(&layout(&given, active, &known), &folder, &[&thread], false, &paths).unwrap();
            let named = || {
                let text = std::fs::read_to_string(folder.join(".git/info/exclude")).unwrap();
                text.lines().filter(|line| line.ends_with("/notes")).map(str::to_owned).collect::<Vec<_>>()
            };
            let status = || git(&folder, &["status", "--porcelain", "--untracked-files=all"]);
            assert_eq!(put(&claude).slugs, ["notes"], "{what}");
            assert_eq!(named(), ["/.claude/skills/notes"], "{what}");

            let (skills, aside) = (folder.join(&claude), dir.join(format!("aside-{what}")));
            let extra = |n: usize| skills.join(format!("extra-{n}"));
            if what == "unlisted" {
                (0..=at::MAX_NAMES).for_each(|n| drop(std::fs::File::create(extra(n)).unwrap()));
            } else {
                std::fs::rename(&skills, &aside).unwrap();
                std::os::unix::fs::symlink(&aside, &skills).unwrap();
            }
            assert_eq!(put(&agents), LaidOut { slugs: vec!["notes".into()], changed: true }, "{what}");
            assert!(skills.join("notes/SKILL.md").exists(), "{what}: left there");
            assert_eq!(named(), ["/.agents/skills/notes", "/.claude/skills/notes"], "{what}");
            assert!(!status().contains("/notes/"), "{what}");

            if what == "unlisted" {
                (0..=at::MAX_NAMES).for_each(|n| std::fs::remove_file(extra(n)).unwrap());
            } else {
                std::fs::remove_file(&skills).unwrap();
                std::fs::rename(&aside, &skills).unwrap();
            }
            assert_eq!(put(&agents), LaidOut { slugs: vec!["notes".into()], changed: true }, "{what}");
            assert!(!skills.join("notes").exists(), "{what}: taken away");
            assert_eq!(named(), ["/.agents/skills/notes"], "{what}");
            assert_eq!(status(), "", "{what}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A marked folder is the node's only where its record says it laid it
    /// out, as that very folder: one carried into another working folder
    /// (copied, checked out) or put in place of the node's is the member's,
    /// never taken away nor written over (#S2 P2-2).
    #[cfg(unix)]
    #[test]
    fn a_marked_folder_the_record_does_not_name_there_is_never_taken() {
        let dir = scratch("hub-skills-record");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (one, two) = (thread_folder(&paths, "thr_one"), thread_folder(&paths, "thr_two"));
        let known = shipped_dirs();
        let active = PathBuf::from(".agents/skills");
        let notes = hub_skill(&dir, "notes", "v1");
        put_hub_skills(&layout(std::slice::from_ref(&notes), &active, &known), &one, &["thr_one"], false, &paths).unwrap();
        // Carried into another thread's folder, mark and all.
        let copied = two.join(".agents/skills/notes");
        std::fs::create_dir_all(copied.parent().unwrap()).unwrap();
        assert!(std::process::Command::new("cp").arg("-R").arg(one.join(".agents/skills/notes")).arg(&copied).status().unwrap().success());
        let other = hub_skill(&dir, "other", "v1");
        let laid = put_hub_skills(&layout(std::slice::from_ref(&other), &active, &known), &two, &["thr_two"], false, &paths).unwrap();
        assert_eq!(laid.slugs, ["other"]);
        assert!(copied.join("SKILL.md").is_file(), "a marked folder the record does not name there stays");
        // The node's own, swapped for another folder of the same name and mark.
        let ours = one.join(".agents/skills/notes");
        std::fs::rename(&ours, dir.join("aside")).unwrap();
        assert!(std::process::Command::new("cp").arg("-R").arg(dir.join("aside")).arg(&ours).status().unwrap().success());
        put_hub_skills(&layout(&[], &active, &known), &one, &["thr_one"], false, &paths).unwrap();
        assert!(ours.join("SKILL.md").is_file(), "not the very folder laid out: the member's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an Isolated VM is given of a thread's own skills is open to everyone to read,
    /// and to nobody to write, whatever the node's mask made of it, and whichever node laid
    /// it out; and the node still replaces it and takes it away. A link in it is left, and
    /// what it leads to.
    #[cfg(unix)]
    #[test]
    fn a_threads_own_skills_are_only_ever_read_and_still_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("hub-skills-held");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let own = thread_own(&paths, "thr_h");
        let active = Path::new(HUB_SKILLS_OWN).join(".agents/skills");
        let known = [active.clone()];
        let set = |at: &Path, mode: u32| std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
        // As a mask of 077 makes them.
        std::fs::create_dir_all(own.join(&active)).unwrap();
        let way = [own.join(HUB_SKILLS_OWN), own.join(HUB_SKILLS_OWN).join(".agents"), own.join(&active)];
        for at in way.iter().chain([&own]) {
            set(at, 0o700);
        }
        let layout = |skills| HubLayout { skills, active: &active, known: &known, read_only: true, exclude: false, made: None };
        let notes = own.join(&active).join("notes");
        let (v1, v2) = (hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "notes", "v2"));
        put_hub_skills(&layout(std::slice::from_ref(&v1)), &own, &["thr_h"], false, &paths).unwrap();
        for at in &way {
            assert_eq!(file_mode(at), 0o755, "{}", at.display());
        }
        assert_eq!(file_mode(&own), 0o700, "the thread's folder itself is not opened");
        // As an earlier node left it, or one with that mask; and a link out of it.
        let outside = dir.join("outside");
        std::fs::write(&outside, "the member's").unwrap();
        set(&outside, 0o600);
        std::os::unix::fs::symlink(&outside, notes.join("link")).unwrap();
        for (at, mode) in [(notes.clone(), 0o700), (notes.join("scripts"), 0o700), (notes.join(HUB_SKILL_MARK), 0o644), (notes.join("SKILL.md"), 0o600), (notes.join("scripts/run.sh"), 0o700)] {
            set(&at, mode);
        }
        hold_to_reading(&at::open_path(&own.join(HUB_SKILLS_OWN)).unwrap(), REMOVE_MAX_DEPTH).unwrap();
        for (at, mode) in [("", 0o755), ("scripts", 0o755), (HUB_SKILL_MARK, 0o444), ("SKILL.md", 0o444), ("scripts/run.sh", 0o555)] {
            assert_eq!(file_mode(&notes.join(at)), mode, "{at}");
        }
        assert_eq!(file_mode(&outside), 0o600);
        // The mark last of all, whatever the disk lists first: nothing the
        // node changed in it is taken for the member's.
        let when = |at: &str| {
            use std::os::unix::fs::MetadataExt;
            let meta = notes.join(at).symlink_metadata().unwrap();
            (meta.ctime(), meta.ctime_nsec())
        };
        for at in ["SKILL.md", "scripts", "scripts/run.sh", "references", "references/notes.md"] {
            assert!(when(at) <= when(HUB_SKILL_MARK), "{at}");
        }
        // Too deep to be looked through whole: said, never passed over.
        assert!(hold_to_reading(&at::open_path(&own.join(HUB_SKILLS_OWN)).unwrap(), 1).is_err());
        std::fs::remove_file(notes.join("link")).unwrap();
        // The next version in its place, and then none.
        let was = std::fs::read(notes.join("SKILL.md")).unwrap();
        assert!(put_hub_skills(&layout(std::slice::from_ref(&v2)), &own, &["thr_h"], false, &paths).unwrap().changed);
        assert_ne!(std::fs::read(notes.join("SKILL.md")).unwrap(), was);
        assert!(put_hub_skills(&layout(&[]), &own, &["thr_h"], false, &paths).unwrap().changed && !notes.exists());
        // And the thread's folder goes whole with one in it.
        put_hub_skills(&layout(std::slice::from_ref(&v1)), &own, &["thr_h"], false, &paths).unwrap();
        std::fs::remove_dir_all(&own).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's own folder of skills, beside a working folder it shares,
    /// is read only, and each of the six harnesses is pointed at it and
    /// nowhere else, even with none laid out (#S2 addendum): Claude Code the
    /// folder (`--add-dir`, whose `.claude/skills` it reads), which holds
    /// folders of skills alone; Pi, Codex and OpenCode their folder of
    /// skills in it; Antigravity a home of the thread's own (`GEMINI_HOME`)
    /// and Muse a configuration folder of its own (`XDG_CONFIG_HOME`), both
    /// beside it in `.pill-overlays` (never given to Claude Code), each the
    /// shared one's through links but for their skills (and Antigravity's
    /// `brain`), which a sign-in renamed into place is read through.
    #[cfg(unix)]
    #[test]
    fn a_threads_own_folder_of_skills_is_given_to_each_harness_alone() {
        let dir = scratch("hub-skills-own");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let table = |harness: &str, project: &str| HarnessSettings { harness: harness.into(), tools: Some(pill_proto::wire::HarnessTools { project_skills: Some(project.into()), ..Default::default() }), ..HarnessSettings::default() };
        let settings = Settings {
            harnesses: vec![table("claude-code", ".claude/skills"), table("pi", ".pi/skills"), table("codex", ".agents/skills"), table("opencode", ".opencode/skills"), table("antigravity", ".agents/skills"), table("muse", ".agents/skills")],
            ..Default::default()
        };
        let own = thread_own(&paths, "thr_o");
        std::fs::create_dir_all(&own).unwrap();
        let skills = own.join(HUB_SKILLS_OWN);
        let gemini = paths.harness_home("antigravity").unwrap().join(".gemini");
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        for at in [gemini.join("antigravity-acp/conversations"), gemini.join("antigravity-acp/brain"), gemini.join("antigravity-cli"), gemini.join("config"), xdg.join("muse"), xdg.join("git")] {
            std::fs::create_dir_all(at).unwrap();
        }
        std::fs::write(gemini.join("config/mcp_config.json"), "{}").unwrap();
        std::fs::write(gemini.join("antigravity-acp/acp_token.json"), "old").unwrap();
        std::fs::write(gemini.join("antigravity-acp/brain/shared-state"), "the shared home's").unwrap();
        std::fs::write(xdg.join("muse/auth.json"), "old").unwrap();
        let env = BTreeMap::from([("GEMINI_HOME".to_owned(), gemini.to_string_lossy().into_owned()), ("XDG_CONFIG_HOME".to_owned(), xdg.to_string_lossy().into_owned())]);
        let notes = hub_skill(&dir, "notes", "v1");
        let known = hub_skill_dirs_apart(&settings);
        let mark = zeron_harness::EXTRA_SKILL_DIRS_ENV.to_owned();
        let shown = |path: PathBuf| path.to_string_lossy().into_owned();
        let overlays = own.join(HUB_OVERLAYS);
        type Given = Vec<(String, String)>;
        let wanted: [(&str, &str, Given); 6] = [
            ("claude-code", ".pill-skills/.claude/skills", vec![(mark.clone(), shown(skills.clone()))]),
            ("pi", ".pill-skills/.pi/skills", vec![(mark.clone(), shown(skills.join(".pi/skills")))]),
            ("codex", ".pill-skills/.agents/skills", vec![(mark.clone(), shown(skills.join(".agents/skills")))]),
            ("opencode", ".pill-skills/.opencode/skills", vec![(mark.clone(), shown(skills.join(".opencode/skills")))]),
            ("antigravity", ".pill-overlays/gemini-home/config/skills", vec![("GEMINI_HOME".to_owned(), shown(overlays.join("gemini-home")))]),
            ("muse", ".pill-overlays/xdg-config/muse/skills", vec![("XDG_CONFIG_HOME".to_owned(), shown(overlays.join("xdg-config")))]),
        ];
        for (harness, apart, given) in wanted {
            let active = hub_skill_dir_apart(&settings, harness);
            assert_eq!(active, PathBuf::from(apart), "{harness}");
            assert!(known.contains(&active), "{harness}: pruned when no longer given");
            // Even with none laid out yet: never the shared home's skills.
            assert_eq!(hub_skills_env(harness, &paths, "thr_o", &active, &env, &[], crate::grants::RunAuth::Account).unwrap(), given, "{harness}");
            let read_only = HubLayout { skills: std::slice::from_ref(&notes), active: &active, known: &known, read_only: true, exclude: false, made: None };
            let laid = put_hub_skills(&read_only, &own, &["thr_o"], false, &paths).unwrap();
            assert_eq!(laid.slugs, ["notes"], "{harness}");
            assert_eq!((file_mode(&own.join(&active).join("notes/SKILL.md")), file_mode(&own.join(&active).join("notes/scripts/run.sh"))), (0o444, 0o555), "{harness}");
            assert_eq!(file_mode(&own.join(&active).join("notes").join(HUB_SKILL_MARK)), 0o444, "{harness}: the node's mark in it too");
        }
        assert!(hub_skills_env("some-other", &paths, "thr_o", Path::new(".pill-skills/.agents/skills"), &env, &[], crate::grants::RunAuth::Account).unwrap().is_empty(), "nothing for a harness it knows no way to point");
        // What Claude Code is given (`--add-dir`) holds folders of skills
        // alone: never an overlay, never the node's record.
        let mut given: Vec<String> = std::fs::read_dir(&skills).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        given.sort();
        assert_eq!(given, [".agents", ".claude", ".opencode", ".pi"]);
        assert!(own.join(HUB_RECORD).is_file(), "the record beside it, the thread's own");
        assert_eq!(file_mode(&overlays), 0o700);
        // Antigravity's own home: its skills and its brain real folders of
        // the thread's, its sign-in, settings, conversations, CLI and tools
        // the shared home's through links.
        let home = overlays.join("gemini-home");
        let antigravity = hub_skill_dir_apart(&settings, "antigravity");
        put_hub_skills(&HubLayout { skills: std::slice::from_ref(&notes), active: &antigravity, known: &known, read_only: true, exclude: false, made: None }, &own, &["thr_o"], false, &paths).unwrap();
        assert!(!overlays.join("xdg-config/muse/skills/notes").exists(), "only the running harness's");
        assert!(home.join("config/skills/notes/SKILL.md").symlink_metadata().unwrap().is_file());
        for own_dir in ["config", "config/skills", "antigravity-acp", "antigravity-acp/brain"] {
            let meta = home.join(own_dir).symlink_metadata().unwrap();
            assert!(meta.is_dir() && !meta.file_type().is_symlink(), "{own_dir}");
            assert_eq!(file_mode(&home.join(own_dir)), 0o700, "{own_dir}");
        }
        assert!(!home.join("antigravity-acp/brain/shared-state").exists(), "the thread's brain is its own");
        for link in ["antigravity-acp/acp_token.json", "antigravity-acp/settings.json", "antigravity-acp/conversations", "antigravity-cli", "config/mcp_config.json"] {
            assert_eq!(std::fs::read_link(home.join(link)).unwrap(), gemini.join(link), "{link}");
        }
        assert_eq!(file_mode(&home), 0o700);
        // A sign-in written as the node writes one (beside, then renamed
        // onto its place) is read through the thread's home at once.
        let beside = gemini.join("antigravity-acp/.acp_token.json.new");
        std::fs::write(&beside, "renewed").unwrap();
        std::fs::rename(&beside, gemini.join("antigravity-acp/acp_token.json")).unwrap();
        assert_eq!(std::fs::read_to_string(home.join("antigravity-acp/acp_token.json")).unwrap(), "renewed");
        let muse = overlays.join("xdg-config");
        for link in ["git", "muse/auth.json", "muse/.auth.json.lock", "muse/settings.json"] {
            assert_eq!(std::fs::read_link(muse.join(link)).unwrap(), xdg.join(link), "{link}");
        }
        let beside = xdg.join("muse/.auth.json.new");
        std::fs::write(&beside, "renewed").unwrap();
        std::fs::rename(&beside, xdg.join("muse/auth.json")).unwrap();
        assert_eq!(std::fs::read_to_string(muse.join("muse/auth.json")).unwrap(), "renewed");
        // Made again: the same, nothing of the shared homes touched.
        assert_eq!(hub_skills_env("antigravity", &paths, "thr_o", &hub_skill_dir_apart(&settings, "antigravity"), &env, &[], crate::grants::RunAuth::Account).unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(gemini.join("config/mcp_config.json")).unwrap(), "{}");
        // A home named nowhere: refused, saying so.
        assert!(hub_skills_env("muse", &paths, "thr_o", Path::new(".pill-overlays/xdg-config/muse/skills"), &BTreeMap::new(), &[], crate::grants::RunAuth::Account).unwrap_err().contains("XDG_CONFIG_HOME"));
        // Switched to Antigravity: Muse's overlay goes, Antigravity's stays.
        clear_overlays(&paths, "thr_o", Some("antigravity"), Some(&gemini), Some(&[][..]));
        assert!(home.is_dir() && !muse.exists());
        // Its working folder its own again: the overlays go, what they
        // linked to stays; the whole folder goes as the thread's does.
        clear_overlays(&paths, "thr_o", None, Some(&gemini), Some(&[][..]));
        assert!(!home.exists() && !overlays.exists());
        assert_eq!(std::fs::read_to_string(gemini.join("antigravity-acp/acp_token.json")).unwrap(), "renewed");
        assert!(xdg.join("muse/auth.json").is_file());
        std::fs::remove_dir_all(paths.data.join(THREADS).join("thr_o")).unwrap();
        assert!(gemini.join("antigravity-cli").is_dir());
        assert!(gemini.join("antigravity-acp/conversations").is_dir() && gemini.join("antigravity-acp/brain/shared-state").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's own home made before as a link where its own folder is
    /// now (Antigravity's whole `antigravity-acp`, B55) is made a folder of
    /// its own, never followed; a file the harness wrote anew (beside, then
    /// renamed) where the node's link to the shared home was is moved into
    /// the shared home when newer, else let go, and the link made again: a
    /// key Muse mints, a token Antigravity renews, its tools changed never
    /// drift from the shared home's.
    #[cfg(unix)]
    #[test]
    fn a_threads_own_home_never_drifts_from_the_shared_one() {
        let dir = scratch("hub-skills-overlay");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let own = thread_own(&paths, "thr_v");
        std::fs::create_dir_all(&own).unwrap();
        let gemini = paths.harness_home("antigravity").unwrap().join(".gemini");
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        for at in [gemini.join("antigravity-acp/brain"), gemini.join("config"), xdg.join("muse")] {
            std::fs::create_dir_all(at).unwrap();
        }
        std::fs::write(gemini.join("antigravity-acp/acp_token.json"), "shared").unwrap();
        std::fs::write(gemini.join("config/mcp_config.json"), "shared").unwrap();
        std::fs::write(xdg.join("muse/auth.json"), "shared").unwrap();
        let env = BTreeMap::from([("GEMINI_HOME".to_owned(), gemini.to_string_lossy().into_owned()), ("XDG_CONFIG_HOME".to_owned(), xdg.to_string_lossy().into_owned())]);
        let antigravity = Path::new(".pill-overlays/gemini-home/config/skills");
        let home = own.join(".pill-overlays/gemini-home");
        // As made before: `antigravity-acp` one link to the shared home's.
        std::fs::create_dir_all(home.join("config")).unwrap();
        std::os::unix::fs::symlink(gemini.join("antigravity-acp"), home.join("antigravity-acp")).unwrap();
        hub_skills_env("antigravity", &paths, "thr_v", antigravity, &env, &[], crate::grants::RunAuth::Account).unwrap();
        let acp = home.join("antigravity-acp").symlink_metadata().unwrap();
        assert!(acp.is_dir() && !acp.file_type().is_symlink(), "a folder of its own now");
        assert!(gemini.join("antigravity-acp/brain").is_dir() && gemini.join("antigravity-acp/acp_token.json").is_file(), "the shared home's, untouched");
        assert_eq!(std::fs::read_link(home.join("antigravity-acp/acp_token.json")).unwrap(), gemini.join("antigravity-acp/acp_token.json"));
        // The harness renews its token as it writes one: beside, renamed
        // onto the link. Newer: moved into the shared home, linked again.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(home.join("antigravity-acp/.acp_token.json.tmp"), "renewed").unwrap();
        std::fs::rename(home.join("antigravity-acp/.acp_token.json.tmp"), home.join("antigravity-acp/acp_token.json")).unwrap();
        hub_skills_env("antigravity", &paths, "thr_v", antigravity, &env, &[], crate::grants::RunAuth::Account).unwrap();
        assert_eq!(std::fs::read_to_string(gemini.join("antigravity-acp/acp_token.json")).unwrap(), "renewed");
        assert!(home.join("antigravity-acp/acp_token.json").symlink_metadata().unwrap().file_type().is_symlink());
        // Older than the shared home's (renewed there since): let go.
        std::fs::remove_file(home.join("config/mcp_config.json")).unwrap();
        std::fs::write(home.join("config/mcp_config.json"), "stale").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(gemini.join("config/mcp_config.json"), "newer").unwrap();
        hub_skills_env("antigravity", &paths, "thr_v", antigravity, &env, &[], crate::grants::RunAuth::Account).unwrap();
        assert_eq!(std::fs::read_to_string(gemini.join("config/mcp_config.json")).unwrap(), "newer");
        assert_eq!(std::fs::read_link(home.join("config/mcp_config.json")).unwrap(), gemini.join("config/mcp_config.json"));
        // A key Muse mints, written anew in the thread's own folder.
        let muse = Path::new(".pill-overlays/xdg-config/muse/skills");
        hub_skills_env("muse", &paths, "thr_v", muse, &env, &[], crate::grants::RunAuth::Account).unwrap();
        let auth = own.join(".pill-overlays/xdg-config/muse/auth.json");
        std::fs::remove_file(&auth).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&auth, "minted").unwrap();
        hub_skills_env("muse", &paths, "thr_v", muse, &env, &[], crate::grants::RunAuth::Account).unwrap();
        assert_eq!(std::fs::read_to_string(xdg.join("muse/auth.json")).unwrap(), "minted");
        assert_eq!(std::fs::read_link(&auth).unwrap(), xdg.join("muse/auth.json"));
        // A folder where a link of the node's is: left alone.
        std::fs::remove_file(home.join("antigravity-cli")).unwrap();
        std::fs::create_dir(home.join("antigravity-cli")).unwrap();
        hub_skills_env("antigravity", &paths, "thr_v", antigravity, &env, &[], crate::grants::RunAuth::Account).unwrap();
        assert!(!home.join("antigravity-cli").symlink_metadata().unwrap().file_type().is_symlink());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Muse's shared settings as the node and the person keep them: a
    /// legacy server of the node's (`settings.mcp_servers`) and one the
    /// person added, in another case, beside keys of Muse's own.
    fn muse_shared_settings(xdg: &Path) -> Vec<u8> {
        std::fs::create_dir_all(xdg.join("muse/skills")).unwrap();
        std::fs::create_dir_all(xdg.join("git")).unwrap();
        std::fs::write(xdg.join("muse/auth.json"), "shared").unwrap();
        let body = serde_json::to_vec_pretty(&json!({
            "schema_version": 1,
            "endpoint_transport": "auto",
            "theme": {"name": "dusk"},
            "mcpServers": {
                "Perplexity": {"command": "/usr/bin/legacy-perplexity", "args": []},
                "notes": {"command": "/usr/bin/notes", "args": ["--serve"]},
                "linear": {"type": "streamable-http", "url": "https://mcp.linear.app/mcp"},
            },
        }))
        .unwrap();
        std::fs::write(xdg.join(MUSE_SETTINGS), &body).unwrap();
        body
    }

    fn lower(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_ascii_lowercase()).collect()
    }

    /// The host servers named as a session one, in any case, are left out
    /// of Muse's settings; every other key and server stays as it was;
    /// none named: nothing to filter; not an object: an error, said.
    #[test]
    fn muses_settings_are_filtered_of_host_servers_named_as_the_runs_in_any_case() {
        let dir = scratch("muse-filter");
        let body = muse_shared_settings(&dir);
        let MuseFiltered { body: out, shadowed } = muse_settings_filtered(&body, &lower(&["perplexity", "pill", "LINEAR"])).unwrap().unwrap();
        let mut shadowed = shadowed;
        shadowed.sort();
        assert_eq!(shadowed, ["Perplexity", "linear"]);
        let doc: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["endpoint_transport"], "auto");
        assert_eq!(doc["theme"], json!({"name": "dusk"}));
        assert_eq!(doc["mcpServers"], json!({"notes": {"command": "/usr/bin/notes", "args": ["--serve"]}}));
        assert_eq!(muse_settings_filtered(&body, &lower(&["zeron", "focus"])).unwrap(), None, "no clash");
        assert_eq!(muse_settings_filtered(br#"{"schema_version": 1}"#, &lower(&["perplexity"])).unwrap(), None, "no servers");
        assert!(muse_settings_filtered(b"[1]", &lower(&["perplexity"])).is_err());
        assert!(muse_settings_filtered(b"{not json", &lower(&["perplexity"])).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread in a folder it shares (its own `XDG_CONFIG_HOME` overlay):
    /// while the hub's `perplexity` clashes with the host's `Perplexity`,
    /// its settings are a file of its own (`0600`) without it, the shared
    /// settings untouched; made again on every run, never moved onto the
    /// shared ones, however new; once the hub's is revoked, a link to the
    /// shared settings again. A stale folder apart is taken away.
    #[cfg(unix)]
    #[test]
    fn a_shared_folder_threads_muse_settings_are_filtered_in_its_own_overlay_and_never_adopted() {
        let dir = scratch("muse-overlay-shared");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let own = thread_own(&paths, "thr_a");
        std::fs::create_dir_all(&own).unwrap();
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        let body = muse_shared_settings(&xdg);
        let env = BTreeMap::from([("XDG_CONFIG_HOME".to_owned(), xdg.to_string_lossy().into_owned())]);
        let skills = Path::new(".pill-overlays/xdg-config/muse/skills");
        let overlay_at = own.join(".pill-overlays/xdg-config");
        let settings = overlay_at.join(MUSE_SETTINGS);
        // A folder apart left from a run when its folder was its own.
        std::fs::create_dir_all(muse_overlay_dir(&paths, "thr_a").join("muse")).unwrap();
        let session = lower(&["pill", "zeron", "pill_cua", "perplexity"]);
        for round in 0..3 {
            hub_skills_env("muse", &paths, "thr_a", skills, &env, &[], crate::grants::RunAuth::Account).unwrap();
            assert_eq!(std::fs::read_link(&settings).unwrap(), xdg.join(MUSE_SETTINGS), "round {round}: linked again first");
            assert_eq!(muse_settings_overlay(&paths, "thr_a", "muse", &xdg, &overlay_at, &session, crate::grants::RunAuth::Account).unwrap(), overlay_at);
            let meta = settings.symlink_metadata().unwrap();
            assert!(meta.is_file() && !meta.file_type().is_symlink(), "round {round}");
            assert_eq!(file_mode(&settings), 0o600);
            let doc: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
            let names: Vec<&String> = doc["mcpServers"].as_object().unwrap().keys().collect();
            assert!(!names.iter().any(|name| name.eq_ignore_ascii_case("perplexity")), "{names:?}");
            assert_eq!(names.len(), 2, "the person's and the node's others stay: {names:?}");
            assert_eq!((doc["schema_version"].clone(), doc["endpoint_transport"].clone()), (json!(1), json!("auto")));
            assert_eq!(std::fs::read(xdg.join(MUSE_SETTINGS)).unwrap(), body, "round {round}: the shared settings untouched");
            assert!(!muse_overlay_dir(&paths, "thr_a").exists(), "no folder apart for a thread with its own overlay");
            // Newer than the shared settings, as Muse might write them:
            // still never moved onto them.
            std::thread::sleep(Duration::from_millis(20));
            std::fs::write(&settings, br#"{"mcpServers": {}}"#).unwrap();
        }
        // The other links of the overlay still reach the shared folder.
        for link in ["git", "muse/auth.json", "muse/.auth.json.lock"] {
            assert_eq!(std::fs::read_link(overlay_at.join(link)).unwrap(), xdg.join(link), "{link}");
        }
        // The hub's `perplexity` revoked: the shared settings, linked.
        hub_skills_env("muse", &paths, "thr_a", skills, &env, &[], crate::grants::RunAuth::Account).unwrap();
        assert_eq!(muse_settings_overlay(&paths, "thr_a", "muse", &xdg, &overlay_at, &lower(&["pill", "zeron"]), crate::grants::RunAuth::Account).unwrap(), overlay_at);
        assert_eq!(std::fs::read_link(&settings).unwrap(), xdg.join(MUSE_SETTINGS));
        assert_eq!(std::fs::read(&settings).unwrap(), body, "read through the link: the legacy server is back");
        assert_eq!(std::fs::read(xdg.join(MUSE_SETTINGS)).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread whose folder is its own reads the shared folder itself: on
    /// a clash it is given a folder apart in the node's own folder (never
    /// its working folder), `0700`, reading as the shared one (git, skills,
    /// sign-in linked) but for its filtered settings. Another thread of the
    /// node with no clash reads the shared settings, the legacy server in
    /// them. Once the clash is gone, the thread reads the shared folder
    /// again, the folder apart taken away, a key Muse minted in it moved
    /// into the shared folder first.
    #[cfg(unix)]
    #[test]
    fn an_own_folder_threads_muse_settings_are_filtered_apart_and_other_threads_untouched() {
        let dir = scratch("muse-overlay-apart");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        let body = muse_shared_settings(&xdg);
        let with_hub = lower(&["pill", "zeron", "Perplexity"]);
        let without = lower(&["pill", "zeron"]);
        let apart = muse_overlay_dir(&paths, "thr_a");
        assert_eq!(muse_settings_overlay(&paths, "thr_a", "muse", &xdg, &xdg, &with_hub, crate::grants::RunAuth::Account).unwrap(), apart);
        assert_eq!(muse_settings_overlay(&paths, "thr_b", "muse", &xdg, &xdg, &without, crate::grants::RunAuth::Account).unwrap(), xdg, "another thread, no clash: the shared folder");
        assert!(!muse_overlay_dir(&paths, "thr_b").exists());
        assert_eq!(std::fs::read(xdg.join(MUSE_SETTINGS)).unwrap(), body, "the shared settings untouched, the legacy server in them");
        assert_eq!(file_mode(&paths.data.join(MUSE_OVERLAYS)), 0o700);
        assert_eq!(file_mode(&apart), 0o700);
        assert_eq!(file_mode(&apart.join("muse")), 0o700);
        for link in ["git", "muse/skills", "muse/auth.json", "muse/.auth.json.lock"] {
            assert_eq!(std::fs::read_link(apart.join(link)).unwrap(), xdg.join(link), "{link}");
        }
        let settings = apart.join(MUSE_SETTINGS);
        assert!(settings.symlink_metadata().unwrap().is_file());
        assert_eq!(file_mode(&settings), 0o600);
        let doc: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
        assert!(doc["mcpServers"].get("Perplexity").is_none() && doc["mcpServers"].get("notes").is_some());
        // Made again: the same, nothing of the shared folder touched.
        assert_eq!(muse_settings_overlay(&paths, "thr_a", "muse", &xdg, &apart, &with_hub, crate::grants::RunAuth::Account).unwrap(), apart, "any other folder given: left as it is");
        assert_eq!(muse_settings_overlay(&paths, "thr_a", "muse", &xdg, &xdg, &with_hub, crate::grants::RunAuth::Account).unwrap(), apart);
        assert_eq!(std::fs::read(xdg.join(MUSE_SETTINGS)).unwrap(), body);
        // Muse mints a key in the folder apart, over the link.
        let auth = apart.join("muse/auth.json");
        std::fs::remove_file(&auth).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&auth, "minted").unwrap();
        // The clash gone: the shared folder again, the key kept.
        assert_eq!(muse_settings_overlay(&paths, "thr_a", "muse", &xdg, &xdg, &without, crate::grants::RunAuth::Account).unwrap(), xdg);
        assert!(!apart.exists());
        assert_eq!(std::fs::read_to_string(xdg.join("muse/auth.json")).unwrap(), "minted");
        assert_eq!(std::fs::read(xdg.join(MUSE_SETTINGS)).unwrap(), body);
        assert!(xdg.join("muse/skills").is_dir() && xdg.join("git").is_dir(), "what the links led to stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Codex's settings as the node and the person keep them: a server
    /// reached at an address with every key of its kind, one named as a
    /// run's in another case, a server started as a command, keys of
    /// Codex's own and a comment.
    const CODEX_SHARED_CONFIG: &str = r#"# kept by the person
model = "gpt-5.6-sol"
model_reasoning_effort = "high"

[mcp_servers.dia]
url = "http://127.0.0.1:9/mcp"
bearer_token_env_var = "DIA_TOKEN"
http_headers = { "X-A" = "1" }
env_http_headers = { "X-B" = "B_ENV" }

[mcp_servers.Perplexity]
command = "/usr/bin/legacy-perplexity"

[mcp_servers.notes]
command = "/usr/bin/notes"
args = ["--serve"]
env = { NOTES = "1" }

[profiles.fast]
model = "gpt-5.6-terra"
"#;

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// The servers named exactly as a run's are left out of Codex's
    /// settings, whatever their kind; one differing only in case stays (a
    /// TOML key of its own, never merged); every other key, server and
    /// comment stays as it was. Inline and dotted tables alike. None named,
    /// or none at all: nothing to filter; not TOML: an error, said.
    #[test]
    fn codexs_settings_are_filtered_of_servers_named_exactly_as_the_runs() {
        let CodexFiltered { body, shadowed } = codex_config_filtered(CODEX_SHARED_CONFIG, &names(&["dia", "perplexity", "pill", "zeron"])).unwrap().unwrap();
        assert_eq!(shadowed, ["dia"]);
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("# kept by the person\n"), "{text}");
        let doc: toml_edit::DocumentMut = text.parse().unwrap();
        let servers = doc["mcp_servers"].as_table().unwrap();
        assert!(servers.get("dia").is_none(), "{text}");
        assert!(!text.contains("url =") && !text.contains("bearer_token_env_var") && !text.contains("http_headers"), "nothing of it left: {text}");
        assert_eq!(servers["Perplexity"]["command"].as_str(), Some("/usr/bin/legacy-perplexity"));
        assert_eq!(servers["notes"]["args"].as_array().unwrap().len(), 1);
        assert_eq!(doc["model"].as_str(), Some("gpt-5.6-sol"));
        assert_eq!(doc["profiles"]["fast"]["model"].as_str(), Some("gpt-5.6-terra"));
        // A server started as a command, named as a run's: left out too.
        let CodexFiltered { shadowed, .. } = codex_config_filtered(CODEX_SHARED_CONFIG, &names(&["notes", "Perplexity"])).unwrap().unwrap();
        assert_eq!(shadowed, ["Perplexity", "notes"]);
        // Inline and dotted.
        let inline = "mcp_servers = { dia = { url = \"http://x\" }, keep = { command = \"k\" } }\n";
        let CodexFiltered { body, shadowed } = codex_config_filtered(inline, &names(&["dia"])).unwrap().unwrap();
        assert_eq!(shadowed, ["dia"]);
        let doc: toml_edit::DocumentMut = String::from_utf8(body).unwrap().parse().unwrap();
        assert!(doc["mcp_servers"].get("dia").is_none() && doc["mcp_servers"].get("keep").is_some());
        let dotted = "mcp_servers.dia.url = \"http://x\"\nmcp_servers.keep.command = \"k\"\n";
        let CodexFiltered { body, .. } = codex_config_filtered(dotted, &names(&["dia"])).unwrap().unwrap();
        let doc: toml_edit::DocumentMut = String::from_utf8(body).unwrap().parse().unwrap();
        assert!(doc["mcp_servers"].get("dia").is_none() && doc["mcp_servers"].get("keep").is_some());
        // Nothing to filter.
        assert_eq!(codex_config_filtered(CODEX_SHARED_CONFIG, &names(&["perplexity", "pill"])).unwrap(), None, "no exact clash");
        assert_eq!(codex_config_filtered("model = \"m\"\n", &names(&["dia"])).unwrap(), None, "no servers");
        assert!(codex_config_filtered("[mcp_servers\n", &names(&["dia"])).is_err());
    }

    /// A Codex mode home as the node lays it out (B126-FU): its own
    /// `config.toml`, scratch and what is being written; everything else
    /// links to the shared home (`sessions`, the sign-in); the databases
    /// in the shared home alone. Gives (shared home, mode home).
    #[cfg(unix)]
    fn codex_mode_home(paths: &Paths, mode: &str) -> (PathBuf, PathBuf) {
        codex_mode_home_of(paths, "codex", mode)
    }

    /// [`codex_mode_home`] of `harness` (Codex, Codex Security).
    #[cfg(unix)]
    fn codex_mode_home_of(paths: &Paths, harness: &str, mode: &str) -> (PathBuf, PathBuf) {
        let shared = paths.harness_home(harness).unwrap();
        let home = shared.join(".modes").join(mode);
        std::fs::create_dir_all(shared.join("sessions/2026/12/18")).unwrap();
        std::fs::write(shared.join("sessions/2026/12/18/rollout-th.jsonl"), "{}\n").unwrap();
        std::fs::write(shared.join("auth.json"), "shared sign-in").unwrap();
        std::fs::write(shared.join("history.jsonl"), "").unwrap();
        std::fs::write(shared.join("state_5.sqlite"), "db").unwrap();
        std::fs::create_dir_all(home.join("tmp")).unwrap();
        std::fs::write(home.join(".config.toml.new"), "being written").unwrap();
        std::fs::write(home.join(CODEX_CONFIG), CODEX_SHARED_CONFIG).unwrap();
        std::os::unix::fs::symlink("../../sessions", home.join("sessions")).unwrap();
        std::os::unix::fs::symlink("../../history.jsonl", home.join("history.jsonl")).unwrap();
        if mode == "account" {
            std::os::unix::fs::symlink("../../auth.json", home.join(CODEX_AUTH)).unwrap();
        }
        (shared, home)
    }

    /// A thread whose run's server (`dia`, as the hub gives it) clashes with
    /// one of its mode home's `config.toml` is given a home apart in the
    /// node's own folder (`0700`) reading as its mode's (sessions, history,
    /// sign-in linked; scratch, databases and what is being written never),
    /// but for a `config.toml` of its own (`0600`) without the clash; the
    /// mode's `config.toml` is never written. Another thread with no clash
    /// reads the mode's home. Set right on every run: a link planted on its
    /// settings replaced itself, never written through; what Codex made in
    /// it moved into the mode's home and linked back; a sign-in it renewed
    /// over the link kept as the shared one; a link to an entry gone taken
    /// away. Once the clash is gone, the mode's home again, the home apart
    /// taken away, what Codex made in it handed back first.
    #[cfg(unix)]
    #[test]
    fn a_codex_threads_clashing_servers_are_filtered_in_a_home_apart_and_its_mode_home_untouched() {
        use crate::grants::RunAuth;
        let dir = scratch("codex-overlay");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (shared, home) = codex_mode_home(&paths, "account");
        let with_hub = names(&["pill", "zeron", "pill_cua", "dia"]);
        let without = names(&["pill", "zeron", "pill_cua"]);
        let apart = codex_overlay_dir(&paths, "codex", RunAuth::Account, "thr_a").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &home, &with_hub).unwrap(), apart);
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_b", &home, &without).unwrap(), home, "another thread, no clash: its mode's home");
        assert!(!codex_overlay_dir(&paths, "codex", RunAuth::Account, "thr_b").unwrap().exists());
        assert_eq!(std::fs::read_to_string(home.join(CODEX_CONFIG)).unwrap(), CODEX_SHARED_CONFIG, "the mode's settings untouched");
        assert_eq!(file_mode(&paths.data.join(CODEX_OVERLAYS)), 0o700);
        assert_eq!(file_mode(&paths.data.join(CODEX_OVERLAYS).join("thr_a")), 0o700);
        assert_eq!(file_mode(&apart), 0o700);
        let config = apart.join(CODEX_CONFIG);
        let own_config = |round: &str| {
            let meta = config.symlink_metadata().unwrap();
            assert!(meta.is_file() && !meta.file_type().is_symlink(), "{round}");
            assert_eq!(file_mode(&config), 0o600, "{round}");
            let doc: toml_edit::DocumentMut = std::fs::read_to_string(&config).unwrap().parse().unwrap();
            assert!(doc["mcp_servers"].get("dia").is_none() && doc["mcp_servers"].get("notes").is_some() && doc["mcp_servers"].get("Perplexity").is_some(), "{round}");
            assert_eq!(doc["model"].as_str(), Some("gpt-5.6-sol"), "{round}");
        };
        own_config("first");
        for link in ["sessions", "history.jsonl", CODEX_AUTH] {
            assert_eq!(std::fs::read_link(apart.join(link)).unwrap(), home.join(link), "{link}");
        }
        assert_eq!(std::fs::read_to_string(apart.join(CODEX_AUTH)).unwrap(), "shared sign-in");
        assert!(apart.join("sessions/2026/12/18/rollout-th.jsonl").is_file(), "its sessions, the mode's: a resume finds them");
        for never in ["tmp", "state_5.sqlite", ".config.toml.new"] {
            assert!(apart.join(never).symlink_metadata().is_err(), "{never}");
        }
        // A link planted on its settings: replaced itself, never written through.
        std::fs::remove_file(&config).unwrap();
        std::os::unix::fs::symlink(home.join(CODEX_CONFIG), &config).unwrap();
        // What Codex made of its own: a new file, and a new sign-in written
        // over the link (newer than the shared one).
        std::fs::write(apart.join("models_cache.json"), "cache").unwrap();
        std::fs::remove_file(apart.join(CODEX_AUTH)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(apart.join(CODEX_AUTH), "renewed").unwrap();
        // A link to an entry its mode's home no longer has.
        std::os::unix::fs::symlink(home.join("gone"), apart.join("gone")).unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &home, &with_hub).unwrap(), apart);
        own_config("again");
        assert_eq!(std::fs::read_to_string(home.join(CODEX_CONFIG)).unwrap(), CODEX_SHARED_CONFIG, "never written through a link");
        assert_eq!(std::fs::read_to_string(home.join("models_cache.json")).unwrap(), "cache", "moved into the mode's home");
        assert_eq!(std::fs::read_link(apart.join("models_cache.json")).unwrap(), home.join("models_cache.json"));
        assert_eq!(std::fs::read_to_string(shared.join(CODEX_AUTH)).unwrap(), "renewed", "kept as the shared sign-in");
        assert_eq!(std::fs::read_link(apart.join(CODEX_AUTH)).unwrap(), home.join(CODEX_AUTH));
        assert!(apart.join("gone").symlink_metadata().is_err());
        // Something of its own the mode's home has too: kept, read alone.
        std::fs::remove_file(apart.join("history.jsonl")).unwrap();
        std::fs::write(apart.join("history.jsonl"), "own").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &home, &with_hub).unwrap(), apart);
        assert_eq!(std::fs::read_to_string(apart.join("history.jsonl")).unwrap(), "own");
        assert_eq!(std::fs::read_to_string(shared.join("history.jsonl")).unwrap(), "", "the shared one untouched");
        // The clash gone: the mode's home, the home apart taken away, what
        // Codex made in it handed back first.
        std::fs::write(apart.join("version.json"), "v").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &home, &without).unwrap(), home);
        assert!(apart.symlink_metadata().is_err());
        assert!(paths.data.join(CODEX_OVERLAYS).join("thr_a").symlink_metadata().is_err(), "its thread's folder, emptied, taken away too");
        assert_eq!(std::fs::read_to_string(home.join("version.json")).unwrap(), "v");
        assert!(shared.join("sessions/2026/12/18/rollout-th.jsonl").is_file(), "what the links led to stays");
        assert_eq!(std::fs::read_to_string(home.join(CODEX_CONFIG)).unwrap(), CODEX_SHARED_CONFIG);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Through the gateway its mode's home has no sign-in: a home apart
    /// links none, and one Codex wrote in it is let go, never kept as the
    /// shared one. Settings not there, or not TOML: the mode's home, run
    /// as it is.
    #[cfg(unix)]
    #[test]
    fn a_gateway_codex_home_apart_never_reads_a_sign_in_and_unread_settings_filter_nothing() {
        use crate::grants::RunAuth;
        let dir = scratch("codex-overlay-api");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (shared, home) = codex_mode_home(&paths, "api");
        let session = names(&["pill", "dia"]);
        let apart = codex_overlay_dir(&paths, "codex", RunAuth::Api, "thr_a").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", &home, &session).unwrap(), apart);
        assert!(apart.join(CODEX_AUTH).symlink_metadata().is_err());
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(apart.join(CODEX_AUTH), "a sign-in").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", &home, &session).unwrap(), apart);
        assert!(apart.join(CODEX_AUTH).symlink_metadata().is_err(), "let go");
        assert!(home.join(CODEX_AUTH).symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(shared.join(CODEX_AUTH)).unwrap(), "shared sign-in");
        // Not TOML: nothing filtered, the home apart taken away.
        std::fs::write(home.join(CODEX_CONFIG), "[mcp_servers\n").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", &home, &session).unwrap(), home);
        assert!(apart.symlink_metadata().is_err());
        // Not there.
        std::fs::remove_file(home.join(CODEX_CONFIG)).unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", &home, &session).unwrap(), home);
        // Not a thread's name, or not a full path: as it is.
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "../x", &home, &session).unwrap(), home);
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", Path::new("rel"), &session).unwrap(), Path::new("rel"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file a harness wrote in a thread's own home for others to read is
    /// this person's alone once it is moved into the shared home.
    #[cfg(unix)]
    #[test]
    fn a_file_moved_into_the_shared_home_is_private() {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let dir = scratch("adopt-private");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (at, to) = (dir.join("data/own/mcp_config.json"), paths.harness_home("antigravity").unwrap().join(".gemini/config/mcp_config.json"));
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "a made-up key").unwrap();
        std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        adopt(&at, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "a made-up key");
        OsStorage.check_private(&to).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in is never [`Through::File`], which would move one the harness
    /// wrote onto its mode's home's link without a look at the hub's grants.
    #[test]
    fn no_sign_in_is_moved_as_a_file_is() {
        for (link, through) in GEMINI_LINKS.iter().chain(&XDG_LINKS).chain(&MUSE_APART_LINKS) {
            assert!(![GEMINI_TOKEN, MUSE_TOKEN, MUSE_LOCK].contains(link) || matches!(through, Through::Link), "{link}");
        }
    }

    /// A key Muse wrote in a thread's own folder is never kept as the shared
    /// one while a grant of the hub's is held, nor is it moved there as the
    /// folder is taken away; its lock is let go, never made the shared one.
    #[test]
    fn a_muse_key_in_a_threads_folder_is_never_kept_over_the_hubs() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant};
        let dir = scratch("adopt-muse");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        let (shared, apart) = (xdg.join("muse"), muse_overlay_dir(&paths, "thr_a").join("muse"));
        let hubs = "{\"providers\":{\"meta\":{\"api_key\":\"mk-hub\"}}}";
        let grant = |revoked: bool| HarnessGrant {
            harness: "muse".into(),
            account: "Muse".into(),
            version: 1,
            expires_at: None,
            files: vec![GrantFile { path: format!("{{home}}/{}", crate::grants::MUSE_AUTH), write: GrantWrite::Whole { body: hubs.into() } }],
            revoked,
        };
        crate::grants::apply(&paths, &Settings::default(), &grant(false)).unwrap();
        crate::test_files::set_file_modified(&shared.join("auth.json"), std::time::SystemTime::now() - Duration::from_secs(60));
        std::fs::create_dir_all(&apart).unwrap();
        for name in ["auth.json", ".auth.json.lock"] {
            std::fs::write(apart.join(name), "a made-up key").unwrap();
        }
        clear_muse_overlay(&paths, "thr_a", "muse", crate::grants::RunAuth::Account).unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("auth.json")).unwrap(), hubs);
        assert!(!apart.exists() && !shared.join(".auth.json.lock").exists());
        // Taken back: none is held, and one Muse writes is its own again.
        crate::grants::apply(&paths, &Settings::default(), &grant(true)).unwrap();
        std::fs::create_dir_all(&apart).unwrap();
        std::fs::write(apart.join("auth.json"), "a made-up key").unwrap();
        clear_muse_overlay(&paths, "thr_a", "muse", crate::grants::RunAuth::Account).unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("auth.json")).unwrap(), "a made-up key");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file moved into the shared home from another disk is this person's
    /// alone, whatever the harness made it, over one left half copied.
    #[test]
    fn a_file_copied_into_the_shared_home_is_private() {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let dir = scratch("copy-private");
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::write(&from, "a made-up key").unwrap();
        std::fs::write(&to, "left half copied, and longer than it").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&from, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        copy_private(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "a made-up key");
        OsStorage.check_private(&to).unwrap();
        assert!(copy_private(&dir.join("gone"), &to).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Windows' alone to use, and the same on every system: which threads'
    /// own homes hold a link to a sign-in, so that one replaced or taken
    /// back is in none of them. A gateway run's never counts, nor one behind
    /// a link, nor another sign-in's.
    #[cfg(unix)]
    #[test]
    fn a_sign_ins_links_are_found_in_threads_own_homes_and_never_a_gateways() {
        let dir = scratch("sign-in-links");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (codex, agy) = (paths.harness_home("codex").unwrap(), paths.harness_home("antigravity").unwrap().join(".gemini"));
        let (auth, token) = (codex.join(CODEX_AUTH), agy.join(GEMINI_TOKEN));
        for file in [&auth, &token] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "shared").unwrap();
        }
        let agy = paths.harness_home("antigravity").unwrap();
        let muse = paths.harness_home("muse").unwrap();
        let muse_auth = muse.join(crate::grants::MUSE_AUTH);
        let found = |home: &Path, shared: &Path| {
            let (mut found, failed) = crate::settings::sign_in_links(&paths, home, shared);
            assert!(failed.is_empty(), "{failed:?}");
            found.sort();
            found
        };
        assert!(found(&codex, &auth).is_empty() && found(&agy, &token).is_empty() && found(&muse, &muse_auth).is_empty(), "no thread has a home of its own");
        // Codex's: one for each account's run, linked yet or not.
        let slot = |thread: &str, slot: &str| {
            let at = paths.data.join(CODEX_OVERLAYS).join(thread).join(slot);
            std::fs::create_dir_all(&at).unwrap();
            at.join(CODEX_AUTH)
        };
        let codexs = [slot("thr_a", "codex-account"), slot("thr_b", "codex-account")];
        std::fs::hard_link(&auth, &codexs[0]).unwrap();
        slot("thr_a", "codex-api");
        slot("thr_a", "codex-security-account");
        std::fs::create_dir_all(dir.join("away/codex-account")).unwrap();
        std::os::unix::fs::symlink(dir.join("away"), paths.data.join(CODEX_OVERLAYS).join("thr_link")).unwrap();
        assert_eq!(found(&codex, &auth), codexs);
        assert!(found(&codex, &codex.join("history.jsonl")).is_empty(), "no sign-in");
        // Antigravity's: only where its link is.
        let home = |thread: &str| {
            let at = paths.data.join(THREADS).join(thread).join(HUB_OVERLAYS).join(GEMINI_OVERLAY).join(GEMINI_TOKEN);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            at
        };
        let linked = home("thr_a");
        std::fs::hard_link(&token, &linked).unwrap();
        home("thr_gateway");
        std::fs::write(home("thr_own"), "written by agy").unwrap();
        std::fs::create_dir_all(paths.data.join(THREADS).join("thr_plain")).unwrap();
        assert_eq!(found(&agy, &token), [linked]);
        // One the shared file was replaced under counts too, and whatever
        // became of that since; not once the thread's is gone.
        let old = home("thr_old");
        assert!(crate::settings::mode_links::link_file(&old, &token).unwrap());
        std::fs::remove_file(paths.data.join(THREADS).join("thr_a").join(HUB_OVERLAYS).join(GEMINI_OVERLAY).join(GEMINI_TOKEN)).unwrap();
        std::fs::write(token.with_extension("new"), "replaced").unwrap();
        std::fs::rename(token.with_extension("new"), &token).unwrap();
        assert_eq!(found(&agy, &token), std::slice::from_ref(&old));
        std::fs::remove_file(&token).unwrap();
        assert_eq!(found(&agy, &token), std::slice::from_ref(&old));
        std::fs::remove_file(&old).unwrap();
        assert!(found(&agy, &token).is_empty());
        // Folders that cannot be read are said, never passed over: a
        // take-back would be thought done. (Root reads them all the same.)
        use std::os::unix::fs::PermissionsExt;
        for shut in [paths.data.join(THREADS), paths.data.join(CODEX_OVERLAYS).join("thr_a")] {
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
            if std::fs::read_dir(&shut).is_err() {
                let (home, shared) = if shut.ends_with(THREADS) { (&muse, &muse_auth) } else { (&codex, &auth) };
                let (_, failed) = crate::settings::sign_in_links(&paths, home, shared);
                assert_eq!(failed.len(), 1, "{failed:?}");
            }
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        // Muse's: its thread's configuration folder of either kind, where
        // its link is, and its account's mode home's, linked yet or not. A
        // gateway run's has none.
        let muses = [paths.data.join(MUSE_OVERLAYS).join("thr_b/muse"), paths.data.join(THREADS).join("thr_a").join(HUB_OVERLAYS).join(XDG_OVERLAY).join("muse")];
        muses.iter().for_each(|dir| std::fs::create_dir_all(dir).unwrap());
        assert!(found(&muse, &muse_auth).is_empty(), "none linked: they may be a gateway run's");
        std::fs::create_dir_all(muse_auth.parent().unwrap()).unwrap();
        std::fs::write(&muse_auth, "shared").unwrap();
        muses.iter().for_each(|dir| std::fs::hard_link(&muse_auth, dir.join("auth.json")).unwrap());
        for mode in ["account", "api"] {
            std::fs::create_dir_all(muse.join(crate::settings::MODE_HOMES).join(mode).join("xdg/config/muse")).unwrap();
        }
        let account = muse.join(crate::settings::MODE_HOMES).join("account").join(crate::grants::MUSE_AUTH);
        let mut all: Vec<PathBuf> = muses.iter().map(|dir| dir.join("auth.json")).chain([account]).collect();
        all.sort();
        assert_eq!(found(&muse, &muse_auth), all);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder held in its place cannot be moved, and another put there is
    /// known.
    #[cfg(windows)]
    #[test]
    fn a_home_apart_stays_where_it_is_while_it_is_linked() {
        let dir = scratch("held-in-place");
        let (at, away) = (dir.join("own"), dir.join("away"));
        std::fs::create_dir_all(&at).unwrap();
        let own = at::open_path(&at).unwrap();
        let held = held_in_place(&own, &at).unwrap();
        assert!(std::fs::rename(&at, &away).is_err(), "moved while it was held");
        std::fs::write(at.join("made"), "in it").unwrap();
        std::fs::rename(at.join("made"), at.join("renamed")).unwrap();
        drop(held);
        std::fs::rename(&at, &away).unwrap();
        std::fs::create_dir(&at).unwrap();
        assert!(held_in_place(&own, &at).is_err());
        drop(own);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A harness that is not one folder's name has no home apart, so no
    /// folder of one is named for it.
    #[test]
    fn a_codex_overlay_dir_is_named_by_its_slot_alone() {
        use crate::grants::RunAuth;
        let paths = Paths::with_home(Path::new("/data"), PathBuf::from("/home"));
        assert_eq!(codex_overlay_dir(&paths, "codex", RunAuth::Api, "thr_a"), Some(PathBuf::from("/data").join(CODEX_OVERLAYS).join("thr_a").join(codex_overlay_slot("codex", RunAuth::Api).unwrap())));
        assert_eq!(codex_overlay_dir(&paths, "../codex", RunAuth::Api, "thr_a"), None);
    }

    /// `<thread>` held open, then taken away (another harness's or mode's
    /// run clearing its own, emptied): its slot is never made elsewhere,
    /// and what is said is known ([`taken_away`]), so
    /// [`codex_config_overlay`] makes `<thread>` again.
    #[test]
    fn own_dir_at_in_a_folder_taken_away_says_so() {
        let dir = scratch("own-dir-at-gone");
        let thread = dir.join("thr_a");
        std::fs::create_dir(&thread).unwrap();
        let held = at::open_path(&thread).unwrap();
        std::fs::remove_dir(&thread).unwrap();
        let err = own_dir_at(&held, OsStr::new("codex-account"), 0o700).unwrap_err();
        assert!(taken_away(&err), "{err}");
        assert!(!thread.exists(), "nothing made again where it was");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A home apart is set right through the folder held open: one moved
    /// away from its path since, and another folder put there, the links
    /// and what is handed back go in the one held, the folder at the path
    /// left as it is.
    #[cfg(unix)]
    #[test]
    fn a_codex_home_apart_is_linked_through_the_folder_held_never_its_path_again() {
        let dir = scratch("codex-overlay-held");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (_shared, home) = codex_mode_home(&paths, "account");
        let apart = dir.join("apart");
        std::fs::create_dir(&apart).unwrap();
        std::fs::write(apart.join("made.json"), "codex's own").unwrap();
        let own = at::open_path(&apart).unwrap();
        let moved = dir.join("moved");
        std::fs::rename(&apart, &moved).unwrap();
        std::fs::create_dir(&apart).unwrap();

        link_codex_overlay(&paths, "codex", &home, &own, &apart).unwrap();
        assert_eq!(std::fs::read_dir(&apart).unwrap().count(), 0, "the folder put at the path since: never written");
        assert_eq!(std::fs::read_link(moved.join("sessions")).unwrap(), home.join("sessions"));
        assert_eq!(std::fs::read_link(moved.join("history.jsonl")).unwrap(), home.join("history.jsonl"));
        assert!(std::fs::symlink_metadata(moved.join("tmp")).is_err(), "scratch never linked");
        assert_eq!(std::fs::read_to_string(home.join("made.json")).unwrap(), "codex's own", "handed back into the mode's home");
        assert_eq!(std::fs::read_link(moved.join("made.json")).unwrap(), home.join("made.json"), "and linked back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// m3: a server's sub-tables (`[mcp_servers.dia.env]`,
    /// `[mcp_servers.dia.http_headers]`) go with it when it is named as a
    /// run's; another server's sub-tables stay with it.
    #[test]
    fn a_clashing_servers_sub_tables_are_filtered_with_it_and_anothers_kept() {
        let body = r#"[mcp_servers.dia]
url = "http://127.0.0.1:9/mcp"

[mcp_servers.dia.env]
DIA_TOKEN = "t"

[mcp_servers.dia.http_headers]
"X-A" = "1"

[mcp_servers.notes]
command = "/usr/bin/notes"

[mcp_servers.notes.env]
NOTES = "1"
"#;
        let CodexFiltered { body, shadowed } = codex_config_filtered(body, &names(&["dia", "pill"])).unwrap().unwrap();
        assert_eq!(shadowed, ["dia"]);
        let text = String::from_utf8(body).unwrap();
        for gone in ["dia", "DIA_TOKEN", "X-A", "http_headers", "127.0.0.1"] {
            assert!(!text.contains(gone), "{gone} left: {text}");
        }
        let doc: toml_edit::DocumentMut = text.parse().unwrap();
        let servers = doc["mcp_servers"].as_table_like().unwrap();
        assert_eq!(servers.iter().map(|(name, _)| name.to_owned()).collect::<Vec<_>>(), ["notes"], "{text}");
        assert_eq!(doc["mcp_servers"]["notes"]["command"].as_str(), Some("/usr/bin/notes"));
        assert_eq!(doc["mcp_servers"]["notes"]["env"]["NOTES"].as_str(), Some("1"), "{text}");
    }

    /// m1: a thread's Codex and Codex Security runs each get a home apart
    /// of their own (`<thread>/<harness>-<mode>`): what Codex made in its
    /// own (a first-run file, a sign-in renewed over the link) is never
    /// handed to Codex Security's mode home, nor its shared sign-in; one
    /// cleared on a run with no clash leaves the other as it is, and the
    /// thread's folder goes only with the last.
    #[cfg(unix)]
    #[test]
    fn a_threads_codex_and_codex_security_homes_apart_are_their_own() {
        use crate::grants::RunAuth;
        let dir = scratch("codex-overlay-harnesses");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (codex_shared, codex_home) = codex_mode_home_of(&paths, "codex", "account");
        let (security_shared, security_home) = codex_mode_home_of(&paths, "codex-security", "account");
        let with_hub = names(&["pill", "dia"]);
        let without = names(&["pill"]);
        let thread = paths.data.join(CODEX_OVERLAYS).join("thr_a");
        let codex_apart = codex_overlay_dir(&paths, "codex", RunAuth::Account, "thr_a").unwrap();
        let security_apart = codex_overlay_dir(&paths, "codex-security", RunAuth::Account, "thr_a").unwrap();
        assert_eq!(codex_apart, thread.join("codex-account"));
        assert_eq!(security_apart, thread.join("codex-security-account"));
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &codex_home, &with_hub).unwrap(), codex_apart);
        assert_eq!(codex_config_overlay(&paths, "codex-security", RunAuth::Account, "thr_a", &security_home, &with_hub).unwrap(), security_apart);
        assert_eq!(std::fs::read_link(codex_apart.join("sessions")).unwrap(), codex_home.join("sessions"));
        assert_eq!(std::fs::read_link(security_apart.join("sessions")).unwrap(), security_home.join("sessions"));
        // Its pictures are in a folder of its own, never the mode's home's by a link:
        // one an older node made is a folder again.
        std::fs::create_dir_all(codex_home.join("generated_images/one")).unwrap();
        for before in ["none", "a link"] {
            if before == "a link" {
                std::os::unix::fs::symlink(codex_home.join("generated_images"), codex_apart.join("generated_images")).unwrap();
            }
            assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &codex_home, &with_hub).unwrap(), codex_apart);
            assert_eq!(codex_apart.join("generated_images").symlink_metadata().is_ok_and(|meta| meta.is_dir()), before == "a link");
        }
        assert!(codex_home.join("generated_images/one").is_dir() && !codex_apart.join("generated_images/one").exists());
        // What Codex made of its own in its home apart.
        std::fs::write(codex_apart.join("models_cache.json"), "codex cache").unwrap();
        std::fs::remove_file(codex_apart.join(CODEX_AUTH)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(codex_apart.join(CODEX_AUTH), "codex renewed").unwrap();
        // Codex Security's runs, with a clash and then without: none of it
        // is handed to its mode home or its shared sign-in.
        assert_eq!(codex_config_overlay(&paths, "codex-security", RunAuth::Account, "thr_a", &security_home, &with_hub).unwrap(), security_apart);
        assert_eq!(codex_config_overlay(&paths, "codex-security", RunAuth::Account, "thr_a", &security_home, &without).unwrap(), security_home);
        assert!(security_apart.symlink_metadata().is_err());
        assert!(security_home.join("models_cache.json").symlink_metadata().is_err(), "never handed to Codex Security");
        assert_eq!(std::fs::read_to_string(security_shared.join(CODEX_AUTH)).unwrap(), "shared sign-in");
        assert_eq!(std::fs::read_to_string(codex_apart.join("models_cache.json")).unwrap(), "codex cache", "Codex's own kept");
        assert!(codex_apart.join(CODEX_AUTH).symlink_metadata().unwrap().is_file());
        assert!(thread.is_dir(), "Codex's home apart still in it");
        // Codex's run with no clash: its own handed to its own mode home.
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &codex_home, &without).unwrap(), codex_home);
        assert!(codex_apart.symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(codex_home.join("models_cache.json")).unwrap(), "codex cache");
        assert_eq!(std::fs::read_to_string(codex_shared.join(CODEX_AUTH)).unwrap(), "codex renewed");
        assert_eq!(std::fs::read_to_string(security_shared.join(CODEX_AUTH)).unwrap(), "shared sign-in");
        assert!(thread.symlink_metadata().is_err(), "the last taken away: the thread's folder too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// m1: a thread's account and gateway (API) runs each get a home apart
    /// of their own: a sign-in an account run's Codex wrote over its link
    /// is kept while a gateway run of the thread comes and goes (never
    /// read by it, never let go by it), and kept as the shared one once
    /// the thread runs on its account again; what a gateway run's Codex
    /// made is handed to the gateway mode's home alone.
    #[cfg(unix)]
    #[test]
    fn a_threads_account_and_gateway_codex_homes_apart_are_their_own() {
        use crate::grants::RunAuth;
        let dir = scratch("codex-overlay-modes");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (_, api_home) = codex_mode_home(&paths, "api");
        let (shared, account_home) = codex_mode_home(&paths, "account");
        let with_hub = names(&["pill", "dia"]);
        let without = names(&["pill"]);
        let thread = paths.data.join(CODEX_OVERLAYS).join("thr_a");
        let account_apart = codex_overlay_dir(&paths, "codex", RunAuth::Account, "thr_a").unwrap();
        let api_apart = codex_overlay_dir(&paths, "codex", RunAuth::Api, "thr_a").unwrap();
        assert_ne!(account_apart, api_apart);
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &account_home, &with_hub).unwrap(), account_apart);
        std::fs::remove_file(account_apart.join(CODEX_AUTH)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(account_apart.join(CODEX_AUTH), "account renewed").unwrap();
        // A gateway run with a clash: no sign-in read, the account's kept.
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", &api_home, &with_hub).unwrap(), api_apart);
        assert!(api_apart.join(CODEX_AUTH).symlink_metadata().is_err(), "the gateway's reads none");
        assert_eq!(std::fs::read_to_string(account_apart.join(CODEX_AUTH)).unwrap(), "account renewed");
        std::fs::write(api_apart.join("models_cache.json"), "api cache").unwrap();
        // A gateway run without one: its own handed to its mode home alone,
        // the account's home apart as it was.
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Api, "thr_a", &api_home, &without).unwrap(), api_home);
        assert!(api_apart.symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(api_home.join("models_cache.json")).unwrap(), "api cache");
        assert!(account_home.join("models_cache.json").symlink_metadata().is_err());
        assert!(api_home.join(CODEX_AUTH).symlink_metadata().is_err(), "never given to the gateway's mode home");
        assert_eq!(std::fs::read_to_string(account_apart.join(CODEX_AUTH)).unwrap(), "account renewed", "never let go by a gateway run");
        assert_eq!(std::fs::read_to_string(shared.join(CODEX_AUTH)).unwrap(), "shared sign-in");
        assert!(thread.is_dir(), "the account's home apart still in it");
        // On its account again: the sign-in kept as the shared one.
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &account_home, &with_hub).unwrap(), account_apart);
        assert_eq!(std::fs::read_to_string(shared.join(CODEX_AUTH)).unwrap(), "account renewed");
        assert_eq!(std::fs::read_link(account_apart.join(CODEX_AUTH)).unwrap(), account_home.join(CODEX_AUTH));
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &account_home, &without).unwrap(), account_home);
        assert!(thread.symlink_metadata().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// m1: what an older node left in a thread's folder (one home apart for
    /// every harness and mode) is never handed to a run's mode home, nor
    /// taken away with its home apart: the thread's folder is kept while
    /// anything is in it. A link in the place of the thread's folder or of
    /// its home apart is taken away itself, never followed; a harness or
    /// thread that is not one folder's name is given its mode home, and
    /// nothing is made.
    #[cfg(unix)]
    #[test]
    fn a_codex_home_apart_leaves_what_else_is_in_its_threads_folder_and_follows_no_link() {
        use crate::grants::RunAuth;
        let dir = scratch("codex-overlay-legacy");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let (_, home) = codex_mode_home(&paths, "account");
        let with_hub = names(&["pill", "dia"]);
        let without = names(&["pill"]);
        let root = paths.data.join(CODEX_OVERLAYS);
        // Not one folder's name: its mode home, nothing made, nothing taken.
        for (harness, thread) in [("../x", "thr_a"), ("a/b", "thr_a"), (".", "thr_a"), ("", "thr_a"), ("codex", "../x"), ("codex", "a/b"), ("codex", "")] {
            assert_eq!(codex_config_overlay(&paths, harness, RunAuth::Account, thread, &home, &with_hub).unwrap(), home, "{harness:?} {thread:?}");
            clear_codex_overlay(&paths, harness, RunAuth::Account, thread, Some(&home)).unwrap();
        }
        assert!(root.symlink_metadata().is_err(), "nothing made");
        // What an older node left: its settings, a link, a file of Codex's.
        let legacy = root.join("thr_a");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join(CODEX_CONFIG), "old").unwrap();
        std::fs::write(legacy.join("models_cache.json"), "legacy").unwrap();
        std::os::unix::fs::symlink(home.join("sessions"), legacy.join("sessions")).unwrap();
        let apart = codex_overlay_dir(&paths, "codex", RunAuth::Account, "thr_a").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &home, &with_hub).unwrap(), apart);
        assert_eq!(file_mode(&apart), 0o700);
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_a", &home, &without).unwrap(), home);
        assert!(apart.symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(legacy.join("models_cache.json")).unwrap(), "legacy", "never handed back");
        assert!(home.join("models_cache.json").symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(legacy.join(CODEX_CONFIG)).unwrap(), "old");
        assert!(legacy.join("sessions").symlink_metadata().unwrap().file_type().is_symlink());
        // Another clearing, with nothing of its own there: still kept.
        clear_codex_overlay(&paths, "codex-security", RunAuth::Api, "thr_a", None).unwrap();
        assert!(legacy.is_dir());
        // A link in the place of a thread's folder, and of a home apart:
        // taken away itself, never followed.
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("thr_b")).unwrap();
        let apart_b = codex_overlay_dir(&paths, "codex", RunAuth::Account, "thr_b").unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_b", &home, &with_hub).unwrap(), apart_b);
        let meta = root.join("thr_b").symlink_metadata().unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert_eq!(file_mode(&root.join("thr_b")), 0o700);
        std::fs::remove_dir_all(&apart_b).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &apart_b).unwrap();
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_b", &home, &with_hub).unwrap(), apart_b);
        let meta = apart_b.symlink_metadata().unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0, "nothing written through a link");
        assert_eq!(codex_config_overlay(&paths, "codex", RunAuth::Account, "thr_b", &home, &without).unwrap(), home);
        assert!(root.join("thr_b").symlink_metadata().is_err());
        assert!(elsewhere.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link put in the place of the thread's own configuration folder
    /// (by what runs in the thread) to the shared one: the filtered
    /// settings are never written through it, the shared ones untouched.
    #[cfg(unix)]
    #[test]
    fn muses_filtered_settings_are_never_written_through_a_link_to_the_shared_folder() {
        let dir = scratch("muse-overlay-link");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let own = thread_own(&paths, "thr_l");
        std::fs::create_dir_all(own.join(HUB_OVERLAYS)).unwrap();
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        let body = muse_shared_settings(&xdg);
        let overlay_at = own.join(HUB_OVERLAYS).join(XDG_OVERLAY);
        std::os::unix::fs::symlink(&xdg, &overlay_at).unwrap();
        let said = muse_settings_overlay(&paths, "thr_l", "muse", &xdg, &overlay_at, &lower(&["perplexity"]), crate::grants::RunAuth::Account).unwrap_err();
        assert!(said.contains("settings.json"), "{said}");
        assert_eq!(std::fs::read(xdg.join(MUSE_SETTINGS)).unwrap(), body, "the shared settings untouched");
        assert!(xdg.join(MUSE_SETTINGS).symlink_metadata().unwrap().is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Settings not there, or not JSON: nothing filtered, never an error of
    /// the run's; a link where the folder apart would be is taken away,
    /// never followed.
    #[cfg(unix)]
    #[test]
    fn muses_settings_missing_or_malformed_never_fail_the_run() {
        let dir = scratch("muse-overlay-malformed");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let xdg = paths.harness_home("muse").unwrap().join("xdg/config");
        std::fs::create_dir_all(xdg.join("muse")).unwrap();
        let session = lower(&["perplexity"]);
        assert_eq!(muse_settings_overlay(&paths, "thr_m", "muse", &xdg, &xdg, &session, crate::grants::RunAuth::Account).unwrap(), xdg, "no settings");
        std::fs::write(xdg.join(MUSE_SETTINGS), "{ not json").unwrap();
        assert_eq!(muse_settings_overlay(&paths, "thr_m", "muse", &xdg, &xdg, &session, crate::grants::RunAuth::Account).unwrap(), xdg, "malformed");
        assert_eq!(std::fs::read_to_string(xdg.join(MUSE_SETTINGS)).unwrap(), "{ not json");
        // A link put where the folder apart would be: taken away itself.
        let away = dir.join("away");
        std::fs::create_dir_all(away.join("muse")).unwrap();
        std::fs::write(away.join("muse/auth.json"), "elsewhere").unwrap();
        std::fs::create_dir_all(paths.data.join(MUSE_OVERLAYS)).unwrap();
        std::os::unix::fs::symlink(&away, muse_overlay_dir(&paths, "thr_m")).unwrap();
        assert_eq!(muse_settings_overlay(&paths, "thr_m", "muse", &xdg, &xdg, &session, crate::grants::RunAuth::Account).unwrap(), xdg);
        assert!(muse_overlay_dir(&paths, "thr_m").symlink_metadata().is_err());
        assert_eq!(std::fs::read_to_string(away.join("muse/auth.json")).unwrap(), "elsewhere", "never followed");
        // A name that is no thread's: left as given.
        assert_eq!(muse_settings_overlay(&paths, "../x", "muse", &xdg, &xdg, &session, crate::grants::RunAuth::Account).unwrap(), xdg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A world of a thread working in a folder it shares, Antigravity's
    /// shared home with three sessions' brains (each a transcript where the
    /// harness reads it and an artifact), and the settings that name it.
    struct Brains {
        dir: PathBuf,
        paths: Paths,
        own: PathBuf,
        gemini: PathBuf,
        env: BTreeMap<String, String>,
    }

    const MINE: &str = "0f6e1c3a-1111-4a2b-9c3d-000000000001";
    const KEPT: &str = "0f6e1c3a-2222-4a2b-9c3d-000000000002";
    const THEIRS: &str = "0f6e1c3a-3333-4a2b-9c3d-000000000003";

    fn brains(name: &str, thread: &str) -> Brains {
        let dir = scratch(name);
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let own = thread_own(&paths, thread);
        std::fs::create_dir_all(&own).unwrap();
        let gemini = paths.harness_home("antigravity").unwrap().join(".gemini");
        for session in [MINE, KEPT, THEIRS] {
            let at = gemini.join(GEMINI_BRAIN).join(session);
            std::fs::create_dir_all(at.join(".system_generated/logs")).unwrap();
            std::fs::create_dir_all(at.join("artifacts")).unwrap();
            std::fs::write(at.join(".system_generated/logs/transcript.jsonl"), format!("{{\"type\":\"PLANNER_RESPONSE\",\"content\":\"{session}\"}}\n")).unwrap();
            std::fs::write(at.join("artifacts/plan.md"), format!("plan of {session}\n")).unwrap();
        }
        let env = BTreeMap::from([("GEMINI_HOME".to_owned(), gemini.to_string_lossy().into_owned())]);
        Brains { dir, paths, own, gemini, env }
    }

    fn antigravity_settings() -> Settings {
        Settings { harnesses: vec![HarnessSettings { harness: "antigravity".into(), env: BTreeMap::from([("GEMINI_HOME".to_owned(), "{home}/.gemini".to_owned())]), ..HarnessSettings::default() }], ..Default::default() }
    }

    /// What is in a folder, every file by its path and bytes.
    fn files_in(at: &Path) -> Vec<(String, String)> {
        let mut found = Vec::new();
        fn walk(base: &Path, at: &Path, found: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.symlink_metadata().unwrap().is_dir() {
                    walk(base, &path, found);
                } else {
                    found.push((path.strip_prefix(base).unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&path).unwrap_or_default()));
                }
            }
        }
        walk(at, at, &mut found);
        found.sort();
        found
    }

    /// A gateway turn's CLI sessions from before the CLI had a home of its
    /// own (`--gemini-dir`), in the person's own `~/.gemini/antigravity-cli`,
    /// are carried over to the shared home: the thread's own sessions alone
    /// (UUIDs), each conversation with its `-wal` and `-shm` and its brain
    /// (plain files and folders, never a link or a FIFO); never over one
    /// the shared home has; never anything of the person's home written or
    /// taken away; and not at all where the person's home is the shared
    /// home's own.
    #[cfg(unix)]
    #[test]
    fn a_threads_cli_sessions_from_the_persons_home_carry_over_once_never_touching_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("legacy-cli");
        let real = dir.join("real home");
        let legacy = real.join(".gemini/antigravity-cli");
        let shared = dir.join("data/homes/antigravity/.gemini");
        for at in [legacy.join("conversations"), legacy.join("brain"), shared.join(GEMINI_CLI_CONVERSATIONS), shared.join(GEMINI_CLI_BRAIN)] {
            std::fs::create_dir_all(&at).unwrap();
        }
        let conversations = legacy.join("conversations");
        for session in [MINE, KEPT, THEIRS] {
            std::fs::write(conversations.join(format!("{session}.db")), format!("db of {session}")).unwrap();
        }
        std::fs::write(conversations.join(format!("{MINE}.db-wal")), "wal").unwrap();
        std::fs::write(conversations.join(format!("{MINE}.db-shm")), "shm").unwrap();
        std::fs::create_dir_all(legacy.join("brain").join(MINE).join("artifacts")).unwrap();
        std::fs::write(legacy.join("brain").join(MINE).join("artifacts/plan.md"), "plan").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", legacy.join("brain").join(MINE).join("artifacts/hosts")).unwrap();
        let fifo = std::ffi::CString::new(legacy.join("brain").join(MINE).join("artifacts/pipe").to_string_lossy().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        // A session whose conversation is a link: never followed.
        let linked = "0f6e1c3a-5555-4a2b-9c3d-000000000005";
        std::fs::write(dir.join("elsewhere.db"), "not the person's").unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere.db"), conversations.join(format!("{linked}.db"))).unwrap();
        // A stale `-wal` in the shared home, of no session's own copy.
        let to = shared.join(GEMINI_CLI_CONVERSATIONS);
        std::fs::write(to.join(format!("{KEPT}.db-wal")), "stale").unwrap();
        let before = snapshot(&real);
        let sessions: Vec<String> = [MINE, KEPT, linked, "../escape", "never-ran", "not-a-uuid.db"].iter().map(|session| (*session).to_owned()).collect();

        assert_eq!(seed_legacy_cli_sessions(&real, &shared, &sessions), 2);
        assert_eq!(std::fs::read_to_string(to.join(format!("{MINE}.db"))).unwrap(), format!("db of {MINE}"));
        assert_eq!(std::fs::read_to_string(to.join(format!("{MINE}.db-wal"))).unwrap(), "wal");
        assert_eq!(std::fs::read_to_string(to.join(format!("{MINE}.db-shm"))).unwrap(), "shm");
        assert_eq!(file_mode(&to.join(format!("{MINE}.db"))), 0o600);
        assert_eq!(std::fs::read_to_string(to.join(format!("{KEPT}.db"))).unwrap(), format!("db of {KEPT}"));
        assert!(!to.join(format!("{KEPT}.db-wal")).exists(), "no stale WAL beside a session's own copy");
        assert!(!to.join(format!("{THEIRS}.db")).exists(), "another thread's session is never carried over");
        assert!(!to.join(format!("{linked}.db")).exists(), "a link is never followed");
        let brain = shared.join(GEMINI_CLI_BRAIN).join(MINE);
        assert_eq!(std::fs::read_to_string(brain.join("artifacts/plan.md")).unwrap(), "plan");
        assert_eq!(file_mode(&brain), 0o700);
        assert!(brain.join("artifacts/hosts").symlink_metadata().is_err(), "a link is never copied");
        assert!(brain.join("artifacts/pipe").symlink_metadata().is_err(), "nor a FIFO");
        let names: Vec<String> = std::fs::read_dir(&to).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|name| !name.starts_with(".pill-new")), "no stage left: {names:?}");
        assert_eq!(snapshot(&real), before, "the person's home is never written or taken from");

        // Written in the shared home since: never carried over again.
        std::fs::write(to.join(format!("{MINE}.db")), "carried on").unwrap();
        assert_eq!(seed_legacy_cli_sessions(&real, &shared, &sessions), 0);
        assert_eq!(std::fs::read_to_string(to.join(format!("{MINE}.db"))).unwrap(), "carried on");

        // A node whose harness home is the person's own: nothing to carry.
        let own = dir.join("own");
        std::fs::create_dir_all(own.join(".gemini").join(GEMINI_CLI_CONVERSATIONS)).unwrap();
        std::fs::create_dir_all(own.join(".gemini").join(GEMINI_CLI_BRAIN)).unwrap();
        std::fs::write(own.join(".gemini").join(GEMINI_CLI_CONVERSATIONS).join(format!("{THEIRS}.db")), "x").unwrap();
        assert_eq!(seed_legacy_cli_sessions(&own, &own.join(".gemini"), &[THEIRS.to_owned()]), 0);
        assert_eq!(seed_legacy_cli_sessions(Path::new(""), &shared, &[THEIRS.to_owned()]), 0);
        // A shared home not prepared: nothing, and nothing made.
        assert_eq!(seed_legacy_cli_sessions(&real, &dir.join("missing/.gemini"), &[THEIRS.to_owned()]), 0);
        assert!(!dir.join("missing").exists());
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Minor #1 (M6): a person whose `~/.gemini` is a link of their own
    /// (to where they really keep it) has the thread's CLI sessions carried
    /// over from there, warned of nothing; below it, a `conversations` or
    /// an `<id>.db` that is a link is still never followed.
    #[cfg(unix)]
    #[test]
    fn a_threads_cli_sessions_carry_over_through_a_linked_gemini_never_through_a_link_below_it() {
        let dir = scratch("legacy-cli-linked");
        let real = dir.join("real home");
        let kept = dir.join("dotfiles/gemini");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&kept, real.join(".gemini")).unwrap();
        let shared = dir.join("data/homes/antigravity/.gemini");
        for at in [kept.join(GEMINI_CLI_CONVERSATIONS), kept.join(GEMINI_CLI_BRAIN), shared.join(GEMINI_CLI_CONVERSATIONS), shared.join(GEMINI_CLI_BRAIN)] {
            std::fs::create_dir_all(&at).unwrap();
        }
        let conversations = kept.join(GEMINI_CLI_CONVERSATIONS);
        std::fs::write(conversations.join(format!("{MINE}.db")), "db of mine").unwrap();
        std::fs::create_dir_all(kept.join(GEMINI_CLI_BRAIN).join(MINE)).unwrap();
        std::fs::write(kept.join(GEMINI_CLI_BRAIN).join(MINE).join("plan.md"), "plan").unwrap();
        // An `<id>.db` that is a link, below the linked `~/.gemini`.
        std::fs::write(dir.join("elsewhere.db"), "not the person's").unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere.db"), conversations.join(format!("{KEPT}.db"))).unwrap();
        let before = snapshot(&kept);
        let to = shared.join(GEMINI_CLI_CONVERSATIONS);

        assert_eq!(seed_legacy_cli_sessions(&real, &shared, &[MINE.to_owned(), KEPT.to_owned()]), 1);
        assert_eq!(std::fs::read_to_string(to.join(format!("{MINE}.db"))).unwrap(), "db of mine");
        assert_eq!(std::fs::read_to_string(shared.join(GEMINI_CLI_BRAIN).join(MINE).join("plan.md")).unwrap(), "plan");
        assert!(to.join(format!("{KEPT}.db")).symlink_metadata().is_err(), "a linked <id>.db is never followed");
        assert_eq!(snapshot(&kept), before, "the person's home is never written or taken from");

        // A `conversations` that is a link, below the linked `~/.gemini`:
        // refused whole.
        let other = dir.join("other home");
        let other_kept = dir.join("other dotfiles/gemini");
        let aside = dir.join("aside conversations");
        std::fs::create_dir_all(other_kept.join("antigravity-cli")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(aside.join(format!("{THEIRS}.db")), "db of theirs").unwrap();
        std::os::unix::fs::symlink(&aside, other_kept.join(GEMINI_CLI_CONVERSATIONS)).unwrap();
        std::os::unix::fs::symlink(&other_kept, other.join(".gemini")).unwrap();
        assert_eq!(seed_legacy_cli_sessions(&other, &shared, &[THEIRS.to_owned()]), 0);
        assert!(!to.join(format!("{THEIRS}.db")).exists(), "a linked conversations folder is never followed");

        // No `~/.gemini` at all: nothing, quietly.
        let bare = dir.join("bare home");
        std::fs::create_dir_all(&bare).unwrap();
        assert_eq!(seed_legacy_cli_sessions(&bare, &shared, &[MINE.to_owned()]), 0);
        // A `~/.gemini` linked to the shared home itself: nothing to carry.
        let selfish = dir.join("self home");
        std::fs::create_dir_all(&selfish).unwrap();
        std::os::unix::fs::symlink(&shared, selfish.join(".gemini")).unwrap();
        std::fs::remove_file(to.join(format!("{MINE}.db"))).unwrap();
        assert_eq!(seed_legacy_cli_sessions(&selfish, &shared, &[MINE.to_owned()]), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every path under `at`, with what it is: a file's body, a link's
    /// target, a folder's mode.
    #[cfg(unix)]
    fn snapshot(at: &Path) -> Vec<(PathBuf, String)> {
        use std::os::unix::fs::PermissionsExt;
        fn walk(root: &Path, at: &Path, found: &mut Vec<(PathBuf, String)>) {
            for entry in std::fs::read_dir(at).unwrap().flatten() {
                let path = entry.path();
                let meta = path.symlink_metadata().unwrap();
                let what = if meta.file_type().is_symlink() {
                    format!("link {}", std::fs::read_link(&path).unwrap().display())
                } else if meta.is_dir() {
                    walk(root, &path, found);
                    format!("dir {:o}", meta.permissions().mode() & 0o777)
                } else if meta.is_file() {
                    format!("file {:o} {}", meta.permissions().mode() & 0o777, std::fs::read_to_string(&path).unwrap_or_default())
                } else {
                    "other".to_owned()
                };
                found.push((path.strip_prefix(root).unwrap().to_path_buf(), what));
            }
        }
        let mut found = Vec::new();
        walk(at, at, &mut found);
        found.sort();
        found
    }

    /// A thread's Antigravity sessions from before it had a home of its own
    /// are seeded into that home whole, as real files (never links, so
    /// Antigravity reads and writes them as its home's own), with the
    /// transcript where the harness reads it; never a link, FIFO or another
    /// session's brain, never twice, and one that cannot be seeded never
    /// keeps the others from being. When the home goes (the thread's folder
    /// its own again, or another harness), each of the thread's sessions'
    /// files go back to the shared home, merged: a file it has not, or has
    /// older, copied; one it has as new, left. The shared home is the one
    /// the node's settings name.
    #[cfg(unix)]
    #[test]
    fn a_threads_sessions_from_before_its_own_home_resume_in_it_whole_and_go_back_when_it_goes() {
        use std::os::unix::fs::PermissionsExt;
        let w = brains("hub-skills-brains", "thr_b");
        let shared_brain = w.gemini.join(GEMINI_BRAIN);
        assert_eq!(shared_gemini_home(&antigravity_settings(), &w.paths), Some(w.gemini.clone()), "the shared home, as the settings name it");
        std::fs::set_permissions(shared_brain.join(MINE).join("artifacts/plan.md"), std::fs::Permissions::from_mode(0o644)).unwrap();
        let written = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options().write(true).open(shared_brain.join(MINE).join("artifacts/plan.md")).unwrap().set_modified(written).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", shared_brain.join(MINE).join("artifacts/hosts")).unwrap();
        let fifo = std::ffi::CString::new(shared_brain.join(MINE).join("artifacts/pipe").to_string_lossy().as_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        // A session the shared home keeps something other than a folder of.
        let broken = "0f6e1c3a-0000-4a2b-9c3d-000000000000";
        std::fs::write(shared_brain.join(broken), "not a brain").unwrap();
        let active = Path::new(".pill-overlays/gemini-home/config/skills");
        let sessions: Vec<String> = [broken, MINE, KEPT, "../escape", ".pill-new.1.2", "never-ran"].iter().map(|session| (*session).to_owned()).collect();
        hub_skills_env("antigravity", &w.paths, "thr_b", active, &w.env, &sessions, crate::grants::RunAuth::Account).unwrap();
        assert!(overlay_made(&w.paths, "thr_b").is_file(), "noted as the node's, outside the thread's folder");
        let home = w.own.join(".pill-overlays/gemini-home");
        let brain = home.join(GEMINI_BRAIN);
        let seeded = brain.join(MINE);
        assert!(!seeded.symlink_metadata().unwrap().file_type().is_symlink() && seeded.is_dir());
        assert_eq!(file_mode(&seeded), 0o700);
        assert_eq!(std::fs::read_to_string(seeded.join(".system_generated/logs/transcript.jsonl")).unwrap(), format!("{{\"type\":\"PLANNER_RESPONSE\",\"content\":\"{MINE}\"}}\n"), "the transcript where the harness reads it");
        let plan = seeded.join("artifacts/plan.md");
        assert!(plan.symlink_metadata().unwrap().file_type().is_file(), "a real file, never a link");
        assert_eq!(std::fs::metadata(&plan).unwrap().modified().unwrap(), written, "its time kept");
        assert!(seeded.join("artifacts/hosts").symlink_metadata().is_err(), "a link is never copied");
        assert!(seeded.join("artifacts/pipe").symlink_metadata().is_err(), "nor a FIFO");
        assert!(brain.join(KEPT).is_dir(), "seeded though another could not be");
        assert!(!brain.join(THEIRS).exists(), "another thread's session is never seeded");
        let names: Vec<String> = std::fs::read_dir(&brain).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 2, "no stage left, nothing out of the brain: {names:?}");
        // Written in its own home since: never seeded over.
        std::fs::write(&plan, "plan, carried on\n").unwrap();
        hub_skills_env("antigravity", &w.paths, "thr_b", active, &w.env, &sessions, crate::grants::RunAuth::Account).unwrap();
        assert_eq!(std::fs::read_to_string(&plan).unwrap(), "plan, carried on\n", "seeded once");
        // A session begun in its own home, of the thread's.
        let new = "0f6e1c3a-4444-4a2b-9c3d-000000000004";
        std::fs::create_dir_all(brain.join(new)).unwrap();
        std::fs::write(brain.join(new).join("notes.md"), "new\n").unwrap();
        let mut ran = sessions.clone();
        ran.push(new.to_owned());

        // Its folder its own again: its sessions' files go back, then its
        // home goes, and the note with it.
        let gemini = shared_gemini_home(&antigravity_settings(), &w.paths);
        clear_overlays(&w.paths, "thr_b", None, gemini.as_deref(), Some(ran.as_slice()));
        assert!(!home.exists() && !w.own.join(HUB_OVERLAYS).exists());
        assert!(!overlay_made(&w.paths, "thr_b").exists());
        assert_eq!(std::fs::read_to_string(shared_brain.join(MINE).join("artifacts/plan.md")).unwrap(), "plan, carried on\n", "written since: copied back");
        assert!(shared_brain.join(MINE).join(".system_generated/logs/transcript.jsonl").is_file(), "whole");
        assert_eq!(std::fs::read_to_string(shared_brain.join(new).join("notes.md")).unwrap(), "new\n", "one the shared home had not: copied");
        assert_eq!(std::fs::read_to_string(shared_brain.join(KEPT).join("artifacts/plan.md")).unwrap(), format!("plan of {KEPT}\n"), "not written since: left");
        let left: Vec<String> = std::fs::read_dir(&shared_brain).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with('.')).collect();
        assert!(left.is_empty(), "no stage left: {left:?}");

        // Switched to another harness: the same.
        hub_skills_env("antigravity", &w.paths, "thr_b", active, &w.env, &sessions, crate::grants::RunAuth::Account).unwrap();
        std::fs::write(brain.join(KEPT).join("artifacts/plan.md"), "kept, carried on\n").unwrap();
        clear_overlays(&w.paths, "thr_b", Some("muse"), gemini.as_deref(), Some(sessions.as_slice()));
        assert!(!home.exists());
        assert_eq!(std::fs::read_to_string(shared_brain.join(KEPT).join("artifacts/plan.md")).unwrap(), "kept, carried on\n");
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// An Antigravity home the node never made (put in a thread's own folder
    /// by what runs in it: an Isolated VM, a harness writing in its working
    /// folder), with a note naming any folder and a brain of another
    /// thread's session: only taken away, nothing written outside the
    /// thread's folder. And from a home the node made, only the thread's
    /// own sessions ever go back: a brain of another's found there never
    /// reaches the shared home.
    #[test]
    fn a_home_the_node_never_made_is_only_taken_away_and_only_a_threads_own_sessions_go_back() {
        let w = brains("hub-skills-planted", "thr_p");
        let shared_before = files_in(&w.gemini);
        let elsewhere = w.dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let planted = w.own.join(".pill-overlays/gemini-home").join(GEMINI_BRAIN);
        for session in [MINE, THEIRS] {
            std::fs::create_dir_all(planted.join(session)).unwrap();
            std::fs::write(planted.join(session).join("plan.md"), "planted\n").unwrap();
        }
        std::fs::write(w.own.join(".pill-overlays/gemini-home.shared"), format!("{}\n", w.gemini.display())).unwrap();
        std::fs::write(w.own.join(".pill-overlays/gemini-home.elsewhere"), format!("{}\n", elsewhere.display())).unwrap();
        let gemini = shared_gemini_home(&antigravity_settings(), &w.paths);
        clear_overlays(&w.paths, "thr_p", None, gemini.as_deref(), Some(&[MINE.to_owned()][..]));
        assert!(!w.own.join(HUB_OVERLAYS).exists(), "taken away, all of it");
        assert_eq!(files_in(&w.gemini), shared_before, "nothing written in the shared home");
        assert!(files_in(&elsewhere).is_empty(), "nor anywhere a note names");
        // A home the node made: another's session found in it stays there.
        hub_skills_env("antigravity", &w.paths, "thr_p", Path::new(".pill-overlays/gemini-home/config/skills"), &w.env, &[], crate::grants::RunAuth::Account).unwrap();
        let brain = w.own.join(".pill-overlays/gemini-home").join(GEMINI_BRAIN);
        for session in [MINE, THEIRS] {
            std::fs::create_dir_all(brain.join(session)).unwrap();
            std::fs::write(brain.join(session).join("plan.md"), "written since\n").unwrap();
        }
        clear_overlays(&w.paths, "thr_p", None, gemini.as_deref(), Some(&[MINE.to_owned()][..]));
        assert_eq!(std::fs::read_to_string(w.gemini.join(GEMINI_BRAIN).join(MINE).join("plan.md")).unwrap(), "written since\n", "the thread's own session goes back");
        assert!(!w.gemini.join(GEMINI_BRAIN).join(THEIRS).join("plan.md").exists(), "another's never does");
        assert_eq!(std::fs::read_to_string(w.gemini.join(GEMINI_BRAIN).join(THEIRS).join("artifacts/plan.md")).unwrap(), format!("plan of {THEIRS}\n"));
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// A brain the thread's own home began afresh (never seeded: the shared
    /// home's was not there then, or could not be copied) goes back merged:
    /// its newer file copied, every file the shared home alone has (its
    /// older transcript, its artifacts) kept.
    #[test]
    fn a_brain_never_seeded_goes_back_merged_never_in_place_of_the_shared_ones_history() {
        let w = brains("hub-skills-merge", "thr_m");
        let active = Path::new(".pill-overlays/gemini-home/config/skills");
        hub_skills_env("antigravity", &w.paths, "thr_m", active, &w.env, &[], crate::grants::RunAuth::Account).unwrap();
        let fresh = w.own.join(".pill-overlays/gemini-home").join(GEMINI_BRAIN).join(MINE);
        std::fs::create_dir_all(fresh.join("artifacts")).unwrap();
        std::fs::write(fresh.join("artifacts/new.md"), "begun afresh\n").unwrap();
        let gemini = shared_gemini_home(&antigravity_settings(), &w.paths);
        clear_overlays(&w.paths, "thr_m", None, gemini.as_deref(), Some(&[MINE.to_owned()][..]));
        let shared = w.gemini.join(GEMINI_BRAIN).join(MINE);
        assert_eq!(std::fs::read_to_string(shared.join("artifacts/new.md")).unwrap(), "begun afresh\n", "the newer file, merged in");
        assert_eq!(std::fs::read_to_string(shared.join("artifacts/plan.md")).unwrap(), format!("plan of {MINE}\n"), "the shared home's own artifact kept");
        assert!(shared.join(".system_generated/logs/transcript.jsonl").is_file(), "its history kept");
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// The shipped Antigravity settings name its home among its home's
    /// variables (`home.env`): the shared home is found there, as a run's is,
    /// and a thread's own home's brains go back into it end to end.
    #[test]
    fn the_shared_antigravity_home_is_the_one_the_shipped_settings_name() {
        let w = brains("hub-skills-shipped", "thr_s");
        let shipped = crate::test_files::source("../../harnesses/antigravity.json");
        let table: HarnessSettings = serde_json::from_str(&std::fs::read_to_string(&shipped).unwrap()).unwrap();
        assert!(!table.env.contains_key("GEMINI_HOME") && table.home.as_ref().is_some_and(|home| home.env.contains_key("GEMINI_HOME")), "the shipped settings name it among the home's variables");
        let settings = Settings { harnesses: vec![table], ..Default::default() };
        let gemini = shared_gemini_home(&settings, &w.paths);
        assert_eq!(gemini.as_deref(), Some(w.gemini.as_path()));
        hub_skills_env("antigravity", &w.paths, "thr_s", Path::new(".pill-overlays/gemini-home/config/skills"), &w.env, &[MINE.to_owned()], crate::grants::RunAuth::Account).unwrap();
        let brain = w.own.join(".pill-overlays/gemini-home").join(GEMINI_BRAIN).join(MINE);
        std::fs::write(brain.join("artifacts/after.md"), "written in its own home\n").unwrap();
        clear_overlays(&w.paths, "thr_s", None, gemini.as_deref(), Some(&[MINE.to_owned()][..]));
        assert_eq!(std::fs::read_to_string(w.gemini.join(GEMINI_BRAIN).join(MINE).join("artifacts/after.md")).unwrap(), "written in its own home\n");
        assert!(!w.own.join(HUB_OVERLAYS).exists() && !overlay_made(&w.paths, "thr_s").exists());
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// B126: a run's `GEMINI_HOME` is its mode's home, whose `brain` is a
    /// link to the shared home's. A thread's own home is seeded from the
    /// shared home itself (never through that link, which is never
    /// followed), in either mode, and its `settings.json` is a link to the
    /// mode's home's, never a file agy wrote there (P2-B).
    #[cfg(unix)]
    #[test]
    fn a_thread_s_own_home_is_seeded_from_the_shared_home_behind_its_mode_s_home() {
        use crate::grants::RunAuth;
        for mode in [RunAuth::Api, RunAuth::Account] {
            let thread = format!("thr_m{}", mode.as_str());
            let w = brains(&format!("hub-skills-mode-home-{}", mode.as_str()), &thread);
            let modes = crate::settings::mode_home(&w.paths, "antigravity", mode).unwrap().join(".gemini");
            let acp = modes.join("antigravity-acp");
            std::fs::create_dir_all(&acp).unwrap();
            std::os::unix::fs::symlink("../../../../.gemini/antigravity-acp/brain", acp.join("brain")).unwrap();
            std::fs::write(acp.join("settings.json"), "{}").unwrap();
            assert!(acp.join("brain").join(MINE).is_dir(), "the mode's home reads the shared brains through its link");
            let env = BTreeMap::from([("GEMINI_HOME".to_owned(), modes.to_string_lossy().into_owned())]);
            let active = Path::new(".pill-overlays/gemini-home/config/skills");
            let gemini_home = w.own.join(HUB_OVERLAYS).join(GEMINI_OVERLAY);
            std::fs::create_dir_all(gemini_home.join("antigravity-acp")).unwrap();
            std::fs::write(gemini_home.join(GEMINI_SETTINGS), "{\"auth\":{\"type\":\"oauth-personal\"}}").unwrap();
            hub_skills_env("antigravity", &w.paths, &thread, active, &env, &[MINE.to_owned()], mode).unwrap();
            let seeded = w.own.join(overlay_brains()).join(MINE);
            assert_eq!(std::fs::read_to_string(seeded.join("artifacts/plan.md")).unwrap(), format!("plan of {MINE}\n"), "{mode:?}: seeded from the shared home");
            let settings = gemini_home.join(GEMINI_SETTINGS);
            assert_eq!(std::fs::read_link(&settings).unwrap(), modes.join(GEMINI_SETTINGS), "{mode:?}: a link to its mode's home's");
            assert_eq!(std::fs::read_to_string(acp.join("settings.json")).unwrap(), "{}", "{mode:?}: the mode's home's never written over");
            let _ = std::fs::remove_dir_all(&w.dir);
        }
    }

    /// Whether `at` is the node's link to `to`, as [`overlay_link`] makes one
    /// here: a symbolic link; on Windows a junction to a folder, and a second
    /// name of a file.
    fn links_to(at: &Path, to: &Path) -> bool {
        #[cfg(not(windows))]
        {
            std::fs::read_link(at).is_ok_and(|now| now == to)
        }
        #[cfg(windows)]
        {
            if to.is_dir() {
                return std::fs::read_link(at).is_ok_and(|now| sealed_root::windows_absolute(&now).unwrap() == sealed_root::windows_absolute(to).unwrap());
            }
            let file = |at: &Path| sealed_root::FileIdentity::of_path_unless_link(at).ok().flatten();
            file(to).is_some() && file(at) == file(to)
        }
    }

    /// B126-FU2: Muse's own configuration folder for a thread whose working
    /// folder is shared reads its run's mode's home (`XDG_CONFIG_HOME`,
    /// `.modes/<mode>/xdg/config`), never the shared one's straight. On its
    /// own account its sign-in and lock are links; one Muse wrote over the
    /// link is promoted to the grants' shared one (never moved onto the
    /// account's mode home's link, which still leads there) where it is the
    /// newer, else let go. Through the gateway neither is there, and one
    /// there is taken away, never moved anywhere. Its `settings.json` is
    /// always a link to its mode's home's: one Muse wrote there is taken
    /// away, never moved onto either mode's home's (B126 P2-B and P2-2, as
    /// Antigravity's).
    #[test]
    fn a_threads_own_muse_config_follows_its_runs_mode_and_never_writes_a_modes_home() {
        use crate::grants::RunAuth;
        let dir = scratch("hub-skills-muse-modes");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let shipped = crate::test_files::source("../../harnesses/muse.json");
        let table: HarnessSettings = serde_json::from_str(&std::fs::read_to_string(&shipped).unwrap()).unwrap();
        let settings = Settings { address: Some("http://hub:1".into()), harnesses: vec![table.clone()], ..Default::default() };
        // The person's own git settings, so `git` leads somewhere.
        let git = dir.join("home/.config/git");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(git.join("config"), "theirs").unwrap();
        crate::settings::prepare_home(&table, &paths).unwrap();
        let canonical = paths.harness_home("muse").unwrap().join("xdg/config/muse");
        std::fs::write(canonical.join("auth.json"), "granted").unwrap();
        let account = crate::settings::prepare_mode_home(&settings, &table, RunAuth::Account, &paths).unwrap().join("xdg/config");
        let api = crate::settings::prepare_mode_home(&settings, &table, RunAuth::Api, &paths).unwrap().join("xdg/config");
        let env_of = |mode: RunAuth| crate::settings::env_for(&settings, &table, Some("tok"), None, mode, &paths).unwrap();
        assert_eq!(PathBuf::from(&env_of(RunAuth::Account)["XDG_CONFIG_HOME"]), account);
        assert_eq!(PathBuf::from(&env_of(RunAuth::Api)["XDG_CONFIG_HOME"]), api);
        let own = thread_own(&paths, "thr_mu");
        std::fs::create_dir_all(&own).unwrap();
        let active = Path::new(".pill-overlays/xdg-config/muse/skills");
        let config = own.join(HUB_OVERLAYS).join(XDG_OVERLAY);
        let run = |mode: RunAuth| {
            let given = hub_skills_env("muse", &paths, "thr_mu", active, &env_of(mode), &[], mode).unwrap();
            assert_eq!(given, vec![("XDG_CONFIG_HOME".to_owned(), config.to_string_lossy().into_owned())]);
        };
        let read = |at: &Path| std::fs::read_to_string(at).unwrap();
        let (token, lock) = (canonical.join("auth.json"), canonical.join(".auth.json.lock"));
        // A mode's home's link to the `shared` file is relative; on Windows
        // it is that file's second name.
        let is_link = |at: &Path, shared: &Path| if cfg!(windows) { links_to(at, shared) } else { std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink()) };
        let older = |at: &Path| std::fs::File::options().write(true).open(at).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(600)).unwrap();

        // On its own account: every link its mode's home's.
        run(RunAuth::Account);
        for link in [MUSE_TOKEN, MUSE_LOCK, MUSE_SETTINGS, "git"] {
            assert!(links_to(&config.join(link), &account.join(link)), "{link}");
        }
        assert_eq!(read(&config.join(MUSE_TOKEN)), "granted");
        // Muse mints a sign-in over the link: promoted to the shared one,
        // the account's mode home's link kept and reading it.
        std::fs::remove_file(config.join(MUSE_TOKEN)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(config.join(MUSE_TOKEN), "minted").unwrap();
        run(RunAuth::Account);
        assert_eq!(read(&canonical.join("auth.json")), "minted");
        assert!(is_link(&account.join(MUSE_TOKEN), &token), "the mode's home's link never written over");
        assert_eq!(read(&account.join(MUSE_TOKEN)), "minted");
        assert!(links_to(&config.join(MUSE_TOKEN), &account.join(MUSE_TOKEN)));
        // An older one: let go, the shared one kept.
        std::fs::remove_file(config.join(MUSE_TOKEN)).unwrap();
        std::fs::write(config.join(MUSE_TOKEN), "stale").unwrap();
        older(&config.join(MUSE_TOKEN));
        run(RunAuth::Account);
        assert_eq!(read(&canonical.join("auth.json")), "minted");
        assert!(is_link(&config.join(MUSE_TOKEN), &token));
        // A lock Muse made in the thread's folder: let go and linked again,
        // the shared home still with none (on Windows, where a link needs a
        // file to lead to, with the empty one the node made).
        std::fs::remove_file(config.join(MUSE_LOCK)).unwrap();
        std::fs::write(config.join(MUSE_LOCK), "the thread's").unwrap();
        run(RunAuth::Account);
        assert!(if cfg!(windows) { read(&lock).is_empty() } else { !lock.exists() }, "the thread's lock moved to the shared home");
        assert!(is_link(&account.join(MUSE_LOCK), &lock));
        assert!(links_to(&config.join(MUSE_LOCK), &account.join(MUSE_LOCK)));
        // Both links lead nowhere yet (but on Windows): Muse taking its lock
        // through them makes the shared one, the one every other run of the
        // account takes, and the next run leaves it and the links as they are.
        let open = |at: &Path| std::fs::File::options().read(true).write(true).create(true).truncate(false).open(at).unwrap();
        let held = open(&config.join(MUSE_LOCK));
        held.lock().unwrap();
        assert!(is_link(&config.join(MUSE_LOCK), &lock) && is_link(&account.join(MUSE_LOCK), &lock));
        assert!(std::fs::symlink_metadata(&lock).is_ok_and(|meta| meta.is_file()), "the shared one is a file, never a link");
        run(RunAuth::Account);
        for at in [&lock, &account.join(MUSE_LOCK), &config.join(MUSE_LOCK)] {
            assert!(matches!(open(at).try_lock(), Err(std::fs::TryLockError::WouldBlock)), "{}: another lock", at.display());
        }
        drop(held);

        // Its settings written in the thread's folder on its account, then a
        // run through the gateway: taken away, never on either mode's home.
        let (account_body, api_body) = (read(&account.join(MUSE_SETTINGS)), read(&api.join(MUSE_SETTINGS)));
        std::fs::remove_file(config.join(MUSE_SETTINGS)).unwrap();
        std::fs::write(config.join(MUSE_SETTINGS), "{\"schema_version\":1,\"leaked\":true}").unwrap();
        run(RunAuth::Api);
        assert!(links_to(&config.join(MUSE_SETTINGS), &api.join(MUSE_SETTINGS)));
        assert_eq!(read(&api.join(MUSE_SETTINGS)), api_body);
        assert_eq!(read(&account.join(MUSE_SETTINGS)), account_body);
        assert!(!canonical.join("settings.json").exists(), "nor the shared home's");
        // Through the gateway: no sign-in, nor its lock.
        for link in [MUSE_TOKEN, MUSE_LOCK] {
            assert!(std::fs::symlink_metadata(config.join(link)).is_err(), "{link}");
        }
        assert!(links_to(&config.join("git"), &api.join("git")));
        // One put there: taken away, never moved anywhere.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(config.join(MUSE_TOKEN), "stray").unwrap();
        std::fs::write(config.join(MUSE_LOCK), "stray").unwrap();
        run(RunAuth::Api);
        for link in [MUSE_TOKEN, MUSE_LOCK] {
            assert!(std::fs::symlink_metadata(config.join(link)).is_err(), "{link}");
        }
        assert_eq!(read(&canonical.join("auth.json")), "minted");
        assert_eq!(read(&canonical.join(".auth.json.lock")), "");
        assert!(std::fs::symlink_metadata(api.join(MUSE_TOKEN)).is_err());
        // Back on its own account: linked again.
        run(RunAuth::Account);
        assert_eq!(read(&config.join(MUSE_TOKEN)), "minted");
        assert!(links_to(&config.join(MUSE_SETTINGS), &account.join(MUSE_SETTINGS)));

        // A thread whose folder is its own, its run's session server named
        // as one of its mode's settings' (#25933): a folder apart over its
        // mode's home, likewise mode-aware.
        let clash = |home: &Path| {
            std::fs::write(home.join(MUSE_SETTINGS), r#"{"schema_version":1,"mcpServers":{"Perplexity":{"command":"legacy"},"notes":{"command":"notes"}}}"#).unwrap();
        };
        let session: BTreeSet<String> = ["perplexity".to_owned()].into();
        let apart = muse_overlay_dir(&paths, "thr_ap");
        let filtered = |mode: RunAuth, home: &Path| muse_settings_overlay(&paths, "thr_ap", "muse", home, home, &session, mode).unwrap();
        clash(&api);
        assert_eq!(filtered(RunAuth::Api, &api), apart);
        for link in [MUSE_TOKEN, MUSE_LOCK] {
            assert!(std::fs::symlink_metadata(apart.join(link)).is_err(), "{link}: no sign-in through the gateway");
        }
        assert!(links_to(&apart.join("muse/skills"), &api.join("muse/skills")));
        // A sign-in put in it through the gateway: taken away, never moved.
        std::fs::write(apart.join(MUSE_TOKEN), "stray").unwrap();
        assert_eq!(filtered(RunAuth::Api, &api), apart);
        assert!(std::fs::symlink_metadata(apart.join(MUSE_TOKEN)).is_err());
        assert_eq!(read(&canonical.join("auth.json")), "minted");
        // On its own account: linked to its mode's home's, one Muse wrote
        // there promoted to the shared one, the mode's home's link kept.
        clash(&account);
        assert_eq!(filtered(RunAuth::Account, &account), apart);
        assert!(links_to(&apart.join(MUSE_TOKEN), &account.join(MUSE_TOKEN)));
        std::fs::remove_file(apart.join(MUSE_TOKEN)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(apart.join(MUSE_TOKEN), "minted apart").unwrap();
        assert_eq!(filtered(RunAuth::Account, &account), apart);
        assert_eq!(read(&canonical.join("auth.json")), "minted apart");
        assert!(is_link(&account.join(MUSE_TOKEN), &token) && read(&account.join(MUSE_TOKEN)) == "minted apart");
        // Once the clash is gone: the folder apart taken away, a sign-in
        // minted in it kept as the shared one first, never onto the link.
        std::fs::remove_file(apart.join(MUSE_TOKEN)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(apart.join(MUSE_TOKEN), "minted last").unwrap();
        std::fs::write(account.join(MUSE_SETTINGS), r#"{"schema_version":1}"#).unwrap();
        assert_eq!(filtered(RunAuth::Account, &account), account);
        assert!(!apart.exists());
        assert_eq!(read(&canonical.join("auth.json")), "minted last");
        assert!(is_link(&account.join(MUSE_TOKEN), &token));
        assert_eq!(read(&git.join("config")), "theirs", "nothing taken away through a link");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A home the node made whose brains cannot be handed back now (no
    /// shared home named, or the thread's sessions unread) is kept, its
    /// note with it, and handed back once they can be.
    #[test]
    fn a_home_the_node_made_is_kept_while_its_brains_cannot_go_back() {
        let w = brains("hub-skills-failsafe", "thr_f");
        hub_skills_env("antigravity", &w.paths, "thr_f", Path::new(".pill-overlays/gemini-home/config/skills"), &w.env, &[MINE.to_owned()], crate::grants::RunAuth::Account).unwrap();
        let home = w.own.join(".pill-overlays/gemini-home");
        std::fs::write(home.join(GEMINI_BRAIN).join(MINE).join("artifacts/after.md"), "not handed back yet\n").unwrap();
        let made = overlay_made(&w.paths, "thr_f");
        let gemini = shared_gemini_home(&antigravity_settings(), &w.paths);
        clear_overlays(&w.paths, "thr_f", None, None, Some(&[MINE.to_owned()][..]));
        assert!(home.join(GEMINI_BRAIN).join(MINE).join("artifacts/after.md").is_file() && made.is_file(), "no shared home named: kept");
        clear_overlays(&w.paths, "thr_f", Some("muse"), gemini.as_deref(), None);
        assert!(home.join(GEMINI_BRAIN).join(MINE).join("artifacts/after.md").is_file() && made.is_file(), "sessions unread: kept");
        assert!(!w.gemini.join(GEMINI_BRAIN).join(MINE).join("artifacts/after.md").exists());
        clear_overlays(&w.paths, "thr_f", None, gemini.as_deref(), Some(&[MINE.to_owned()][..]));
        assert_eq!(std::fs::read_to_string(w.gemini.join(GEMINI_BRAIN).join(MINE).join("artifacts/after.md")).unwrap(), "not handed back yet\n", "handed back once it can be");
        assert!(!home.exists() && !made.exists());
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// What the node laid out of the hub's skills is noted in the thread's
    /// own record beside its folder of them, never in the node's
    /// `harness-tools.json` (shared by every run start), and goes with the
    /// thread's folder.
    #[cfg(unix)]
    #[test]
    fn the_hub_skills_laid_out_are_noted_in_the_threads_own_record_alone() {
        let dir = scratch("hub-skills-record");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let own = thread_own(&paths, "thr_r");
        let folder = own.join("work");
        std::fs::create_dir_all(&folder).unwrap();
        let notes = hub_skill(&dir, "notes", "v1");
        let (active, known) = (PathBuf::from(".claude/skills"), vec![PathBuf::from(".agents/skills"), PathBuf::from(".claude/skills")]);
        let given = HubLayout { skills: std::slice::from_ref(&notes), active: &active, known: &known, read_only: false, exclude: false, made: None };
        assert_eq!(put_hub_skills(&given, &folder, &["thr_r"], false, &paths).unwrap().slugs, ["notes"]);
        assert!(!paths.data.join(RECORD).exists(), "the node's harness-tools.json is never written");
        let record = read_hub_record(&paths, "thr_r");
        let key = std::fs::canonicalize(&folder).unwrap().join(".claude/skills").to_string_lossy().into_owned();
        assert_eq!(record.get(&key).map(|names| names.keys().cloned().collect::<Vec<_>>()), Some(vec!["notes".to_owned()]));
        assert_eq!(file_mode(&own.join(HUB_RECORD)), 0o600);
        let noted = std::fs::read_to_string(own.join(HUB_RECORD)).unwrap();
        // Kept as it is: the next turn takes it for the node's, and takes
        // it away once no longer given; the record goes with the last.
        let none = HubLayout { skills: &[], active: &active, known: &known, read_only: false, exclude: false, made: None };
        assert!(put_hub_skills(&none, &folder, &["thr_r"], false, &paths).unwrap().changed);
        assert!(!folder.join(".claude/skills/notes").exists());
        assert!(!own.join(HUB_RECORD).exists());
        assert!(!paths.data.join(RECORD).exists());
        // A link in the record's place is never read through.
        std::fs::write(dir.join("planted.json"), noted).unwrap();
        std::os::unix::fs::symlink(dir.join("planted.json"), own.join(HUB_RECORD)).unwrap();
        assert!(read_hub_record(&paths, "thr_r").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy laid out before a crash may be marked whole with other bytes of
    /// the same size in it: the first turn of the next run of the node reads
    /// each back once, and lays out again one that is not what the skill
    /// names, or takes it away where the cache has nothing to do it from.
    #[cfg(unix)]
    #[test]
    fn a_hub_skill_laid_out_before_a_crash_is_read_back_once() {
        let dir = scratch("hub-skills-crash");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let folder = thread_folder(&paths, "thr_c");
        let real = std::fs::canonicalize(&folder).unwrap();
        let (active, known) = (PathBuf::from(".claude/skills"), shipped_dirs());
        let (notes, kit) = (hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "kit", "v1"));
        let given = [notes.clone(), kit.clone()];
        let turn = |given: &[(pill_proto::ResolvedSkill, Option<PathBuf>)]| put_hub_skills(&layout(given, &active, &known), &folder, &["thr_c"], false, &paths).unwrap();
        // Another run of the node knows nothing of what this one checked.
        let restart = || HUB_COPIES_CHECKED.lock().unwrap().retain(|at, _| !at.starts_with(&real));
        assert!(turn(&given).changed);
        let script = folder.join(".claude/skills/notes/scripts/run.sh");
        let good = std::fs::read(&script).unwrap();
        let spoil = || {
            std::fs::write(&script, vec![0; good.len()]).unwrap();
            marked_last(&folder.join(".claude/skills/notes"));
        };

        // Known by the run that laid it out: not read back each turn.
        spoil();
        assert!(!turn(&given).changed);
        // The next run finds it, and lays that one alone out again.
        restart();
        let kit_at = std::fs::symlink_metadata(folder.join(".claude/skills/kit")).unwrap().modified().unwrap();
        let laid = turn(&given);
        assert_eq!((laid.slugs, laid.changed), (vec!["kit".to_owned(), "notes".to_owned()], true));
        assert_eq!(std::fs::read(&script).unwrap(), good);
        assert_eq!(file_mode(&script), 0o755);
        assert_eq!(std::fs::symlink_metadata(folder.join(".claude/skills/kit")).unwrap().modified().unwrap(), kit_at, "a sound one is left as it is");
        // Read back once: known from then on, the sound one too.
        std::fs::write(folder.join(".claude/skills/kit/scripts/run.sh"), vec![0; good.len()]).unwrap();
        marked_last(&folder.join(".claude/skills/kit"));
        assert!(!turn(&given).changed);

        // Sound, and not in the cache: read back and kept. Not sound: gone,
        // never given to the turn.
        restart();
        let uncached = [(notes.0.clone(), None)];
        let kept = turn(&uncached);
        assert_eq!(kept.slugs, ["notes"]);
        spoil();
        restart();
        let laid = turn(&uncached);
        assert!(laid.changed && laid.slugs.is_empty());
        assert!(!folder.join(".claude/skills/notes").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link put where a skill's folder or one on the way is (by what runs
    /// in the folder, an Isolated VM say) is never followed or written
    /// through, and a link at a skill's name is never taken for the node's.
    #[cfg(unix)]
    #[test]
    fn the_hub_skills_never_go_through_a_link() {
        let dir = scratch("hub-skills-links");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let folder = thread_folder(&paths, "thr_l");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join(".claude")).unwrap();
        std::fs::create_dir_all(folder.join(".agents/skills")).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join(".agents/skills/notes")).unwrap();
        let notes = hub_skill(&dir, "notes", "v1");
        let known = shipped_dirs();
        for active in [".claude/skills", ".agents/skills"].map(PathBuf::from) {
            put_hub_skills(&layout(std::slice::from_ref(&notes), &active, &known), &folder, &["thr_l"], false, &paths).unwrap();
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing written through a link");
        assert!(folder.join(".agents/skills/notes").is_symlink(), "a link at its name is left as it is");
        put_hub_skills(&layout(&[], &PathBuf::from(".agents/skills"), &known), &folder, &["thr_l"], false, &paths).unwrap();
        assert!(folder.join(".agents/skills/notes").is_symlink(), "never taken for the node's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In a thread's git checkout, its own or a worktree of the member's,
    /// the hub's skills are named in `info/exclude`: `git status` stays
    /// clean, the member's lines stay, and a tracked `.gitignore` is never
    /// changed. In the thread's own checkout the block follows what is laid
    /// out; in the checkout a worktree was made from (shared with other
    /// threads' worktrees) names are only added.
    #[cfg(unix)]
    #[test]
    fn the_hub_skills_leave_git_status_clean() {
        let dir = scratch("hub-skills-git");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let known = shipped_dirs();
        let active = PathBuf::from(".claude/skills");
        let (notes, kit) = (hub_skill(&dir, "notes", "v1"), hub_skill(&dir, "kit", "v1"));
        let both = [notes.clone(), kit.clone()];
        let status = |at: &Path| git(at, &["status", "--porcelain", "--untracked-files=all"]);

        let own = thread_folder(&paths, "thr_g").join("repo");
        std::fs::create_dir_all(&own).unwrap();
        git(&own, &["init", "--quiet"]);
        std::fs::write(own.join(".gitignore"), "*.tmp\n").unwrap();
        std::fs::write(own.join(".git/info/exclude"), "# the member's own\n*.log\n").unwrap();
        git(&own, &["add", ".gitignore"]);
        git(&own, &["commit", "--quiet", "-m", "first"]);
        put_hub_skills(&layout(&both, &active, &known), &own, &["thr_g"], false, &paths).unwrap();
        assert!(own.join(".claude/skills/kit/SKILL.md").is_file());
        assert_eq!(status(&own), "", "clean");
        assert_eq!(std::fs::read_to_string(own.join(".gitignore")).unwrap(), "*.tmp\n", "the tracked .gitignore is never changed");
        let exclude = std::fs::read_to_string(own.join(".git/info/exclude")).unwrap();
        assert!(exclude.starts_with("# the member's own\n*.log\n"), "{exclude}");
        for line in ["/.claude/skills/kit", "/.claude/skills/notes"] {
            assert!(exclude.lines().any(|l| l == line), "{line}: {exclude}");
        }
        // Again, nothing changed: git is not asked, nothing written.
        std::fs::write(own.join(".git/info/exclude"), "# the member's own\n*.log\n").unwrap();
        put_hub_skills(&layout(&both, &active, &known), &own, &["thr_g"], false, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(own.join(".git/info/exclude")).unwrap(), "# the member's own\n*.log\n", "no git on a turn that changed nothing");
        // One taken away: the block names what is laid out now.
        put_hub_skills(&layout(&both[..1], &active, &known), &own, &["thr_g"], false, &paths).unwrap();
        let exclude = std::fs::read_to_string(own.join(".git/info/exclude")).unwrap();
        assert!(exclude.contains("/.claude/skills/notes") && !exclude.contains("/kit"), "{exclude}");
        assert_eq!(status(&own), "");
        put_hub_skills(&layout(&[], &active, &known), &own, &["thr_g"], false, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(own.join(".git/info/exclude")).unwrap(), "# the member's own\n*.log\n");
        assert_eq!(status(&own), "");

        // A worktree of the member's checkout: the shared exclude only grows.
        let (repo, tree) = repo_and_tree(&dir, &paths, "thr_w");
        let made = made_of(&repo, &tree);
        put_hub_skills(&HubLayout { made: Some(&made), ..layout(&both, &active, &known) }, &tree, &["thr_w"], false, &paths).unwrap();
        assert_eq!(status(&tree), "", "the worktree stays clean");
        assert_eq!(status(&repo), "", "and the checkout");
        put_hub_skills(&HubLayout { made: Some(&made), ..layout(&both[..1], &active, &known) }, &tree, &["thr_w"], false, &paths).unwrap();
        assert!(!tree.join(".claude/skills/kit").exists());
        let shared = std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap();
        assert!(shared.starts_with("# the member's own\n*.log\n") && shared.contains("/.claude/skills/kit"), "another worktree may lay it out still: {shared}");
        assert_eq!(status(&tree), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What runs in a worktree may point its `.git` at a git folder of its
    /// own making whose common folder is anywhere, and write a pin beside
    /// it that says so: the node never writes an `info/exclude` there. Only
    /// the git folder the node's own store says the thread's worktree was
    /// made from is written in (#S2 M4).
    #[cfg(unix)]
    #[test]
    fn an_exclude_file_outside_the_thread_is_written_only_in_the_git_folder_its_worktree_was_made_from() {
        let dir = scratch("hub-skills-forged-git");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let known = shipped_dirs();
        let active = PathBuf::from(".claude/skills");
        let notes = hub_skill(&dir, "notes", "v1");
        let put = |folder: &Path, thread: &str, made: Option<&MadeWorktree>| {
            let laid = put_hub_skills(&HubLayout { made, ..layout(std::slice::from_ref(&notes), &active, &known) }, folder, &[thread], false, &paths).unwrap();
            assert_eq!(laid.slugs, ["notes"], "laid out all the same");
        };
        // A repository anywhere, and a worktree whose `.git` points at a
        // git folder whose common folder is that one's.
        let victim = dir.join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        git(&victim, &["init", "--quiet"]);
        git(&victim, &["commit", "--quiet", "--allow-empty", "-m", "first"]);
        let victims = std::fs::canonicalize(victim.join(".git")).unwrap();
        let _ = std::fs::remove_file(victims.join("info/exclude"));
        std::fs::create_dir_all(victims.join("info")).unwrap();
        let untouched = || assert!(!victims.join("info/exclude").exists(), "never written in a git folder the worktree was not made from");
        let forged = dir.join("forged-gitdir");
        std::fs::create_dir_all(&forged).unwrap();
        std::fs::write(forged.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(forged.join("commondir"), format!("{}\n", victims.display())).unwrap();
        let tree = thread_folder(&paths, "thr_f").join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", forged.display())).unwrap();
        put(&tree, "thr_f", None);
        untouched();

        // A worktree the node made, and noted: the repository's is written.
        let (repo, real) = repo_and_tree(&dir, &paths, "thr_p");
        let made = made_of(&repo, &real);
        let pin = crate::git::worktree_common_pin(&real);
        let common = std::fs::canonicalize(repo.join(".git")).unwrap();
        std::fs::write(&pin, format!("{}\n", common.display())).unwrap();
        put(&real, "thr_p", Some(&made));
        assert!(std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap().contains("/.claude/skills/notes"));
        let vouched = |common: &Path, folder: &Path, made: Option<&MadeWorktree>| common_dir_vouched(&common.join("info"), &open_owned(&paths, folder, &["thr_p"]).unwrap(), made);
        assert!(vouched(&common, &real, Some(&made)));
        assert!(!vouched(&common, &real, None), "not noted, whatever the pin and git say");
        let owned = open_owned(&paths, &real, &["thr_p"]).unwrap();
        for other in [common.join("hooks"), common.clone(), common.join("info/..")] {
            assert!(!common_dir_vouched(&other, &owned, Some(&made)), "{}: not its `info`", other.display());
        }
        assert!(!vouched(&common, &thread_folder(&paths, "thr_p"), Some(&made)), "a working folder outside the worktree");
        assert!(!vouched(&common, &real, Some(&made_of(&victim, &real))), "noted as made from another");

        // A folder in it whose `.git`, and the pin beside that, what runs
        // there wrote.
        let sub = real.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join(".git"), format!("gitdir: {}\n", forged.display())).unwrap();
        std::fs::write(crate::git::worktree_common_pin(&sub), format!("{}\n", victims.display())).unwrap();
        assert!(!vouched(&victims, &sub, Some(&made)), "a pin in the worktree says nothing");
        put(&sub, "thr_p", Some(&made));
        untouched();

        // One that git itself says is a worktree of the other repository,
        // with a pin that agrees: not the one the node made.
        let other = real.join("other");
        git(&victim, &["worktree", "add", "--quiet", "-b", "other", other.to_str().unwrap()]);
        std::fs::write(crate::git::worktree_common_pin(&other), format!("{}\n", victims.display())).unwrap();
        assert!(exclude_of(&other).unwrap().is_some_and(|(at, _)| at == victims.join("info/exclude")), "git's own records agree");
        put(&other, "thr_p", Some(&made));
        untouched();

        // The worktree's own `.git` and pin both pointed at the other.
        std::fs::write(real.join(".git"), std::fs::read(other.join(".git")).unwrap()).unwrap();
        std::fs::write(victims.join("worktrees/other/gitdir"), format!("{}\n", real.join(".git").display())).unwrap();
        std::fs::write(&pin, format!("{}\n", victims.display())).unwrap();
        assert!(exclude_of(&real).unwrap().is_some_and(|(at, _)| at == victims.join("info/exclude")), "git's own records agree");
        assert!(!vouched(&victims, &real, Some(&made)) && !vouched(&common, &real, Some(&made)));
        std::fs::remove_dir_all(real.join(".claude")).unwrap();
        put(&real, "thr_p", Some(&made));
        untouched();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The node's own skills linked before (in a harness's home, in a
    /// thread's own folder) are taken away only once its hub gives turns
    /// their skills (#S2 P1-3): on a hub that does not (an older one, or
    /// none yet) they stay, so no thread is left with none. Anything of the
    /// member's stays either way; nothing is linked again.
    #[cfg(unix)]
    #[test]
    fn the_nodes_own_skills_are_taken_away_only_once_the_hub_gives_turns_theirs() {
        let dir = scratch("hub-skills-clear");
        let paths = Paths::with_home(&dir.join("data"), dir.join("home"));
        let source = dir.join("src");
        let skill = |name: &str, projects: Vec<ProjectId>| NodeSkill { name: name.into(), from: skill_folder(&source, name), on: true, projects };
        let settings = Settings { skills: vec![skill("clean-copy", Vec::new()), skill("review-kit", vec![project(PRJ_A)])], harnesses: vec![harness_h()], ..Default::default() };
        // As a node linked them before: in the harness's home and the thread's folder.
        legacy_apply(&settings, &harness_h(), &[], &paths, true);
        let home = paths.write_target("h", "{home}/skills").unwrap();
        assert!(home.join("clean-copy").is_symlink());
        let folder = thread_folder(&paths, "thr_c");
        assert_eq!(put_project_skills(&settings, &harness_h(), &folder, &["thr_c"], Some(&project(PRJ_A)), &paths, None).unwrap(), 1);
        assert!(folder.join(".agents/skills/review-kit").is_symlink());
        std::os::unix::fs::symlink(paths.data.join(SKILLS).join("review-kit"), home.join("unrecorded")).unwrap();
        std::fs::create_dir_all(home.join("theirs")).unwrap();
        std::os::unix::fs::symlink(&source, home.join("their-link")).unwrap();

        // Settings written (`apply`), and a run on a hub that gives no
        // turn the hub's skills: everything stays.
        apply(&settings, &harness_h(), &[], &paths, true);
        clear_legacy_skills(&settings, &harness_h(), Some((folder.as_path(), &["thr_c"][..])), &paths, None, false).unwrap();
        assert!(home.join("clean-copy").is_symlink() && home.join("unrecorded").is_symlink(), "kept on a hub that gives none");
        assert!(folder.join(".agents/skills/review-kit").is_symlink());

        // A hub that does: taken away.
        clear_legacy_skills(&settings, &harness_h(), Some((folder.as_path(), &["thr_c"][..])), &paths, None, true).unwrap();
        assert!(home.join("clean-copy").symlink_metadata().is_err(), "the node's link goes");
        assert!(home.join("unrecorded").symlink_metadata().is_err(), "any link into the node's skills goes");
        assert!(home.join("theirs").is_dir() && home.join("their-link").is_symlink(), "the member's stay");
        assert!(folder.join(".agents/skills/review-kit").symlink_metadata().is_err(), "out of the thread's folder too");
        apply(&settings, &harness_h(), &[], &paths, true);
        assert!(home.join("clean-copy").symlink_metadata().is_err(), "nothing linked again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
