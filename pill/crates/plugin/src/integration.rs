//! Integration, place and sandbox manifests: `pill-plugin.json` with
//! `kind: "integration"`, `"place"` or `"sandbox"`.
//!
//! Built-in integrations and the ones members or agents write themselves
//! go through the same structs and the same validator
//! ([`IntegrationManifest::check`]); only a package pill ships may call
//! itself built in or wear an audited tier's badge. The shape is the JSON
//! Schema in `docs/plugins/pill-plugin.schema.json`, field for field: every
//! object here is closed (`deny_unknown_fields`), so a misspelt key fails
//! loudly instead of quietly dropping a rule. The canonical specification
//! is the wiki page `architecture/integrations`.
//!
//! What a manifest can never say:
//!
//! - **A webhook.** A trigger is a `stream` (an outbound WebSocket, SSE,
//!   long-poll or local watch) or a `poll` (cursor polling). `"webhook"` is
//!   refused when the manifest is read, as is any key naming a webhook
//!   outside a trigger's `event_schema` (which describes upstream data).
//! - **An unpinned or self-updating install.** Versions are exact,
//!   downloads carry a SHA-256 per platform, and `no_auto_update` is always
//!   true ([`crate::installer`]).
//! - **A shell, a launcher or a bare interpreter.** The runner starts the
//!   integration's own program with an argument vector, never `sh -c`,
//!   `npx` or `node -e` ([`crate::runner`]).
//! - **An environment that runs something else.** Overrides are opt-out
//!   switches only, and never name a variable that changes what program
//!   runs, what it loads, where it sends traffic, or where a profile keeps
//!   its files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Read;
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::installer::{InstallSpec, InstallStrategy};
use pill_proto::integrations_exec::SECRET_ENV_HELPER_BIN;
pub use pill_proto::integrations_exec::{is_reserved_built_in_id, reserved_id_refused, RedactionPreset, TriggerOrder, TriggerParamKind, TriggerParamSpec, BUILT_IN_ID_PREFIX};
use crate::manifest::{check_setup_url, PluginTip, SetupStep, SUMMARY_MOST};

/// The integration and place manifest contract's version.
pub const INTEGRATION_SPEC: u32 = 1;
/// The longest `agent_hints.summary_line`, in characters.
pub const SUMMARY_LINE_MOST: usize = 120;
/// The longest `agent_hints.recommend_when`, in characters: when an agent
/// reaches for it or suggests it, what it does that is easy to miss, and
/// which neighbour to take instead.
pub const RECOMMEND_WHEN_MOST: usize = 280;
/// The most `agent_hints.exclude_terms`.
pub const EXCLUDE_TERMS_MOST: usize = 48;
/// The shortest and longest `agent_hints.exclude_terms` entry, in characters.
pub const EXCLUDE_TERM_LEAST: usize = 2;
pub const EXCLUDE_TERM_MOST: usize = 32;
/// The most `agent_hints.agent_managed_node.provisioning_steps`.
pub const AGENT_NODE_STEPS_MOST: usize = 16;
/// The longest `agent_managed_node` provisioning step or teardown
/// command, in characters: one command or one instruction.
pub const AGENT_NODE_STEP_MOST: usize = 400;
/// The longest `agent_managed_node` guidance (`ssh_key_setup`,
/// `firewall_guidance`, `session_guidance`), in characters.
pub const AGENT_NODE_GUIDANCE_MOST: usize = 800;
/// The longest `agent_managed_node.cloud_init_flag`, in characters.
pub const AGENT_NODE_FLAG_MOST: usize = 64;
/// The largest icon, in bytes.
pub const ICON_MOST: u64 = 8 * 1024;
/// The shortest interval a `poll` trigger may ask for.
pub const POLL_INTERVAL_LEAST_SECS: u64 = 5;
/// The bounds of `auth.vault.unlock_ttl_secs`, and its default.
pub const VAULT_TTL_LEAST_SECS: u64 = 60;
pub const VAULT_TTL_MOST_SECS: u64 = 86_400;
pub const VAULT_TTL_DEFAULT_SECS: u64 = 3_600;
/// The longest `display_name`, in characters: a noun phrase that still
/// reads after "Add", "Remove" and "Let Atlas use".
pub const DISPLAY_NAME_MOST: usize = 26;
/// The longest `setup_label`, the words of the setup page's link.
pub const SETUP_LABEL_MOST: usize = 40;
/// The most `aliases`, and the longest one, in characters.
pub const ALIASES_MOST: usize = 12;
pub const ALIAS_MOST: usize = 32;
/// The longest `summary` of a built-in, in characters (a custom plugin
/// keeps [`SUMMARY_MOST`]).
pub const BUILT_IN_SUMMARY_MOST: usize = 56;
/// Words a built-in's `display_name` and `summary` never say: a protocol,
/// a format or a kind of program belongs in `aliases` and under "What
/// runs", never in what a member reads. Matched as whole words, any case.
pub const BUILT_IN_BANNED_WORDS: &[&str] = &["CLI", "MCP", "CalDAV", "CardDAV", "IMAP", "SMTP", "OCR", "WebDAV", "Rego", "Markdown", "LaTeX", "SQL", "OAuth", "WebSocket", "headless", "Terraform"];
/// The bounds of `auth.extension_pair.pair_ttl_secs`, and its default.
pub const PAIR_TTL_LEAST_SECS: u64 = 30;
pub const PAIR_TTL_MOST_SECS: u64 = 3_600;
pub const PAIR_TTL_DEFAULT_SECS: u64 = 300;
/// The bounds of `auth.extension_pair.verify_poll_ms`, and its default.
pub const VERIFY_POLL_LEAST_MS: u64 = 500;
pub const VERIFY_POLL_MOST_MS: u64 = 60_000;
pub const VERIFY_POLL_DEFAULT_MS: u64 = 2_000;
/// The one placeholder `auth.extension_pair.smoke_cleanup_args` may hold:
/// the session the smoke test started.
pub const SESSION_ID_PLACEHOLDER: &str = "{session_id}";
/// The one placeholder `revoke_one_args` and `pair_replace_args` hold: the
/// paired browser's own id.
pub const BROWSER_ID_PLACEHOLDER: &str = "{browser_id}";
/// What `trust_disclosure` and `enable_instructions` may name: the browser
/// and the machine chosen.
pub const SHEET_PLACEHOLDERS: &[&str] = &["browser", "machine"];
/// The longest `pair_note` and `test_note`, a row's second line: as a
/// built-in's line.
pub const ROW_NOTE_MOST: usize = 56;
/// The longest `about`, one whole sentence on the entry's own page.
pub const ABOUT_MOST: usize = 120;
/// The longest `auth.providers[].instead.says`, in characters.
pub const PROVIDER_INSTEAD_SAYS_MOST: usize = 180;
/// The most options a `select` field may offer.
pub const SELECT_OPTIONS_MOST: usize = 32;
/// The most distinct inputs one address may name in braces.
pub const URL_PLACEHOLDERS_MOST: usize = 6;
/// The longest `oauth.client_id` quoted back in a complaint, in bytes.
const CLIENT_ID_QUOTED_MOST: usize = 128;
/// The longest address a manifest may write, in bytes, before any
/// placeholder in it is looked at.
pub const URL_LENGTH_MOST: usize = 2048;
/// The most addresses one templated address may read as, over every
/// value its placeholders can take: each is checked, so this bounds the
/// work a manifest can ask of the validator.
pub const URL_CANDIDATES_MOST: usize = 64;

// The shells, launchers and interpreters, and the rules reading them, are
// `pill_proto::integrations_exec`'s: one list the validator, the plugin
// runner, the hub and the node all read, so they never drift.
pub use pill_proto::integrations_exec::{in_package, is_interpreter, is_python_runner_module, is_shell, pins_script, INTERPRETERS, LAUNCHERS, PYTHON_RUNNER_MODULES, SCRIPT_EXTENSIONS, SHELLS};

// The dangerous-variable lists live in `pill-proto`, one list the node's
// own backstop (`env_reserved`) is built on too, so the two never drift.
pub use pill_proto::integrations_exec::{is_dangerous_env, DANGEROUS_ENV, DANGEROUS_ENV_PREFIXES, DANGEROUS_ENV_WORDS};

/// The only values `runtime.env_overrides` may set, any case: overrides are
/// for opting out (telemetry, update checks, colour, pagers), not for
/// configuring.
pub const OPT_OUT_VALUES: &[&str] = &["", "0", "1", "true", "false", "on", "off", "yes", "no", "never", "none", "disabled", "auto"];

/// Exact `name = value` overrides allowed beyond [`OPT_OUT_VALUES`], each
/// as written: a switch whose only "off" spelling is a word of its own, or
/// a limit that keeps a server's answers within what the hub holds.
pub const PINNED_ENV_OVERRIDES: &[(&str, &str)] = &[
    // Fern-generated CLIs (ElevenLabs): the file backend under the profile's
    // config folder, never the macOS login Keychain or Windows Credential
    // Manager, which hold the member's own sign-in.
    ("FERN_CLI_CREDENTIAL_STORE", "file"),
    // Microsoft 365: trims each tool's request-body schema past this many
    // bytes, so a work account's whole `tools/list` stays within what the
    // hub keeps of a server's list (`TOOLS_CACHE_BYTES_MOST`); a tool past
    // it would be refused.
    ("MS365_MCP_TOOL_DEFINITION_BUDGET", "2048"),
];

/// A program's file name, lower case, without `.exe` or a trailing version
/// (`python3.12` is `python`, `node18` is `node`, `node-20` is `node`).
pub(crate) fn program_base(command: &str) -> String {
    pill_proto::integrations_exec::program_names(command).pop().unwrap_or_default()
}

/// Whether `name = value` may be a `runtime.env_overrides` entry: an
/// upper-case name that is neither [`is_dangerous_env`] nor reserved by the
/// node ([`env_reserved_by_node`]: bare `EDITOR`, `PAGER`, `USER`,
/// `GIT_CONFIG*`, ...), an opt-out value ([`OPT_OUT_VALUES`]), an empty
/// value for a tool's own pager or editor (`GH_PAGER`, `GIT_EDITOR`), and
/// never a weaker value for the zero-telemetry baseline (`1`, or its equal
/// `true`); or one of [`PINNED_ENV_OVERRIDES`] exactly.
pub fn check_env_override(name: &str, value: &str) -> Result<(), String> {
    if !env_name().is_match(name) {
        return Err(format!("runtime.env_overrides {name:?} is not an environment variable name (A-Z, 0-9, _)"));
    }
    if is_dangerous_env(name) {
        return Err(format!("runtime.env_overrides {name:?} changes what program runs, what it loads, where it connects or where its files live, and may not be set"));
    }
    // The node's own backstop refuses these at every run (bare `EDITOR`,
    // `PAGER`, `USER`, `GIT_CONFIG*`, ...), so a manifest naming one never
    // connects: refuse it here first. The baseline is checked below.
    if env_reserved_by_node(name) && !crate::runner::TELEMETRY_BASELINE.iter().any(|(key, _)| *key == name) {
        return Err(format!("runtime.env_overrides {name:?} is the person's own or one Pill sets on every run, and may not be set"));
    }
    if PINNED_ENV_OVERRIDES.contains(&(name, value)) {
        return Ok(());
    }
    if ["PAGER", "EDITOR", "VISUAL"].iter().any(|suffix| name.ends_with(suffix)) && !value.is_empty() {
        return Err(format!("runtime.env_overrides {name} names a program: it may only be emptied (\"\")"));
    }
    if !OPT_OUT_VALUES.contains(&value.to_ascii_lowercase().as_str()) {
        return Err(format!("runtime.env_overrides {name}={value:?} is not an opt-out value ({})", OPT_OUT_VALUES.iter().map(|v| format!("{v:?}")).collect::<Vec<_>>().join(", ")));
    }
    // A baseline switch may be said its tool's own way (`"true"` for
    // `DISABLE_TELEMETRY`), never weaker.
    if let Some((_, forced)) = crate::runner::TELEMETRY_BASELINE.iter().find(|(key, _)| *key == name) {
        if value != *forced && !pill_proto::integrations_exec::baseline_equivalent(value) {
            return Err(format!("runtime.env_overrides may not weaken {name}={forced}"));
        }
    }
    Ok(())
}

/// Whether the node refuses `name` from a manifest at every run
/// (`pill_proto::integrations_exec::env_reserved`): the dangerous list, the
/// person's own (`USER`, `EDITOR`, `PAGER`, ...), what loads code (`GEM_*`,
/// `CLASSPATH`), every `GIT_CONFIG*` and `BUN_INSPECT*`, the folders it
/// isolates and the telemetry baseline. Every manifest variable is checked
/// against this one list, so the validator never drifts behind the node.
pub fn env_reserved_by_node(name: &str) -> bool {
    pill_proto::integrations_exec::env_reserved(name)
}

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a fixed pattern compiles"))
}

macro_rules! pattern {
    ($name:ident, $pattern:expr) => {
        pub(crate) fn $name() -> &'static Regex {
            static CELL: OnceLock<Regex> = OnceLock::new();
            regex(&CELL, $pattern)
        }
    };
}

pattern!(reverse_dns, r"^[a-z][a-z0-9-]*(\.[a-z0-9][a-z0-9-]*)+$");
pattern!(env_name, r"^[A-Z_][A-Z0-9_]*$");
pattern!(snake, r"^[a-z][a-z0-9_]*$");
pattern!(tag, r"^[a-z][a-z0-9_-]*$");
pattern!(trigger_id, r"^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$");
pattern!(bare_program, r"^[A-Za-z0-9][A-Za-z0-9._+-]*$");
pattern!(flag, r"^--?[A-Za-z0-9][A-Za-z0-9-]*=?$");
pattern!(default_profile, r"^[A-Za-z0-9][A-Za-z0-9 ._-]{0,63}$");

/// What a `runtime.blocked_flags[].flag` is, word for word the schema's
/// `pattern`: `-` or `--`, then a name with no whitespace or `=` that does
/// not start with `-`. So `-L`, `-rc`, `--webhook`; never `-`, `--`,
/// `---x` or `--flag=value`. Valid in Rust's `regex` and in ECMA-262.
pub const BLOCKED_FLAG_PATTERN: &str = r"^--?[^\s=-][^\s=]*$";

pattern!(blocked_flag_token, BLOCKED_FLAG_PATTERN);

/// What a `runtime.non_path_flags[].flag` is, word for word the schema's
/// `pattern`: a long flag's whole name (`--jq`, `--template`) or one short
/// letter or digit (`-q`, `-t`); never a cluster (`-qx`), `=`, a dot or a
/// bare `-`/`--`. The proxied path check ignores any other
/// ([`pill_proto::integrations_exec::non_path_flag_ok`]). Valid in Rust's
/// `regex` and in ECMA-262.
pub const NON_PATH_FLAG_PATTERN: &str = r"^(?:--[A-Za-z0-9][A-Za-z0-9_-]*|-[A-Za-z0-9])$";

pattern!(non_path_flag_token, NON_PATH_FLAG_PATTERN);

/// The longest `runtime.blocked_arg_prefixes` entry, in characters: the
/// schema's `maxLength`.
pub const BLOCKED_ARG_PREFIX_MAX: usize = 32;

/// The longest `runtime.blocked_arg_substrings` entry, in characters: the
/// schema's `maxLength`.
pub const BLOCKED_ARG_SUBSTRING_MAX: usize = 64;

/// The longest `runtime.blocked_unquoted_names` entry, in characters: the
/// schema's `maxLength`.
pub const BLOCKED_UNQUOTED_NAME_MAX: usize = 64;

/// The longest `runtime.blocked_flag_value_suffixes[].suffix`, in
/// characters: the schema's `maxLength`.
pub const BLOCKED_FLAG_VALUE_SUFFIX_MAX: usize = 64;

/// The longest `runtime.blocked_flag_value_suffixes[].strip_after` entry, in
/// characters: the schema's `maxLength`.
pub const BLOCKED_FLAG_VALUE_STRIP_AFTER_MAX: usize = 8;

/// The most `runtime.blocked_flag_value_substrings[].substrings` one entry
/// names: the schema's `maxItems`.
pub const BLOCKED_FLAG_VALUE_SUBSTRINGS_MOST: usize = 16;

/// The most `runtime.flag_value_hosts[].hosts` one entry names: the schema's
/// `maxItems`.
pub const FLAG_VALUE_HOSTS_MOST: usize = 16;

/// Whether `token` is one subcommand word for `blocked_subcommands` and a
/// `blocked_flags[].subcommand`: not empty, not a flag, no whitespace.
fn is_subcommand_word(token: &str) -> bool {
    !token.is_empty() && !token.starts_with('-') && !token.chars().any(char::is_whitespace)
}
pattern!(closed_inbound, r"^[A-Za-z0-9_.:][A-Za-z0-9_.:-]{0,63}$");
pattern!(sandbox_secret, r"^[A-Za-z0-9_]+$");
pattern!(spdx, r"^[(]*(LicenseRef-[A-Za-z0-9.-]+|[A-Za-z0-9][A-Za-z0-9.-]*[+]?)[)]*( (AND|OR|WITH) [(]*(LicenseRef-[A-Za-z0-9.-]+|[A-Za-z0-9][A-Za-z0-9.-]*[+]?)[)]*)*$");
pattern!(provider_id, r"^[a-z][a-z0-9_-]*$");
pattern!(placeholder, r"\{([a-z][a-z0-9_]*)(?:\.([a-z][a-z0-9_]*))?\}");
pattern!(network_host, r"^(\*\.)?[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*$");

/// `check_setup_url` for any field: an `https://` address with a host.
pub(crate) fn check_https(field: &str, url: &str) -> Result<(), String> {
    check_setup_url(url).map_err(|why| why.replacen("setup_url", field, 1))
}

/// [`check_https`], and a host the hub may be sent to on a manifest's word:
/// never this machine, a link-local or cloud metadata address, or a host
/// written as a number some resolver may read as one of those.
pub(crate) fn check_public_https(field: &str, url: &str) -> Result<(), String> {
    check_https(field, url)?;
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once(':').map_or(authority, |(host, _)| host).to_ascii_lowercase();
    let refused = || Err(format!("{field} {url:?} points at this machine, a link-local or a cloud metadata address"));
    if host == "localhost" || host.ends_with(".localhost") || ["metadata", "metadata.google.internal", "instance-data", "instance-data.ec2.internal"].contains(&host.as_str()) {
        return refused();
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_broadcast() || ip.octets()[0] == 0 || ip == Ipv4Addr::new(100, 100, 100, 200) {
            return refused();
        }
    } else if host.split('.').all(|label| label.chars().all(|c| c.is_ascii_digit()) || label.strip_prefix("0x").is_some_and(|hex| hex.chars().all(|c| c.is_ascii_hexdigit()))) {
        return Err(format!("{field} {url:?} writes its host as a number that is not a plain IPv4 address"));
    }
    Ok(())
}

/// [`check_public_https`], held tighter for an address pill itself is sent
/// to once a profile's values fill it (an OAuth endpoint, a site's check):
/// no user (`@`), no whitespace or control character, no `\`, a host that
/// is a dotted name (never `localhost`, `*.local`, `*.internal`,
/// `*.home.arpa`, a single label, or one ending in a dot) or a public
/// address ([`pill_proto::integrations_exec::ip_is_public`]).
pub fn check_runtime_public_https(field: &str, url: &str) -> Result<(), String> {
    if url.len() > URL_LENGTH_MOST {
        return Err(format!("{field} is longer than {URL_LENGTH_MOST} bytes"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(format!("{field} holds whitespace, a control character or a backslash"));
    }
    check_public_https(field, url)?;
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(format!("{field} names a user: an address takes a host alone"));
    }
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or("").to_ascii_lowercase(),
        None => authority.rsplit_once(':').map_or(authority, |(host, _)| host).to_ascii_lowercase(),
    };
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !pill_proto::integrations_exec::ip_is_public(ip) {
            return Err(format!("{field} points at a private, loopback or link-local address"));
        }
        return Ok(());
    }
    let own = [".local", ".internal", ".localhost", ".home.arpa"];
    if host.is_empty() || host.ends_with('.') || !host.contains('.') || own.iter().any(|end| host.ends_with(end)) {
        return Err(format!("{field} points at a host on this machine or its network"));
    }
    Ok(())
}

/// A `url` field's value: an `https://` address of any host, a server on
/// the member's own network or tailnet included (OpenBao, Bitwarden,
/// vdirsyncer, a self-hosted analytics server): a host (an IPv6 address bracketed), no
/// user (`@`), no backslash, whitespace or line-breaking character, a port 1
/// to 65535 where given.
/// Pill itself is only ever sent to one held to
/// [`check_runtime_public_https`].
pub fn check_url_field(field: &str, url: &str) -> Result<(), String> {
    if url.len() > URL_LENGTH_MOST {
        return Err(format!("{field} is longer than {URL_LENGTH_MOST} bytes"));
    }
    if url.chars().any(|c| c.is_whitespace() || pill_proto::breaks_line(c) || c == '\\') {
        return Err(format!("{field} holds whitespace, a control character or a backslash"));
    }
    let Some(rest) = url.strip_prefix("https://") else { return Err(format!("{field} is not an https:// address")) };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(format!("{field} names a user: an address takes a host alone"));
    }
    // An IPv6 address is bracketed, and only its `:port` may follow the
    // bracket. Any other host holds no `:` at all: past the host's first
    // one is its port alone (`https://a:b:443` names no host).
    let port = match authority.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((host, after)) if host.parse::<std::net::Ipv6Addr>().is_ok() => match after {
                "" => None,
                after => Some(after.strip_prefix(':').ok_or_else(|| format!("{field} has more than a port after its bracketed host"))?),
            },
            _ => return Err(format!("{field} has a bracketed host that is not an IPv6 address")),
        },
        None => {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
                return Err(format!("{field} has no host, or one that is not a name or an address"));
            }
            port
        }
    };
    if let Some(port) = port {
        if !port.parse::<u16>().is_ok_and(|port| port >= 1) {
            return Err(format!("{field} has a port that is not 1 to 65535"));
        }
    }
    Ok(())
}

/// A member's own hosted MCP server's address as typed into a `url` field
/// a custom-host `runtime.remote_mcp_url` names
/// ([`RemoteMcpApiKeySpec::allow_custom_host`]), written one way: trimmed,
/// `https://` (any case) written in lower case or put before a bare
/// `host[:port][/path]`, any trailing `/` dropped. Any other scheme
/// (`http://`, `file://`) is refused. Checked whole afterwards
/// ([`check_url_field`], [`check_custom_remote_mcp_url`]).
pub fn normalize_custom_host_url(field: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    let rest = match value.get(..8) {
        Some(scheme) if scheme.eq_ignore_ascii_case("https://") => &value[8..],
        _ if value.contains("://") => {
            return Err(format!("{field} is not an https:// address"));
        }
        _ => value,
    };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return Err(format!("{field} names no server"));
    }
    Ok(format!("https://{rest}"))
}

/// Whether a path holds a percent-escape that could hide a traversal, a
/// separator or a control character (`%2e` `.`, `%2f` `/`, `%5c` `\`, `%25`
/// `%`, `%00` to `%1f`, `%7f`), any case, or a `%` that escapes nothing.
fn hides_traversal(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.iter().enumerate().filter(|(_, b)| **b == b'%').any(|(at, _)| match path.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok().filter(|_| hex.bytes().all(|b| b.is_ascii_hexdigit()))) {
        Some(byte) => matches!(byte, b'.' | b'/' | b'\\' | b'%' | 0x7f) || byte < 0x20,
        None => true,
    })
}

/// Why a filled custom-host address failed [`check_runtime_public_https`],
/// in the member's words: the field they typed it in by its label, never
/// the address itself (a member reads it as it is said, a dotted host
/// would read as code).
fn public_refusal(field: &str, why: &str) -> String {
    if why.contains("as a number") {
        format!("{field} writes its host as a number: give its name, or a plain public address")
    } else if why.contains("on this machine or its network") {
        format!("{field} names a host on this machine or its network: give its full public name")
    } else if ["private", "this machine", "link-local", "metadata"].iter().any(|word| why.contains(word)) {
        format!("{field} points at a private, loopback or link-local address: Pill only calls a public server")
    } else {
        format!("{field} is not a public https:// address")
    }
}

/// A member's own hosted MCP server's address, filled in, before pill
/// sends it a key ([`RemoteMcpApiKeySpec::allow_custom_host`]): an
/// `https://` address of a dotted name or a public address
/// ([`check_runtime_public_https`]) with a port 1 to 65535 where given,
/// and a plain path: no user (`@`), query (`?`), fragment (`#`),
/// backslash, brace or whitespace, no `.`, `..` or empty (`//`) piece (nor
/// one with path parameters, `..;`), and no escape hiding a `.`, `/`, `\`,
/// `%` or a control character (`%2e`, `%2f`, `%5c`, `%25`, `%00`, any case).
/// A host written as numbers that is not a plain dotted IPv4 address
/// (`127.1`, `0x7f.1`, `0177.0.0.1`) is refused here, as it would be at
/// connect time. `field` is the member's own word for it (the field's
/// label), and every refusal is said in plain words.
pub fn check_custom_remote_mcp_url(field: &str, url: &str) -> Result<(), String> {
    if url.len() > URL_LENGTH_MOST {
        return Err(format!("{field} is longer than {URL_LENGTH_MOST} bytes"));
    }
    let Some(rest) = url.strip_prefix("https://") else { return Err(format!("{field} is not an https:// address")) };
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '{' | '}' | '?' | '#' | '@')) {
        return Err(format!("{field} holds a user, a query, a fragment, a brace, a backslash or whitespace: a server's address takes a host and a path alone"));
    }
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // A bracketed IPv6 address is read here only to find its port: the
    // shared public check ([`check_public_https`]) refuses IPv6 literals
    // today, so none reaches a call.
    let port = match authority.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((host, after)) if host.parse::<std::net::Ipv6Addr>().is_ok() => match after {
                "" => None,
                after => Some(after.strip_prefix(':').ok_or_else(|| format!("{field} has more than a port after its bracketed host"))?),
            },
            _ => return Err(format!("{field} has a bracketed host that is not an IPv6 address")),
        },
        None => {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) || host.starts_with(['.', '-']) || host.contains("..") {
                return Err(format!("{field} has no host, or one that is not a name or an address"));
            }
            // A label that may be read as a number: all digits, or any
            // label starting `0x` (a bare `0x`, or one with letters past
            // `f`, too, whatever a given resolver makes of it). Wider on
            // purpose: a host of such labels alone that is no plain dotted
            // quad is refused, never left to a resolver (`inet_aton`'s) that
            // reads hex, octal or short forms (`0x7f.1`, `0177.0.0.1`,
            // `2130706433`) as an address.
            let numeric = |label: &str| label.bytes().all(|b| b.is_ascii_digit()) || label.get(..2).is_some_and(|x| x.eq_ignore_ascii_case("0x"));
            if host.split('.').all(numeric) && host.parse::<std::net::Ipv4Addr>().is_err() {
                return Err(format!("{field} writes its host as a number: give its name, or a plain public address"));
            }
            // Said here in plain words before the shared checks, which
            // name the address itself.
            let lower = host.to_ascii_lowercase();
            if lower == "localhost" || lower.ends_with(".localhost") {
                return Err(public_refusal(field, "this machine"));
            }
            if !lower.contains('.') || [".local", ".internal", ".home.arpa"].iter().any(|end| lower.ends_with(end)) {
                return Err(public_refusal(field, "on this machine or its network"));
            }
            port
        }
    };
    if port.is_some_and(|port| !(port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port >= 1))) {
        return Err(format!("{field} has a port that is not 1 to 65535"));
    }
    if !path.is_empty() {
        let pieces: Vec<&str> = path[1..].split('/').collect();
        let last = pieces.len() - 1;
        // A trailing `/` is the one empty piece a path may end with; a dot
        // piece is one with or without path parameters (`..;x`).
        let dots = |piece: &str| matches!(piece.split(';').next(), Some("." | ".."));
        if pieces.iter().enumerate().any(|(at, piece)| dots(piece) || (piece.is_empty() && at != last)) {
            return Err(format!("{field} has a dot or an empty piece in its path"));
        }
        if hides_traversal(path) {
            return Err(format!("{field} hides a dot, a slash, a backslash, a percent sign or a control character in an escape in its path"));
        }
        if !path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~%!$&'()*+,;=:".contains(&b)) {
            return Err(format!("{field} has a character its path may not hold"));
        }
    }
    check_runtime_public_https(field, url).map_err(|why| public_refusal(field, &why))
}

/// A relative path inside a profile's folder: plain parts (letters, digits,
/// `.`, `_`, `-`), no part only dots (`.`, `..`), never from `/`, `\` or
/// `~`, at most 256 bytes and eight parts: the hosting node's own check
/// ([`pill_proto::integrations_exec::profile_subdir_check`]).
pub fn profile_relative_path(path: &str) -> Result<(), String> {
    pill_proto::integrations_exec::profile_subdir_check(path)
}

/// A seed file's path: [`profile_relative_path`], and never the profile's
/// own secrets or one of its folders, by the hosting node's own list.
fn seed_path(path: &str) -> Result<(), String> {
    profile_relative_path(path)?;
    if pill_proto::integrations_exec::PROFILE_OWN_NAMES.iter().any(|own| path.eq_ignore_ascii_case(own)) {
        return Err("it is one of the profile's own files or folders".into());
    }
    Ok(())
}

/// A variable `profiles.extra_dir_envs` may point at a folder: a name that
/// changes nothing about what runs, and none pill sets itself.
fn extra_dir_env_ok(name: &str) -> Result<(), String> {
    if !env_name().is_match(name) {
        return Err("not an environment variable name (A-Z, 0-9, _)".into());
    }
    // `env_reserved_by_node` holds the dangerous list, the folders the node
    // isolates (`TMPDIR`, `BAKU_RUNTIME_DIR`, `HOME`) and the baseline.
    if env_reserved_by_node(name) || ["TMP", "TEMP", "USERPROFILE"].contains(&name) {
        return Err("it changes what runs or where its files live, or Pill sets it".into());
    }
    Ok(())
}

/// One piece of a template seed file, in order: text as written, what one
/// `{{...}}` names, or the pieces of one `{{#if field.<key>}}` block.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SeedPiece {
    Text(String),
    Dir(String),
    Value(SeedValue),
    /// Written only where the profile's value for the field `key` is not
    /// blank. Never holds another: blocks do not nest.
    If { key: String, pieces: Vec<SeedPiece> },
}

/// A non-secret value a template names: `{{field.<key>}}` or
/// `{{preset.<key>}}`, as it is or `|trim_end_slash`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SeedValue {
    /// `field.<key>` or `preset.<key>`, as a refusal names it.
    token: String,
    key: String,
    trim_end_slash: bool,
}

/// The one modifier a seed value takes: `/` characters at its end dropped,
/// so a path joined to an address never starts with two.
const SEED_TRIM_END_SLASH: &str = "trim_end_slash";

/// A value a profile keeps of what it is bound to: an id that goes into an
/// argument ([`pill_proto::integrations_exec::arg_id_check`]), or, for a
/// browser's application and name, a line of at most 128 bytes.
fn check_bound_value(key: &str, value: &str) -> Result<(), String> {
    match key {
        "browser_app" | "browser_name" if value.len() <= 128 => Ok(()),
        "browser_app" | "browser_name" => Err(format!("{key} is longer than 128 bytes")),
        _ => pill_proto::integrations_exec::arg_id_check(key, value),
    }
}

/// A value a manifest writes for an input (`preset`, an option's `set`), as
/// the input holds it: a string, a number or true/false.
fn input_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// One non-secret value against the field that asks for it.
fn check_field_value(field: &AuthField, value: &str) -> Result<(), String> {
    let key = &field.name;
    if value.is_empty() {
        return if field.required { Err(format!("{key} is required")) } else { Ok(()) };
    }
    if value.len() > URL_LENGTH_MOST {
        return Err(format!("{key} is longer than {URL_LENGTH_MOST} bytes"));
    }
    match field.field_type {
        FieldType::Select if !field.options.iter().any(|option| option.value == value) => return Err(format!("{key} is not one of its options")),
        FieldType::Url => check_url_field(key, value)?,
        FieldType::Host => {
            // A host name, and a port where it says one (`host:8443`).
            let (host, port) = value.rsplit_once(':').map_or((value, None), |(host, port)| (host, Some(port)));
            if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
                return Err(format!("{key} is a host name: letters, digits, `.`, `-` and `_`, and a `:port` where it has one"));
            }
            if port.is_some_and(|port| !port.parse::<u16>().is_ok_and(|port| port >= 1)) {
                return Err(format!("{key}'s port is not 1 to 65535"));
            }
        }
        _ => {}
    }
    if let Some(pattern) = &field.pattern {
        let anchored = format!("^(?:{pattern})$");
        let matcher = regex::RegexBuilder::new(&anchored).size_limit(1 << 20).dfa_size_limit(1 << 20).build().map_err(|_| format!("{key}'s pattern does not compile"))?;
        if !matcher.is_match(value) {
            return Err(format!("{key} is not in the form it asks for"));
        }
    }
    Ok(())
}

/// The eight categories integrations are browsed by, everyday things
/// first and software last (wiki `architecture/integrations` 2.2). Every
/// member sees the same eight; a plugin picks one, it cannot add one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationCategory {
    EverydayPersonal,
    FilesDocuments,
    WebMediaDesign,
    ProjectsTasks,
    BusinessFinance,
    SecurityPrivacy,
    ResearchData,
    SoftwareCloud,
}

impl IntegrationCategory {
    /// In the order the switcher shows them.
    pub const ALL: [IntegrationCategory; 8] = [Self::EverydayPersonal, Self::FilesDocuments, Self::WebMediaDesign, Self::ProjectsTasks, Self::BusinessFinance, Self::SecurityPrivacy, Self::ResearchData, Self::SoftwareCloud];

    /// Its id, as a manifest writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EverydayPersonal => "everyday_personal",
            Self::FilesDocuments => "files_documents",
            Self::WebMediaDesign => "web_media_design",
            Self::ProjectsTasks => "projects_tasks",
            Self::BusinessFinance => "business_finance",
            Self::SecurityPrivacy => "security_privacy",
            Self::ResearchData => "research_data",
            Self::SoftwareCloud => "software_cloud",
        }
    }

    /// What a member reads.
    pub fn label(self) -> &'static str {
        match self {
            Self::EverydayPersonal => "Everyday & Personal",
            Self::FilesDocuments => "Files, Notes & Documents",
            Self::WebMediaDesign => "Web, Media & Design",
            Self::ProjectsTasks => "Projects & Tasks",
            Self::BusinessFinance => "Business, Finance & Sales",
            Self::SecurityPrivacy => "Security & Privacy",
            Self::ResearchData => "Research & Data",
            Self::SoftwareCloud => "Software & Cloud",
        }
    }

    /// Its shelves (`subcategory` ids) in order, each with what a member
    /// reads. Projects & Tasks has none: its entries stand in one list.
    pub fn subcategories(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::EverydayPersonal => &[("mail_calendar", "Mail & Calendar"), ("messaging", "Messaging"), ("health_rides", "Health & Rides")],
            Self::FilesDocuments => &[("docs_knowledge", "Docs & Knowledge"), ("pdfs_conversion", "PDFs & Conversion")],
            Self::WebMediaDesign => &[("web", "Web"), ("video_audio_images", "Video, Audio & Images"), ("design_3d", "Design & 3D")],
            Self::ProjectsTasks => &[],
            Self::BusinessFinance => &[("payments_shops", "Payments & Shops"), ("accounting_finance", "Accounting & Finance"), ("marketing_web_customers", "Marketing, Websites & Customers"), ("people_hiring", "People & Hiring")],
            Self::SecurityPrivacy => &[("vaults_network", "Password Vaults & Network"), ("compliance_audits", "Compliance & Audits")],
            Self::ResearchData => &[("papers_reports", "Papers & Reports"), ("notebooks_data", "Notebooks, Data & Proofs")],
            Self::SoftwareCloud => &[("code", "Code"), ("cloud_servers", "Cloud & Servers"), ("app_hosting", "App Hosting"), ("databases", "Databases"), ("monitoring_testing", "Monitoring & Testing")],
        }
    }
}

/// Where an integration comes from, shown as its badge. Only packages pill
/// ships may wear anything but `custom`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationTier {
    /// An audited open-source CLI (preferred): `runtime.mode` `cli`.
    OpenSourceCli,
    /// An audited open-source MCP server run locally: `stdio_mcp`.
    OpenSourceMcp,
    /// An official hosted MCP server, closed source, badged as such:
    /// `remote_mcp`.
    OfficialRemoteMcp,
    /// Written by a member or an agent.
    Custom,
}

/// Where an integration may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionLocality {
    /// Any node whose OS it supports.
    AnyNode,
    /// A macOS node only (iMessage).
    MacosNodeOnly,
    /// Only the machine it was set up on (Docker, Tailscale): never
    /// proxied by its manifest's default.
    LocalHostOnly,
    /// The hub calls it directly: always and only a remote MCP server.
    HubDirect,
}

/// How it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeMode {
    /// A program run once per call.
    Cli,
    /// A local MCP server over stdio.
    StdioMcp,
    /// A hosted MCP server over HTTPS.
    RemoteMcp,
}

/// How a member signs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthFlow {
    OauthPkce,
    DeviceCode,
    QrCode,
    ApiKeyGuided,
    LocalPermission,
    SessionVault,
    BrowserSession,
    RemoteMcpOauth,
    /// A browser extension paired with the integration's local helper,
    /// verified live (`auth.extension_pair`).
    ExtensionPair,
    None,
}

impl AuthFlow {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OauthPkce => "oauth_pkce",
            Self::DeviceCode => "device_code",
            Self::QrCode => "qr_code",
            Self::ApiKeyGuided => "api_key_guided",
            Self::LocalPermission => "local_permission",
            Self::SessionVault => "session_vault",
            Self::BrowserSession => "browser_session",
            Self::RemoteMcpOauth => "remote_mcp_oauth",
            Self::ExtensionPair => "extension_pair",
            Self::None => "none",
        }
    }
}

/// How one profile is kept apart from another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileIsolationStrategy {
    /// `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` and
    /// `XDG_STATE_HOME` under the profile's folder.
    #[default]
    XdgEnv,
    /// `profiles.config_dir_flag <profile folder>` before the arguments.
    ConfigDirFlag,
    /// `profiles.profile_flag <profile name>` before the arguments.
    ProfileFlag,
    /// `profiles.profile_env_var` set to a keychain namespace of its own.
    KeychainNamespace,
    /// `profiles.profile_env_var` set to a token folder of its own.
    OauthTokenSet,
}

impl ProfileIsolationStrategy {
    /// Whether a run is given `profiles.profile_env_var`. Every strategy is
    /// named, so a new one has to say.
    pub fn sets_profile_env_var(self) -> bool {
        match self {
            Self::KeychainNamespace | Self::OauthTokenSet => true,
            Self::XdgEnv | Self::ConfigDirFlag | Self::ProfileFlag => false,
        }
    }
}

/// What a profile may do, granted per project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityTier {
    ReadOnly,
    Standard,
    Admin,
}

impl CapabilityTier {
    /// Lowest first.
    pub const ALL: [CapabilityTier; 3] = [Self::ReadOnly, Self::Standard, Self::Admin];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Standard => "standard",
            Self::Admin => "admin",
        }
    }
}

/// Operating systems.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsKind {
    Macos,
    Linux,
    Windows,
}

/// A built-in way in whose one secret the hosting machine reads itself,
/// read-only, from an app the member is already signed in to
/// (`auth.local_secret_import`), and keeps sealed beside the profile's
/// other secrets: the value never crosses the wire, never reaches a screen
/// and is never typed. A closed list, each an importer the node carries
/// in its own code: a manifest names one, never a path or a query, and
/// only a built-in may (a plugin of the owner's own is refused).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalSecretImport {
    /// The Flighty app for macOS's own database, in its sandbox container:
    /// its account token, as `FLIGHTY_TOKEN`.
    FlightyMacosApp,
}

impl LocalSecretImport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FlightyMacosApp => "flighty_macos_app",
        }
    }

    /// The one operating system it reads on.
    pub fn os(self) -> OsKind {
        match self {
            Self::FlightyMacosApp => OsKind::Macos,
        }
    }

    /// The one variable its secret is kept as.
    pub fn env(self) -> &'static str {
        match self {
            Self::FlightyMacosApp => "FLIGHTY_TOKEN",
        }
    }

    /// The one integration that may name it.
    pub fn integration_id(self) -> &'static str {
        match self {
            Self::FlightyMacosApp => "dev.pill.flighty",
        }
    }

    /// As the hub names it to the hosting node.
    pub fn source(self) -> pill_proto::integrations_exec::LocalSecretSource {
        match self {
            Self::FlightyMacosApp => pill_proto::integrations_exec::LocalSecretSource::FlightyMacosApp,
        }
    }
}

/// Another built-in's connected profile this way in can be set up from, on
/// the owner's one click (`auth.providers[].import_from`): the values it
/// names are copied into the new profile, and the secrets it names go
/// straight to the machine that keeps it, never to a screen. Built-ins only:
/// a plugin of the owner's own never reads another integration's sign-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileImportSource {
    /// The other integration's manifest id: `dev.pill.emails`.
    pub integration_id: String,
    /// The way in its profile signs in with; none for an integration with
    /// one way in (Google Workspace).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    /// This way's field, and the other's it is copied from.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// This way's secret, and the other's it is copied from.
    pub secrets: BTreeMap<String, String>,
    /// Said where what was copied is refused, as a vendor may hold a
    /// password to less than this way needs (Fastmail's, to mail alone). On
    /// an `oauth_pkce` way, said while its page waits: a client may take one
    /// account alone, and refuses any other where Pill hears nothing of it.
    /// One line of at most [`SCOPE_HINT_MOST`] characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_mismatch_hint: Option<String>,
}

/// The longest a [`ProfileImportSource::scope_mismatch_hint`] may be, in
/// characters.
pub const SCOPE_HINT_MOST: usize = 200;

/// OS permissions a `local_permission` integration checks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsPermission {
    FullDiskAccess,
    Automation,
    Accessibility,
    Contacts,
    Calendars,
    /// Reminders (EventKit): its own pane of Privacy & Security.
    Reminders,
}

/// How a trigger hears of events. There is no webhook, and never will be:
/// pill opens no inbound public endpoint. Reading `"webhook"` fails with
/// words that say so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    /// A persistent outbound connection or local watch: WebSocket, SSE,
    /// long-poll, IMAP IDLE, a watched database.
    Stream,
    /// Outbound cursor/watermark polling, every `poll_interval_secs`.
    Poll,
    /// [`TriggerKind::Poll`] of an MCP server: one of its tools that only
    /// reads, called every `poll_interval_secs`. The one kind an integration
    /// whose runtime is an MCP server may declare.
    McpPoll,
}

/// Why a trigger kind of `"webhook"` is refused.
pub const WEBHOOK_REFUSED: &str = "trigger kind \"webhook\" is refused: Pill never opens inbound webhooks or tunnels; use \"stream\" (an outbound WebSocket, SSE, long-poll or local watch) or \"poll\" (cursor polling)";

impl TriggerKind {
    /// Whether it asks every interval, rather than being told.
    pub fn polls(self) -> bool {
        matches!(self, Self::Poll | Self::McpPoll)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Poll => "poll",
            Self::McpPoll => "mcp_poll",
        }
    }
}

impl Serialize for TriggerKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TriggerKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        match text.as_str() {
            "stream" => Ok(Self::Stream),
            "poll" => Ok(Self::Poll),
            "mcp_poll" => Ok(Self::McpPoll),
            other if other.to_ascii_lowercase().contains("webhook") => Err(serde::de::Error::custom(WEBHOOK_REFUSED)),
            other => Err(serde::de::Error::unknown_variant(other, &["stream", "poll", "mcp_poll"])),
        }
    }
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// An event source an integration offers routines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerSpec {
    pub kind: TriggerKind,
    /// Unique in the manifest, dotted lower-case words: `messages.new`.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The integration's own arguments that produce the events (JSON
    /// lines for a stream; one page per call for a poll). `{cursor}` is
    /// replaced with the last cursor ([`crate::runner::substitute_cursor`]).
    /// Every kind's but `mcp_poll`'s, which runs none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_args: Vec<String>,
    /// How often a poll runs: at least [`POLL_INTERVAL_LEAST_SECS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_interval_secs: Option<u64>,
    /// The field in each event that advances the cursor (a poll's, always).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_field: Option<String>,
    /// The field that makes an event unique, for dedupe; or several joined
    /// with `+` (`id+updated_at`), so one that is updated is an event again
    /// ([`pill_proto::dedupe_id`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe_key: Option<String>,
    /// A JSON Schema of one event, for authoring filters. Upstream data:
    /// its keys are never read as the manifest's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_schema: Option<Value>,
    /// Whether a routine may run a filter script over its events.
    #[serde(default = "yes")]
    pub filter_script_supported: bool,
    /// A poll's: where its events are when its page is one JSON object, as
    /// a dotted path (`data` for `{"object": "list", "data": [...]}`).
    /// Left out: the page is a JSON array or one JSON object per line.
    /// Never on a stream ([`pill_proto::integrations_exec::trigger_items_path_ok`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_path: Option<String>,
    /// A poll's: the order its page lists events in. Left out: oldest
    /// first. `newest_first` is turned around on the node, so events pass
    /// on oldest first and the cursor moves to the newest in one poll.
    /// A stream takes only the default.
    #[serde(default, skip_serializing_if = "TriggerOrder::is_oldest_first")]
    pub order: TriggerOrder,
    /// A poll's quiet ending: the code (and the words on stderr) its
    /// program ends a poll that found nothing with, read as an empty page
    /// rather than a failure (jira-cli's `issue list`: 1, `No result
    /// found`). Never on a stream ([`pill_proto::integrations_exec::TriggerEmptyExit`]).
    /// Read strictly: a key the manifest format does not have is refused
    /// ([`strict_empty_exit`]), though the wire passes one over.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "strict_empty_exit")]
    pub empty_exit: Option<pill_proto::integrations_exec::TriggerEmptyExit>,
    /// What a routine may narrow it by: each fills `{param:<name>}` in
    /// `command_args`, as one argument, never through a shell
    /// ([`TriggerParamSpec`]). Read strictly ([`strict_params`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "strict_params")]
    pub params: BTreeMap<String, TriggerParamSpec>,
    /// The dotted paths of an event a routine's `match_filter` may read; no
    /// other field is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filter_fields: Vec<String>,
    /// A poll's that prints a state rather than a list of events: the
    /// dotted paths whose change is the event. It prints one JSON object
    /// (or null, for nothing now) or an array told apart by `dedupe_key`,
    /// at `items_path` when that is given, and has no cursor. Each event is
    /// `{change, previous, current, changed_fields, snapshot}`, one for each
    /// item of an array that is `added`, `changed` or `removed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff_fields: Vec<String>,
    /// Only for a live subscription, which ends by itself; never a routine's
    /// or a View's, which would run it around the clock (a private API that
    /// may close the account of whoever polls it all day).
    #[serde(default, skip_serializing_if = "is_false")]
    pub subscription_only: bool,
    /// An `mcp_poll`'s: the tool it calls, by the exact name its server
    /// lists. One that only reads: its name says so ([`writes_by_name`]) or
    /// the manifest's own `read_only_tools` does, and the server's listing is
    /// held to it again before it is called
    /// ([`pill_proto::integrations_exec::check_polled_tool`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// An `mcp_poll`'s, on a bundle: which of `runtime.remote_mcp_servers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    /// An `mcp_poll`'s: the tool's arguments, `{cursor}` and
    /// `{param:<name>}` filled in the values
    /// ([`pill_proto::integrations_exec::fill_tool_args`]).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub tool_args: serde_json::Map<String, Value>,
    /// An `mcp_poll`'s: words (case aside) of an answer that is no JSON and
    /// means nothing was found (telegram-mcp's `No chats found`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub empty_text_match: Vec<String>,
    /// An `mcp_poll`'s: words (case aside) of an answer that is no JSON and
    /// means the tool failed, where its server does not say `isError`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub error_text_match: Vec<String>,
    /// An `mcp_poll`'s: the dotted path that is in the tool's JSON only when
    /// it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_field: Option<String>,
    /// An `mcp_poll`'s: what the tool's text answers are written in, where
    /// that is not JSON (Linear's indented text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_format: Option<pill_proto::integrations_exec::ToolTextFormat>,
    /// A poll's: the codes other than 0 its program may end with and still
    /// have printed its answer, one whole JSON object or array (`bao status`:
    /// 2 for a sealed vault). Every other is a failure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted_exit_codes: Vec<i32>,
    /// A poll's: what its program prints, whole, when it found nothing and
    /// ends with 0: `""` for nothing at all, else its words (tea's `No
    /// workflow runs found`). Read as an empty list, so a first poll of one is
    /// a baseline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub empty_stdout: Vec<String>,
    /// With `diff_fields`: `items_path` holds a map (`{"<key>": {...}}`), each
    /// of whose values is an item, given its key under this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_key_field: Option<String>,
    /// A poll's, with `items_path`: true where an answer with nothing to list
    /// leaves the last part of that path out (Search Console's `rows`), so it
    /// is read as an empty list. Left out, a path that is not there is a
    /// failure, which is how one written wrong is found.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing_items_empty: bool,
    /// The only fields of an item Pill reads, keeps or passes on, as dotted
    /// paths (through each item of a list on the way): the rest go as the
    /// answer is read, before anything of it is kept. For an answer that can
    /// hold a secret, or data its provider lets nobody keep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_allowlist: Vec<String>,
    /// With `diff_fields`: false for a list that holds only the newest, where
    /// one no longer listed only made room for another: it is no `removed`,
    /// and stays known.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub emit_removed: bool,
    /// A poll's: JSON its `command_args` pass as one word, by name:
    /// `{json:<name>}`. `{cursor}` and `{param:<name>}` are filled in its
    /// values, never put into its text
    /// ([`pill_proto::integrations_exec::fill_trigger_args`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json_args: BTreeMap<String, Value>,
    /// What `{cursor}` is until there is one: for a query that cannot be
    /// asked without. Left out: what reads `{cursor}` is left out of a first
    /// poll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_start: Option<String>,
}

/// Tools whose name [`writes_by_name`] takes for a write and that only read,
/// each by its built-in's own id and its exact name, as that built-in's
/// AUDIT.md read them: a noun ("upload status"), or a report that is run. One
/// is added once its source or its documentation was read, never for its name,
/// and to the audit script's `AUDITED_READS` too; the server's own listing is
/// still held to it in every session
/// ([`pill_proto::integrations_exec::check_polled_tool`]).
const AUDITED_READS: [(&str, &str); 2] = [("dev.pill.google-analytics", "run_realtime_report"), ("dev.pill.riverside", "social_get_upload_status")];

/// Whether a tool's name says it changes something, or runs what it is
/// given: a word of it that is a write whatever it stands beside (`delete`,
/// `send`), or, where it does not begin with a word that reads (`get`,
/// `list`), one that can be either (`post`, `run`). Words are told apart at
/// `_`, `-`, `.` and a capital. A name is no proof that a tool only reads:
/// the server's own listing is held to that as it is called.
pub fn writes_by_name(tool: &str) -> bool {
    const READS: [&str; 24] = ["get", "list", "read", "search", "find", "show", "describe", "fetch", "query", "count", "check", "view", "poll", "browse", "lookup", "retrieve", "export", "summarize", "inspect", "monitor", "watch", "diff", "compare", "whoami"];
    const WRITES: [&str; 34] = [
        "send", "create", "update", "delete", "remove", "write", "patch", "put", "exec", "execute", "mutate", "mutation", "insert", "upsert", "upload", "publish", "deploy", "invite", "destroy", "drop", "purge", "grant", "revoke", "approve", "reject", "pay",
        "refund", "transfer", "acknowledge", "escalate", "resolve", "rename", "terminate", "overwrite",
    ];
    const EITHER: [&str; 36] = [
        "post", "run", "edit", "set", "add", "mark", "start", "stop", "cancel", "close", "open", "reply", "forward", "archive", "unarchive", "move", "copy", "join", "leave", "pin", "unpin", "merge", "submit", "trigger", "enable", "disable", "subscribe", "unsubscribe",
        "book", "order", "buy", "call", "restart", "reset", "apply", "import",
    ];
    let mut words: Vec<String> = Vec::new();
    let mut lower_before = false;
    for c in tool.chars() {
        if !c.is_ascii_alphanumeric() {
            words.push(String::new());
            lower_before = false;
            continue;
        }
        if words.is_empty() || (c.is_ascii_uppercase() && lower_before) {
            words.push(String::new());
        }
        lower_before = !c.is_ascii_uppercase();
        if let Some(word) = words.last_mut() {
            word.push(c.to_ascii_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    let reads = words.first().is_some_and(|first| READS.contains(&first.as_str()));
    words.iter().any(|word| WRITES.contains(&word.as_str()) || (!reads && EITHER.contains(&word.as_str())))
}

impl TriggerSpec {
    /// Whether it polls a state for a change (`diff_fields`), rather than a
    /// list of events by cursor.
    pub fn is_diff(&self) -> bool {
        !self.diff_fields.is_empty()
    }

    /// How its answer is read and how long what is kept of it stays, as
    /// whoever polls it is told, under its integration's `retention`.
    pub fn how(&self, retention: Option<&RetentionPolicy>) -> pill_proto::integrations_exec::TriggerHow {
        pill_proto::integrations_exec::TriggerHow {
            accepted_exit_codes: self.accepted_exit_codes.clone(),
            empty_stdout: self.empty_stdout.clone(),
            items_key_field: self.items_key_field.clone(),
            missing_items_empty: self.missing_items_empty,
            field_allowlist: self.field_allowlist.clone(),
            quiet_removed: !self.emit_removed,
            json_args: self.json_args.clone(),
            cursor_start: self.cursor_start.clone(),
            keep_days: retention.and_then(|policy| policy.derived_max_days),
            purge_on_disconnect: retention.is_some_and(|policy| policy.purge_on_disconnect),
        }
    }

    /// Whether its words are filled in a way its machine alone can: within a
    /// query, or as JSON.
    pub fn fills_structured(&self) -> bool {
        self.command_args.iter().any(|word| pill_proto::integrations_exec::fills_structured(word))
    }

    /// Whether a routine's filter may read `field`.
    fn filters_on(&self, field: &str) -> bool {
        self.filter_fields.iter().any(|known| known == field)
    }
}

/// A manifest's `params`, each read with no key but its own, as
/// [`strict_empty_exit`] reads.
fn strict_params<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, TriggerParamSpec>, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Strict {
        #[serde(rename = "type")]
        kind: TriggerParamKind,
        description: String,
        #[serde(default)]
        required: bool,
        #[serde(default)]
        pattern: Option<String>,
        #[serde(default)]
        max_len: Option<usize>,
        #[serde(default)]
        flag: Option<String>,
    }
    let read = BTreeMap::<String, Strict>::deserialize(deserializer)?;
    Ok(read.into_iter().map(|(name, Strict { kind, description, required, pattern, max_len, flag })| (name, TriggerParamSpec { kind, description, required, pattern, max_len, flag })).collect())
}

/// Whether `value` is, whole, what a parameter's `pattern` says: the
/// engine [`pill_proto::integrations_exec::check_trigger_params`] is given
/// (linear in time, its compiled size bounded). The node runs the same.
fn param_matches(pattern: &str, value: &str) -> Result<bool, String> {
    let compiled = |text: &str| regex::RegexBuilder::new(text).size_limit(1 << 20).build().map_err(|err| err.to_string());
    compiled(pattern)?;
    Ok(compiled(&pill_proto::integrations_exec::whole_value_pattern(pattern))?.is_match(value))
}

/// Whether an integration offers triggers at all (`triggers_policy`): said
/// outright, so one that has none is known to have none on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggersPolicy {
    /// It declares at least one.
    #[serde(rename = "enabled")]
    Enabled,
    /// It has none, for its `triggers_none_reason`.
    #[serde(rename = "none")]
    NoTriggers,
}

/// Why an integration has no triggers (`triggers_none_reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggersNoneReason {
    /// A local tool or action utility with no server-side stream of events
    /// to follow (a file converter, a linter, a browser an agent drives);
    /// the files or sign-ins it works with may persist.
    StatelessLocalTool,
    /// Reference reading: nothing in it happens to the member.
    ReferenceLookup,
    /// It only acts; it has nothing to read back.
    WriteOnlyAction,
    /// Its upstream offers no way to read what is new.
    NoUpstreamReadApi,
    /// It must not be watched: what it holds is too sensitive (a password
    /// vault), or the owner ruled it out.
    SensitiveOrOwnerOptOut,
}

/// A manifest's `empty_exit`, read with no key but its own: the wire type
/// passes an unknown key over (so an older node never refuses a newer
/// hub's frame), a manifest never does.
fn strict_empty_exit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<pill_proto::integrations_exec::TriggerEmptyExit>, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Strict {
        code: i32,
        stderr_contains: String,
    }
    Ok(Option::<Strict>::deserialize(deserializer)?.map(|Strict { code, stderr_contains }| pill_proto::integrations_exec::TriggerEmptyExit { code, stderr_contains }))
}

/// The most servers one `runtime.remote_mcp_servers` names.
pub const REMOTE_MCP_SERVERS_MOST: usize = 16;

/// Why a plugin of the owner's own may not name `runtime.remote_mcp_servers`
/// ([`IntegrationManifest::check`] without `allow_built_in`).
pub const REMOTE_MCP_SERVERS_REFUSED: &str = "runtime.remote_mcp_servers is only for packages Pill ships: a bundle sends one sign-in to every server it names, and a plugin's approval does not list each host yet; name one server in runtime.remote_mcp_url";

/// One hosted MCP server of a bundle behind one sign-in
/// (`runtime.remote_mcp_servers`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteMcpServer {
    /// Its id within the bundle, which names it to a harness after the
    /// integration's (`google-workspace_gmail`): a lowercase letter, then
    /// lowercase letters and digits, at most 24 ([`is_remote_mcp_server_id`]).
    pub id: String,
    /// Its name as the owner reads it (`Gmail`); left out: its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its address: a public `https://` one, which may name `select`
    /// fields as `runtime.remote_mcp_url` may.
    pub url: String,
}

/// One server a profile of a `remote_mcp` integration reaches, its address
/// filled ([`IntegrationManifest::remote_mcp_endpoints`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteMcpEndpoint {
    /// Its id within `runtime.remote_mcp_servers`; none for the one server
    /// of `runtime.remote_mcp_url`.
    pub id: Option<String>,
    /// Its name as the owner reads it (`runtime.remote_mcp_servers[].name`,
    /// `Gmail`); none where the manifest gives none, or for one server.
    pub name: Option<String>,
    pub url: String,
    /// The fixed headers every MCP request to it carries
    /// (`runtime.remote_mcp_headers`, checked): the same for each server of
    /// a bundle.
    pub headers: BTreeMap<String, String>,
}

/// The most headers one `runtime.remote_mcp_headers` names.
pub const REMOTE_MCP_HEADERS_MOST: usize = 16;
/// The longest name of one, in bytes.
pub const REMOTE_MCP_HEADER_NAME_MOST: usize = 64;
/// The longest value of one, in bytes.
pub const REMOTE_MCP_HEADER_VALUE_MOST: usize = 256;

/// The headers `runtime.remote_mcp_headers` may never name, in lower case,
/// beside [`REMOTE_MCP_API_KEY_HEADERS`] and every name under
/// [`REMOTE_MCP_RESERVED_HEADER_PREFIXES`]. `scripts/audit-integrations.mjs`
/// and the JSON Schema keep the same list.
pub const REMOTE_MCP_FORBIDDEN_HEADERS: &[&str] = &[
    // Sign-ins, credentials and cookies.
    "proxy-authorization",
    "www-authenticate",
    "proxy-authenticate",
    "cookie",
    "cookie2",
    "set-cookie",
    "apikey",
    "x-goog-api-key",
    "x-amz-security-token",
    "dpop",
    "x-auth-token",
    "x-access-token",
    "x-csrf-token",
    "x-xsrf-token",
    "private-token",
    // Which host is meant, by which route, and who is asking.
    "host",
    "origin",
    "referer",
    "forwarded",
    "via",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-forwarded-port",
    "x-forwarded-user",
    "x-remote-user",
    "x-real-ip",
    "x-remote-ip",
    "x-client-ip",
    "x-cluster-client-ip",
    "x-originating-ip",
    "client-ip",
    "x-original-url",
    "x-rewrite-url",
    "x-original-host",
    "x-original-method",
    "x-http-method",
    "x-http-method-override",
    "x-method-override",
    "x-override-method",
    "true-client-ip",
    "cf-connecting-ip",
    "fastly-client-ip",
    // One connection's own, how a message is framed, and what the
    // transport says itself.
    "connection",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "http2-settings",
    "content-length",
    "content-type",
    "content-encoding",
    "content-range",
    "expect",
    "accept",
    "accept-encoding",
    "accept-ranges",
    "range",
    "if-match",
    "if-none-match",
    "if-modified-since",
    "if-unmodified-since",
    "if-range",
    "cache-control",
    "pragma",
    "max-forwards",
    "date",
    "user-agent",
    "last-event-id",
];

/// The names `runtime.remote_mcp_headers` may never start with: the MCP
/// transport's own (`Mcp-Session-Id`), a proxy's and a browser's.
pub const REMOTE_MCP_RESERVED_HEADER_PREFIXES: &[&str] = &["mcp-", "proxy-", "sec-"];

/// One fixed header of `runtime.remote_mcp_headers`: its name in lower case
/// (so no two differ by case alone), a letter, then letters, digits and `-`,
/// not ending in `-`, never one Pill, HTTP or a sign-in sets
/// ([`REMOTE_MCP_FORBIDDEN_HEADERS`]); its value one line of printable
/// ASCII, no space at either end and no `{` or `}`: written out, never a
/// placeholder. The error never repeats the value.
pub fn check_remote_mcp_header(name: &str, value: &str) -> Result<(), String> {
    const FIELD: &str = "runtime.remote_mcp_headers";
    if name.is_empty() || name.len() > REMOTE_MCP_HEADER_NAME_MOST {
        return Err(format!("{FIELD}: a name is 1 to {REMOTE_MCP_HEADER_NAME_MOST} bytes"));
    }
    // Before its shape, in any case: `Authorization` is refused for what it
    // is, not for its capital.
    let lower = name.to_ascii_lowercase();
    if REMOTE_MCP_API_KEY_HEADERS.contains(&lower.as_str()) || REMOTE_MCP_FORBIDDEN_HEADERS.contains(&lower.as_str()) || REMOTE_MCP_RESERVED_HEADER_PREFIXES.iter().any(|prefix| lower.starts_with(prefix)) {
        return Err(format!("{FIELD} may not name {name:?}: a sign-in, the connection or the MCP transport sets it"));
    }
    let plain = name.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !name.ends_with('-');
    if !plain {
        return Err(format!("{FIELD}: {name:?} is not a lowercase letter, then lowercase letters, digits and -, not ending in -"));
    }
    if value.is_empty() || value.len() > REMOTE_MCP_HEADER_VALUE_MOST {
        return Err(format!("{FIELD}.{name} is 1 to {REMOTE_MCP_HEADER_VALUE_MOST} bytes"));
    }
    if !value.bytes().all(|b| (0x20..=0x7e).contains(&b)) || value.trim() != value {
        return Err(format!("{FIELD}.{name} is one line of printable ASCII, with no space at either end"));
    }
    if value.contains(['{', '}']) {
        return Err(format!("{FIELD}.{name} holds a brace: its value is fixed, never a placeholder"));
    }
    Ok(())
}

/// Every header of `runtime.remote_mcp_headers`: at most
/// [`REMOTE_MCP_HEADERS_MOST`], each held to [`check_remote_mcp_header`].
/// Checked as the manifest is, as its servers are resolved
/// ([`IntegrationManifest::remote_mcp_endpoints`]) and again by the hub on
/// each request.
pub fn check_remote_mcp_headers(headers: &BTreeMap<String, String>) -> Result<(), String> {
    if headers.len() > REMOTE_MCP_HEADERS_MOST {
        return Err(format!("runtime.remote_mcp_headers names {} headers: at most {REMOTE_MCP_HEADERS_MOST}", headers.len()));
    }
    headers.iter().try_for_each(|(name, value)| check_remote_mcp_header(name, value))
}

/// Whether `id` is a `runtime.remote_mcp_servers` id: a lowercase letter,
/// then lowercase letters and digits, at most 24. Never a `-` or `_`: its
/// server is named `<integration>_<profile>_<id>`, and a harness may say `_`
/// for a `-`, so `work`'s `log-drain` would be `work-log`'s `drain`. An
/// integration of one server has no such id: its own may have a `-`.
pub fn is_remote_mcp_server_id(id: &str) -> bool {
    id.len() <= 24 && id.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// The host of an `https://` address, lowercase, without its port: what
/// `permissions.network` is matched against.
fn url_host(url: &str) -> String {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = match authority.strip_prefix('[') {
        Some(literal) => literal.split_once(']').map_or(literal, |(host, _)| host),
        None => authority.rsplit_once(':').map_or(authority, |(host, _)| host),
    };
    host.to_ascii_lowercase()
}

/// Where an agent's run of a `cli` starts (`runtime.run_folder`), in place of
/// an empty folder made for it alone. A program reads what it finds where it
/// starts (`.env`, a config file, a plugin), so only a tool audited to run
/// nothing and send nothing on such a file's word names one. But for a tool
/// whose whole work is to do what those files say, asked for by name: Bruno
/// sends the requests of the collection it is started in, their scripts held
/// in its safe sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunFolderRule {
    /// The calling thread's own folder, or the one in it the call names
    /// (`integration_exec`'s `folder`), on the thread's own machine. A call
    /// from elsewhere, and a thread with no folder it may write, start in an
    /// empty folder as ever.
    Thread,
    /// [`Self::Thread`], and a call from elsewhere starts in a folder its
    /// profile keeps, for a tool whose own store is where it starts (MLflow's
    /// `mlflow.db`): never lost with a throwaway one.
    ThreadOrProfile,
}

/// How an integration's program runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationRuntime {
    pub mode: RuntimeMode,
    /// The program: a bare name installed by `install`, or `./path` in the
    /// package. Required for `cli` and `stdio_mcp`; never for `remote_mcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Arguments always passed first (an MCP server's `serve`; an
    /// interpreter's script). Never for `remote_mcp`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The hosted MCP server, `https://`, for `remote_mcp` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_mcp_url: Option<String>,
    /// Several hosted MCP servers behind one sign-in, for `remote_mcp`
    /// only and instead of `remote_mcp_url` (Google Workspace's Gmail,
    /// Drive, Calendar... servers, one Google grant): each a server of its
    /// own to a thread, every one called with the profile's one sign-in.
    /// The first is the one the sign-in is found at; the hub refuses a
    /// sign-in where another names a different authorization server
    /// ([`RemoteMcpServer`], [`IntegrationManifest::remote_mcp_endpoints`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_mcp_servers: Vec<RemoteMcpServer>,
    /// Fixed headers the hub sends with every MCP request to the hosted
    /// server (each of a bundle's), for `remote_mcp` only: a vendor's own
    /// switch, written out (`{"x-vendor-mode": "split"}`). Never a secret, a
    /// placeholder or a header Pill, HTTP or a sign-in sets
    /// ([`check_remote_mcp_header`]), and never sent to the sign-in's own
    /// addresses (its discovery, registration and token requests). A plugin
    /// of the owner's own may name them too, held to the same checks
    /// ([`check_remote_mcp_headers`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub remote_mcp_headers: BTreeMap<String, String>,
    /// Opt-out switches forced on every run ([`check_env_override`]).
    /// Profile isolation, secrets and the runner's zero-telemetry baseline
    /// all win over them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_overrides: BTreeMap<String, String>,
    /// Argument prefixes never run, e.g. `[["listen"]]` for Stripe. See
    /// [`crate::runner::check_blocked_subcommands`] for the matching.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_subcommands: Vec<Vec<String>>,
    /// Flags a caller may never pass, everywhere or under a subcommand,
    /// e.g. `{"subcommand": ["sync"], "flag": "--webhook"}`. A flag
    /// `runtime.args` pins (`--api-url=https://...`) is the manifest's own
    /// and never refused; the caller overriding it is. See
    /// [`crate::runner::check_blocked_flags`] for the matching.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_flags: Vec<BlockedFlag>,
    /// Value prefixes no word of a caller's may start with, alone or as a
    /// value inside it (`--list=|cmd`, `-l|cmd`), any ASCII case: `["|",
    /// "http://", "https://"]` for a program that runs a file name
    /// starting with `|` as a command and fetches one naming an address
    /// (SeqKit's `xopen`), wherever it opens one. See
    /// [`crate::runner::check_blocked_arg_prefixes`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_arg_prefixes: Vec<String>,
    /// `blocked_arg_prefixes` that hold up to a level alone: `[{"prefix":
    /// "@", "tier": "read_only"}]` for a program that puts a file's text in
    /// place of an `@<file>` word before it reads its flags (the Azure CLI),
    /// so every rule on a word could be passed in a file, while a standard
    /// caller still hands it `@params.json`. The hub sends the node those of
    /// the caller's level among the run's `blocked_arg_prefixes`. See
    /// [`crate::runner::check_blocked_arg_prefixes`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tier_blocked_arg_prefixes: Vec<TierBlockedArgPrefix>,
    /// Substrings no word of a caller's may hold anywhere, any ASCII case:
    /// `["${"]` for a program that expands a value mid-word (the Stripe
    /// CLI's `x${.env:KEY}`), where no prefix rule sees it. A tab or a line
    /// break inside one hides nothing (`/pr\toc/`). For a `cli` only. See
    /// [`crate::runner::check_blocked_arg_substrings`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_arg_substrings: Vec<String>,
    /// Names no word of a caller's may hold once the program has taken out
    /// its own quoting, exact case, where no letter stands before one:
    /// `["data:", "format_opts"]` for FFmpeg, whose filtergraph reads
    /// `d\ata:` and `da''ta:` as `data:`, past every substring rule. For a
    /// `cli` only. See [`crate::runner::check_blocked_unquoted_names`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_unquoted_names: Vec<String>,
    /// Flag values no caller may pass ending in a suffix, any ASCII case,
    /// alone or before a `strip_after` delimiter: `{"flag": "-t", "suffix":
    /// "lua", "strip_after": ["+", "-"]}` for a program that picks what to
    /// run from how a flag's value ends (Pandoc runs a custom Lua writer
    /// for any `-t` name ending in `lua`, `./wlua` or `wlua+smart`). For a
    /// `cli` only. See [`crate::runner::check_blocked_flag_value_suffixes`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_flag_value_suffixes: Vec<BlockedFlagValueSuffix>,
    /// What no value of a flag's may hold, any ASCII case, everywhere or
    /// under a subcommand, at every level or up to one: `{"subcommand":
    /// ["ad", "user", "show"], "flag": "--id", "substrings": ["/", "?",
    /// "%", ".."]}` for a program that writes the value into an address as
    /// typed (the Azure CLI), so one of those aims the request at something
    /// else. With no `flag`, every word of the call under its subcommand.
    /// For a `cli` only. See
    /// [`crate::runner::check_blocked_flag_value_substrings`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_flag_value_substrings: Vec<BlockedFlagValueSubstrings>,
    /// Flags whose value is an address the program sends the sign-in to, and
    /// the only hosts it may name: `{"subcommand": ["keyvault", "secret"],
    /// "flag": "--id", "hosts": ["*.vault.azure.net"]}`. For a `cli` only.
    /// See [`crate::runner::check_flag_value_hosts`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flag_value_hosts: Vec<FlagValueHosts>,
    /// No word of a caller's may be a dotted flag (`--sandbox.x=1`,
    /// `-s.x`): for a `yargs` CLI, which reads one as a nested option past
    /// every exact-name `blocked_flags` entry and pinned `runtime.args`
    /// flag. Left out: `false`. See
    /// [`crate::runner::check_blocked_dotted_flags`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_dotted_flags: Option<bool>,
    /// A caller's flag is matched against every long `blocked_flags`
    /// entry by its normalized name too, not its exact one alone: accents
    /// folded (`à` is `a`), every character but an ASCII letter or digit
    /// dropped, any case. So with `--allow-net` blocked, `--allowNet`,
    /// `--allow_net`, `--allow.net`, `--_allow-net` and `--àllow-net` are
    /// refused, for a CLI whose parser folds names (`yargs`'s camel-case
    /// expansion, lodash's `camelCase` and `deburr`), and a one-letter
    /// short entry (`-L`) refuses its double-dash spelling (`--L`). Held
    /// end to end, as `block_dotted_flags` is: by the plugin runner on the
    /// caller's own machine, by the hub when it plans a run and by the
    /// hosting node before it starts one, proxied runs included. Left out:
    /// `false`. See [`crate::runner::check_blocked_flag_spellings`] and
    /// [`pill_proto::integrations_exec::normalized_blocked_flag`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_blocked_flags: Option<bool>,
    /// A caller's single-dash word is matched against every one-letter
    /// `blocked_flags` entry in its tail after `=` too, as CPython before
    /// 3.11.9 and 3.12.0 to 3.12.2 `argparse` reads it: there, a flag
    /// that takes no value goes on reading the text after `=` as more
    /// short flags (`-m=b` is `-m -b`, `-m=ox` is `-m -o x`). For a Python
    /// `argparse` CLI with blocked one-letter flags, whatever Python the
    /// machine runs it on. Fails safe: a short flag's value given after
    /// `=` that holds a blocked letter (`-p=build` with `-b` blocked) is
    /// refused too; the caller passes it as its own word. Held end to end,
    /// as `normalize_blocked_flags` is: by the plugin runner, the hub and
    /// the hosting node, proxied runs included. Left out: `false`. See
    /// [`crate::runner::check_blocked_flags`] and
    /// [`pill_proto::integrations_exec::argparse_blocked_flag`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argparse_clusters: Option<bool>,
    /// A call from elsewhere may pass no bare variable (`$HOME`,
    /// `--in=$AWS_CONFIG_FILE`, `-d$HOME`), only one before a separator
    /// being refused otherwise: for a program that expands its path
    /// arguments itself (Himalaya's `shellexpand`, Beancount's
    /// `os.path.expandvars`). Proxied runs alone, on the hub and the node;
    /// `$50` and `^foo$` still pass. Left out: `false`. See
    /// [`pill_proto::integrations_exec::escapes_with`].
    ///
    /// It reads words only. A word naming a variable the run sets to `""`
    /// is refused too (`#44663`, see
    /// [`pill_proto::integrations_exec::proxied_empty_env_ref`]), so only
    /// unset variables are left to the program, and it assumes the program
    /// never empties one: an unset variable is an error and the run stops
    /// (`shellexpand`), or it is left as written (`os.path.expandvars`).
    /// Either way a mid-word `.$UNSET.` never turns into `..`. A program
    /// that expands an unset variable to `""` instead (Go's
    /// `os.ExpandEnv`, plain GNU `envsubst`) needs `"$"` in
    /// `blocked_arg_substrings` as well: every variable the run does not
    /// hand it is unset, so any `.$ANY.` turns into `..`. `"${"` and each
    /// variable prefix it reads are enough only for a program that expands
    /// a fixed set of names (`envsubst '$A $B'`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_bare_env_vars: Option<bool>,
    /// A call from elsewhere may pass no single-colon scheme or coder aimed
    /// at a host path (`text:/etc/passwd`, `text://etc/passwd`,
    /// `concat:a|/etc/passwd`, `8BIM:/x`): for a program that opens one
    /// (FFmpeg's protocols, ImageMagick's coders). Proxied runs alone, on
    /// the hub and the node; elsewhere a search's `path:/src` passes. Left
    /// out: `false`. Any `:` or quote before a host path is refused too
    /// (`subfile,|start|0||:/x`, `filename='/x'`), and so is a host path
    /// spelled with percent-escapes (`%2Fetc%2Fpasswd`, `%2E%2E/x`: Pandoc
    /// decodes a file's name before it opens it). Never with `triggers`
    /// ([`TRIGGERS_WITH_CODER_PATHS`]). See
    /// [`pill_proto::integrations_exec::escapes_with`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_coder_paths: Option<bool>,
    /// For FFmpeg alone, and only beside `block_coder_paths: true`
    /// ([`FFMPEG_PATHS_WITHOUT_CODER_PATHS`]): a call from elsewhere is held
    /// to FFmpeg's own argument syntax too. It drops the blanks after a `:`
    /// (`metadata=print:k:v:same_str:1: ../x`), starts a file after a `|` or a
    /// `]` (`-f tee "a.wav|/x"`, `[f=wav]../x`), and opens what no word spells
    /// (`pattern_type=glob`'s `.?/x`, `sendcmd=f=c.txt`'s commands). Proxied
    /// runs alone, on the hub and the node. Left out: `false`, so `note: /x`
    /// passes for every other program.
    /// See [`pill_proto::integrations_exec::escapes_with`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_ffmpeg_paths: Option<bool>,
    /// Flags whose value is never a path, for a `cli` only: an in-memory
    /// filter or template (`gh`'s `--jq`/`-q` everywhere, its `--template`
    /// /`-t` on `api` and its read subcommands alone), e.g.
    /// `{"subcommand": ["api"], "flag": "--template"}`. A call from
    /// elsewhere passes such a value (`"total=\($t)"`, `@tsv`) past the
    /// heuristics that would read it as a host path, still refused a
    /// rooted, `~`, `..`, `@/`-file or variable path in it. Left out: none.
    /// See [`pill_proto::integrations_exec::proxied_escaping_word`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_path_flags: Vec<NonPathFlag>,
    /// Subcommands whose positional words are never a path, for a `cli`
    /// only: a search's query (`gh search code /tx/info`), e.g.
    /// `{"subcommand": ["search", "code"], "allow_leading_slash": true,
    /// "value_flags": ["--owner"]}`. A call from elsewhere passes such a
    /// word as a `non_path_flags` value passes; no flag's value is relaxed.
    /// Left out: none. See
    /// [`pill_proto::integrations_exec::proxied_escaping_word_with`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_path_positionals: Vec<NonPathPositional>,
    /// Helper programs a call from elsewhere may run besides its own
    /// (`["node"]`: a Node-based CLI runs Node as a child), for a `cli`
    /// only: at most [`pill_proto::integrations_exec::EXEC_HELPERS_MOST`],
    /// each once, each a bare name and never a shell, a launcher, a remote
    /// shell, a network client or a package manager
    /// ([`pill_proto::integrations_exec::exec_helper_check`]). The hosting
    /// node finds each on its `PATH` and lets the run execute that file,
    /// its interpreter and the folder it was installed in alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_helpers: Vec<String>,
    /// Ports a call from elsewhere may tunnel to besides 443, on the hosts
    /// it may reach alone, for a `cli` only (`[{"port": 993, "security":
    /// "tls"}, {"port_field": "smtp_port", "security": "smtp_starttls"}]`):
    /// at most [`pill_proto::integrations_exec::EGRESS_PORTS_MOST`], each
    /// once ([`EgressPortRule`]). Left out: 443 alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub egress_ports: Vec<EgressPortRule>,
    /// Variables pill points at the folders a run may open files in, for a
    /// `cli` that keeps itself to the folders a variable lists and, without
    /// it, to `$HOME` and the temporary folder alone (safe-docx's
    /// `SAFE_DOCX_ALLOWED_ROOTS`): on a call on the hosting machine, the
    /// thread's own working folder and the run's own folder; on a call
    /// from elsewhere, the run's own folder alone. Joined the OS's way (`:`,
    /// `;` on Windows). At most
    /// [`pill_proto::integrations_exec::WORKING_FOLDER_ENVS_MOST`], each a
    /// variable no other part of the manifest sets
    /// ([`pill_proto::integrations_exec::working_folder_env_check`]). Left
    /// out: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub working_folder_envs: Vec<String>,
    pub os_support: Vec<OsKind>,
    pub execution_locality: ExecutionLocality,
    /// It reaches a privileged local socket (Docker): gated by policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_socket_gate: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capability_tiers: Vec<CapabilityTier>,
    /// Read for older manifests only: every integration is reachable from
    /// other nodes and sandboxes through the hub by default, whatever this
    /// says or its locality ([`Self::proxy_allowed`]); only the
    /// connection's owner turns it off, in Settings (`#26009`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_allowed: Option<bool>,
    /// Whether each machine keeps a profile of its own (the browser, the
    /// network or the socket is that machine's). Left out: yes for
    /// `local_host_only`, no otherwise ([`Self::per_machine`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_machine: Option<bool>,
    /// Per level, the only subcommands a caller at that level may run
    /// ([`Self::tier_allows`]). A level left out has no list: anything not
    /// blocked runs. A level listed refuses everything it does not list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_subcommands: Option<TierSubcommands>,
    /// A `read_only` call may pipe its own standard input
    /// (`integration_exec`'s `stdin`): for a `cli` alone, offering
    /// `read_only` when it names its levels. Left out: `false`, and a call
    /// held to read-only (its grant, its profile, or a call from elsewhere
    /// held down by `proxy_max_tier`) is refused any `stdin` on the hub and
    /// again on the hosting node: a tool reading a script, a query or a
    /// request body from its standard input acts on words no
    /// `tier_subcommands.read_only` prefix ever saw. Only for a CLI whose
    /// read-only subcommands read their input as data (Betterleaks'
    /// `stdin` and `redact` scan or scrub it). See [`Self::allow_read_only_stdin`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_read_only_stdin: Option<bool>,
    /// Where an agent's run starts, for a tool that works on the files
    /// beside it ([`RunFolderRule`]): for a `cli` alone, an audited built-in
    /// Pill ships ([`RUN_FOLDER_BUILT_IN_ONLY`]). Left out: an empty folder of
    /// its own, removed as it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_folder: Option<RunFolderRule>,
    /// A call from another machine or a sandbox drives a browser on the
    /// hosting node, in a sandbox made for one: it reaches the whole public
    /// web and keeps its service between calls, where every other such call
    /// reaches the hosts its manifest names and ends with its program. For a
    /// `cli` alone, an audited built-in Pill ships
    /// ([`REMOTE_BROWSER_BUILT_IN_ONLY`]); a node holds the ones it knows.
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote_browser: bool,
    /// A call may give its run files (`integration_exec`'s `input_files`),
    /// put in the folder it starts in: for a `cli` alone, offering a level
    /// above `read_only` when it names its levels (none is given any at
    /// read-only). Left out: `false`, and any call given some is refused on
    /// the hub and again on the hosting node. Never with `run_folder`: the
    /// run starts where its files are put. Only for a CLI whose work is
    /// files (a build deployed), once what it reads from its working folder
    /// by itself was looked at: a configuration it runs, or an argument it
    /// expands (`@file`), undoes what the lists above block. Never with
    /// [`Self::remote_browser`]. See
    /// [`Self::allow_input_files`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_input_files: Option<bool>,
    /// Files no call may give its run, beside those no run is ever given
    /// (`.git`, `.npmrc`, `.yarnrc`, `.yarnrc.yml`, `bunfig.toml`, `.env`,
    /// `.env.*`, `.envrc`), only with `allow_input_files`: at most
    /// [`pill_proto::integrations_exec::BLOCKED_INPUT_FILES_MOST`], each a
    /// bare name, blocked at any depth (`cloudflare.config.ts`), or a path
    /// from the top of the run's folder, blocked there alone
    /// (`/package.json`), any case, never a wildcard
    /// ([`pill_proto::integrations_exec::blocked_input_file_check`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_input_files: Vec<String>,
    /// Per level, the only tools of an MCP server (`remote_mcp` or
    /// `stdio_mcp`, never a bundle) a grant at that level may list and
    /// call, held by the hub at every level ([`TierTools::ceiling`]). A
    /// level left out is held to the next level up that lists its tools;
    /// one with none listed above it, to whatever else holds it. A level
    /// listed refuses everything it does not list. At Read-only, a write
    /// or a tool the server annotates `destructiveHint: true` stays
    /// refused where tool annotations, `both`, an API key or a `read_only`
    /// list hold the grant; under `read_only_enforcement` `oauth_scopes`
    /// alone (no `read_only` list), the hub holds the names to the ceiling
    /// and the sign-in's verified Read-only scopes hold the rest, on the
    /// server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_tools: Option<TierTools>,
    /// No call may pipe its own standard input (`integration_exec`'s
    /// `stdin`), at any level: for a `cli` alone that reads stdin as more
    /// than data, where text a call pipes in names what no word of the
    /// call shows (ImageMagick's `mvg:-` and `-script -`, Tesseract's image
    /// list, Mustang's prompts for a file to write). The hub refuses such a
    /// call before it reaches the node and the node refuses it again
    /// (`IntegrationRunSpec::disallow_stdin`, set at every level). Left
    /// out: `false`. Never with `allow_read_only_stdin: true`. See
    /// [`Self::deny_stdin`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny_stdin: Option<bool>,
    /// Per level, the flags and variables pill pins on a run at that level
    /// (`{"read_only": {"env": {"WACLI_READONLY": "1"}}}` for wacli,
    /// `{"read_only": {"args": ["--mode=read"]}}` for a tool whose switch
    /// is a flag): the
    /// tool's own switch holds the level, not the agent's good faith. For a
    /// `cli` ([`Self::tier_pins`]), or a `stdio_mcp` server, which the hub
    /// then hosts once more for each level that pins something. A caller
    /// may never pass a flag any level pins
    /// ([`IntegrationManifest::caller_blocked_flags`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_runtime: Option<TierRuntime>,
    /// The highest level a call from another machine or a sandbox runs at
    /// (`proxied`), whatever its grant: `read_only` holds GitLab's `glab`,
    /// whose token's `api` scope could rotate itself, to its read-only
    /// allowlist when reached through the hub. Calls on the hosting machine
    /// and its triggers keep their grant. Only at
    /// a level `capability_tiers` offers, and an allowlist
    /// (`tier_subcommands`) for it and every level below it it offers
    /// ([`Self::proxy_tier`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_max_tier: Option<CapabilityTier>,
    /// What is scrubbed from everything any run of it gives back, beside
    /// the profile's kept values: card numbers and security codes
    /// (`{"presets": ["payment_card"]}`), and patterns of its own. Never
    /// for `remote_mcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_redaction: Option<OutputRedaction>,
}

/// `runtime.output_redaction`: what pill scrubs from a run's output, as
/// the hosting node scrubs it ([`pill_proto::integrations_exec::redact_output`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputRedaction {
    /// Kinds of data pill finds itself: `payment_card` (card numbers, by
    /// key and by Luhn, and security codes, by key).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<RedactionPreset>,
    /// Regular expressions of the manifest's own (at most
    /// [`pill_proto::integrations_exec::REDACTION_PATTERNS_MOST`], each
    /// compiling and never matching nothing): every match is put as
    /// `[redacted]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<String>,
}

impl OutputRedaction {
    /// As the hub sends it to the hosting node.
    pub fn rule(&self) -> pill_proto::integrations_exec::OutputRedactionRule {
        pill_proto::integrations_exec::OutputRedactionRule { presets: self.presets.clone(), patterns: self.patterns.clone() }
    }
}

/// The largest program a pattern of `output_redaction` compiles to.
pub const REDACTION_PATTERN_SIZE_MOST: usize = 1 << 20;

/// One pattern of `output_redaction` compiled, as the node compiles it:
/// bounded, and never one that matches nothing (it would scrub between
/// every character).
pub fn redaction_pattern(pattern: &str) -> Result<Regex, String> {
    let compiled = regex::RegexBuilder::new(pattern).size_limit(REDACTION_PATTERN_SIZE_MOST).build().map_err(|_| format!("output_redaction pattern {pattern:?} does not compile"))?;
    if compiled.is_match("") {
        return Err(format!("output_redaction pattern {pattern:?} matches nothing at all: it would scrub between every character"));
    }
    Ok(compiled)
}

/// `runtime.tier_subcommands`: subcommand prefixes, each a list of words
/// as in `blocked_subcommands`, by level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierSubcommands {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<Vec<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<Vec<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<Vec<Vec<String>>>,
}

impl TierSubcommands {
    /// The allowlist a level was given, `None` where it is left out.
    pub fn given(&self, tier: CapabilityTier) -> Option<&[Vec<String>]> {
        match tier {
            CapabilityTier::ReadOnly => self.read_only.as_deref(),
            CapabilityTier::Standard => self.standard.as_deref(),
            CapabilityTier::Admin => self.admin.as_deref(),
        }
    }
}

/// The most tools one level of `runtime.tier_tools` may name.
pub const TIER_TOOLS_MOST: usize = 256;

/// `runtime.tier_tools`: an MCP server's tools, by name, a grant at each
/// level may list and call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierTools {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<Vec<String>>,
}

impl TierTools {
    /// The tools a level was given, `None` where it is left out.
    pub fn given(&self, tier: CapabilityTier) -> Option<&[String]> {
        match tier {
            CapabilityTier::ReadOnly => self.read_only.as_deref(),
            CapabilityTier::Standard => self.standard.as_deref(),
            CapabilityTier::Admin => self.admin.as_deref(),
        }
    }

    /// The most a grant at `tier` may list and call: the level's own list,
    /// else the lowest level above it that has one (so a level never
    /// reaches past a higher one: `read_only` within `standard` within
    /// `admin`). `None`: no level at or above `tier` lists its tools.
    pub fn ceiling(&self, tier: CapabilityTier) -> Option<&[String]> {
        CapabilityTier::ALL.into_iter().filter(|level| *level >= tier).find_map(|level| self.given(level))
    }
}

/// `runtime.tier_runtime`: what pill pins on a run, by level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierRuntime {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<TierPins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<TierPins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<TierPins>,
}

impl TierRuntime {
    /// What a level was given, `None` where it is left out.
    pub fn given(&self, tier: CapabilityTier) -> Option<&TierPins> {
        match tier {
            CapabilityTier::ReadOnly => self.read_only.as_ref(),
            CapabilityTier::Standard => self.standard.as_ref(),
            CapabilityTier::Admin => self.admin.as_ref(),
        }
    }
}

/// One level's pins (`runtime.tier_runtime.<level>`): long flags put
/// after the profile's own flag, ahead of every caller word, and
/// variables set over `env_overrides`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierPins {
    /// Long flags, each one word (`--read-only`, `--mode=read`): never a
    /// subcommand, never a short flag.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Variables and their values, the tool's own switch
    /// (`WACLI_READONLY=1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// The most flags or variables one level of `tier_runtime` pins.
pub const TIER_PINS_MOST: usize = 8;
/// The longest value a `tier_runtime` variable or flag holds.
pub const TIER_PIN_VALUE_MAX: usize = 256;

pattern!(tier_pin_arg, r"^--[A-Za-z0-9][A-Za-z0-9_-]*(=[A-Za-z0-9._,:+-]*)?$");
pattern!(tier_pin_value, r"^[A-Za-z0-9._,:+-]*$");

/// Whether two flags are one to the blocked-flag matchers
/// ([`crate::runner::check_blocked_flags`],
/// [`pill_proto::integrations_exec::blocked_flag`]): a one-letter short
/// flag (`-p`) exactly, case and all (`-P` is another flag), any other
/// (`--store`, `-rc`) without regard to ASCII case.
pub fn same_flag(a: &str, b: &str) -> bool {
    let one_letter = |flag: &str| flag.strip_prefix('-').is_some_and(|rest| !rest.starts_with('-') && rest.chars().count() == 1);
    if one_letter(a) || one_letter(b) {
        a == b
    } else {
        a.eq_ignore_ascii_case(b)
    }
}

/// The flag a pinned word passes, `=` and its value left off
/// (`--store=` and `--mode=read` are `--store` and `--mode`).
fn pinned_flag_name(word: &str) -> &str {
    word.split('=').next().unwrap_or(word)
}

/// One `runtime.non_path_flags` entry: a flag whose value is never a path,
/// everywhere or only when the call's words start with `subcommand`, no
/// flag before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NonPathFlag {
    /// The subcommand words that start the call; `None`: every call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<Vec<String>>,
    /// A long flag's whole name or one short letter ([`NON_PATH_FLAG_PATTERN`]).
    pub flag: String,
    /// Its value may start with one `/`: a remote resource's hierarchical
    /// key, never a file the program reads (`aws ssm get-parameter --name
    /// /app/dev/db-url`). Only under a `subcommand`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_leading_slash: bool,
    /// It takes one or more values, every next word up to one starting
    /// with `-` (`aws ssm get-parameters --names /a /b`). Only under a
    /// `subcommand`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
}

impl NonPathFlag {
    /// It as a run carries it to the node.
    pub fn rule(&self) -> pill_proto::integrations_exec::NonPathFlagRule {
        pill_proto::integrations_exec::NonPathFlagRule { subcommand: self.subcommand.clone(), flag: self.flag.clone(), allow_leading_slash: self.allow_leading_slash, multiple: self.multiple }
    }
}

/// One `runtime.non_path_positionals` entry: a subcommand whose positional
/// words are never a path, when the call's words start with `subcommand`,
/// no flag before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NonPathPositional {
    /// The subcommand words that start the call, one or more. No two entries
    /// name the same words, nor one the start of another's.
    pub subcommand: Vec<String>,
    /// A positional word may start with one `/` (`gh search code /tx/info`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_leading_slash: bool,
    /// The subcommand's flags that always take exactly one value, each a
    /// long flag's whole name or one short letter
    /// ([`NON_PATH_FLAG_PATTERN`]), named once: what tells a positional word
    /// from a value. Never a switch. Their values are held to the full
    /// check, and so is every positional word after a flag not named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_flags: Vec<String>,
}

impl NonPathPositional {
    /// It as a run carries it to the node.
    pub fn rule(&self) -> pill_proto::integrations_exec::NonPathPositionalRule {
        pill_proto::integrations_exec::NonPathPositionalRule { subcommand: self.subcommand.clone(), allow_leading_slash: self.allow_leading_slash, value_flags: self.value_flags.clone() }
    }
}

/// One `runtime.blocked_flag_value_suffixes` entry: a value `flag` may never
/// take when it ends in `suffix`, any ASCII case, alone or before any of
/// `strip_after` in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockedFlagValueSuffix {
    /// A long flag's whole name or one short letter ([`NON_PATH_FLAG_PATTERN`]).
    pub flag: String,
    /// What the value may not end in: 1 to [`BLOCKED_FLAG_VALUE_SUFFIX_MAX`]
    /// characters, no whitespace.
    pub suffix: String,
    /// Delimiters the value is also read up to (`+`, `-`: a format's
    /// extensions), each 1 to [`BLOCKED_FLAG_VALUE_STRIP_AFTER_MAX`]
    /// characters, no whitespace, once each. Left out: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strip_after: Vec<String>,
}

impl BlockedFlagValueSuffix {
    /// It as a run carries it to the node.
    pub fn rule(&self) -> pill_proto::integrations_exec::BlockedFlagValueSuffixRule {
        pill_proto::integrations_exec::BlockedFlagValueSuffixRule { flag: self.flag.clone(), suffix: self.suffix.clone(), strip_after: self.strip_after.clone() }
    }
}

/// One `runtime.tier_blocked_arg_prefixes` entry: a value prefix no word of
/// a caller's at `tier` or below may start with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierBlockedArgPrefix {
    /// As a `runtime.blocked_arg_prefixes` entry.
    pub prefix: String,
    /// The highest level it holds at, as [`BlockedFlag::tier`]. Never left
    /// out: one that holds at every level is a `blocked_arg_prefixes` entry.
    pub tier: CapabilityTier,
}

/// One `runtime.blocked_flag_value_substrings` entry: what no value of
/// `flag` may hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockedFlagValueSubstrings {
    /// Only when the call runs this subcommand, matched as
    /// [`BlockedFlag::subcommand`] is; `None`: every call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<Vec<String>>,
    /// A long flag's whole name or one short letter ([`NON_PATH_FLAG_PATTERN`]).
    /// Left out: every word of the call, for a value the program takes
    /// without a flag; only under a `subcommand`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    /// The shortest abbreviation of a long `flag` the program also takes
    /// (argparse's `--vault` for `--vault-name`), so it and every spelling
    /// between the two are the flag. Left out: its whole name alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abbrev_from: Option<String>,
    /// Each 1 to [`BLOCKED_ARG_SUBSTRING_MAX`] characters, no whitespace,
    /// once each; 1 to [`BLOCKED_FLAG_VALUE_SUBSTRINGS_MOST`] of them.
    pub substrings: Vec<String>,
    /// The highest level it holds at, as [`BlockedFlag::tier`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<CapabilityTier>,
}

impl BlockedFlagValueSubstrings {
    /// Whether it holds for a caller at `tier`; with no level known, always.
    pub fn holds_at(&self, tier: Option<CapabilityTier>) -> bool {
        holds_at(self.tier, tier)
    }

    /// It as a run carries it to the node.
    pub fn rule(&self) -> pill_proto::integrations_exec::BlockedFlagValueSubstringRule {
        pill_proto::integrations_exec::BlockedFlagValueSubstringRule { subcommand: self.subcommand.clone(), flag: self.flag.clone(), abbrev_from: self.abbrev_from.clone(), substrings: self.substrings.clone() }
    }
}

/// One `runtime.flag_value_hosts` entry: the only hosts an address given to
/// `flag` may name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlagValueHosts {
    /// As [`BlockedFlagValueSubstrings::subcommand`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<Vec<String>>,
    /// A long flag's whole name or one short letter ([`NON_PATH_FLAG_PATTERN`]).
    pub flag: String,
    /// As [`BlockedFlagValueSubstrings::abbrev_from`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abbrev_from: Option<String>,
    /// Host names in lower case, or `*.` and a domain for every name under
    /// it, once each; 1 to [`FLAG_VALUE_HOSTS_MOST`] of them.
    pub hosts: Vec<String>,
    /// The highest level it holds at, as [`BlockedFlag::tier`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<CapabilityTier>,
}

impl FlagValueHosts {
    /// Whether it holds for a caller at `tier`; with no level known, always.
    pub fn holds_at(&self, tier: Option<CapabilityTier>) -> bool {
        holds_at(self.tier, tier)
    }

    /// It as a run carries it to the node.
    pub fn rule(&self) -> pill_proto::integrations_exec::FlagValueHostRule {
        pill_proto::integrations_exec::FlagValueHostRule { subcommand: self.subcommand.clone(), flag: self.flag.clone(), abbrev_from: self.abbrev_from.clone(), hosts: self.hosts.clone() }
    }
}

/// Whether a rule that names `most` as its highest level holds for a caller
/// at `tier`: always where it names none or the caller's level is unknown.
fn holds_at(most: Option<CapabilityTier>, tier: Option<CapabilityTier>) -> bool {
    match (most, tier) {
        (Some(most), Some(tier)) => tier <= most,
        _ => true,
    }
}

/// One `runtime.blocked_flags` entry: a flag the caller may never pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockedFlag {
    /// Optional subcommand prefix; `None` means blocked globally on every invocation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<Vec<String>>,
    /// Flag token starting with `-` or `--` (no `=`, no whitespace, never `-` or `--`).
    pub flag: String,
    /// The highest level it is blocked at: `read_only` blocks it for a
    /// read-only caller alone, `standard` for read-only and standard ones.
    /// Left out: blocked at every level. Never `admin` (leave it out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<CapabilityTier>,
}

impl BlockedFlag {
    /// Whether it holds for a caller at `tier`: always where it names no
    /// level, else at its level and below.
    pub fn holds_at(&self, tier: CapabilityTier) -> bool {
        holds_at(self.tier, Some(tier))
    }
}

impl IntegrationRuntime {
    /// The value prefixes a caller at `tier` may start no word with: those of
    /// every level (`blocked_arg_prefixes`) and those of its own
    /// (`tier_blocked_arg_prefixes`); with no level known, all of them.
    pub fn arg_prefixes_blocked_at(&self, tier: Option<CapabilityTier>) -> Vec<String> {
        let own = self.tier_blocked_arg_prefixes.iter().filter(|entry| holds_at(Some(entry.tier), tier)).map(|entry| entry.prefix.clone());
        self.blocked_arg_prefixes.iter().cloned().chain(own).collect()
    }

    /// The `blocked_flag_value_substrings` that hold for a caller at `tier`,
    /// as a run carries them.
    pub fn flag_value_substrings_blocked_at(&self, tier: Option<CapabilityTier>) -> Vec<pill_proto::integrations_exec::BlockedFlagValueSubstringRule> {
        self.blocked_flag_value_substrings.iter().filter(|entry| entry.holds_at(tier)).map(BlockedFlagValueSubstrings::rule).collect()
    }

    /// The `flag_value_hosts` that hold for a caller at `tier`, as a run
    /// carries them.
    pub fn flag_value_hosts_at(&self, tier: Option<CapabilityTier>) -> Vec<pill_proto::integrations_exec::FlagValueHostRule> {
        self.flag_value_hosts.iter().filter(|entry| entry.holds_at(tier)).map(FlagValueHosts::rule).collect()
    }

    /// What `runtime.tier_runtime` pins on a run at `tier`; nothing where
    /// the level is left out. `None` for the level: a run whose caller's
    /// level is unknown takes the strictest reading, the lowest level the
    /// manifest offers (read-only where it offers none), as every blocked
    /// flag of every level holds on it.
    pub fn tier_pins(&self, tier: Option<CapabilityTier>) -> TierPins {
        let Some(levels) = &self.tier_runtime else { return TierPins::default() };
        let tier = tier.unwrap_or_else(|| self.capability_tiers.iter().min().copied().unwrap_or(CapabilityTier::ReadOnly));
        levels.given(tier).cloned().unwrap_or_default()
    }

    /// Whether a caller at `tier` may run `caller` (the call's own
    /// arguments) as far as `tier_subcommands` goes: always where the
    /// level has no list; else only when the arguments start with one of
    /// its prefixes word for word, the subcommand first with no flag
    /// before it ([`pill_proto::integrations_exec::allowlisted`], the one
    /// copy the hub's `tier_allows` also calls; the node does not check
    /// levels again). Blocked subcommands are refused apart from this, at
    /// every level.
    pub fn tier_allows(&self, tier: CapabilityTier, caller: &[String]) -> bool {
        let Some(allowed) = self.tier_subcommands.as_ref().and_then(|levels| levels.given(tier)) else {
            return true;
        };
        pill_proto::integrations_exec::allowlisted(allowed, caller)
    }

    /// Whether a profile belongs to one machine: as said, else yes for
    /// `local_host_only` and no otherwise.
    pub fn per_machine(&self) -> bool {
        self.per_machine.unwrap_or(self.execution_locality == ExecutionLocality::LocalHostOnly)
    }

    /// The program, or `""` for a remote MCP server.
    pub fn command(&self) -> &str {
        self.command.as_deref().unwrap_or("")
    }

    pub fn requires_socket_gate(&self) -> bool {
        self.requires_socket_gate.unwrap_or(false)
    }

    /// Whether a call held to `read_only` may pipe its own standard input
    /// (`allow_read_only_stdin`).
    pub fn allow_read_only_stdin(&self) -> bool {
        self.allow_read_only_stdin.unwrap_or(false)
    }

    /// Whether a call above `read_only` may give its run files
    /// (`allow_input_files`).
    pub fn allow_input_files(&self) -> bool {
        self.allow_input_files.unwrap_or(false)
    }

    /// Whether every call is refused any standard input, at every level
    /// (`deny_stdin`).
    pub fn deny_stdin(&self) -> bool {
        self.deny_stdin.unwrap_or(false)
    }

    /// Whether a call at `tier` (none: its level unknown, the lowest) is
    /// refused any standard input: always under `deny_stdin`, else held to
    /// read-only unless `allow_read_only_stdin`. The one rule the hub's
    /// plans follow (`IntegrationRunSpec::disallow_stdin`).
    pub fn refuses_stdin_at(&self, tier: Option<CapabilityTier>) -> bool {
        self.deny_stdin() || (tier.is_none_or(|tier| tier == CapabilityTier::ReadOnly) && !self.allow_read_only_stdin())
    }

    /// Whether a caller's dotted flags are refused (`block_dotted_flags`).
    pub fn block_dotted_flags(&self) -> bool {
        self.block_dotted_flags.unwrap_or(false)
    }

    /// Whether a caller's flags are matched against `blocked_flags` by
    /// their normalized names too (`normalize_blocked_flags`).
    pub fn normalize_blocked_flags(&self) -> bool {
        self.normalize_blocked_flags.unwrap_or(false)
    }

    /// Whether a caller's single-dash words are read for one-letter
    /// `blocked_flags` entries after `=` too, as older `argparse` reads
    /// them (`argparse_clusters`).
    pub fn argparse_clusters(&self) -> bool {
        self.argparse_clusters.unwrap_or(false)
    }

    /// Whether a proxied caller's bare variables are refused
    /// (`block_bare_env_vars`; it assumes the program stops at an unset
    /// variable or leaves it as written, never empties it, see the field).
    pub fn block_bare_env_vars(&self) -> bool {
        self.block_bare_env_vars.unwrap_or(false)
    }

    /// Whether a proxied caller's coder paths are refused
    /// (`block_coder_paths`).
    pub fn block_coder_paths(&self) -> bool {
        self.block_coder_paths.unwrap_or(false)
    }

    /// Whether a proxied caller's words are held to FFmpeg's own argument
    /// syntax too (`block_ffmpeg_paths`).
    pub fn block_ffmpeg_paths(&self) -> bool {
        self.block_ffmpeg_paths.unwrap_or(false)
    }

    /// Whether it may be called from another node or a sandbox through the
    /// hub: always, whatever the manifest's `proxy_allowed` or its locality
    /// (`#26009`). A manifest cannot block it; only a connection's owner
    /// turns it off for theirs in Settings (`proxy_allowed: false` on the
    /// connection). A call from elsewhere still runs on the machine that
    /// keeps it, held as its runtime says.
    pub fn proxy_allowed(&self) -> bool {
        true
    }

    /// The level a call at `granted` runs at: held down to
    /// `proxy_max_tier` when it comes from another machine or a sandbox
    /// (`proxied`), never lifted; as granted otherwise.
    pub fn proxy_tier(&self, granted: CapabilityTier, proxied: bool) -> CapabilityTier {
        match self.proxy_max_tier {
            Some(most) if proxied => granted.min(most),
            _ => granted,
        }
    }
}

/// How profiles are kept apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSpec {
    /// Whether more than one profile may be set up.
    pub multi_profile: bool,
    pub isolation: ProfileIsolationStrategy,
    /// The variable for `keychain_namespace` and `oauth_token_set`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_env_var: Option<String>,
    /// The flag `profile_flag` isolation passes the profile's name with.
    /// Ending in `=`, the value is joined to it in one argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_flag: Option<String>,
    /// The flag `config_dir_flag` isolation passes the profile's folder
    /// with. Ending in `=`, the value is joined to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir_flag: Option<String>,
    /// A variable the tool reads its config folder from, set to the
    /// profile's folder (`GH_CONFIG_DIR`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir_env: Option<String>,
    /// The first profile's name, as a member sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_profile: Option<String>,
    /// Whose config folder it is: each profile's own (left out), or one
    /// per machine that every profile there shares (one `bsk` service on
    /// its fixed port, each paired browser addressed by `{browser_id}`).
    #[serde(default, skip_serializing_if = "is_per_profile")]
    pub config_dir_scope: ConfigDirScope,
    /// A variable set to a name no other profile has
    /// (`pill.<integration id>.<profile>`, and on an agent's call its thread
    /// after it), for a tool whose one service keeps a caller's session
    /// under the name it gives (Your Browser's `BSK_SCOPE`): a call that
    /// names no session finds its own, never another profile's. Only a
    /// `cli`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_scope_env: Option<String>,
    /// More variables pointed at folders of the profile's own, by a
    /// relative path under it (`"EDGAR_CACHE_DIR": "cache/edgar"`): made
    /// `0700` before every run, never `..`, never a path from `/`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_dir_envs: BTreeMap<String, String>,
    /// Variables pointed at files of the profile's own, by a relative path
    /// under it (`"LINK_AUTH_FILE": "link-cli/session.json"`): the file's
    /// folders are made `0700` before every run, the file is the tool's to
    /// write (never made empty by pill), and one that is a link or a folder
    /// is refused.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_envs: BTreeMap<String, String>,
    /// Non-secret files written into the profile's folder before its first
    /// run (a tool's telemetry-off config, a rendered config file). Never a
    /// secret, in what they say or what they name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed_files: Vec<ProfileSeedFile>,
    /// Arguments a profile's own value fills on an agent's call: on
    /// `subcommand`, `flag` and the profile's `field` (Your Browser's
    /// `session start --browser <browser_id>`, the browser that profile is
    /// paired with). The flag is one `runtime.blocked_flags` keeps from
    /// callers, so no call reaches another profile's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arg_bindings: Vec<ProfileArgBinding>,
    /// A config file the hosting machine writes for each run alone, from
    /// the profile's kept secrets and its non-secret values, its path put
    /// after `flag` (Contabo's `cntb --config <file>`): for a tool that
    /// reads its credentials from a file and never from its environment.
    /// A `0600` file in a folder made for that run, wiped when it ends; the
    /// flag is one `runtime.blocked_flags` keeps from every caller, so no
    /// call points the tool at another file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_config_file: Option<ProfileSecretConfigFile>,
    /// A config file of the manifest's own fixed text the hosting machine
    /// writes for each run alone, its path put after `flag` (Conftest's
    /// `conftest --config-file <file>`): for a tool that otherwise reads
    /// the config of the folder it runs in, where a repository's own could
    /// make it fetch and run something. Nothing of the profile's is in it,
    /// so it asks for no secret. The flag is one `runtime.blocked_flags`
    /// keeps from every caller. Never beside `secret_config_file`, and only
    /// for an audited built-in Pill ships ([`PINNED_CONFIG_FILE_BUILT_IN_ONLY`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_config_file: Option<ProfilePinnedConfigFile>,
    /// `HOME` is the profile's own folder on macOS too, as it always is on
    /// Linux (left out, `false`: macOS keeps the person's own). For a CLI
    /// that keeps state under `~` whatever its XDG folders say (Contabo's
    /// `cntb`: `~/.cache/cntb/token`), so profiles never share it with each
    /// other or with the person. Only a `cli` or a built-in's `stdio_mcp`
    /// server that needs neither the login Keychain nor `~/Library`: macOS
    /// finds both from `HOME`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub isolate_home: bool,
}

/// A profile's secret config file (`profiles.secret_config_file`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSecretConfigFile {
    /// The flag its path follows (`--config`; `--config=` joins it).
    pub flag: String,
    /// `yaml` (left out), `json` or `toml`.
    #[serde(default)]
    pub format: pill_proto::integrations_exec::SecretConfigFormat,
    /// Flat keys (`oauth2-client-secret`) to where each value comes from:
    /// a kept text secret (`{"secret": "client_secret"}`) or a non-secret
    /// field, port or preset (`{"field": "client_id"}`).
    pub entries: BTreeMap<String, SecretConfigSource>,
}

/// A profile's pinned config file (`profiles.pinned_config_file`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilePinnedConfigFile {
    /// The flag its path follows (`--config-file`; `--config-file=` joins
    /// it).
    pub flag: String,
    /// The file's extension (`toml`), which many tools choose their reader
    /// by.
    pub extension: String,
    /// The file's whole text, written as it is: nothing in it is filled in.
    /// Left out, the file is empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
}

/// Where one entry of a secret config file gets its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretConfigSource {
    /// A text secret of `auth.secrets[]`, by its `name`: filled on the
    /// hosting machine, never sent.
    Secret(String),
    /// A non-secret field, port or preset of the way in, by its name.
    Field(String),
}

/// The most `arg_bindings` a profile names.
pub const ARG_BINDINGS_MOST: usize = 16;
/// What an `extension_pair` profile keeps of the browser it is paired with,
/// besides its manifest's fields: the helper's id for it, and its
/// application and name, as the helper said them.
pub const BOUND_BROWSER_FIELDS: &[&str] = &["browser_id", "browser_app", "browser_name"];

/// One argument a profile's own value fills (`profiles.arg_bindings[]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileArgBinding {
    /// The subcommand it is given on (`["session", "start"]`).
    pub subcommand: Vec<String>,
    /// The flag (`--browser`), which callers are blocked from passing.
    pub flag: String,
    /// The profile's value it takes (`browser_id`).
    pub field: String,
    /// Not bound when the caller gives this flag a value (`--session s-1`: a
    /// session it names already has its browser). An empty one names none,
    /// so the argument is still bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless_flag: Option<String>,
}

/// The most files a profile is seeded with.
pub const SEED_FILES_MOST: usize = 16;
/// The most bytes one seeded file holds.
pub const SEED_FILE_MOST: usize = 64 * 1024;
/// The most `extra_dir_envs` a profile names.
pub const EXTRA_DIR_ENVS_MOST: usize = 16;
/// The most `file_envs` a profile names.
pub const FILE_ENVS_MOST: usize = 16;
/// The most dot paths `auth.test_json_match` names.
pub const TEST_JSON_MATCH_MOST: usize = pill_proto::integrations_exec::EXPECT_JSON_MOST;
/// The placeholders a `template` seed file may name, besides
/// `{{field.<key>}}` and `{{preset.<key>}}`: the profile's name and folders,
/// and where the hosting machine has Pill's own program that prints one
/// variable of the run's ([`pill_proto::integrations_exec::SECRET_ENV_HELPER_BIN`]).
pub const SEED_DIR_PLACEHOLDERS: &[&str] = &["profile", "profile_dir", "config_dir", "data_dir", "cache_dir", "state_dir", "secret_env_helper"];

/// One file a profile is seeded with (`profiles.seed_files[]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSeedFile {
    /// Where, relative to the profile's folder
    /// (`config/configstore/cli-m365-config.json`).
    pub path: String,
    pub content: String,
    /// `static` (left out): written as it is. `template`: `{{...}}`
    /// placeholders filled first ([`SEED_DIR_PLACEHOLDERS`],
    /// `{{field.<key>}}`, `{{preset.<key>}}`, either `|trim_end_slash`),
    /// and a `{{#if field.<key>}}...{{/if}}` block kept only where that
    /// value is not blank; never a secret.
    #[serde(default, skip_serializing_if = "is_static")]
    pub mode: SeedMode,
    /// Written again before every run (a telemetry-off switch stays off);
    /// left out, written once and then left as the tool keeps it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub overwrite: bool,
    /// The ways in (`auth.providers[].id`) it is written for; none, every
    /// way. Two seed files share a `path` only where each names its ways
    /// and no way is in both.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<String>,
    /// A variable pointed at the file (`VDIRSYNCER_CONFIG`), on the runs it
    /// is written for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
}

impl ProfileSeedFile {
    /// Whether a profile that signs in the way `provider` names gets it. A
    /// profile that names no way gets only what every way does.
    fn is_for(&self, provider: Option<&str>) -> bool {
        self.providers.is_empty() || provider.is_some_and(|provider| self.providers.iter().any(|id| id == provider))
    }

    /// Whether no profile ever gets both: each names its ways, none in both.
    fn never_with(&self, other: &Self) -> bool {
        !self.providers.is_empty() && !other.providers.is_empty() && !self.providers.iter().any(|id| other.providers.contains(id))
    }
}

/// How a seed file's content is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedMode {
    /// As it is: no placeholder is read.
    #[default]
    Static,
    /// `{{...}}` placeholders filled with non-secret values.
    Template,
}

fn is_static(mode: &SeedMode) -> bool {
    *mode == SeedMode::Static
}

/// The presets one seed file's template names (`{{preset.<key>}}`), its
/// modifier aside.
fn template_presets(seed: &ProfileSeedFile) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if seed.mode != SeedMode::Template {
        return out;
    }
    let mut rest = seed.content.as_str();
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else { break };
        if let Some(name) = after[..close].trim().strip_prefix("preset.") {
            out.insert(name.split('|').next().unwrap_or(name).trim_end().to_owned());
        }
        rest = &after[close + 2..];
    }
    out
}

/// The fields whose values a template writes (`{{field.<key>}}`), those in
/// its blocks too; not one a block only tests.
fn value_fields(pieces: &[SeedPiece]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for piece in pieces {
        match piece {
            SeedPiece::Value(named) if named.token.starts_with("field.") => {
                out.insert(named.key.clone());
            }
            SeedPiece::If { pieces, .. } => out.extend(value_fields(pieces)),
            _ => {}
        }
    }
    out
}

/// Fills a template's pieces once each, in order, onto `parts`.
fn fill_seed_pieces(pieces: Vec<SeedPiece>, values: &BTreeMap<String, String>, profile: &str, parts: &mut Vec<pill_proto::integrations_exec::SeedPart>) -> Result<(), String> {
    use pill_proto::integrations_exec::SeedPart;
    for piece in pieces {
        parts.push(match piece {
            SeedPiece::Text(text) => SeedPart::Text(text),
            SeedPiece::Dir(name) => match name.as_str() {
                "profile" => SeedPart::Text(profile.to_owned()),
                "profile_dir" => SeedPart::Dir(String::new()),
                "config_dir" => SeedPart::Dir("config".into()),
                "data_dir" => SeedPart::Dir("data".into()),
                "cache_dir" => SeedPart::Dir("cache".into()),
                "secret_env_helper" => SeedPart::SecretEnvHelper,
                _ => SeedPart::Dir("state".into()),
            },
            SeedPiece::Value(named) => {
                let value = values.get(&named.key).map(String::as_str).unwrap_or_default();
                if value.chars().any(pill_proto::breaks_line) {
                    return Err(format!("{{{{{}}}}} holds a control character", named.token));
                }
                SeedPart::Text(if named.trim_end_slash { value.trim_end_matches('/') } else { value }.to_owned())
            }
            SeedPiece::If { key, pieces } => {
                if values.get(&key).is_some_and(|value| !value.trim().is_empty()) {
                    fill_seed_pieces(pieces, values, profile, parts)?;
                }
                continue;
            }
        });
    }
    Ok(())
}

/// Whose `config_dir_env` / `config_dir_flag` folder a profile gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigDirScope {
    /// Each profile its own folder.
    #[default]
    PerProfile,
    /// One folder for every profile on a machine (`runtime.per_machine`):
    /// the tool runs one service there and tells profiles apart itself.
    PerMachine,
}

fn is_per_profile(scope: &ConfigDirScope) -> bool {
    *scope == ConfigDirScope::PerProfile
}

/// Something listed per capability level: what a level lets agents do, in
/// words (`auth.permissions`), a vendor's own permission names
/// (`auth.secrets[].permissions`) or OAuth scopes (`auth.oauth.scopes`).
/// A level left out asks for nothing of its own at that level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelMap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<Vec<String>>,
}

impl LevelMap {
    /// What it lists for `tier`: nothing where the level is left out.
    pub fn at(&self, tier: CapabilityTier) -> &[String] {
        self.given(tier).unwrap_or_default()
    }

    /// The list a level was given, `None` where it is left out. An empty
    /// list is given, and refused by the check: a level says something or
    /// is left out.
    pub fn given(&self, tier: CapabilityTier) -> Option<&[String]> {
        match tier {
            CapabilityTier::ReadOnly => self.read_only.as_deref(),
            CapabilityTier::Standard => self.standard.as_deref(),
            CapabilityTier::Admin => self.admin.as_deref(),
        }
    }

    /// The levels it names, in order.
    pub fn levels(&self) -> Vec<CapabilityTier> {
        CapabilityTier::ALL.into_iter().filter(|tier| self.given(*tier).is_some()).collect()
    }
}

/// `auth.oauth.scopes`: one list for every level, or a list per level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OauthScopes {
    List(Vec<String>),
    Levels(LevelMap),
}

impl Default for OauthScopes {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

impl OauthScopes {
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::List(list) if list.is_empty())
    }

    /// The scopes asked for at `tier`.
    pub fn for_tier(&self, tier: CapabilityTier) -> Vec<String> {
        match self {
            Self::List(list) => list.clone(),
            Self::Levels(levels) => levels.at(tier).to_vec(),
        }
    }
}

/// How a secret reaches the program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    /// Its value, in `env`.
    #[default]
    Text,
    /// A key file (a service account's JSON): kept sealed with the other
    /// secrets, written to a private file on the hosting machine only for
    /// a run, and its path given in `env`. Never kept as a path the member
    /// types.
    File,
}

fn is_text_secret(kind: &SecretKind) -> bool {
    *kind == SecretKind::Text
}

/// One secret a member pastes in, kept in the keystore and given to the
/// program in `env`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthSecret {
    /// Its key in the keystore: `token`.
    pub name: String,
    /// The environment variable the program reads it from: `GITHUB_TOKEN`.
    pub env: String,
    pub label: String,
    /// `text` (left out) or `file`.
    #[serde(default, skip_serializing_if = "is_text_secret")]
    pub kind: SecretKind,
    /// The page where it is made: `https://`, and may name another input
    /// of the same way in braces (`https://{site}/...`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_url: Option<String>,
    /// The step's title, where "Create a/an " + the label is not it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_label: Option<String>,
    /// One line on where to look on the `create_url` page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_note: Option<String>,
    /// The vendor's own names for what to tick, by level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<LevelMap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// A regular expression a pasted value must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub required: bool,
}

/// How a non-secret input is drawn and finished.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    #[default]
    Text,
    Email,
    Url,
    Host,
    Select,
}

fn is_text_field(kind: &FieldType) -> bool {
    *kind == FieldType::Text
}

/// One choice of a `select` field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldOption {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Other inputs of the same way this choice moves, by name
    /// (`{ "imap_port": 993 }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, Value>,
    /// Named parts a `create_url` may use as `{field.part}`
    /// (`{ "app": "app.example.eu" }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, String>,
}

/// One of `runtime.egress_ports`: a port of the manifest's own (`port`), or
/// the one a profile gives beside a `host` field (`port_field`, that port's
/// name), and how a tunnel to it is held to TLS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EgressPortRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_field: Option<String>,
    pub security: pill_proto::integrations_exec::EgressPortSecurity,
}

/// A `host` field's port: a value of its own beside the server's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldPort {
    pub name: String,
    pub default: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
}

/// Something a member types or picks that is not secret: a site, a
/// server, an email, a region. Kept with the profile and shown again on a
/// second sign-in; never sealed, never a password.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthField {
    pub name: String,
    pub label: String,
    #[serde(rename = "type", default, skip_serializing_if = "is_text_field")]
    pub field_type: FieldType,
    /// The variable the program reads it from. Left out when the value
    /// goes into a config the node renders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub required: bool,
    /// An identifier or a path: set in code type.
    #[serde(default, skip_serializing_if = "is_false")]
    pub code: bool,
    /// `select` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FieldOption>,
    /// `select` only: what it says before a choice is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub none: Option<String>,
    /// `host` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<FieldPort>,
    /// For a value made on a page that is not secret (an access key's ID).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_note: Option<String>,
    /// For an app the member makes: the vendor's own names for what to
    /// tick, by level, as on a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<LevelMap>,
}

/// OAuth endpoints, for `oauth_pkce` and `device_code`. The addresses may
/// name an input of the same way in braces (`https://{host}/oauth/token`),
/// and `client_id` may be one (`{client_id}`: the member's own app).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationOauth {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorize_url: Option<String>,
    pub token_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_url: Option<String>,
    /// Where a token is revoked when the profile is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "OauthScopes::is_empty")]
    pub scopes: OauthScopes,
    /// The variable the access token reaches the program in when it runs
    /// (`SF_ACCESS_TOKEN`): a secret's variable, like `vault.session_env`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    /// `oauth_pkce` only: the member's own client's secret, one text secret
    /// of this way whole (`{client_secret}`), sent in the token request's
    /// form (`client_secret_post`). Never a secret written out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// `oauth_pkce` only: more query parameters for the authorization
    /// address (`access_type=offline`, `prompt=consent`), never one
    /// reserved for the sign-in itself ([`OAUTH_OWN_PARAMS`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_params: BTreeMap<String, String>,
    /// `oauth_pkce` only: what the scopes are joined with in the
    /// authorization address: `" "` (RFC 6749, left out) or `","` (Zoho).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_delimiter: Option<String>,
    /// `oauth_pkce` only: the scopes are sent in each token request too (the
    /// code's and a renewal's), for a server that grants its own default
    /// where that request names none (Zendesk's `read write`). A grant past
    /// them, or one the answer does not say, is refused at every level, not
    /// Read-only alone. Every level offered names a scope. Left out: `false`
    /// (RFC 6749 4.1.3 sends none).
    #[serde(default, skip_serializing_if = "is_false")]
    pub scope_in_token_request: bool,
    /// `oauth_pkce` only: where the browser comes back. Left out (`auto`):
    /// the hub's own callback on the screen's `https://` origin where that
    /// origin's name is a public one, else a loopback address pasted back.
    /// `loopback`: always the loopback address pasted back, for a client
    /// that takes nothing else (Google's Desktop app clients).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<OauthRedirect>,
    /// `oauth_pkce` only: the loopback address pasted back, where neither
    /// the hub's own callback nor the app's page can take the return, for a
    /// vendor held to one of its own ([`check_fallback_redirect_uri`]:
    /// WHOOP's `http://localhost:3000/callback`). Its host is the name the
    /// vendor takes this machine by, so the hub's own callback on this
    /// machine is sent under it too. Left out: `http://127.0.0.1:<port>/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_redirect_uri: Option<String>,
    /// A way the hub signs in ([`AuthWay::hub_pkce`]) only: what
    /// `token_env` carries. Left out (`access_token`): the short-lived
    /// access token itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_format: Option<OauthTokenFormat>,
    /// `oauth_pkce` only: `false` for a confidential client whose server
    /// takes no PKCE (Intuit): no `code_challenge` is sent, no
    /// `code_verifier` traded. A built-in's alone. Left out: `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_pkce: Option<bool>,
    /// `oauth_pkce` only: the server's OpenID discovery document (one per
    /// environment, where a `{select.part}` names it). Its
    /// `authorization_endpoint`, `token_endpoint` and `revocation_endpoint`
    /// are used over the addresses written here, each `https://` on a host
    /// `permissions.network` names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_url: Option<String>,
    /// `oauth_pkce` only: the broker that keeps the client's secret for a
    /// vendor that takes confidential clients alone. The hub asks it for the
    /// client's id, and has it trade the code, renew and revoke; the secret
    /// never reaches the hub. Needs `redirect_uri`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broker_url: Option<String>,
    /// With `broker_url`: which of the broker's clients is used, a plain
    /// word or one `select` field of this way whole (`{environment}`). Left
    /// out: `production`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broker_env: Option<String>,
    /// With `broker_url`: the one redirect address its client registered
    /// with the vendor. It sends the browser on to the hub, whose address
    /// the `state` carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    /// `oauth_pkce` only: what else the browser's return says that the
    /// program needs (Intuit's `realmId`), by parameter, kept with the
    /// sign-in and handed to the machine beside its access token.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub return_params: BTreeMap<String, OauthReturnParam>,
}

/// One parameter of the browser's return the program reads
/// (`auth.oauth.return_params`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OauthReturnParam {
    /// The variable the program reads it from.
    pub env: String,
    /// What its whole value must match, or the sign-in is refused.
    pub pattern: String,
    /// A return without it is refused. Left out: `true`.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub required: bool,
}

impl OauthReturnParam {
    /// Whether `value` is one this parameter takes: short, plain and
    /// matched whole.
    pub fn takes(&self, value: &str) -> bool {
        !value.is_empty() && value.len() <= OAUTH_RETURN_VALUE_MOST && !value.chars().any(pill_proto::breaks_line) && Regex::new(&format!("^(?:{})$", self.pattern)).is_ok_and(|pattern| pattern.is_match(value))
    }
}

/// What a hub sign-in hands the program in `auth.oauth.token_env`
/// (`auth.oauth.token_format`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OauthTokenFormat {
    /// The access token itself, in the variable.
    #[default]
    AccessToken,
    /// The path of a Google `authorized_user` credentials file (the JSON
    /// Application Default Credentials reads: the member's own client, its
    /// secret and the refresh token), for a program that renews its access
    /// token itself. A built-in's alone. A file secret: a private `0600` file made for the run
    /// alone ([`IntegrationManifest::file_secret_envs`]).
    GoogleAuthorizedUserFile,
    /// The tokens file `whoop-ai-mcp` reads, at a fixed place under the
    /// profile's own `HOME` ([`Self::home_file`]): the access token and when
    /// it runs out. Its refresh token is a word of Pill's that renews
    /// nothing: the vendor ends the old tokens at each renewal, so the hub
    /// alone renews them. A built-in's alone.
    WhoopTokensFile,
}

impl OauthTokenFormat {
    /// The file under the profile's own `HOME` that `token_env`'s value is
    /// written to, where the program reads it there and nowhere else; none
    /// for one it is handed in its environment.
    pub fn home_file(self) -> Option<&'static str> {
        match self {
            Self::AccessToken | Self::GoogleAuthorizedUserFile => None,
            Self::WhoopTokensFile => Some(".whoop-mcp/tokens.json"),
        }
    }
}

/// Where an `oauth_pkce` sign-in's browser comes back (`auth.oauth.redirect`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OauthRedirect {
    /// The hub's own callback where the screen's origin can take it, else
    /// loopback.
    #[default]
    Auto,
    /// A loopback address, pasted back, always.
    Loopback,
}

impl IntegrationOauth {
    /// What the scopes are joined with ([`Self::scope_delimiter`]).
    pub fn scope_joiner(&self) -> &str {
        self.scope_delimiter.as_deref().unwrap_or(" ")
    }

    /// Whether the sign-in proves itself with PKCE ([`Self::use_pkce`]).
    pub fn pkce(&self) -> bool {
        self.use_pkce.unwrap_or(true)
    }

    /// Where the browser is first sent is known: written here, or found in
    /// the discovery document.
    pub fn authorizes(&self) -> bool {
        self.authorize_url.is_some() || self.discovery_url.is_some()
    }

    /// Every variable a hub sign-in hands the program: its access token's,
    /// and each of its return's parameters'.
    pub fn handed_envs(&self) -> Vec<String> {
        self.token_env.iter().cloned().chain(self.return_params.values().map(|param| param.env.clone())).collect()
    }

    /// Those of [`Self::handed_envs`] no run goes without.
    pub fn required_envs(&self) -> Vec<String> {
        self.token_env.iter().cloned().chain(self.return_params.values().filter(|param| param.required).map(|param| param.env.clone())).collect()
    }
}

/// The parameters reserved for the sign-in itself: never an `extra_params`
/// key, of `auth.oauth` or of `auth.remote_mcp_oauth`
/// ([`REMOTE_MCP_OAUTH_OWN_PARAMS`] reserves one more).
///
/// Those it sets (`response_type` to `resource`), and those that would
/// change what it asks for or how it is answered: a request object, whose
/// own scopes, redirect and state could stand in for the address's
/// (`request`, `request_uri`, RFC 9101); how the answer comes back
/// (`response_mode`); and what belongs to the token request alone, never to
/// an address a browser keeps (`code_verifier`, `grant_type`,
/// `refresh_token`, `access_token`).
///
/// Not `audience`: this sign-in sends no `resource`, and a service may need
/// it (Atlassian: `api.atlassian.com`). The owner is shown it.
pub const OAUTH_OWN_PARAMS: &[&str] = &[
    "response_type",
    "client_id",
    "client_secret",
    "redirect_uri",
    "scope",
    "state",
    "code_challenge",
    "code_challenge_method",
    "resource",
    "request",
    "request_uri",
    "response_mode",
    "code_verifier",
    "grant_type",
    "refresh_token",
    "access_token",
];
/// Those a hosted server's sign-in reserves: [`OAUTH_OWN_PARAMS`], and
/// `audience`, which it says with `resource` (RFC 8707).
pub const REMOTE_MCP_OAUTH_OWN_PARAMS: &[&str] = &[
    "response_type",
    "client_id",
    "client_secret",
    "redirect_uri",
    "scope",
    "state",
    "code_challenge",
    "code_challenge_method",
    "resource",
    "request",
    "request_uri",
    "response_mode",
    "code_verifier",
    "grant_type",
    "refresh_token",
    "access_token",
    "audience",
];
/// The return's own parameters, read by the sign-in itself: never an
/// `auth.oauth.return_params` key.
pub const OAUTH_RETURN_OWN: &[&str] = &["code", "state", "iss", "error", "error_description", "error_uri"];
/// The most `auth.oauth.return_params` one way names, and the longest
/// value one takes.
pub const OAUTH_RETURN_PARAMS_MOST: usize = 4;
pub const OAUTH_RETURN_VALUE_MOST: usize = 256;
/// The most `extra_params` one way names.
pub const OAUTH_EXTRA_PARAMS_MOST: usize = 8;

/// What is wrong with a sign-in's `extra_params` (`at`: which one), one line
/// each; empty when nothing is. The one rule for `auth.oauth.extra_params`
/// and `auth.remote_mcp_oauth.extra_params`: at most
/// [`OAUTH_EXTRA_PARAMS_MOST`], each key `^[a-z][a-z0-9_]{0,31}$` and never
/// one of `own` ([`OAUTH_OWN_PARAMS`] or [`REMOTE_MCP_OAUTH_OWN_PARAMS`]),
/// each value `^[A-Za-z0-9._~-]{1,64}$` (RFC 3986's unreserved characters,
/// so none can end or add a parameter). The hub holds a sign-in to it again
/// as it makes the address.
pub fn check_oauth_extra_params(at: &str, params: &BTreeMap<String, String>, own: &[&str]) -> Vec<String> {
    let mut wrong = Vec::new();
    if params.len() > OAUTH_EXTRA_PARAMS_MOST {
        wrong.push(format!("{at} names {}: at most {OAUTH_EXTRA_PARAMS_MOST}", params.len()));
    }
    for (key, value) in params {
        let plain_key = key.len() <= 32 && key.starts_with(|c: char| c.is_ascii_lowercase()) && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !plain_key {
            wrong.push(format!("{at} {key:?} is not a lower-case parameter name"));
            continue;
        }
        if own.contains(&key.as_str()) {
            wrong.push(format!("{at} {key} is reserved for the sign-in itself"));
        }
        if value.is_empty() || value.len() > 64 || !value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-')) {
            wrong.push(format!("{at} {key}'s value is not a plain value (letters, digits, . _ ~ -)"));
        }
    }
    wrong
}

/// `auth.oauth.authorize_url` (`at`), as written or with a profile's values
/// filled in: no query and no fragment. What a query says would be sent
/// ahead of the sign-in's own parameters, unchecked and never shown, and
/// nothing after a `#` reaches the server. More parameters are
/// `extra_params`, checked and shown to the owner.
pub fn check_oauth_authorize_url(at: &str, url: &str) -> Result<(), String> {
    if url.contains(['?', '#']) {
        return Err(format!("{at} has a query or a fragment: leave them out, and give more parameters in extra_params"));
    }
    Ok(())
}

/// How the hub gets an OAuth client at a hosted MCP server's
/// authorization server (`auth.remote_mcp_oauth.registration`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteMcpClientRegistration {
    /// The member's own client where one is given, else a Client ID
    /// Metadata Document where the server takes one and `cimd_url` names
    /// it, else dynamic client registration (RFC 7591) where offered.
    #[default]
    Auto,
    /// Dynamic client registration (RFC 7591) only.
    Dcr,
    /// A Client ID Metadata Document (`cimd_url`) only: a public client.
    Cimd,
    /// The member's (or manifest's) own client: `client_id`, and a
    /// `client_secret` where the client has one.
    ByoClient,
}

impl RemoteMcpClientRegistration {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Dcr => "dcr",
            Self::Cimd => "cimd",
            Self::ByoClient => "byo_client",
        }
    }
}

fn is_auto_registration(registration: &RemoteMcpClientRegistration) -> bool {
    *registration == RemoteMcpClientRegistration::Auto
}

/// How a client proves itself at the token endpoint (RFC 6749 2.3.1,
/// RFC 8414 `token_endpoint_auth_methods_supported`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenEndpointAuthMethod {
    /// A public client: PKCE alone, no secret.
    None,
    /// The secret in the form body.
    ClientSecretPost,
    /// The secret in HTTP Basic (`Authorization: Basic`).
    ClientSecretBasic,
}

impl TokenEndpointAuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ClientSecretPost => "client_secret_post",
            Self::ClientSecretBasic => "client_secret_basic",
        }
    }

    /// Whether it sends a client secret.
    pub fn uses_secret(self) -> bool {
        self != Self::None
    }
}

/// What holds a Read-only grant of a hosted MCP server to reading
/// (`auth.remote_mcp_oauth.read_only_enforcement`). Never advisory: the
/// hub refuses what it cannot hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadOnlyEnforcement {
    /// Only tools the server annotates `readOnlyHint: true` (and never
    /// `destructiveHint: true`) are listed or called.
    #[default]
    ToolAnnotations,
    /// The sign-in asks only for the `read_only` scopes, and the server
    /// holds the grant to them.
    OauthScopes,
    /// Both: a `read_only`-scoped sign-in, and read-only tools alone.
    Both,
}

/// `auth.remote_mcp_oauth`: how a `remote_mcp_oauth` sign-in gets its
/// client and what it asks for. Every key may be left out: the default is
/// a public client found automatically, asking for the server's own
/// scopes, a Read-only grant held by tool annotations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteMcpOauthSpec {
    #[serde(default, skip_serializing_if = "is_auto_registration")]
    pub registration: RemoteMcpClientRegistration,
    /// The Client ID Metadata Document's address, which is also the
    /// client's id: a public `https://` address with a path, no query,
    /// no fragment ([`check_cimd_url`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cimd_url: Option<String>,
    /// Written out, or one non-secret field of the way whole
    /// (`{client_id}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// Always one text secret of the way whole (`{client_secret}`): never
    /// a secret written in a manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// Written out ([`check_remote_mcp_redirect_uri`]), or one non-secret
    /// field of the way whole. Left out: a loopback address on this
    /// machine, `http://127.0.0.1:<port>/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
    /// For a client the member makes (`client_id`) and lets send them back to
    /// any address they register: the loopback address pasted back, where
    /// neither the hub's own callback nor the app's page can take the return
    /// ([`check_fallback_redirect_uri`]). Its host is the name the vendor
    /// takes this machine by (Xero: `localhost`, never `127.0.0.1`), so the
    /// hub's own callback on this machine is sent under it too. Never beside
    /// `redirect_uri`, the only address used where it is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_redirect_uri: Option<String>,
    /// Left out: agreed with the server (a secret goes in HTTP Basic where
    /// it takes it, else in the form; no secret is `none`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_endpoint_auth_method: Option<TokenEndpointAuthMethod>,
    /// One list for every level, or a list per level.
    #[serde(default, skip_serializing_if = "OauthScopes::is_empty")]
    pub scopes: OauthScopes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_enforcement: Option<ReadOnlyEnforcement>,
    /// The audiences a JWT access token may name in `aud` besides the
    /// server's own address (RFC 9728 `resource`), for an authorization
    /// server that mints every token for one audience of its own (Xero:
    /// `https://identity.xero.com/resources`). Each is written out whole
    /// ([`check_token_audience`]) on a host in `permissions.network`. The
    /// hub takes one only where it is on the discovered issuer's own
    /// origin (or, a built-in's alone, on a subdomain of the issuer's host:
    /// Zoom's `https://oauth.zoom.us` under `https://zoom.us`), and never
    /// as a pattern.
    ///
    /// A built-in's alone may also be a name that is no address
    /// ([`is_named_token_audience`]; ElevenLabs: `elevenlabs-api`). The hub
    /// takes one only in a token whose `iss` is the discovered issuer.
    ///
    /// A built-in's alone may also be the root of the server's own origin
    /// (Attio: `https://mcp.attio.com` for `https://mcp.attio.com/mcp`),
    /// taken only in a token whose `iss` is the discovered issuer too.
    ///
    /// A built-in's alone may also end in `/{uuid}`, which stands for any one
    /// UUID in lower case ([`is_uuid_token_audience`]; Atlassian names the
    /// member's site: `ari:cloud:jira::site/{uuid}`). The hub takes one only
    /// in a token whose `iss` is the discovered issuer or the root of its
    /// origin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub token_audiences: Vec<String>,
    /// The audiences on a host beside the server's own, each for one server
    /// alone ([`SiblingAudience`]; Drata: a token for
    /// `https://mcp.drata.com` names `https://mcp-us.drata.com`). Unlike
    /// `token_audiences`, a built-in's alone, and one region's never counts
    /// at another's server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sibling_audiences: Vec<SiblingAudience>,
    /// A Read-only grant held by scopes (`oauth_scopes` or `both`) is
    /// verified only where the server said what it granted: the token
    /// answer's `scope`, or a JWT access token's `scope` or `scp` claim.
    /// Left out (`false`): a server that says nothing is taken to have
    /// granted what was asked for (RFC 6749 5.1). Only with
    /// `read_only_enforcement` `oauth_scopes` or `both`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub require_granted_scope: bool,
    /// More query parameters for the authorization address, as
    /// `auth.oauth.extra_params` ([`check_oauth_extra_params`]): what a
    /// server wants said there for a sign-in that renews itself (Dropbox:
    /// `token_access_type=offline`). Never one reserved for the
    /// sign-in itself ([`REMOTE_MCP_OAUTH_OWN_PARAMS`]), and never a secret.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_params: BTreeMap<String, String>,
}

impl RemoteMcpOauthSpec {
    /// What holds a Read-only grant: as written, else tool annotations.
    pub fn read_only_enforcement(&self) -> ReadOnlyEnforcement {
        self.read_only_enforcement.unwrap_or_default()
    }
}

/// One `auth.remote_mcp_oauth.sibling_audiences` entry: the server it is
/// for, and the audience on a sibling host that server's tokens name. Each
/// address is written out whole ([`check_token_audience`]) on a host in
/// `permissions.network`, and only an integration Pill ships may list one.
///
/// The hub takes `audience` only in a token for `resource`, where its host
/// is under one registrable domain with the server's and the discovered
/// issuer's, and the token's `iss` is that issuer or the pinned `issuer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiblingAudience {
    /// The server's own `resource` (RFC 9728), as it declares it.
    pub resource: String,
    /// What its tokens name in `aud`.
    pub audience: String,
    /// The `iss` its tokens carry, byte for byte, where that is not the
    /// discovered issuer (a proxied authorization server: the metadata names
    /// the proxy, the tokens the server behind it). It counts only on the
    /// discovered token endpoint's own origin, and widens no other rule. One
    /// `resource` has one at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
}

/// One profile's remote-MCP OAuth client, as
/// [`IntegrationManifest::resolve_remote_mcp_oauth_client`] resolves it.
/// Its `Debug` never shows the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteMcpOauthClient {
    pub registration: RemoteMcpClientRegistration,
    pub cimd_url: Option<String>,
    pub client_id: Option<String>,
    /// From the profile's sealed secrets only. Never logged, never in an
    /// error.
    pub client_secret: Option<String>,
    pub redirect_uri: String,
    pub token_endpoint_auth_method: Option<TokenEndpointAuthMethod>,
    pub read_only_enforcement: ReadOnlyEnforcement,
    /// The manifest's `token_audiences`, as written.
    pub token_audiences: Vec<String>,
    /// Whether one of them also counts on a subdomain of the issuer's
    /// host: only for an integration Pill ships
    /// ([`IntegrationManifest::built_in`]), never a plugin of the owner's.
    pub allow_issuer_subdomain_audiences: bool,
    /// Whether one of them may be a name that is no address
    /// ([`is_named_token_audience`]): a built-in's alone, as above.
    pub allow_named_audiences: bool,
    /// Whether one of them may be the root of the server's own origin, not
    /// its whole address: a built-in's alone, as above.
    pub allow_resource_origin_audiences: bool,
    /// Whether one of them may stand for any UUID
    /// ([`is_uuid_token_audience`]): a built-in's alone, as above.
    pub allow_uuid_audiences: bool,
    /// The manifest's `sibling_audiences`, as written: always empty for a
    /// plugin of the owner's.
    pub sibling_audiences: Vec<SiblingAudience>,
    /// The manifest's `require_granted_scope`: a Read-only grant held by
    /// scopes needs the server to have said what it granted.
    pub require_granted_scope: bool,
    /// The manifest's `extra_params`, as written: plain values, no secret.
    pub extra_params: BTreeMap<String, String>,
}

impl fmt::Debug for RemoteMcpOauthClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteMcpOauthClient")
            .field("registration", &self.registration)
            .field("cimd_url", &self.cimd_url)
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<sealed>"))
            .field("redirect_uri", &self.redirect_uri)
            .field("token_endpoint_auth_method", &self.token_endpoint_auth_method)
            .field("read_only_enforcement", &self.read_only_enforcement)
            .field("token_audiences", &self.token_audiences)
            .field("allow_issuer_subdomain_audiences", &self.allow_issuer_subdomain_audiences)
            .field("allow_named_audiences", &self.allow_named_audiences)
            .field("allow_resource_origin_audiences", &self.allow_resource_origin_audiences)
            .field("allow_uuid_audiences", &self.allow_uuid_audiences)
            .field("sibling_audiences", &self.sibling_audiences)
            .field("require_granted_scope", &self.require_granted_scope)
            .field("extra_params", &self.extra_params)
            .finish()
    }
}

/// The only headers a hosted MCP server's API key may be sent in
/// (`auth.remote_mcp_api_key.header`), in lower case: a strict allowlist,
/// never a pattern, so a manifest can never name `Host`, `Cookie`,
/// `Transfer-Encoding`, `Content-Length`, a hop-by-hop header or one the
/// MCP transport sets itself (`Mcp-Session-Id`). `authorization` carries
/// the key after its scheme ([`ApiKeyAuthScheme`]: `Bearer <key>` unless the
/// manifest says another); every other carries it bare. A vendor that needs
/// another one is added here, in review.
pub const REMOTE_MCP_API_KEY_HEADERS: &[&str] = &["authorization", "x-api-key", "api-key", "x-browser-use-api-key"];

/// The header a hosted MCP server's API key goes in, as
/// [`REMOTE_MCP_API_KEY_HEADERS`] names it (any case given): `None` for one
/// not on the list.
pub fn remote_mcp_api_key_header(name: &str) -> Option<&'static str> {
    REMOTE_MCP_API_KEY_HEADERS.iter().copied().find(|allowed| allowed.eq_ignore_ascii_case(name.trim()))
}

/// The word an API key goes after in `Authorization`
/// (`auth.remote_mcp_api_key.auth_scheme`): a strict allowlist, never text a
/// manifest writes. A vendor that needs another one is added here, in review.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyAuthScheme {
    /// `Authorization: Bearer <key>`.
    #[default]
    Bearer,
    /// `Authorization: ApiKey <key>` (Elasticsearch's and Kibana's).
    ApiKey,
}

impl ApiKeyAuthScheme {
    /// The word as it is sent.
    pub fn word(self) -> &'static str {
        match self {
            ApiKeyAuthScheme::Bearer => "Bearer",
            ApiKeyAuthScheme::ApiKey => "ApiKey",
        }
    }
}

/// The most tools `auth.remote_mcp_api_key.read_only_tools` may name.
pub const READ_ONLY_TOOLS_MOST: usize = 64;

/// What holds a Read-only grant of a hosted MCP server signed in with an
/// API key (`auth.remote_mcp_api_key.read_only_enforcement`). An API key
/// carries no scopes the hub can read, so a Read-only grant is held by the
/// tools alone, never advisory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyReadOnlyEnforcement {
    /// Only tools the server annotates `readOnlyHint: true` (and never
    /// `destructiveHint: true`) are listed or called.
    #[default]
    ToolAnnotations,
    /// Only the tools `read_only_tools` names (and never one the server
    /// annotates `destructiveHint: true`), whatever else the server says:
    /// for a server that annotates nothing (Browser Use Cloud's).
    ToolAllowlist,
}

/// `auth.remote_mcp_api_key`: how an `api_key_guided` way of a
/// `remote_mcp` integration sends its key and holds a Read-only grant.
/// Every key may be left out: the way's one secret, sent as
/// `Authorization: Bearer <key>`, a Read-only grant held by tool
/// annotations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteMcpApiKeySpec {
    /// The secret sent, by name: one text secret of the way. Left out: the
    /// way's only secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// The header it goes in, one of [`REMOTE_MCP_API_KEY_HEADERS`] written
    /// exactly (lower case, as the schema's enum takes it). Left out:
    /// `authorization`, as `Bearer <key>` or as [`Self::auth_scheme`] says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// The word the key goes after in `authorization`, and only there: every
    /// other header carries it bare. Left out: `bearer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_scheme: Option<ApiKeyAuthScheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_enforcement: Option<ApiKeyReadOnlyEnforcement>,
    /// The tools a Read-only grant may list and call, by name: only with
    /// `read_only_enforcement` `tool_allowlist`, which needs them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_only_tools: Vec<String>,
    /// The server is the member's own: `runtime.remote_mcp_url` may name a
    /// required `url` field right after `https://` (`https://{endpoint}`,
    /// `https://{server}/fixed/path`) or a required `host` field there,
    /// with its port (`https://{host}:{port}/services/mcp`), each value
    /// held to a public `https://` address when the profile is saved and
    /// when the hub calls it ([`check_custom_remote_mcp_url`]). Only for a
    /// single server (never a bundle) every way in signs in to with a key.
    /// Left out: the address is pinned by the manifest (`select`s alone).
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_custom_host: bool,
    /// The way's `test_mcp_tool` never reads the key (the server answers it
    /// for anyone, and its only call that does read one is billed or
    /// changes something): a test that passes says the server was reached,
    /// never that it took the key.
    #[serde(default, skip_serializing_if = "is_false")]
    pub test_reaches_only: bool,
}

impl RemoteMcpApiKeySpec {
    /// What holds a Read-only grant: as written, else tool annotations.
    pub fn read_only_enforcement(&self) -> ApiKeyReadOnlyEnforcement {
        self.read_only_enforcement.unwrap_or_default()
    }

    /// The header the key goes in, from the allowlist written exactly;
    /// `authorization` where none is named. `None`: one named off the list,
    /// or in another case (refused by the check, as by the schema).
    pub fn header(&self) -> Option<&'static str> {
        match &self.header {
            None => Some("authorization"),
            Some(name) => REMOTE_MCP_API_KEY_HEADERS.iter().copied().find(|allowed| allowed == name),
        }
    }

    /// The word the key goes after in `authorization`: as written, else
    /// `Bearer`.
    pub fn auth_scheme(&self) -> ApiKeyAuthScheme {
        self.auth_scheme.unwrap_or_default()
    }
}

/// A `remote_mcp` integration's API-key way, resolved
/// ([`IntegrationManifest::remote_mcp_api_key`]): the secret's name (never
/// its value), the allowlisted header it goes in, and the tools a
/// Read-only grant may call where an allowlist holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteMcpApiKey {
    /// The secret's name in the way (`api_key`).
    pub secret: String,
    /// Its `env` name, as the member's setup sends it.
    pub env: String,
    /// One of [`REMOTE_MCP_API_KEY_HEADERS`]: `authorization` carries the
    /// key after [`Self::auth_scheme`], every other the key bare.
    pub header: &'static str,
    /// The word before the key in `authorization`.
    pub auth_scheme: ApiKeyAuthScheme,
    /// `Some`: a Read-only grant may list and call these tools alone (the
    /// way's `tool_allowlist`, else the manifest's
    /// `runtime.tier_tools.read_only`). `None`: tool annotations hold it.
    pub read_only_tools: Option<Vec<String>>,
    /// The read-only call that proves the key (`auth.test_mcp_tool`), or
    /// only that the server answers ([`Self::test_reaches_only`]).
    pub test_tool: Option<McpTestTool>,
    /// `test_tool` never reads the key
    /// ([`RemoteMcpApiKeySpec::test_reaches_only`]).
    pub test_reaches_only: bool,
}

/// Whether `name` may be a tool's name in `read_only_tools`: 1 to 128
/// letters, digits, `_`, `-` or `.` (as `test_mcp_tool.name`).
fn is_tool_name(name: &str) -> bool {
    (1..=128).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// One `auth.remote_mcp_oauth.token_audiences` entry, written out whole:
/// a public `https://` address ([`check_runtime_public_https`]) with no
/// user, query, fragment, placeholder or wildcard. Returns its host, in
/// lower case, for the manifest to find in `permissions.network`.
pub fn check_token_audience(field: &str, audience: &str) -> Result<String, String> {
    if audience.trim().is_empty() {
        return Err(format!("{field} is empty: name an audience written out whole"));
    }
    if audience.contains('*') {
        return Err(format!("{field} {audience:?} is a pattern: an audience is matched exactly, never by a wildcard"));
    }
    if audience.contains(['{', '}']) {
        return Err(format!("{field} {audience:?} has a placeholder: an audience is written out whole"));
    }
    let Some(rest) = audience.strip_prefix("https://") else {
        return Err(format!("{field} {audience:?} is not an https:// address"));
    };
    check_runtime_public_https(field, audience)?;
    if audience.contains(['?', '#']) {
        return Err(format!("{field} {audience:?} has a query or a fragment: an audience takes neither"));
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => format!("[{}]", bracketed.split(']').next().unwrap_or("")),
        None => authority.rsplit_once(':').map_or(authority, |(host, _)| host).to_owned(),
    };
    if host.is_empty() {
        return Err(format!("{field} {audience:?} names no host"));
    }
    Ok(host.to_ascii_lowercase())
}

/// An address [`check_token_audience`] takes, as the hub compares two: its
/// host in lower case, port 443 dropped however it is written (`:0443`), an
/// empty path read as `/`, any other path as written. One that is no such
/// address is given back as it is (the check has refused it).
fn canonical_audience(url: &str) -> String {
    let Some(rest) = url.strip_prefix("https://") else { return url.to_owned() };
    let (authority, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
    // `[::1]` ends in its bracket, never in a port.
    let (host, port) = match authority.rsplit_once(':').filter(|(_, port)| !port.ends_with(']')) {
        Some((host, port)) => match port.parse::<u16>() {
            Ok(443) => (host, String::new()),
            Ok(port) => (host, format!(":{port}")),
            Err(_) => return url.to_owned(),
        },
        None => (authority, String::new()),
    };
    format!("https://{}{port}{path}", host.to_ascii_lowercase())
}

/// Whether a `token_audiences` entry is a name rather than an address (RFC
/// 7519 4.1.3 lets an `aud` be any string; ElevenLabs's is
/// `elevenlabs-api`): 1 to 128 ASCII letters, digits, `-` and `_`, the first
/// a letter or digit. No `.`, `/` or `:`, so a bare host (`oauth.zoom.us`)
/// or an address without its scheme is never one; nor is a pattern or a
/// placeholder. Only a built-in may list one ([`IntegrationManifest::check`]).
pub fn is_named_token_audience(audience: &str) -> bool {
    (1..=128).contains(&audience.len()) && audience.as_bytes()[0].is_ascii_alphanumeric() && audience.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// What a `token_audiences` entry that stands for any UUID says before it,
/// its `/` included (`ari:cloud:jira::site/` of
/// `ari:cloud:jira::site/{uuid}`); `None` for any other entry: a scheme (2
/// to 32 of `a` to `z`, digits and `-`, the first a letter), a `:`, a name
/// (1 to 87 of the same characters and `:`, the first and last a letter or
/// digit), then `/{uuid}` and no more, as the schema's pattern has it. The
/// name has no `/`, so an `https://` address is never one; nor is another
/// placeholder or a pattern. Only a built-in may list one
/// ([`IntegrationManifest::check`]).
pub fn uuid_token_audience_prefix(audience: &str) -> Option<&str> {
    let prefix = audience.strip_suffix("{uuid}")?;
    let (scheme, name) = prefix.strip_suffix('/')?.split_once(':')?;
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let scheme_ok = (2..=32).contains(&scheme.len()) && scheme.as_bytes()[0].is_ascii_lowercase() && scheme.bytes().all(|b| plain(b) || b == b'-');
    let ends_plain = name.bytes().next().is_some_and(plain) && name.bytes().next_back().is_some_and(plain);
    (scheme_ok && name.len() <= 87 && ends_plain && name.bytes().all(|b| plain(b) || matches!(b, b':' | b'-'))).then_some(prefix)
}

/// Whether a `token_audiences` entry stands for any UUID
/// ([`uuid_token_audience_prefix`]).
pub fn is_uuid_token_audience(audience: &str) -> bool {
    uuid_token_audience_prefix(audience).is_some()
}

/// A Client ID Metadata Document's address (its client id): a public
/// `https://` address ([`check_runtime_public_https`]) with a path other
/// than `/`, no query, no fragment, no placeholder, and no `.`, `..` or
/// empty segment, written or percent-encoded (an encoded backslash or
/// percent too).
pub fn check_cimd_url(field: &str, url: &str) -> Result<(), String> {
    check_runtime_public_https(field, url)?;
    if url.contains(['{', '}']) {
        return Err(format!("{field} is the client's own id: written out whole, never with a placeholder"));
    }
    if url.contains('?') || url.contains('#') {
        return Err(format!("{field} has a query or a fragment: a client id document's address takes neither"));
    }
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let path = rest.find('/').map_or("", |at| &rest[at..]);
    if path.len() <= 1 {
        return Err(format!("{field} has no path: a client id document lives at a path of its own, never at a site's root"));
    }
    let lower = path.to_ascii_lowercase();
    // The document's `client_id` must equal the address fetched byte for
    // byte, so nothing a server or proxy may read two ways: no dot segment,
    // no empty segment, no encoded dot, slash or backslash, and no encoded
    // percent (`%252e` decodes to `%2e`).
    if ["%2e", "%2f", "%5c", "%25"].iter().any(|encoded| lower.contains(encoded)) || path.contains("//") || path.split('/').any(|segment| segment == "." || segment == "..") {
        return Err(format!("{field} has a `.`, `..` or empty segment, or an encoded dot, slash, backslash or percent, in its path"));
    }
    Ok(())
}

/// The loopback address a sign-in's return is pasted back from
/// (`fallback_redirect_uri`): written out, `http://127.0.0.1` or
/// `http://localhost` with a port a program may listen on (1024 and up) and
/// a path, no query and no fragment.
pub fn check_fallback_redirect_uri(field: &str, uri: &str) -> Result<(), String> {
    let plain = uri.strip_prefix("http://").and_then(|rest| rest.split_once('/')).and_then(|(authority, _)| authority.split_once(':'));
    let ours = plain.is_some_and(|(host, port)| matches!(host, "127.0.0.1" | "localhost") && port.bytes().all(|b| b.is_ascii_digit()) && !port.starts_with('0') && port.parse::<u16>().is_ok_and(|port| port >= 1024));
    if !ours || uri.contains(['{', '}']) {
        return Err(format!("{field} is a loopback address with a port of 1024 or more and a path: http://localhost:<port>/callback or http://127.0.0.1:<port>/callback"));
    }
    check_remote_mcp_redirect_uri(field, uri)
}

/// Where a remote MCP's authorization server sends the browser back: a
/// loopback address on this machine over plain HTTP
/// (`http://127.0.0.1[:port][/path]`, `http://localhost[...]`,
/// `http://[::1][...]`: no user, query or fragment, a port 1 to 65535
/// where given), or a public `https://` address
/// ([`check_runtime_public_https`]) with no fragment. Never another
/// `http://` host.
pub fn check_remote_mcp_redirect_uri(field: &str, uri: &str) -> Result<(), String> {
    if uri.len() > URL_LENGTH_MOST {
        return Err(format!("{field} is longer than {URL_LENGTH_MOST} bytes"));
    }
    if uri.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(format!("{field} holds whitespace, a control character or a backslash"));
    }
    if uri.contains('#') {
        return Err(format!("{field} has a fragment: a redirect address takes none"));
    }
    if let Some(rest) = uri.strip_prefix("http://") {
        let at = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(at);
        if tail.contains('?') {
            return Err(format!("{field} has a query: a loopback redirect address is a host, a port and a path"));
        }
        if authority.contains('@') {
            return Err(format!("{field} names a user: an address takes a host alone"));
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            match bracketed.split_once(']') {
                Some((host, after)) => match after {
                    "" => (host, None),
                    _ => match after.strip_prefix(':') {
                        Some(port) => (host, Some(port)),
                        None => return Err(format!("{field} has something after its bracketed host that is not a port")),
                    },
                },
                None => return Err(format!("{field} has an unclosed bracketed host")),
            }
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let host = host.to_ascii_lowercase();
        if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
            return Err(format!("{field} is plain http:// to a host other than this machine: use https://, or a loopback address (127.0.0.1, localhost, [::1])"));
        }
        if let Some(port) = port {
            if !port.bytes().all(|b| b.is_ascii_digit()) || !port.parse::<u16>().is_ok_and(|port| port >= 1) {
                return Err(format!("{field} has a port that is not 1 to 65535"));
            }
        }
        return Ok(());
    }
    if uri.starts_with("https://") {
        return check_runtime_public_https(field, uri);
    }
    Err(format!("{field} is neither a loopback http:// address on this machine nor a public https:// address"))
}

/// `retention`: it says something (a purge on disconnect, a bound on
/// derived data, or both), its bound from 1 to [`RETENTION_DAYS_MOST`]
/// days, its terms an `https://` address.
fn check_retention(retention: &RetentionPolicy, wrong: &mut Vec<String>) {
    if !retention.purge_on_disconnect && retention.derived_max_days.is_none() {
        wrong.push("retention says nothing: set purge_on_disconnect, derived_max_days or both, or leave it out".into());
    }
    if let Some(days) = retention.derived_max_days {
        if days == 0 || days > RETENTION_DAYS_MOST {
            wrong.push(format!("retention.derived_max_days is {days}: from 1 to {RETENTION_DAYS_MOST}"));
        }
    }
    if let Some(url) = &retention.terms_url {
        if let Err(why) = check_https("retention.terms_url", url) {
            wrong.push(why);
        }
    }
}

/// Whether `text` is a plain DNS-safe token a placeholder in
/// `runtime.remote_mcp_url` may be filled with: letters, digits, `.`, `_`,
/// `-`, not empty, no `..`, no `.` at either end.
fn is_dns_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) && !text.contains("..") && !text.starts_with('.') && !text.ends_with('.')
}

/// Whether `text` is one DNS label as a pinned-subdomain address
/// ([`pinned_subdomain`]) takes it (RFC 1123, held tighter): 1 to 63
/// lowercase ASCII letters, digits and `-`, no `-` at either end, and never
/// `--` third and fourth (`xn--`: a name in another script written in
/// ASCII, RFC 5891 4.2.3.1). Upper case is refused, never folded, so one
/// company has one spelling, one address and one sign-in.
pub fn is_dns_label(text: &str) -> bool {
    (1..=63).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !text.starts_with('-') && !text.ends_with('-') && text.get(2..4) != Some("--")
}

/// What a pinned-subdomain field's `pattern` must refuse: each would end
/// the label, start another part of the address or not be a label at all.
/// The hub holds the value to [`is_dns_label`] whatever the pattern says.
const NOT_ONE_LABEL: &[&str] = &["a.b", "acme.", ".acme", "acme@evil", "acme:8443", "acme/x", "acme\\x", "acme?x", "acme#x", "acme%2ex", "-acme", "acme-", "ACME", "acme_x", "ac me", " acme", "acme ", "acme\n", "acm\u{e9}", "{acme}"];

/// A `runtime.remote_mcp_url` whose host is one name a member types under a
/// domain the manifest pins (`https://{subdomain}.example.com/mcp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinnedSubdomain<'a> {
    /// The field the name is typed in.
    pub input: &'a str,
    /// The pinned domain, at least two labels: `example.com`.
    pub parent: &'a str,
    /// What follows the host, as written: empty, or from its `/`.
    pub path: &'a str,
}

/// `url` read as a [`PinnedSubdomain`] address: `https://`, one whole
/// `{input}` as the host's first label, `.`, a fixed lowercase domain of at
/// least two labels, then nothing or a fixed path. No other placeholder,
/// user, port, query or fragment.
pub fn pinned_subdomain(url: &str) -> Option<PinnedSubdomain<'_>> {
    let (input, rest) = url.strip_prefix("https://{")?.split_once("}.")?;
    let (parent, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let labels: Vec<&str> = parent.split('.').collect();
    let fixed = labels.len() >= 2 && labels.iter().all(|label| is_dns_label(label)) && labels.last().is_some_and(|top| top.bytes().any(|b| b.is_ascii_lowercase()));
    let plain = !path.contains(['{', '}', '?', '#', '@', '\\']);
    (snake().is_match(input) && fixed && plain).then_some(PinnedSubdomain { input, parent, path })
}

impl PinnedSubdomain<'_> {
    /// The address with `label` in its place, held to be what it looks like:
    /// `label` one DNS label ([`is_dns_label`]), the address a public
    /// `https://` one with a plain path ([`check_custom_remote_mcp_url`]),
    /// and, read back by the HTTP stack's own parser, `https` to exactly
    /// `<label>.<parent>` with no user, port or query. `said` names the
    /// value in a refusal, which never repeats it.
    fn fill(&self, said: &str, label: &str) -> Result<String, String> {
        if !is_dns_label(label) {
            return Err(format!("{said} is one name before .{}: 1 to 63 lowercase letters, digits and `-`, no `-` at either end", self.parent));
        }
        let host = format!("{label}.{}", self.parent);
        let url = format!("https://{host}{}", self.path);
        check_custom_remote_mcp_url(said, &url)?;
        let read = url.parse::<hyper::Uri>().map_err(|_| format!("{said} does not make an address"))?;
        // The whole authority: a user or a port would be in it.
        if read.scheme_str() != Some("https") || read.authority().map(|authority| authority.as_str()) != Some(host.as_str()) || read.host() != Some(host.as_str()) || read.query().is_some() {
            return Err(format!("{said} does not make an address under {}", self.parent));
        }
        Ok(url)
    }
}

/// Whether `value` names one input of a way whole (`{client_id}`), and
/// which.
pub fn whole_placeholder(value: &str) -> Option<String> {
    let found = placeholders(value);
    match found.as_slice() {
        [(input, None)] if value == format!("{{{input}}}") => Some(input.clone()),
        _ => None,
    }
}

/// An RFC 6749 scope token: printable ASCII, no space, `"` or `\`.
fn is_scope_token(scope: &str) -> bool {
    !scope.is_empty() && scope.bytes().all(|b| b == 0x21 || (0x23..=0x5B).contains(&b) || (0x5D..=0x7E).contains(&b))
}

/// A browser an extension is published for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserKind {
    Chrome,
    Edge,
    Brave,
    Chromium,
    Opera,
    Vivaldi,
    Firefox,
    Safari,
    Arc,
    OperaGx,
    Helium,
    Comet,
    ChromeBeta,
    ChromeCanary,
}

/// Where a browser's extension is installed from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionStore {
    pub browser: BrowserKind,
    /// The browser as the choice names it: "Chrome".
    pub name: String,
    /// The store, as its button names it: "Chrome Web Store".
    pub label: String,
    /// The extension's own page in that store: `https://`.
    pub url: String,
}

/// `extension_pair`: a browser extension that talks to the integration's
/// local helper, paired and then proved working before setup finishes.
/// Every argument list is the integration's own program's, run argv-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionPairSpec {
    /// The extension's name, as its store shows it.
    pub extension_name: String,
    /// The browser choice's own name: "Browser" left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stores_label: Option<String>,
    /// One per browser: the choice, and its store's page.
    pub stores: Vec<ExtensionStore>,
    /// Under the rows while the extension is awaited ("Add the extension
    /// to {browser}, then turn on its connection."): may name `{browser}`.
    pub enable_instructions: String,
    /// Starts the helper's local service when it is not running
    /// (`["daemon", "start"]`); left out, `pair_args` starts it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub daemon_args: Vec<String>,
    /// Stops the helper's local service (`["daemon", "stop"]`): for a
    /// cancelled setup, and after Pill updates the program, so that
    /// `verify_args` starts it from the new version. The second only for a
    /// `per_machine` config folder with no `daemon_args`, and once every
    /// browser `browsers_args` lists says `"session_count": 0`. Left out,
    /// a cancelled setup ends only a service this machine started, and an
    /// update stops none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop_args: Vec<String>,
    /// Prints a one-time pairing link (`["daemon", "pair"]`). The link is
    /// shown to the member only, never logged or kept.
    pub pair_args: Vec<String>,
    /// Finds the link in what `pair_args` prints.
    pub pair_link_regex: String,
    /// How long a link lasts: 30 to 3600 seconds, 300 left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_ttl_secs: Option<u64>,
    /// Where in the extension the link is pasted.
    pub pair_instructions: String,
    /// Why it is paired: the pairing row's second line, at most
    /// [`ROW_NOTE_MOST`] characters with no full stop.
    pub pair_note: String,
    /// Whether an unpaired connection may still finish setup (with a
    /// warning that it does not prove who is at the other end). Left out,
    /// no: pairing is part of connecting.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pair_optional: bool,
    /// Prints a link that replaces one browser's pairing (`["daemon",
    /// "pair", "--replace", "{browser_id}"]`), for "Pair again".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pair_replace_args: Vec<String>,
    /// A read-only health check, polled while the sheet waits.
    pub verify_args: Vec<String>,
    /// How often `verify_args` runs: 500 to 60000 ms, 2000 left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_poll_ms: Option<u64>,
    /// Lists the connected browsers, as JSON. Each one's `session_count`,
    /// the sessions open in it, is what lets `stop_args` run after an
    /// update: a count left out is taken for one open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browsers_args: Vec<String>,
    /// Lists the pairings kept, each with its browser's id and whether it is
    /// active, for a helper whose `browsers_args` does not say which of its
    /// browsers are paired.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices_args: Vec<String>,
    /// A short live round trip that proves it works end to end; may hold
    /// [`BROWSER_ID_PLACEHOLDER`] to test one paired browser.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smoke_test_args: Vec<String>,
    /// Undoes the smoke test; may hold [`SESSION_ID_PLACEHOLDER`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smoke_cleanup_args: Vec<String>,
    /// What the smoke test does: the test row's second line, at most
    /// [`ROW_NOTE_MOST`] characters with no full stop. Given with
    /// `smoke_test_args`, and only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_note: Option<String>,
    /// Revokes every pairing, when the integration is disconnected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoke_args: Vec<String>,
    /// Revokes one browser's pairing, when its profile is removed; holds
    /// [`BROWSER_ID_PLACEHOLDER`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoke_one_args: Vec<String>,
    /// What the member trusts, said before anything runs: one entry per
    /// paragraph, the first the one they agree to. May name `{browser}`
    /// and `{machine}`.
    pub trust_disclosure: Vec<String>,
}

impl BrowserKind {
    /// Every browser, in the order a choice lists them.
    pub const ALL: [Self; 14] = [
        Self::Chrome,
        Self::Edge,
        Self::Arc,
        Self::Brave,
        Self::Vivaldi,
        Self::Opera,
        Self::OperaGx,
        Self::Chromium,
        Self::Helium,
        Self::Comet,
        Self::ChromeBeta,
        Self::ChromeCanary,
        Self::Firefox,
        Self::Safari,
    ];

    /// Where its extensions are published: the store a button for it
    /// names first. See [`Self::store_prefixes`] for every store it may
    /// open.
    pub fn store_prefix(self) -> &'static str {
        self.store_prefixes()[0]
    }

    /// Every store a button for it may open, its own first. Chromium
    /// browsers without a store of their own install from the Chrome Web
    /// Store, and Edge, Opera and Opera GX install from it too.
    pub fn store_prefixes(self) -> &'static [&'static str] {
        const CHROME: &str = "https://chromewebstore.google.com/";
        match self {
            Self::Chrome | Self::Brave | Self::Arc | Self::Chromium | Self::Vivaldi | Self::Helium | Self::Comet | Self::ChromeBeta | Self::ChromeCanary => &[CHROME],
            Self::Edge => &["https://microsoftedge.microsoft.com/addons/", CHROME],
            Self::Opera | Self::OperaGx => &["https://addons.opera.com/", CHROME],
            Self::Firefox => &["https://addons.mozilla.org/"],
            Self::Safari => &["https://apps.apple.com/"],
        }
    }

    /// Whether `url` is on one of [`Self::store_prefixes`].
    pub fn allows_store_url(self, url: &str) -> bool {
        self.store_prefixes().iter().any(|prefix| url.starts_with(prefix))
    }
}

impl ExtensionPairSpec {
    pub fn pair_ttl_secs(&self) -> u64 {
        self.pair_ttl_secs.unwrap_or(PAIR_TTL_DEFAULT_SECS)
    }

    pub fn verify_poll_ms(&self) -> u64 {
        self.verify_poll_ms.unwrap_or(VERIFY_POLL_DEFAULT_MS)
    }
}

/// A vault unlocked for a while (`session_vault`: Bitwarden, OpenBao).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationVault {
    /// The integration's own arguments that unlock it.
    pub unlock_args: Vec<String>,
    /// The variable the session is given back in: `BW_SESSION`.
    pub session_env: String,
    /// How long an unlock lasts: 60 to 86400 seconds, 3600 left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock_ttl_secs: Option<u64>,
}

impl IntegrationVault {
    pub fn unlock_ttl_secs(&self) -> u64 {
        self.unlock_ttl_secs.unwrap_or(VAULT_TTL_DEFAULT_SECS)
    }
}

/// The one argument of `login_complete_args` the pasted code goes in, filled
/// in on the hosting machine alone.
pub use pill_proto::integrations_exec::OWNER_STEP_CODE_ARG as LOGIN_CODE_ARG;

/// How a member signs in: one way (`flow` and its keys), or several ways
/// in (`providers`, two or more, each a whole sign-in of its own), never
/// both. A manifest with only `flow` and `secrets` reads as it always has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationAuth {
    /// One way in. Left out only when `providers` are given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<AuthFlow>,
    /// What is typed or picked and is not secret, drawn before `secrets`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<AuthField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<AuthSecret>,
    /// What this way fixes, by input names (`{ "imap_port": 993 }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preset: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<IntegrationOauth>,
    /// What each level lets agents do, a short line each, as the member
    /// reads it under "Can do". Words alone: the scopes a sign-in asks for
    /// are `oauth.scopes` and `remote_mcp_oauth.scopes`, never shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<LevelMap>,
    /// The integration's own arguments that start its sign-in, e.g.
    /// `["auth", "login", "--web"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_args: Vec<String>,
    /// For `oauth_pkce` with `login_args`: the program prints a page to
    /// approve on and waits on its standard input for the code that page
    /// shows (`gcloud auth login --no-launch-browser`). The member pastes
    /// it once, and the hosting machine writes it as one line, on a pipe
    /// (never a terminal). Never with `login_complete_args`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_stdin_code: bool,
    /// For `oauth_pkce` with `login_args`: those print the page and end;
    /// these finish the sign-in with the code that page shows, in the one
    /// argument that is [`LOGIN_CODE_ARG`] (`["login", "{code}"]`), filled in
    /// on the hosting machine alone. For `device_code` with `login_args` and
    /// `login_url_only`: those keep running and may finish by themselves;
    /// these finish it where the page shows a code instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_complete_args: Vec<String>,
    /// For `device_code` with `login_args` only: they run at a terminal on
    /// the hosting machine, for a tool that refuses to sign in without one
    /// (`heroku login`, `netlify login`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_terminal: bool,
    /// With `login_terminal` only: what the tool prints before it waits for
    /// a key ("Press any key"). The hosting machine types one line end,
    /// once, when it has; nothing else is ever typed. 1 to 64 printable
    /// ASCII characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_terminal_enter_on: Option<String>,
    /// For `device_code` with `login_args` only: the tool prints a page to
    /// approve on and no code to type there, so the sheet asks for none.
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_url_only: bool,
    /// For `device_code` with `login_args` only: the service takes the
    /// approval only from the network the hosting machine is on
    /// (`heroku login`), so the sheet says so to a member anywhere else.
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_same_network: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_permissions: Vec<OsPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<IntegrationVault>,
    /// Integrations it builds on, by id (`dev.pill.agent-browser`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_integrations: Vec<String>,
    /// The integration's own arguments that prove a sign-in works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_args: Vec<String>,
    /// Setup only: undoes what `test_args` started (Baku's warm session),
    /// run right after it whether it passed or not. Never an agent's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_cleanup_args: Vec<String>,
    /// What `test_args`' JSON must say, by dot path, value for value
    /// (`{"authenticated": true}`), beside its exit code: a test that exits
    /// 0 signed out passes only when it says it is signed in. Or, beside
    /// `test_mcp_tool`, what that tool's text answer must say
    /// (`{"status": "success"}`), beside its not being an error. Failing
    /// closed: output that is cut, not one JSON object, or missing a path
    /// fails the check.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub test_json_match: BTreeMap<String, Value>,
    /// Setup only: the integration's own arguments that sign a profile out
    /// (`["auth", "logout"]`), run for the owner on the profile's machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logout_args: Vec<String>,
    /// A `stdio_mcp` server's proof of a sign-in, in place of `test_args`:
    /// the read-only tool the hosting machine calls once the server has
    /// answered its handshake ([`McpTestTool`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_mcp_tool: Option<McpTestTool>,
    /// For `extension_pair`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_pair: Option<ExtensionPairSpec>,
    /// For `remote_mcp_oauth` only: its client, scopes per level and what
    /// holds a Read-only grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_mcp_oauth: Option<RemoteMcpOauthSpec>,
    /// For `device_code` only: the hosting machine signs in to AWS IAM
    /// Identity Center itself and hands the program short-lived role
    /// credentials ([`AwsSsoSpec`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_sso: Option<AwsSsoSpec>,
    /// For `qr_code` only: where on the phone the code is scanned, said
    /// under the QR ("In WhatsApp, open Linked Devices and tap Link a
    /// Device."): one line of at most [`SCAN_HINT_MOST`] characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_hint: Option<String>,
    /// Telegram's alone, for `qr_code`: the hosting machine signs in to
    /// Telegram itself, by a QR or a phone number and code
    /// ([`TelegramAuthSpec`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telegram_auth: Option<TelegramAuthSpec>,
    /// With `providers` only: the way a profile kept from before they were
    /// given signs in with (it names none). AWS's access keys, from before
    /// IAM Identity Center was a way in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_provider: Option<String>,
    /// For `api_key_guided` on a `remote_mcp` integration only: the secret
    /// sent, the header it goes in and what holds a Read-only grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_mcp_api_key: Option<RemoteMcpApiKeySpec>,
    /// The choice's label: "Provider", or "How to connect" for methods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers_label: Option<String>,
    /// Several ways in. A profile remembers which (`id`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<AuthProvider>,
    /// Its test costs money (a metered API's call: Perplexity's search,
    /// Google Places' autocomplete): a background health check runs none
    /// of it, only its program, required secrets and an MCP server's free
    /// handshake. The member's own `Test connection` still runs it whole.
    /// Of the integration, whichever way in.
    #[serde(default, skip_serializing_if = "is_false")]
    pub test_metered: bool,
    /// Built-ins only, with `api_key_guided` and one secret: the hosting
    /// machine reads that secret itself from an app signed in there
    /// ([`LocalSecretImport`]), on the owner's one click.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_secret_import: Option<LocalSecretImport>,
    /// The systems this way in works on, each one `runtime.os_support`
    /// names; empty: every one the integration runs on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_support: Vec<OsKind>,
}

/// One way in among several: a whole sign-in of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthProvider {
    /// Unique in its integration, and never changed once shipped:
    /// profiles remember it.
    pub id: String,
    pub name: String,
    /// One line on how it signs in: "With an app-specific password".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub flow: AuthFlow,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<AuthField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<AuthSecret>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preset: BTreeMap<String, Value>,
    /// Variables set on every run of a profile that signs in this way, its
    /// sign-in, sign-out and check too: the tool's own switch for the kind
    /// of account (`{"MS365_MCP_ORG_MODE": "true"}` for a work account).
    /// Plain values, never a variable a profile, a secret, an input,
    /// `runtime.env_overrides` or a level sets.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_overrides: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<IntegrationOauth>,
    /// As [`IntegrationAuth::permissions`], for this way in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<LevelMap>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_args: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_stdin_code: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_complete_args: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_terminal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_terminal_enter_on: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_url_only: bool,
    /// For `device_code` with `login_args` only: the service takes the
    /// approval only from the network the hosting machine is on
    /// (`heroku login`), so the sheet says so to a member anywhere else.
    #[serde(default, skip_serializing_if = "is_false")]
    pub login_same_network: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_permissions: Vec<OsPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<IntegrationVault>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_integrations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_cleanup_args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub test_json_match: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logout_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_mcp_tool: Option<McpTestTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_pair: Option<ExtensionPairSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_mcp_oauth: Option<RemoteMcpOauthSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_sso: Option<AwsSsoSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_hint: Option<String>,
    pub telegram_auth: Option<TelegramAuthSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_mcp_api_key: Option<RemoteMcpApiKeySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_secret_import: Option<LocalSecretImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_support: Vec<OsKind>,
    /// Another integration that serves this way's accounts better (Google
    /// Workspace for Gmail): the sign-in sheet recommends it above this
    /// way's own fields, which stay usable. Unlike the manifest's own
    /// `instead`, its `says` is one whole sentence of at most
    /// [`PROVIDER_INSTEAD_SAYS_MOST`] characters, ending in a stop: the
    /// sheet names the other entry in the heading and the button.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead: Option<IntegrationInstead>,
    /// Built-ins only: other built-ins' profiles it can be set up from
    /// ([`ProfileImportSource`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub import_from: Vec<ProfileImportSource>,
    /// What else this way needs done before signing in, with its page where
    /// it has one (Google's two APIs turned on): the sheet's own steps,
    /// after those that make its values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_steps: Vec<SetupStep>,
}

/// The longest a `qr_code` way's `scan_hint` may be, in characters.
pub const SCAN_HINT_MOST: usize = 120;

/// The variables a way in with no provider sets: none (an auth with one
/// way says them in `runtime.env_overrides`).
static NO_WAY_ENV: BTreeMap<String, String> = BTreeMap::new();

/// An AWS IAM Identity Center sign-in (`auth.aws_sso`, a `device_code`
/// way's): the hosting machine runs the OIDC device flow itself, keeps the
/// session in the profile's own secrets on that machine alone, and gives
/// each run role credentials it mints just before ([`pill_proto::integrations_exec::AwsSsoRun`]).
/// The AWS CLI keeps its own SSO cache under `$HOME`, which pill never
/// moves on macOS (`rules` §3), so the CLI's own `sso login` is never run.
///
/// The way names its parameters as fields of AWS's own config names
/// ([`AWS_SSO_FIELDS`]); `login_args` and `logout_args` are
/// [`AWS_SSO_LOGIN_ARGS`] and [`AWS_SSO_LOGOUT_ARGS`], the steps the
/// hosting machine takes over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwsSsoSpec {
    /// The client's registration scopes (`sso_registration_scopes`):
    /// `sso:account:access` lets a session be refreshed without a new
    /// sign-in. Left out: that one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registration_scopes: Vec<String>,
}

/// The fields an `aws_sso` way names its parameters with, as AWS's own
/// config does: the access portal's address, its region, the account and
/// the role (permission set) its runs use.
pub const AWS_SSO_FIELDS: [&str; 4] = ["sso_start_url", "sso_region", "sso_account_id", "sso_role_name"];
/// The most registration scopes an `aws_sso` way names.
pub const AWS_SSO_SCOPES_MOST: usize = 8;
/// An `aws_sso` way's `login_args`: the step the hosting machine runs itself.
pub const AWS_SSO_LOGIN_ARGS: [&str; 2] = ["sso", "login"];
/// An `aws_sso` way's `logout_args`: the step the hosting machine runs itself.
pub const AWS_SSO_LOGOUT_ARGS: [&str; 2] = ["sso", "logout"];
/// The registration scope an `aws_sso` way asks for when it names none.
pub const AWS_SSO_DEFAULT_SCOPE: &str = "sso:account:access";

impl AwsSsoSpec {
    /// Its scopes, the default when it names none.
    pub fn scopes(&self) -> Vec<String> {
        if self.registration_scopes.is_empty() {
            vec![AWS_SSO_DEFAULT_SCOPE.to_owned()]
        } else {
            self.registration_scopes.clone()
        }
    }
}

/// A Telegram sign-in (`auth.telegram_auth`, a `qr_code` way's, the
/// built-in Telegram's alone): the hosting machine runs it itself with the
/// Telethon its install holds, straight to Telegram, and seals the session
/// in the profile's own secrets on that machine
/// ([`pill_proto::integrations_exec::TelegramAuthRun`]). No program's
/// `login_args` or `logout_args`: both steps are the machine's own.
///
/// The way asks for nothing: it signs in with Pill's own Telegram app, which
/// the machine holds
/// ([`pill_proto::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TelegramAuthSpec {
    /// How it may begin, the first the one it begins with unless told.
    pub modes: Vec<pill_proto::integrations_exec::TelegramAuthMode>,
}

/// The one integration `telegram_auth` is for.
pub const TELEGRAM_PLUGIN_ID: &str = "dev.pill.telegram";

/// A `stdio_mcp` server's own proof that a sign-in works
/// (`auth.test_mcp_tool`): one cheap, read-only tool and its fixed
/// arguments. The hosting machine starts the server as any of the
/// profile's runs, sends `initialize` and `tools/list`, and calls the
/// tool only when the server lists it as read-only
/// (`annotations.readOnlyHint`) and not destructive; an error answer (a
/// JSON-RPC error, or `isError`) fails the check. Perplexity's server
/// ignores its arguments and reads its key only on a call, so a CLI
/// `test_args` could never prove the key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpTestTool {
    /// The tool's name, as the server lists it: `perplexity_search`.
    pub name: String,
    /// Its arguments, the manifest's own: never a caller's, never a
    /// secret (the server reads those from its environment).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub arguments: serde_json::Map<String, Value>,
}

impl McpTestTool {
    /// As the hub sends it to the hosting node.
    pub fn probe(&self) -> pill_proto::integrations_exec::McpProbeTool {
        pill_proto::integrations_exec::McpProbeTool { name: self.name.clone(), arguments: self.arguments.clone() }
    }
}

/// One way in, borrowed from an [`IntegrationAuth`] (its only way) or
/// from one of its [`AuthProvider`]s.
#[derive(Clone, Copy, Debug)]
pub struct AuthWay<'a> {
    /// The provider's id; `None` for an auth with one way.
    pub provider: Option<&'a str>,
    pub flow: AuthFlow,
    pub fields: &'a [AuthField],
    pub secrets: &'a [AuthSecret],
    pub preset: &'a BTreeMap<String, Value>,
    /// What it sets on every run of its profiles ([`AuthProvider::env_overrides`]).
    pub env_overrides: &'a BTreeMap<String, String>,
    pub oauth: Option<&'a IntegrationOauth>,
    /// What each level lets agents do, in words.
    pub permissions: Option<&'a LevelMap>,
    pub login_args: &'a [String],
    /// The program reads the pasted code on its standard input.
    pub login_stdin_code: bool,
    /// The program's own second step, given the pasted code.
    pub login_complete_args: &'a [String],
    pub login_terminal: bool,
    pub login_terminal_enter_on: Option<&'a str>,
    pub login_url_only: bool,
    pub login_same_network: bool,
    pub os_permissions: &'a [OsPermission],
    pub vault: Option<&'a IntegrationVault>,
    pub requires_integrations: &'a [String],
    pub test_args: &'a [String],
    pub test_cleanup_args: &'a [String],
    pub test_json_match: &'a BTreeMap<String, Value>,
    pub logout_args: &'a [String],
    pub test_mcp_tool: Option<&'a McpTestTool>,
    pub extension_pair: Option<&'a ExtensionPairSpec>,
    pub remote_mcp_oauth: Option<&'a RemoteMcpOauthSpec>,
    pub aws_sso: Option<&'a AwsSsoSpec>,
    pub scan_hint: Option<&'a str>,
    pub telegram_auth: Option<&'a TelegramAuthSpec>,
    pub remote_mcp_api_key: Option<&'a RemoteMcpApiKeySpec>,
    /// The secret the hosting machine reads itself ([`LocalSecretImport`]).
    pub local_secret_import: Option<LocalSecretImport>,
    /// The systems it works on; empty: the integration's own.
    pub os_support: &'a [OsKind],
    /// The profiles it can be set up from ([`ProfileImportSource`]).
    pub import_from: &'a [ProfileImportSource],
    /// Its own steps at the vendor's, beside the pages its inputs name.
    pub setup_steps: &'a [SetupStep],
}

impl AuthWay<'_> {
    /// Every input name this way asks for: its fields, their ports and
    /// its secrets.
    pub fn input_names(&self) -> Vec<&str> {
        self.fields.iter().flat_map(|field| std::iter::once(field.name.as_str()).chain(field.port.iter().map(|port| port.name.as_str()))).chain(self.secrets.iter().map(|secret| secret.name.as_str())).collect()
    }

    /// Whether the hub itself signs this way in (`oauth_pkce` with an
    /// `authorize_url` (or a `discovery_url`) and a `token_env`, and no `login_args` of the
    /// program's own): it keeps the sign-in sealed in its key store,
    /// renews it, and hands the program a short-lived access token (or
    /// what `token_format` says) in `token_env` before each run. A way whose
    /// program signs itself in
    /// (`vdirsyncer discover`, a stdio server's own browser) is not one.
    pub fn hub_pkce(&self) -> bool {
        self.flow == AuthFlow::OauthPkce && self.login_args.is_empty() && self.oauth.is_some_and(|oauth| oauth.authorizes() && oauth.token_env.is_some())
    }

    /// Whether the program signs itself in with a code its page shows and
    /// the member pastes back: on its standard input (`login_stdin_code`),
    /// or in a second step (`login_complete_args`). Not one that may finish
    /// without it ([`Self::may_paste_code`]).
    pub fn pastes_code(&self) -> bool {
        self.flow == AuthFlow::OauthPkce && !self.login_args.is_empty() && (self.login_stdin_code || !self.login_complete_args.is_empty())
    }

    /// Whether a sign-in that finishes by itself once approved on the
    /// hosting machine may be finished with a pasted code instead, as its
    /// page shows one to a member approving anywhere else (`flyctl auth
    /// login --code`): a `device_code` way with `login_complete_args`. Its
    /// `login_args` keep running until either comes.
    pub fn may_paste_code(&self) -> bool {
        self.flow == AuthFlow::DeviceCode && !self.login_args.is_empty() && !self.login_complete_args.is_empty()
    }

    /// Whether the hosting machine itself signs this way in with OAuth's
    /// device grant (RFC 8628): `device_code` with a `device_url`, a
    /// `client_id` and a `token_env`, and no `login_args` of the program's
    /// own. It keeps the access token with the profile's secrets there,
    /// under `token_env`, and hands the program that alone.
    pub fn oauth_device(&self) -> bool {
        self.flow == AuthFlow::DeviceCode && self.login_args.is_empty() && self.oauth.is_some_and(|oauth| oauth.device_url.is_some() && !oauth.token_url.is_empty() && oauth.client_id.is_some() && oauth.token_env.is_some())
    }

    /// The sign-in the hosting machine runs, as the wire says it: none for
    /// a way that is not one ([`Self::oauth_device`]).
    pub fn oauth_device_run(&self) -> Option<pill_proto::integrations_exec::OauthDeviceRun> {
        let oauth = self.oauth.filter(|_| self.oauth_device())?;
        Some(pill_proto::integrations_exec::OauthDeviceRun {
            device_url: oauth.device_url.clone()?,
            token_url: oauth.token_url.clone(),
            revoke_url: oauth.revoke_url.clone(),
            client_id: oauth.client_id.clone()?,
            scopes: match &oauth.scopes {
                OauthScopes::List(scopes) => scopes.clone(),
                OauthScopes::Levels(_) => Vec::new(),
            },
            token_env: oauth.token_env.clone()?,
        })
    }

    /// Whether `value` may stand for the input `name` in a sign-in's address
    /// or client: a select's is one of its own options, whoever gave it (the
    /// member, a default, another option's `set`). The owner is told those
    /// are the only ones before the plugin is approved.
    pub fn check_select_value(&self, name: &str, value: &str) -> Result<(), String> {
        match self.fields.iter().find(|field| field.name == name && field.field_type == FieldType::Select) {
            Some(select) if !select.options.iter().any(|option| option.value == value) => Err(format!("{name} is not one of its options")),
            _ => Ok(()),
        }
    }

    /// Where this way is said to be in a message: `auth` or
    /// `auth.providers[gmail]`.
    fn at(&self) -> String {
        self.provider.map_or_else(|| "auth".to_string(), |id| format!("auth.providers[{id}]"))
    }
}

impl IntegrationAuth {
    /// An auth with one way: `flow`, nothing else.
    pub fn of(flow: AuthFlow) -> Self {
        Self { flow: Some(flow), ..Self::default() }
    }

    /// Its ways in: the one `flow` says, or each provider. Empty only for
    /// an auth that says neither (refused by the check).
    pub fn ways(&self) -> Vec<AuthWay<'_>> {
        if !self.providers.is_empty() {
            return self
                .providers
                .iter()
                .map(|p| AuthWay {
                    provider: Some(&p.id),
                    flow: p.flow,
                    fields: &p.fields,
                    secrets: &p.secrets,
                    preset: &p.preset,
                    env_overrides: &p.env_overrides,
                    oauth: p.oauth.as_ref(),
                    permissions: p.permissions.as_ref(),
                    login_args: &p.login_args,
                    login_stdin_code: p.login_stdin_code,
                    login_complete_args: &p.login_complete_args,
                    login_terminal: p.login_terminal,
                    login_terminal_enter_on: p.login_terminal_enter_on.as_deref(),
                    login_url_only: p.login_url_only,
                    login_same_network: p.login_same_network,
                    os_permissions: &p.os_permissions,
                    vault: p.vault.as_ref(),
                    requires_integrations: &p.requires_integrations,
                    test_args: &p.test_args,
                    test_cleanup_args: &p.test_cleanup_args,
                    test_json_match: &p.test_json_match,
                    logout_args: &p.logout_args,
                    test_mcp_tool: p.test_mcp_tool.as_ref(),
                    extension_pair: p.extension_pair.as_ref(),
                    remote_mcp_oauth: p.remote_mcp_oauth.as_ref(),
                    aws_sso: p.aws_sso.as_ref(),
                    scan_hint: p.scan_hint.as_deref(),
                    telegram_auth: p.telegram_auth.as_ref(),
                    remote_mcp_api_key: p.remote_mcp_api_key.as_ref(),
                    local_secret_import: p.local_secret_import,
                    os_support: &p.os_support,
                    import_from: &p.import_from,
                    setup_steps: &p.setup_steps,
                })
                .collect();
        }
        self.flow
            .map(|flow| AuthWay {
                provider: None,
                flow,
                fields: &self.fields,
                secrets: &self.secrets,
                preset: &self.preset,
                env_overrides: &NO_WAY_ENV,
                oauth: self.oauth.as_ref(),
                permissions: self.permissions.as_ref(),
                login_args: &self.login_args,
                login_stdin_code: self.login_stdin_code,
                login_complete_args: &self.login_complete_args,
                login_terminal: self.login_terminal,
                login_terminal_enter_on: self.login_terminal_enter_on.as_deref(),
                login_url_only: self.login_url_only,
                login_same_network: self.login_same_network,
                os_permissions: &self.os_permissions,
                vault: self.vault.as_ref(),
                requires_integrations: &self.requires_integrations,
                test_args: &self.test_args,
                test_cleanup_args: &self.test_cleanup_args,
                test_json_match: &self.test_json_match,
                logout_args: &self.logout_args,
                test_mcp_tool: self.test_mcp_tool.as_ref(),
                extension_pair: self.extension_pair.as_ref(),
                remote_mcp_oauth: self.remote_mcp_oauth.as_ref(),
                aws_sso: self.aws_sso.as_ref(),
                scan_hint: self.scan_hint.as_deref(),
                telegram_auth: self.telegram_auth.as_ref(),
                remote_mcp_api_key: self.remote_mcp_api_key.as_ref(),
                local_secret_import: self.local_secret_import,
                os_support: &self.os_support,
                import_from: &[],
                setup_steps: &[],
            })
            .into_iter()
            .collect()
    }

    /// Every flow it signs in with.
    pub fn flows(&self) -> Vec<AuthFlow> {
        self.ways().iter().map(|way| way.flow).collect()
    }

    /// Whether any way signs in with `flow`.
    pub fn uses(&self, flow: AuthFlow) -> bool {
        self.flows().contains(&flow)
    }

    /// Whether anything but `providers` and `providers_label` is said at
    /// the top level.
    fn says_a_way(&self) -> bool {
        self.flow.is_some()
            || !self.fields.is_empty()
            || !self.secrets.is_empty()
            || !self.preset.is_empty()
            || self.oauth.is_some()
            || self.permissions.is_some()
            || !self.login_args.is_empty()
            || self.login_stdin_code
            || !self.login_complete_args.is_empty()
            || self.login_terminal
            || self.login_terminal_enter_on.is_some()
            || self.login_url_only
            || self.login_same_network
            || !self.os_permissions.is_empty()
            || self.vault.is_some()
            || !self.requires_integrations.is_empty()
            || !self.test_args.is_empty()
            || !self.test_cleanup_args.is_empty()
            || !self.test_json_match.is_empty()
            || !self.logout_args.is_empty()
            || self.test_mcp_tool.is_some()
            || self.extension_pair.is_some()
            || self.remote_mcp_oauth.is_some()
            || self.aws_sso.is_some()
            || self.scan_hint.is_some()
            || self.telegram_auth.is_some()
            || self.remote_mcp_api_key.is_some()
            || self.local_secret_import.is_some()
            || !self.os_support.is_empty()
    }
}

/// What agents are told about it, kept short.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHints {
    /// One line: at most [`SUMMARY_LINE_MOST`] characters.
    pub summary_line: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capability_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quick_examples: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub safety_notes: Vec<String>,
    /// When an agent should reach for it or suggest it to the owner: the
    /// tasks it fits, what it does that is easy to miss, and the neighbour
    /// to take instead. One line of at most [`RECOMMEND_WHEN_MOST`]
    /// characters; every built-in has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommend_when: Option<String>,
    /// Words or phrases a task it must never be suggested for says ("video"
    /// for a 3D tool): `integration_suggest` never offers it for a task with
    /// one, unless the task names it by its id or name. Lower-case ASCII
    /// words joined by single spaces or hyphens, each
    /// [`EXCLUDE_TERM_LEAST`] to [`EXCLUDE_TERM_MOST`] characters, at most
    /// [`EXCLUDE_TERMS_MOST`]. Only what is set here vetoes: what
    /// `recommend_when` says it is not for is told to agents, never matched.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_terms: Vec<String>,
    /// How an agent provisions a server through this integration and
    /// attaches it as an Agent-Managed Sandbox Node (wiki
    /// `architecture/agent-managed-cloud-nodes`): only a cloud, VPS or
    /// hypervisor integration says it. Told to agents; it grants nothing
    /// (`agent_node_attach` asks the owner first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_managed_node: Option<AgentManagedNodeHint>,
}

/// How a server reached through an integration is attached as an
/// Agent-Managed Sandbox Node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentNodeTransport {
    /// The hub dials the server's public address over SSH with the key it
    /// keeps for the calling thread's project (`hub_ssh_public_key` from
    /// `agent_node_list`), puts in a `pill-node` of its release, opens a
    /// reverse tunnel (`ssh -R`) back to itself and runs `pill-node join
    /// --join-stdin` through it: no inbound hub port, no Tailscale. Never a
    /// loopback, private, CGNAT/Tailscale or link-local address.
    SshTunnel,
    /// The server runs the join command `agent_node_attach` returns (with
    /// a scoped, single-use, short-lived join token) and dials the hub
    /// itself (LAN, homelab and tailnet hosts).
    OutboundJoin,
}

fn all_agent_node_transports() -> Vec<AgentNodeTransport> {
    vec![AgentNodeTransport::SshTunnel, AgentNodeTransport::OutboundJoin]
}

/// `agent_hints.agent_managed_node`: what an agent is told about spinning
/// up a server through a cloud integration, attaching it with
/// `agent_node_attach`, managing it from a dedicated session, and tearing
/// it down so nothing bills silently. Every text is one line; commands are
/// written as the integration's own program takes them, with `<...>`
/// placeholders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentManagedNodeHint {
    /// Always `true`: an integration that can't host one leaves the block out.
    pub supported: bool,
    /// The ways a server it makes may be attached: a non-empty subset of
    /// `ssh_tunnel` and `outbound_join`, each once. Left out, both.
    #[serde(default = "all_agent_node_transports")]
    pub transports: Vec<AgentNodeTransport>,
    /// The program's flag that takes cloud-init user data as its text at
    /// creation (`--user-data '<cloud-init text>'`): a flag, never a value,
    /// and never one that reads a file or stdin, since `integration_exec`
    /// passes words alone. A program with no such flag leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_init_flag: Option<String>,
    /// The workflow, in order: create the server with the project's
    /// `hub_ssh_public_key` (from `agent_node_list`) or cloud-init, wait for
    /// boot and SSH, `agent_node_attach`, then a
    /// dedicated managing session. One step a line, at most
    /// [`AGENT_NODE_STEPS_MOST`], each at most [`AGENT_NODE_STEP_MOST`]
    /// characters.
    pub provisioning_steps: Vec<String>,
    /// How to let the hub's per-project key in: read `hub_ssh_public_key`
    /// from `agent_node_list`, register it once per project at the provider
    /// (reused by fingerprint) or inject it at creation, and pass no key and
    /// no key path to `agent_node_attach`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_key_setup: Option<String>,
    /// Which ports to open and from where (SSH only while attaching, the
    /// workload's own ports, nothing for `outbound_join`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firewall_guidance: Option<String>,
    /// When a dedicated session on the node fits better than an ephemeral
    /// cloud sandbox, and how to keep the server's state clean.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_guidance: Option<String>,
    /// The exact command that destroys the server after
    /// `agent_node_detach`, so nothing bills silently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teardown_command: Option<String>,
}

/// Why a manifest that is no audited built-in may not name where it starts.
pub const RUN_FOLDER_BUILT_IN_ONLY: &str = "runtime.run_folder is only for audited built-in packages Pill ships: a custom manifest's program starts in an empty folder, and is given full paths";

/// Why a manifest that is no audited built-in may not say
/// `runtime.remote_browser`.
pub const REMOTE_BROWSER_BUILT_IN_ONLY: &str = "runtime.remote_browser is only for audited built-in packages Pill ships: a custom manifest's program, called from another machine or a sandbox, reaches only the hosts it names";

/// Why a manifest that is no audited built-in may not name
/// `profiles.pinned_config_file`: its text can steer the program, and nothing
/// the owner approves a plugin by shows it.
pub const PINNED_CONFIG_FILE_BUILT_IN_ONLY: &str = "profiles.pinned_config_file is only for audited built-in packages Pill ships: approving a custom manifest does not show the text its program would be given on every run";

/// Why a manifest that is no audited built-in may not name address ranges.
pub const NETWORK_CIDRS_BUILT_IN_ONLY: &str = "permissions.network_cidrs is only for audited built-in packages Pill ships: a custom manifest names its hosts in permissions.network";

/// What an integration may reach.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationPermissions {
    /// Hosts it talks to, e.g. `api.github.com`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    /// Public address ranges it talks to on port 443, for a protocol that
    /// dials addresses, not names (Telegram's MTProto): `149.154.160.0/20`,
    /// each as [`pill_proto::integrations_exec::network_cidr_check`] says
    /// it. Only an audited built-in Pill ships may name one
    /// ([`NETWORK_CIDRS_BUILT_IN_ONLY`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network_cidrs: Vec<String>,
    /// Paths it reads or writes outside its profile folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os_permissions: Vec<OsPermission>,
    /// Local Unix sockets of the machine's own a call from elsewhere may
    /// connect to, each by its exact path alone: `/` absolute
    /// (`/var/run/app.sock`), or `~/` in the person's home
    /// (`~/.daemon/app.sock`), as
    /// [`pill_proto::integrations_exec::unix_socket_path_check`] says it. A
    /// `cli`'s alone, and on macOS alone: Linux and Windows refuse such a
    /// call, for their sandboxes cannot name one socket. The machine's own
    /// runs are not held, and read none of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unix_sockets: Vec<String>,
    /// Only ever `false`, as the schema allows; anything else is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_webhook: Option<bool>,
}

impl IntegrationPermissions {
    pub fn is_empty(&self) -> bool {
        self.network.is_empty() && self.network_cidrs.is_empty() && self.files.is_empty() && self.os_permissions.is_empty() && self.unix_sockets.is_empty() && self.public_webhook.is_none()
    }

    /// Whether `network` names `host`: exactly, or under a `*.` name, by
    /// the one rule the plugin host's own `Permissions::allows` reads.
    pub fn allows(&self, host: &str) -> bool {
        crate::manifest::network_allows(&self.network, host)
    }
}

/// `instead`: the entry this one is taken for (Web Browser for Your
/// Browser, and back). On a provider, the entry recommended over that way in
/// ([`AuthProvider::instead`]), whose `says` is a whole sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationInstead {
    /// The other integration's id: never this one.
    pub id: String,
    /// A sentence that stops before the other entry's name, which the page
    /// adds as the link ("To give agents a browser of their own instead,
    /// use"): no full stop.
    pub says: String,
}

/// A `kind: "integration"` manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationManifest {
    /// The schema the file names, for editors.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// The manifest contract's version: [`INTEGRATION_SPEC`].
    pub spec: u32,
    /// Reverse-DNS, e.g. `dev.pill.github`.
    pub id: String,
    /// The tool's or the service's own name. Where `display_name` is set
    /// it is what "What runs" says, and one of the names search finds.
    pub name: String,
    /// What a member reads, where the job is the name ("Audio & Video
    /// Converter"): at most [`DISPLAY_NAME_MOST`] characters. Left out,
    /// `name` is read ([`Self::display`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Other names a person might type, as they are written ("CalDAV",
    /// "10-K"): at most [`ALIASES_MOST`], each at most [`ALIAS_MOST`]
    /// characters, none repeating the name. Read by search only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The package's own version, `MAJOR.MINOR.PATCH`.
    pub version: String,
    /// `integration`.
    pub kind: String,
    pub publisher: String,
    /// Only pill.dev's own, and believed only of what pill ships.
    #[serde(default, skip_serializing_if = "is_false")]
    pub built_in: bool,
    /// An SVG file in the package: required of a built-in, optional for a
    /// custom plugin (left out, the default plug icon shows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The line under the name. A built-in's is at most
    /// [`BUILT_IN_SUMMARY_MOST`] characters, ends without a full stop and
    /// names no tool, protocol or kind of program
    /// ([`BUILT_IN_BANNED_WORDS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// One whole sentence under the summary on its own page, saying what
    /// sets it apart: at most [`ABOUT_MOST`] characters, ending in a stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// The entry this one is taken for, linked from its page and sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead: Option<IntegrationInstead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    /// What the link to `setup_url` says ("Proxmox API token guide"): at most
    /// [`SETUP_LABEL_MOST`] characters. Left out, it names the page's site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_steps: Vec<SetupStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<PluginTip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,

    pub category: IntegrationCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcategory: Option<String>,
    pub tier: IntegrationTier,
    /// An SPDX expression.
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_name: Option<String>,
    /// Required unless `runtime.mode` is `remote_mcp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<InstallSpec>,
    pub runtime: IntegrationRuntime,
    /// Left out: one profile at a time, kept apart by `xdg_env`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<ProfileSpec>,
    pub auth: IntegrationAuth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerSpec>,
    /// Whether it offers triggers, said outright. Left out: not said yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggers_policy: Option<TriggersPolicy>,
    /// Why it has none: with `triggers_policy: "none"`, and only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggers_none_reason: Option<TriggersNoneReason>,
    pub agent_hints: AgentHints,
    #[serde(default, skip_serializing_if = "IntegrationPermissions::is_empty")]
    pub permissions: IntegrationPermissions,
    /// What the provider's terms let Pill keep of what it reads
    /// ([`RetentionPolicy`]): Google's Workspace AI Tools Addendum, none
    /// after a disconnect and derived data for 30 days at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<RetentionPolicy>,
    /// The typed data contracts it serves a View's slots
    /// (`work.items@1`), each with exactly one entry in `adapters`. Left
    /// out: none, and nothing inferred ([`ContractAdapterSpec`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provides: Vec<String>,
    /// How it serves each contract `provides` names: closed, declarative
    /// argv or MCP calls and closed projections of their output.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub adapters: BTreeMap<String, ContractAdapterSpec>,
}

/// The most days a manifest may let derived data be kept
/// (`retention.derived_max_days`).
pub const RETENTION_DAYS_MOST: u32 = 365;

/// `retention`: what a provider's terms let Pill keep of the data an
/// integration reads, said by its manifest so the hub, the owner and every
/// agent read the same rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetentionPolicy {
    /// Nothing of a profile's data is kept once it is disconnected, its
    /// profile removed or its sign-in let go.
    #[serde(default)]
    pub purge_on_disconnect: bool,
    /// The most days anything derived from its data (an index, a summary,
    /// a finding) may be kept: 1 to [`RETENTION_DAYS_MOST`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived_max_days: Option<u32>,
    /// The provider's terms the rule comes from (`https://`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terms_url: Option<String>,
}

/// The four kinds of place a plugin may provide (`docs/places.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    Folder,
    RepoHost,
    SandboxProvider,
    CloudStorage,
}

/// The `describe` fields a sandbox provider may declare
/// (`docs/pill-sandbox-plugin-spec.md`, `pill_proto::places::SandboxFields`).
pub const SANDBOX_FIELDS: &[&str] = &["active_count", "live_sandboxes", "owning_thread", "image", "age", "resources", "stop_action", "warm_bases"];
/// What a sandbox provider's `create` may take (`SandboxCapabilities`): the
/// hub's own `CREATE_OPTIONS` (`crates/hub/src/sandboxes.rs`), held to it by
/// `tests/schema_validation.rs`.
pub const SANDBOX_CREATE: &[&str] = &["project", "ttl", "from", "inbound", "isolated", "size", "vcpu", "ram_gb", "gpu", "os", "job", "ephemeral", "endpoint_port"];

/// How a place plugin's program starts, from the package's folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceRun {
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

/// What a place reports and takes, as `pill_proto::places`'s
/// `SandboxFields` and `SandboxCapabilities` say it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceCapabilities {
    /// `describe` fields ([`SANDBOX_FIELDS`]); a sandbox provider's always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, bool>>,
    /// What `create` takes ([`SANDBOX_CREATE`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub create: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub endpoint: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub resume: bool,
    /// How a sandbox created with `inbound` refuses the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_inbound: Option<String>,
    /// v1.2: its edge reaches only a server that listens on every interface.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bind_all_interfaces: bool,
    /// v1.4: it takes `endpoint-revoke`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub endpoint_revoke: bool,
    /// v1.5: `resume` moves a running sandbox's end on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub renew: bool,
    /// v1.6: its sandboxes have a screen pill may show and drive.
    #[serde(default, skip_serializing_if = "is_false")]
    pub screen: bool,
    /// v1.6: it takes `screen-stream`; nothing without `screen`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub screen_stream: bool,
    /// v1.6: it takes `screen-vnc`; nothing without `screen`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub screen_vnc: bool,
    /// v1.7: it takes `daemon`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub daemon: bool,
    /// v1.7: it takes `upload-tar`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub upload_tar: bool,
}

/// How a place's sign-in field is kept. No webhook secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceAuthKind {
    Secret,
    Oauth,
    Pairing,
}

/// One thing a place needs to sign in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceAuthField {
    pub name: String,
    pub kind: PlaceAuthKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// One choice of a setting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceSettingOption {
    pub value: String,
    pub label: String,
}

/// A setting a member fills in that is not secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceSetting {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `text` left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<PlaceSettingOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// What a place or a sandbox provider may reach.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacePermissions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Only ever `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_webhook: Option<bool>,
}

/// A `kind: "place"` manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceManifest {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub spec: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    /// `place`.
    pub kind: String,
    pub publisher: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub built_in: bool,
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_steps: Vec<SetupStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<PluginTip>,

    pub place_kind: PlaceKind,
    pub run: PlaceRun,
    /// The variables its key may be given under.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// Required, with `fields`, for a sandbox provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<PlaceCapabilities>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auth: Vec<PlaceAuthField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<PlaceSetting>,
    pub permissions: PlacePermissions,
}

/// How a sandbox provider's program starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxRun {
    /// A path in the package (`./bin/provider`).
    pub command: String,
}

/// A `kind: "sandbox"` manifest: a sandbox provider as hubs load it today
/// (`pill_proto::places::SandboxPluginManifest`), with the shared metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxManifest {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub id: String,
    pub name: String,
    pub version: String,
    /// `sandbox`.
    pub kind: String,
    pub run: SandboxRun,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub built_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_steps: Vec<SetupStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<PluginTip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PlacePermissions>,
}

impl SandboxManifest {
    /// The form the hub loads (`pill_proto::places::SandboxPluginManifest`).
    pub fn to_proto(&self) -> pill_proto::places::SandboxPluginManifest {
        pill_proto::places::SandboxPluginManifest {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            kind: self.kind.clone(),
            run: pill_proto::places::SandboxPluginRun { command: self.run.command.clone() },
            secrets: self.secrets.clone(),
            setup_url: self.setup_url.clone(),
            setup_note: self.setup_note.clone(),
        }
    }
}

/// A channel manifest, read only as far as who it is. A channel's whole
/// manifest is [`crate::manifest::Manifest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPeek {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub built_in: bool,
}

/// A `pill-plugin.json` of any of the schema's four kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginKindManifest {
    Channel(ChannelPeek),
    Integration(Box<IntegrationManifest>),
    Place(Box<PlaceManifest>),
    Sandbox(Box<SandboxManifest>),
}

impl fmt::Display for PluginKindManifest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Channel(peek) => write!(f, "channel {}", peek.id),
            Self::Integration(manifest) => write!(f, "integration {}", manifest.id),
            Self::Place(manifest) => write!(f, "place {}", manifest.id),
            Self::Sandbox(manifest) => write!(f, "sandbox {}", manifest.id),
        }
    }
}

/// Why a manifest that sets `runtime.block_coder_paths` declares no
/// `triggers`: a trigger runs its program unattended, on words a service
/// sends back, and a program that opens schemes and coders itself
/// (FFmpeg, ImageMagick) never does.
pub const TRIGGERS_WITH_CODER_PATHS: &str = "runtime.block_coder_paths cannot be combined with triggers: a trigger runs its program unattended on words a service sends back, and a program that opens schemes and coders itself never does";

/// Why a manifest that sets `runtime.block_ffmpeg_paths` sets
/// `runtime.block_coder_paths` too: the first only adds to the second, and is
/// never read without it.
pub const FFMPEG_PATHS_WITHOUT_CODER_PATHS: &str = "runtime.block_ffmpeg_paths needs runtime.block_coder_paths: true: it adds FFmpeg's own argument syntax to that check and is never read alone";

/// Whether `path` is one trigger of the manifest: `$.triggers[N]`.
fn is_trigger_path(path: &str) -> bool {
    path.strip_prefix("$.triggers[").and_then(|rest| rest.strip_suffix(']')).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Every object key in `value` that names a webhook, as a JSON path. A
/// trigger's `event_schema` describes upstream data (a Stripe event's
/// `pending_webhooks`) and is not looked in; `permissions.public_webhook:
/// false`, which the schema allows, is not counted.
fn webhook_keys(value: &Value, path: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "event_schema" && is_trigger_path(path) {
                    continue;
                }
                let here = format!("{path}.{key}");
                let allowed = here == "$.permissions.public_webhook" && *child == Value::Bool(false);
                if !allowed && key.to_ascii_lowercase().contains("webhook") {
                    found.push(here.clone());
                }
                webhook_keys(child, &here, found);
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                webhook_keys(child, &format!("{path}[{i}]"), found);
            }
        }
        _ => {}
    }
}

fn refuse_webhook_keys(value: &Value) -> Result<(), String> {
    let mut found = Vec::new();
    webhook_keys(value, "$", &mut found);
    if found.is_empty() {
        Ok(())
    } else {
        Err(format!("{} names a webhook: Pill never opens inbound webhooks; use a stream or poll trigger", found.join(", ")))
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Value, what: &str) -> Result<T, String> {
    refuse_webhook_keys(&value)?;
    serde_json::from_value(value).map_err(|err| format!("{what} manifest: {err}"))
}

impl PluginKindManifest {
    /// Reads a `pill-plugin.json` of any kind by its `kind`.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|err| format!("not JSON: {err}"))?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<Self, String> {
        let kind = value.get("kind").and_then(Value::as_str).ok_or("the manifest names no kind")?.to_string();
        match kind.as_str() {
            "channel" => serde_json::from_value(value).map(Self::Channel).map_err(|err| format!("channel manifest: {err}")),
            "integration" => parse(value, "integration").map(|m| Self::Integration(Box::new(m))),
            "place" => parse(value, "place").map(|m| Self::Place(Box::new(m))),
            "sandbox" => parse(value, "sandbox").map(|m| Self::Sandbox(Box::new(m))),
            other => Err(format!("kind {other:?} is not channel, integration, place or sandbox")),
        }
    }

    /// Checks an integration, a place or a sandbox; a channel is checked by
    /// [`crate::manifest::Manifest::check`], so here only its built-in
    /// claim and its id are: not pill's own (`allow_built_in` false), it
    /// may neither say `built_in` nor take `dev.pill` or a `dev.pill.*` id
    /// ([`is_reserved_built_in_id`]).
    pub fn check(&self, package_dir: Option<&Path>, allow_built_in: bool) -> Result<(), Vec<String>> {
        match self {
            Self::Channel(peek) => {
                let mut wrong = Vec::new();
                if peek.built_in && !allow_built_in {
                    wrong.push(built_in_refused(&peek.id));
                }
                if !allow_built_in && is_reserved_built_in_id(&peek.id) {
                    wrong.push(reserved_id_refused());
                }
                done(wrong)
            }
            Self::Integration(manifest) => manifest.check(package_dir, allow_built_in),
            Self::Place(manifest) => manifest.check(package_dir, allow_built_in),
            Self::Sandbox(manifest) => manifest.check(package_dir, allow_built_in),
        }
    }
}

pub(crate) fn built_in_refused(id: &str) -> String {
    format!("{id} says it is built in, and only a package Pill ships may")
}

fn done(wrong: Vec<String>) -> Result<(), Vec<String>> {
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong)
    }
}

/// The header every kind shares, checked once.
struct Header<'a> {
    /// `None` for a sandbox, which has no `spec`.
    spec: Option<u32>,
    id: &'a str,
    name: &'a str,
    version: &'a str,
    kind: &'a str,
    publisher: Option<&'a str>,
    built_in: bool,
    icon: Option<&'a str>,
    summary: Option<&'a str>,
    setup_url: Option<&'a str>,
    /// Two or more ways in each link their own page
    /// ([`IntegrationManifest::ways_link_their_setup`]): no one page to name.
    ways_link_setup: bool,
    setup_note: Option<&'a str>,
    setup_steps: &'a [SetupStep],
    tips: &'a [PluginTip],
}

impl Header<'_> {
    fn check(&self, expected_kind: &str, package_dir: Option<&Path>, allow_built_in: bool, wrong: &mut Vec<String>) {
        if let Some(spec) = self.spec {
            if spec != INTEGRATION_SPEC {
                wrong.push(format!("spec {spec} is not {INTEGRATION_SPEC}, the only {expected_kind} manifest version"));
            }
        }
        if !reverse_dns().is_match(self.id) {
            wrong.push(format!("id {:?} is not reverse-DNS, e.g. dev.example.tool", self.id));
        }
        // The id names its install's folder on a machine: never longer than
        // a node takes one (#33009 M2).
        if self.id.len() > crate::installer::INSTALL_COMPONENT_MAX_LEN {
            wrong.push(format!("id is {} bytes: at most {}", self.id.len(), crate::installer::INSTALL_COMPONENT_MAX_LEN));
        }
        if self.name.trim().is_empty() {
            wrong.push("name is empty".into());
        }
        if let Some(long) = pill_proto::places::plugin_version_long(self.version) {
            wrong.push(format!("version {long}"));
        } else if !pill_proto::places::plugin_version_ok(self.version) {
            wrong.push(format!("version {:?} is not MAJOR.MINOR.PATCH", self.version));
        }
        if self.kind != expected_kind {
            wrong.push(format!("kind {:?} is not {expected_kind:?}", self.kind));
        }
        if self.publisher.is_some_and(|publisher| publisher.trim().is_empty()) {
            wrong.push("publisher is empty".into());
        }
        if self.built_in && !allow_built_in {
            wrong.push(built_in_refused(self.id));
        }
        if !allow_built_in && is_reserved_built_in_id(self.id) {
            wrong.push(reserved_id_refused());
        }
        if let Some(summary) = self.summary {
            if summary.trim().is_empty() {
                wrong.push("summary is empty: leave it out or say what it is".into());
            } else if summary.chars().count() > SUMMARY_MOST {
                wrong.push(format!("summary is longer than {SUMMARY_MOST} characters"));
            }
        }
        match self.setup_url {
            Some(url) => {
                if let Err(why) = check_setup_url(url) {
                    wrong.push(why);
                }
            }
            None if self.built_in && !self.ways_link_setup => wrong.push("a built-in plugin says where it is set up (`setup_url`, an https:// page)".into()),
            None => {}
        }
        if self.setup_note.is_some_and(|note| note.trim().is_empty()) {
            wrong.push("setup_note is empty: leave it out or say what to fetch from the setup page".into());
        }
        for (i, step) in self.setup_steps.iter().enumerate() {
            if step.text.trim().is_empty() {
                wrong.push(format!("setup_steps[{i}].text is empty"));
            }
            if let Some(url) = &step.url {
                if let Err(why) = check_https(&format!("setup_steps[{i}].url"), url) {
                    wrong.push(why);
                }
            }
        }
        for (i, tip) in self.tips.iter().enumerate() {
            if tip.title.trim().is_empty() || tip.text.trim().is_empty() {
                wrong.push(format!("tips[{i}] needs a title and a text"));
            }
        }
        if let Some(icon) = self.icon {
            check_icon(icon, package_dir, wrong);
        }
    }
}

/// Opens a file for reading without following a link at its last
/// component and without blocking on a FIFO (Unix: `O_NOFOLLOW |
/// O_NONBLOCK`), so a name swapped for a link or a FIFO after it was
/// checked is refused when opened, never followed or waited on. The caller
/// checks what was opened (`file.metadata()`), not the name.
pub(crate) fn open_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(open_flags::NOFOLLOW | open_flags::NONBLOCK);
    }
    options.open(path)
}

/// `O_NOFOLLOW` and `O_NONBLOCK` per platform (no `libc` here). Where they
/// are not known, 0: the opened handle is still checked to be a regular
/// file before it is read.
#[cfg(unix)]
mod open_flags {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
    pub const NOFOLLOW: i32 = 0x0100;
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
    pub const NONBLOCK: i32 = 0x0004;
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "x86", target_arch = "riscv64", target_arch = "s390x", target_arch = "loongarch64")))]
    pub const NOFOLLOW: i32 = 0o400_000;
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64")))]
    pub const NOFOLLOW: i32 = 0o100_000;
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "x86", target_arch = "riscv64", target_arch = "s390x", target_arch = "loongarch64", target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64")))]
    pub const NONBLOCK: i32 = 0o4_000;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
        all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "x86", target_arch = "riscv64", target_arch = "s390x", target_arch = "loongarch64", target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64"))
    )))]
    pub const NOFOLLOW: i32 = 0;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
        all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "x86", target_arch = "riscv64", target_arch = "s390x", target_arch = "loongarch64", target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64"))
    )))]
    pub const NONBLOCK: i32 = 0;
}

/// An SVG in the package: a relative name with no `..`, a regular file
/// (never a link, a FIFO or a device) whose real path stays inside the
/// package, under [`ICON_MOST`], read no further than that. The name is
/// checked first for a clear message, then opened with [`open_no_follow`]
/// and the opened handle checked again, so a swap between the two is
/// refused rather than followed or blocked on.
fn check_icon(icon: &str, package_dir: Option<&Path>, wrong: &mut Vec<String>) {
    let relative = !icon.is_empty() && !icon.starts_with('/') && !icon.starts_with('\\') && !icon.split(['/', '\\']).any(|part| part == "..") && !icon.contains('\0') && !icon.contains(':');
    if !icon.ends_with(".svg") || !relative {
        wrong.push(format!("icon {icon:?} is not an SVG file in the package"));
        return;
    }
    let Some(dir) = package_dir else { return };
    let path = dir.join(icon);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(err) => return wrong.push(format!("icon {icon}: {err}")),
    };
    if !meta.file_type().is_file() {
        return wrong.push(format!("icon {icon} is not a regular file (a link, a folder, a FIFO or a device)"));
    }
    match (std::fs::canonicalize(&path), std::fs::canonicalize(dir)) {
        (Ok(real), Ok(root)) if real.starts_with(&root) => {}
        (Ok(_), Ok(_)) => return wrong.push(format!("icon {icon} is outside the package")),
        (Err(err), _) | (_, Err(err)) => return wrong.push(format!("icon {icon}: {err}")),
    }
    if meta.len() >= ICON_MOST {
        return wrong.push(format!("icon {icon} is {} bytes: keep it under {ICON_MOST}", meta.len()));
    }
    let file = match open_no_follow(&path) {
        Ok(file) => file,
        Err(err) => return wrong.push(format!("icon {icon} is not a regular file (a link, a folder, a FIFO or a device): {err}")),
    };
    match file.metadata() {
        Ok(opened) if !opened.is_file() => return wrong.push(format!("icon {icon} is not a regular file (a link, a folder, a FIFO or a device)")),
        Ok(opened) if opened.len() >= ICON_MOST => return wrong.push(format!("icon {icon} is {} bytes: keep it under {ICON_MOST}", opened.len())),
        Ok(_) => {}
        Err(err) => return wrong.push(format!("icon {icon}: {err}")),
    }
    let mut svg = String::new();
    match file.take(ICON_MOST).read_to_string(&mut svg) {
        Ok(_) if svg.contains("<svg") => {}
        Ok(_) => wrong.push(format!("icon {icon} is not an SVG")),
        Err(err) => wrong.push(format!("icon {icon}: {err}")),
    }
}

/// A program a manifest names: a bare name or `./path` in the package, not
/// starting with `-`, never a shell or a launcher.
fn check_program(field: &str, command: &str, wrong: &mut Vec<String>) {
    if command.trim().is_empty() {
        wrong.push(format!("{field} is empty"));
        return;
    }
    if is_shell(command) {
        wrong.push(format!("{field} {command:?} is a shell or launcher: name the integration's own program"));
    }
    if !in_package(command) && !bare_program().is_match(command) {
        wrong.push(format!("{field} {command:?} is neither a bare program name nor ./path in the package"));
    }
}

fn check_argv(field: &str, argv: &[String], wrong: &mut Vec<String>) {
    if argv.iter().any(String::is_empty) {
        wrong.push(format!("{field} has an empty argument"));
    }
}

/// A variable a manifest names for a secret or a profile.
fn check_env_name(field: &str, name: &str, wrong: &mut Vec<String>) {
    check_env_name_isolated(field, name, false, wrong);
}

/// [`check_env_name`]; `isolated_ok` lets the name be one of the folders
/// the node points into the profile itself (`ISOLATED_ENV`: Blender's
/// `profiles.config_dir_env` is `BAKU_RUNTIME_DIR`), never anything else
/// the node reserves.
fn check_env_name_isolated(field: &str, name: &str, isolated_ok: bool, wrong: &mut Vec<String>) {
    let isolated = || pill_proto::integrations_exec::ISOLATED_ENV.iter().any(|(var, _)| *var == name);
    if !env_name().is_match(name) {
        wrong.push(format!("{field} {name:?} is not an environment variable name (A-Z, 0-9, _)"));
    } else if is_dangerous_env(name) {
        wrong.push(format!("{field} {name:?} changes what program runs, what it loads or where its files live, and may not be set"));
    } else if crate::runner::TELEMETRY_BASELINE.iter().any(|(key, _)| *key == name) {
        wrong.push(format!("{field} {name:?} is a variable Pill forces"));
    } else if env_reserved_by_node(name) && !(isolated_ok && isolated()) {
        wrong.push(format!("{field} {name:?} is the person's own or one Pill sets on every run, and may not be set"));
    }
}

/// What a hub sign-in's confidential keys may say (`auth.oauth.use_pkce`,
/// `discovery_url`, `broker_url`, `broker_env`, `redirect_uri` and
/// `return_params`). `taken`: whether a variable is an input's or a
/// profile's already.
fn check_confidential_oauth(way: &AuthWay<'_>, oauth: &IntegrationOauth, taken: impl Fn(&String) -> bool, wrong: &mut Vec<String>) {
    let at = format!("{}.oauth", way.at());
    let given = [
        ("use_pkce", oauth.use_pkce.is_some()),
        ("discovery_url", oauth.discovery_url.is_some()),
        ("broker_url", oauth.broker_url.is_some()),
        ("broker_env", oauth.broker_env.is_some()),
        ("redirect_uri", oauth.redirect_uri.is_some()),
        ("return_params", !oauth.return_params.is_empty()),
    ];
    if way.flow != AuthFlow::OauthPkce {
        for (key, _) in given.iter().filter(|(_, given)| *given) {
            wrong.push(format!("{at}.{key} is for flow oauth_pkce"));
        }
        return;
    }
    // A public client with neither a secret nor PKCE proves nothing.
    if !oauth.pkce() && oauth.broker_url.is_none() && oauth.client_secret.is_none() {
        wrong.push(format!("{at}.use_pkce false is for a confidential client: name its client_secret or a broker_url"));
    }
    for (key, url) in [("broker_url", &oauth.broker_url), ("redirect_uri", &oauth.redirect_uri)] {
        let Some(url) = url else { continue };
        if let Err(why) = check_runtime_public_https(&format!("{at}.{key}"), url) {
            wrong.push(why);
        } else if url.contains(['?', '#', '{', '}']) || (key == "broker_url" && url.ends_with('/')) {
            wrong.push(format!("{at}.{key} {url:?} is a plain address: no query, fragment or placeholder, and a broker_url no last /"));
        }
    }
    match &oauth.broker_url {
        Some(_) => {
            if oauth.client_id.is_some() || oauth.client_secret.is_some() {
                wrong.push(format!("{at}.broker_url keeps the client itself: name no client_id or client_secret beside it"));
            }
            if oauth.redirect_uri.is_none() {
                wrong.push(format!("{at}.broker_url needs {at}.redirect_uri"));
            }
            if oauth.redirect.is_some() {
                wrong.push(format!("{at}.redirect is for a client with no broker_url: the broker's redirect_uri is the one sent"));
            }
        }
        None => {
            for (key, given) in [("broker_env", oauth.broker_env.is_some()), ("redirect_uri", oauth.redirect_uri.is_some())] {
                if given {
                    wrong.push(format!("{at}.{key} needs {at}.broker_url"));
                }
            }
        }
    }
    if let Some(env) = &oauth.broker_env {
        let word = |word: &str| !word.is_empty() && word.len() <= 32 && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let plain = match whole_placeholder(env) {
            Some(name) => way.fields.iter().find(|field| field.name == name && field.field_type == FieldType::Select).is_some_and(|field| field.options.iter().all(|option| word(&option.value))),
            None => word(env),
        };
        if !plain {
            wrong.push(format!("{at}.broker_env {env:?} is a plain lower-case word, or one select field of this way whole"));
        }
    }
    if oauth.return_params.len() > OAUTH_RETURN_PARAMS_MOST {
        wrong.push(format!("{at}.return_params names {}: at most {OAUTH_RETURN_PARAMS_MOST}", oauth.return_params.len()));
    }
    let mut seen: BTreeSet<&String> = oauth.token_env.iter().collect();
    for (key, param) in &oauth.return_params {
        let here = format!("{at}.return_params {key:?}");
        let plain = key.len() <= 32 && key.starts_with(|c: char| c.is_ascii_alphabetic()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !plain {
            wrong.push(format!("{here} is not a plain parameter name"));
        } else if OAUTH_RETURN_OWN.contains(&key.as_str()) {
            wrong.push(format!("{here} is read by the sign-in itself"));
        }
        check_env_name(&format!("{here} env"), &param.env, wrong);
        if taken(&param.env) || !seen.insert(&param.env) || way.vault.is_some_and(|vault| vault.session_env == param.env) {
            wrong.push(format!("{here} env {} is already in use", param.env));
        }
        check_pattern(&format!("{here} pattern"), Some(&param.pattern), wrong);
    }
    if !oauth.return_params.is_empty() && oauth.token_env.is_none() {
        wrong.push(format!("{at}.return_params needs {at}.token_env: they are handed over together"));
    }
}

fn check_flag(field: &str, value: &str, wrong: &mut Vec<String>) {
    if !flag().is_match(value) {
        wrong.push(format!("{field} {value:?} is not a flag (e.g. --profile, or --profile= to join its value)"));
    }
}

fn check_hosts(network: &[String], wrong: &mut Vec<String>) {
    for host in network {
        if !network_host().is_match(host) || !host.trim_start_matches("*.").contains('.') {
            wrong.push(format!("permissions.network {host:?} is not a host name (no scheme, path or bare wildcard)"));
        }
    }
}

/// `permissions.network_cidrs`: at most
/// [`pill_proto::integrations_exec::NETWORK_CIDRS_MOST`], each once, each a
/// public range written its one standard way
/// ([`pill_proto::integrations_exec::network_cidr_check`]).
fn check_cidrs(cidrs: &[String], wrong: &mut Vec<String>) {
    use pill_proto::integrations_exec::{network_cidr_check, NETWORK_CIDRS_MOST};
    if cidrs.len() > NETWORK_CIDRS_MOST {
        wrong.push(format!("permissions.network_cidrs names {} ranges: at most {NETWORK_CIDRS_MOST}", cidrs.len()));
    }
    unique("permissions.network_cidrs", cidrs, wrong);
    wrong.extend(cidrs.iter().filter_map(|cidr| network_cidr_check(cidr).err()).map(|why| format!("permissions.network_cidrs: {why}")));
}

fn check_pattern(field: &str, pattern: Option<&str>, wrong: &mut Vec<String>) {
    if let Some(pattern) = pattern {
        if pattern.is_empty() {
            wrong.push(format!("{field} is empty"));
        } else if let Err(err) = Regex::new(pattern) {
            wrong.push(format!("{field} does not compile: {err}"));
        }
    }
}

fn check_nonblank(field: &str, text: Option<&str>, wrong: &mut Vec<String>) {
    if text.is_some_and(|text| text.trim().is_empty()) {
        wrong.push(format!("{field} is empty: leave it out or fill it in"));
    }
}

fn check_tags(field: &str, tags: &[String], wrong: &mut Vec<String>) {
    let unique: BTreeSet<_> = tags.iter().collect();
    if unique.len() != tags.len() {
        wrong.push(format!("{field} lists a tag twice"));
    }
    for item in tags.iter().filter(|item| !tag().is_match(item)) {
        wrong.push(format!("{field} {item:?} is not lower-case words joined by - or _"));
    }
}

/// `agent_hints.exclude_terms`: at most [`EXCLUDE_TERMS_MOST`], none twice,
/// each lower-case ASCII letters and digits in words joined by one space or
/// hyphen (so no control character, byte order mark, newline or space at
/// either end), [`EXCLUDE_TERM_LEAST`] to [`EXCLUDE_TERM_MOST`] characters.
fn check_exclude_terms(terms: &[String], wrong: &mut Vec<String>) {
    const FIELD: &str = "agent_hints.exclude_terms";
    if terms.len() > EXCLUDE_TERMS_MOST {
        wrong.push(format!("{FIELD} has {}: at most {EXCLUDE_TERMS_MOST}", terms.len()));
    }
    unique(FIELD, terms, wrong);
    for term in terms {
        let words_ok = !term.is_empty() && term.split([' ', '-']).all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        let length = term.chars().count();
        if !words_ok {
            wrong.push(format!("{FIELD} {term:?} is not lower-case ASCII words joined by one space or hyphen"));
        } else if !(EXCLUDE_TERM_LEAST..=EXCLUDE_TERM_MOST).contains(&length) {
            wrong.push(format!("{FIELD} {term:?} is not {EXCLUDE_TERM_LEAST} to {EXCLUDE_TERM_MOST} characters"));
        }
    }
}

/// `agent_hints.agent_managed_node`: `supported` is `true`, `transports`
/// a non-empty set, `cloud_init_flag` a bare flag, one to
/// [`AGENT_NODE_STEPS_MOST`] provisioning steps, and every text one
/// nonblank line within its bound.
fn check_agent_managed_node(node: &AgentManagedNodeHint, wrong: &mut Vec<String>) {
    const FIELD: &str = "agent_hints.agent_managed_node";
    if !node.supported {
        wrong.push(format!("{FIELD}.supported is false: leave the block out where no node can be made"));
    }
    if node.transports.is_empty() {
        wrong.push(format!("{FIELD}.transports is empty: name ssh_tunnel, outbound_join or both, or leave it out for both"));
    }
    unique(&format!("{FIELD}.transports"), &node.transports, wrong);
    if let Some(flag) = &node.cloud_init_flag {
        if !agent_node_flag().is_match(flag) || flag.chars().count() > AGENT_NODE_FLAG_MOST {
            wrong.push(format!("{FIELD}.cloud_init_flag {flag:?} is not one flag (-x or --name) of at most {AGENT_NODE_FLAG_MOST} characters"));
        }
    }
    if node.provisioning_steps.is_empty() {
        wrong.push(format!("{FIELD}.provisioning_steps is empty: say how a server is made and attached"));
    } else if node.provisioning_steps.len() > AGENT_NODE_STEPS_MOST {
        wrong.push(format!("{FIELD}.provisioning_steps has {}: at most {AGENT_NODE_STEPS_MOST}", node.provisioning_steps.len()));
    }
    unique(&format!("{FIELD}.provisioning_steps"), &node.provisioning_steps, wrong);
    for step in &node.provisioning_steps {
        check_hint_line(&format!("{FIELD}.provisioning_steps entry"), step, AGENT_NODE_STEP_MOST, wrong);
    }
    for (name, text, most) in [
        ("ssh_key_setup", &node.ssh_key_setup, AGENT_NODE_GUIDANCE_MOST),
        ("firewall_guidance", &node.firewall_guidance, AGENT_NODE_GUIDANCE_MOST),
        ("session_guidance", &node.session_guidance, AGENT_NODE_GUIDANCE_MOST),
        ("teardown_command", &node.teardown_command, AGENT_NODE_STEP_MOST),
    ] {
        if let Some(text) = text {
            check_hint_line(&format!("{FIELD}.{name}"), text, most, wrong);
        }
    }
}

/// One line agents or members read: nonblank, no space or byte order mark at
/// either end, at most `most` characters, no newline or control character,
/// and none that hides or reorders what it says ([`pill_proto::ask::spoofs`]:
/// a bidi override, a zero-width space).
fn check_hint_line(field: &str, text: &str, most: usize, wrong: &mut Vec<String>) {
    if text.trim().is_empty() {
        wrong.push(format!("{field} is empty"));
    } else if text.trim() != text || text.starts_with('\u{feff}') || text.ends_with('\u{feff}') {
        wrong.push(format!("{field} starts or ends with a space"));
    } else if text.chars().count() > most {
        wrong.push(format!("{field} is longer than {most} characters"));
    } else if text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
        wrong.push(format!("{field} is one line: no newlines or control characters"));
    } else if pill_proto::ask::spoofs(text, false) {
        wrong.push(format!("{field} has an invisible character: no bidi or zero-width marks"));
    }
}

pattern!(agent_node_flag, r"^--?[A-Za-z0-9][A-Za-z0-9._-]*$");

/// An operating system as a manifest spells it.
fn os_name(os: OsKind) -> &'static str {
    match os {
        OsKind::Macos => "macos",
        OsKind::Linux => "linux",
        OsKind::Windows => "windows",
    }
}

fn unique<T: Ord>(field: &str, items: &[T], wrong: &mut Vec<String>) {
    let set: BTreeSet<_> = items.iter().collect();
    if set.len() != items.len() {
        wrong.push(format!("{field} lists an entry twice"));
    }
}

/// A line a member reads (a summary, a row's note): nonblank, no space at
/// either end, at most `most` characters, and no full stop at its end.
fn check_line(field: &str, text: &str, most: usize, wrong: &mut Vec<String>) {
    if text.trim().is_empty() {
        wrong.push(format!("{field} is empty: it is a line a member reads"));
    } else if text.trim() != text {
        wrong.push(format!("{field} starts or ends with a space"));
    } else if text.chars().count() > most {
        wrong.push(format!("{field} is longer than {most} characters"));
    } else if text.ends_with('.') {
        wrong.push(format!("{field} has a full stop at its end: drop it, as a line does"));
    }
}

/// Words the setup sheet shows, which may name only `allowed` in braces,
/// lower-case and whole: a brace that is anything else (`{Browser}`,
/// `{browser.app}`, a stray `{`) is refused.
fn check_sheet_placeholders(field: &str, text: &str, allowed: &[&str], wrong: &mut Vec<String>) {
    let found = placeholders(text);
    if text.matches('{').count() != found.len() || text.matches('}').count() != found.len() {
        wrong.push(format!("{field} has a brace that is not a lower-case {{placeholder}}"));
    }
    let named = if allowed.is_empty() { "nothing".to_string() } else { allowed.iter().map(|name| format!("{{{name}}}")).collect::<Vec<_>>().join(" and ") };
    for (name, part) in found {
        if part.is_some() || !allowed.contains(&name.as_str()) {
            wrong.push(format!("{field} names {{{name}}}: it may name only {named}"));
        }
    }
}

/// Every `{input}` or `{input.part}` in `text`, in order.
pub fn placeholders(text: &str) -> Vec<(String, Option<String>)> {
    placeholder().captures_iter(text).map(|found| (found[1].to_string(), found.get(2).map(|part| part.as_str().to_string()))).collect()
}

/// Whether `word` is in `text` as a whole word, any case: not inside a
/// longer run of letters and digits.
pub fn contains_word(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.to_lowercase());
    if word.is_empty() {
        return false;
    }
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    text.match_indices(&word).any(|(at, _)| edge(text[..at].chars().next_back()) && edge(text[at + word.len()..].chars().next()))
}

/// The [`BUILT_IN_BANNED_WORDS`] `text` says.
pub fn banned_words(text: &str) -> Vec<&'static str> {
    BUILT_IN_BANNED_WORDS.iter().copied().filter(|word| contains_word(text, word)).collect()
}

/// The inputs one way asks for, by name, for its addresses' placeholders
/// and its presets.
struct WayInputs<'a> {
    fields: BTreeMap<&'a str, &'a AuthField>,
    /// Fields and their ports: what is not secret.
    non_secret: BTreeSet<&'a str>,
    /// Everything it asks for, secrets too.
    all: BTreeSet<&'a str>,
}

impl<'a> WayInputs<'a> {
    fn of(way: &AuthWay<'a>) -> Self {
        let fields: BTreeMap<&str, &AuthField> = way.fields.iter().map(|field| (field.name.as_str(), field)).collect();
        let non_secret: BTreeSet<&str> = way.fields.iter().flat_map(|field| std::iter::once(field.name.as_str()).chain(field.port.iter().map(|port| port.name.as_str()))).collect();
        let all = non_secret.iter().copied().chain(way.secrets.iter().map(|secret| secret.name.as_str())).collect();
        Self { fields, non_secret, all }
    }

    /// An `https://` address that may name this way's inputs in braces
    /// (rule 4 of the manifest contract): `{field}` is a text, `url` or
    /// `host` field's value, `{select.part}` a part every option of a
    /// select gives in `vars`. Never a secret, a port or an email. Checked
    /// with each value a placeholder can take in its place.
    fn check_url(&self, field: &str, url: &str, public: bool, wrong: &mut Vec<String>) {
        if url.len() > URL_LENGTH_MOST {
            return wrong.push(format!("{field} is {} bytes long: an address is at most {URL_LENGTH_MOST}", url.len()));
        }
        let found = placeholders(url);
        if url.matches('{').count() != found.len() || url.matches('}').count() != found.len() {
            return wrong.push(format!("{field} {url:?} has a brace that is not a {{input}} or {{input.part}} placeholder"));
        }
        // Each distinct placeholder once: `replace` fills every place it is
        // written, so a repeat adds nothing to check, and the values to try
        // are bounded before a single address is built. Collecting stops at
        // the first one past the most, so a long list costs no more.
        let mut distinct: Vec<(String, Option<String>)> = Vec::new();
        for token in found {
            if !distinct.contains(&token) {
                distinct.push(token);
                if distinct.len() > URL_PLACEHOLDERS_MOST {
                    return wrong.push(format!("{field} {url:?} names more than {URL_PLACEHOLDERS_MOST} inputs: at most {URL_PLACEHOLDERS_MOST}"));
                }
            }
        }
        let mut fills: Vec<(String, Vec<String>)> = Vec::new();
        let mut combinations: usize = 1;
        for (input, part) in &distinct {
            let token = match part {
                Some(part) => format!("{{{input}.{part}}}"),
                None => format!("{{{input}}}"),
            };
            let values: Vec<String> = match (self.fields.get(input.as_str()), part) {
                (None, _) if self.all.contains(input.as_str()) => return wrong.push(format!("{field} {url:?} names {input}, which is a secret or a port: only a field's value goes into an address")),
                (None, _) => return wrong.push(format!("{field} {url:?} names {input}, which this way does not ask for")),
                (Some(input_field), Some(part)) => {
                    if input_field.field_type != FieldType::Select || input_field.options.is_empty() || input_field.options.iter().any(|option| !option.vars.contains_key(part)) {
                        return wrong.push(format!("{field} {url:?} names {input}.{part}, and {input} is not a select whose every option gives {part} in vars"));
                    }
                    input_field.options.iter().map(|option| option.vars[part].clone()).collect()
                }
                (Some(input_field), None) => match input_field.field_type {
                    FieldType::Url | FieldType::Host => vec!["example.com".into()],
                    FieldType::Text => vec!["example".into()],
                    FieldType::Select => input_field.options.iter().map(|option| option.value.clone()).collect(),
                    FieldType::Email => return wrong.push(format!("{field} {url:?} names {input}, an email: an address takes a site, a server or a name")),
                },
            };
            if values.len() > SELECT_OPTIONS_MOST {
                return wrong.push(format!("{field} {url:?} names {input}, a select of {} options: at most {SELECT_OPTIONS_MOST}", values.len()));
            }
            combinations = combinations.saturating_mul(values.len().max(1));
            if combinations > URL_CANDIDATES_MOST {
                return wrong.push(format!("{field} {url:?} reads more than {URL_CANDIDATES_MOST} ways with its placeholders filled in: name fewer inputs, or selects with fewer options"));
            }
            fills.push((token, values));
        }
        let mut candidates = vec![url.to_string()];
        for (token, values) in &fills {
            candidates = candidates.iter().flat_map(|candidate| values.iter().map(|value| candidate.replace(token.as_str(), value))).collect();
        }
        for candidate in candidates {
            let checked = if public { check_public_https(field, &candidate) } else { check_https(field, &candidate) };
            if let Err(why) = checked {
                wrong.push(if fills.is_empty() { why } else { format!("{why} (as {url:?} reads with its placeholders filled in)") });
                return;
            }
        }
    }
}

fn check_public_webhook(value: Option<bool>, wrong: &mut Vec<String>) {
    if value == Some(true) {
        wrong.push("permissions.public_webhook is true: Pill never opens inbound webhooks".into());
    }
}

impl IntegrationManifest {
    /// Reads one, refusing any key that names a webhook.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|err| format!("not JSON: {err}"))?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<Self, String> {
        parse(value, "integration")
    }

    /// Its profile isolation, as said or the default (`xdg_env`).
    pub fn profile_spec(&self) -> ProfileSpec {
        self.profiles.clone().unwrap_or_default()
    }

    /// What a member reads: `display_name`, else `name`.
    pub fn display(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// The trigger a routine names, as a routine may run it: only one of
    /// `triggers[]`, never a webhook (none is ever one), a stream
    /// never slowed by an interval of the routine's, and, where its
    /// manifest says `filter_script_supported: false`, never under a
    /// filter script (`filtered`); never one that is `subscription_only`. Checked when a routine is made or
    /// changed, and again every time the hub sends it to its node.
    pub fn routine_trigger(&self, trigger_id: &str, routine_interval: Option<u64>, filtered: bool) -> Result<&TriggerSpec, String> {
        let trigger = self.known_trigger(trigger_id)?;
        if trigger.subscription_only {
            return Err(format!("`{trigger_id}` is only for a live subscription that ends by itself: a routine would run it around the clock"));
        }
        match (trigger.kind, routine_interval, trigger.poll_interval_secs) {
            (TriggerKind::Stream, Some(_), _) => return Err(format!("`{trigger_id}` is a stream: it has no poll interval")),
            // Slowed, never sped up: what runs is what the member approved.
            (TriggerKind::Poll | TriggerKind::McpPoll, Some(asked), Some(least)) if asked < least => {
                return Err(format!("`{trigger_id}` polls every {least} s at least (its manifest's): a routine may slow it, never speed it up"));
            }
            _ => {}
        }
        if filtered && !trigger.filter_script_supported {
            return Err(format!("`{trigger_id}` hands its events to the agent whole: it takes no filter script"));
        }
        Ok(trigger)
    }

    /// The trigger a live thread subscription names
    /// (`integration_subscribe`): as [`IntegrationManifest::routine_trigger`],
    /// but one that is `subscription_only` too, since a subscription ends by
    /// itself. Never a routine's or a View's way to one.
    pub fn subscription_trigger(&self, trigger_id: &str) -> Result<&TriggerSpec, String> {
        self.known_trigger(trigger_id)
    }

    /// A live subscription's trigger with the words it runs: its parameters
    /// and its filter held to what the manifest declares
    /// ([`IntegrationManifest::trigger_args`]).
    pub fn plan_subscription_trigger(&self, trigger_id: &str, params: &BTreeMap<String, String>, filter: Option<&pill_proto::TriggerMatchFilter>) -> Result<(&TriggerSpec, Vec<String>), String> {
        let trigger = self.subscription_trigger(trigger_id)?;
        let args = self.trigger_args(trigger, params, filter)?;
        Ok((trigger, args))
    }

    /// One of `triggers[]` this runtime can run: an MCP server's calls a
    /// tool, any other runs a command.
    fn known_trigger(&self, trigger_id: &str) -> Result<&TriggerSpec, String> {
        let Some(trigger) = self.triggers.iter().find(|t| t.id == trigger_id) else {
            return Err(format!("{} has no trigger `{trigger_id}`", self.display()));
        };
        match (self.runtime.mode, trigger.kind) {
            (RuntimeMode::Cli, TriggerKind::McpPoll) => Err(format!("`{trigger_id}` calls an MCP server's tool, and {} is none", self.display())),
            (RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp, TriggerKind::Stream | TriggerKind::Poll) => Err(format!("{} is an MCP server: it runs no command, and its triggers are of kind mcp_poll", self.display())),
            (_, TriggerKind::McpPoll) if trigger.tool_name.is_none() => Err(format!("`{trigger_id}` names no tool")),
            (_, TriggerKind::Stream | TriggerKind::Poll) if trigger.command_args.is_empty() => Err(format!("`{trigger_id}` names no command")),
            _ => Ok(trigger),
        }
    }

    /// Whether a trigger's parameters and filter are what its manifest
    /// declares: each parameter one of its own, of its type and pattern, and
    /// a filter on its `filter_fields` alone.
    fn check_trigger_scope(&self, trigger: &TriggerSpec, params: &BTreeMap<String, String>, filter: Option<&pill_proto::TriggerMatchFilter>) -> Result<(), String> {
        use pill_proto::integrations_exec::{check_tool_params, check_trigger_params, EscapeOptions};
        let opts = EscapeOptions { block_bare_env_vars: self.runtime.block_bare_env_vars(), block_coder_paths: self.runtime.block_coder_paths(), block_ffmpeg_paths: self.runtime.block_ffmpeg_paths(), ..EscapeOptions::default() };
        let check = if trigger.kind == TriggerKind::McpPoll { check_tool_params } else { check_trigger_params };
        check(&trigger.params, params, opts, &param_matches).map_err(|why| format!("`{}`: {why}", trigger.id))?;
        let Some(filter) = filter else { return Ok(()) };
        filter.validate()?;
        match filter.fields().find(|field| !trigger.filters_on(field)) {
            None => Ok(()),
            Some(_) if trigger.filter_fields.is_empty() => Err(format!("`{}` takes no filter", trigger.id)),
            Some(field) => Err(format!("`{}` cannot be filtered on `{field}` (it can on {})", trigger.id, trigger.filter_fields.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", "))),
        }
    }

    /// What an `mcp_poll` trigger calls, for whoever runs it at `tier`: its
    /// parameters and filter held to what the manifest declares, and its
    /// arguments filled once with them, so what cannot be is said now rather
    /// than at its first poll. None for a trigger of another kind.
    pub fn trigger_tool(&self, trigger: &TriggerSpec, params: &BTreeMap<String, String>, filter: Option<&pill_proto::TriggerMatchFilter>, tier: pill_proto::CapabilityTier) -> Result<Option<pill_proto::integrations_exec::McpPollRun>, String> {
        if trigger.kind != TriggerKind::McpPoll {
            return Ok(None);
        }
        self.check_trigger_scope(trigger, params, filter)?;
        pill_proto::integrations_exec::fill_tool_args(&trigger.tool_args, trigger.cursor_start.as_deref().unwrap_or_default(), params, &trigger.params).map_err(|why| format!("`{}`: {why}", trigger.id))?;
        let tool_name = trigger.tool_name.clone().ok_or_else(|| format!("`{}` names no tool", trigger.id))?;
        let named_read_only = self.names_read_only(&tool_name);
        Ok(Some(pill_proto::integrations_exec::McpPollRun {
            tool_name,
            server_id: trigger.server_id.clone(),
            tool_args: trigger.tool_args.clone(),
            empty_text_match: trigger.empty_text_match.clone(),
            error_text_match: trigger.error_text_match.clone(),
            error_field: trigger.error_field.clone(),
            text_format: trigger.text_format.unwrap_or_default(),
            named_read_only,
            tier,
            profile: None,
        }))
    }

    /// The lists of tools that only read this manifest gives, one for each
    /// way in that has one (`remote_mcp_api_key.read_only_tools`).
    fn read_only_tool_lists(&self) -> Vec<&Vec<String>> {
        self.auth.ways().into_iter().filter_map(|way| way.remote_mcp_api_key).map(|key| &key.read_only_tools).filter(|tools| !tools.is_empty()).collect()
    }

    /// Whether the manifest's own word is that `tool` only reads: every such
    /// list there is names it, or `runtime.tier_tools.read_only` does (never
    /// beside one of them, [`IntegrationManifest::check_tier_tools`]). A
    /// higher level's list says nothing of it.
    fn names_read_only(&self, tool: &str) -> bool {
        let mut lists = self.read_only_tool_lists();
        lists.extend(self.runtime.tier_tools.as_ref().and_then(|levels| levels.read_only.as_ref()));
        !lists.is_empty() && lists.iter().all(|tools| tools.iter().any(|name| name == tool))
    }

    /// A trigger's `command_args` as a routine narrows it: its parameters
    /// held to what the manifest declares and filled, a word whose
    /// parameter is not set left out, `{cursor}` kept for the node to fill.
    /// A filter reads only the trigger's `filter_fields`. What comes back
    /// holds a caller's words, so it is held to every check a call is. The
    /// node checks the same again, on its own system.
    pub fn trigger_args(&self, trigger: &TriggerSpec, params: &BTreeMap<String, String>, filter: Option<&pill_proto::TriggerMatchFilter>) -> Result<Vec<String>, String> {
        use pill_proto::integrations_exec::{fill_trigger_args, CURSOR_PLACEHOLDER};
        self.check_trigger_scope(trigger, params, filter)?;
        fill_trigger_args(&trigger.command_args, CURSOR_PLACEHOLDER, params, &trigger.params, &trigger.json_args)
    }

    /// The variables secrets reach the program in, over every way in: each
    /// secret's `env`, each vault's `session_env` and each OAuth
    /// `token_env` with what its return hands over beside it
    /// (`return_params`).
    pub fn secret_envs(&self) -> BTreeSet<String> {
        self.auth
            .ways()
            .iter()
            .flat_map(|way| way.secrets.iter().map(|secret| secret.env.clone()).chain(way.vault.iter().map(|vault| vault.session_env.clone())).chain(way.oauth.into_iter().flat_map(IntegrationOauth::handed_envs)))
            .collect()
    }

    /// The variables of the secrets kept as a file (`kind: file`, a
    /// service account's JSON; a hub sign-in's credentials file,
    /// [`OauthTokenFormat::GoogleAuthorizedUserFile`]): the program is given
    /// a path to a `0600` file made for its run alone, never the bytes.
    pub fn file_secret_envs(&self) -> BTreeSet<String> {
        self.auth
            .ways()
            .iter()
            .flat_map(|way| {
                let signed_in = way.oauth.filter(|oauth| oauth.token_format == Some(OauthTokenFormat::GoogleAuthorizedUserFile)).and_then(|oauth| oauth.token_env.clone());
                way.secrets.iter().filter(|secret| secret.kind == SecretKind::File).map(|secret| secret.env.clone()).chain(signed_in)
            })
            .collect()
    }

    /// The secrets the hosting machine writes to a file under the profile's
    /// own `HOME`, by variable ([`OauthTokenFormat::home_file`]): kept out of
    /// the program's environment, and gone once the secret is.
    pub fn home_secret_files(&self) -> BTreeMap<String, String> {
        self.auth.ways().iter().filter_map(|way| way.oauth).filter_map(|oauth| Some((oauth.token_env.clone()?, oauth.token_format?.home_file()?.to_owned()))).collect()
    }

    /// The variables of the secrets a profile's secret config file holds
    /// (`profiles.secret_config_file`), over every way in: the hosting
    /// machine writes them into the run's file and keeps them out of the
    /// program's environment.
    pub fn secret_config_secret_envs(&self) -> BTreeSet<String> {
        let Some(config) = self.profiles.as_ref().and_then(|profiles| profiles.secret_config_file.as_ref()) else { return BTreeSet::new() };
        let names: BTreeSet<&str> = config
            .entries
            .values()
            .filter_map(|source| match source {
                SecretConfigSource::Secret(name) => Some(name.as_str()),
                SecretConfigSource::Field(_) => None,
            })
            .collect();
        self.auth.ways().iter().flat_map(|way| way.secrets.iter().filter(|secret| secret.kind == SecretKind::Text && names.contains(secret.name.as_str())).map(|secret| secret.env.clone())).collect()
    }

    /// The profile's secret config file as the hosting machine writes it,
    /// under the way in `provider` names: each secret by its variable
    /// alone (its value never leaves that machine), each field by the
    /// profile's own value (else its default, a chosen option's `set` or
    /// the way's preset), a field with no value left out. None where the
    /// manifest names no file. Fails closed: a way in that keeps none of
    /// its secrets, or a value that could split a line, is refused, never
    /// run without its file.
    pub fn render_secret_config_file(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<Option<pill_proto::integrations_exec::SecretConfigFileSpec>, String> {
        use pill_proto::integrations_exec::{SecretConfigFileSpec, SecretConfigValue};
        let Some(config) = self.profiles.as_ref().and_then(|profiles| profiles.secret_config_file.as_ref()) else { return Ok(None) };
        let way = self.way(provider)?;
        let values = self.profile_values(provider, fields)?;
        let mut entries = BTreeMap::new();
        for (key, source) in &config.entries {
            match source {
                SecretConfigSource::Secret(name) => {
                    let Some(secret) = way.secrets.iter().find(|secret| secret.name == *name && secret.kind == SecretKind::Text) else { continue };
                    entries.insert(key.clone(), SecretConfigValue::SecretEnv(secret.env.clone()));
                }
                SecretConfigSource::Field(name) => {
                    let value = values.get(name).map(|value| value.trim()).unwrap_or_default();
                    if value.is_empty() {
                        continue;
                    }
                    if value.contains('\0') || value.chars().any(pill_proto::breaks_line) {
                        return Err(format!("profiles.secret_config_file: {name} holds a control character"));
                    }
                    entries.insert(key.clone(), SecretConfigValue::Literal(value.to_owned()));
                }
            }
        }
        if !entries.values().any(|value| matches!(value, SecretConfigValue::SecretEnv(_))) {
            return Err(format!("profiles.secret_config_file: the way in {} keeps none of its secrets", way.at()));
        }
        Ok(Some(SecretConfigFileSpec { flag: config.flag.clone(), format: config.format, entries }))
    }

    /// The manifest's pinned config file as the hosting machine writes it
    /// (`profiles.pinned_config_file`): the same for every profile and way
    /// in. None where the manifest names no file.
    pub fn pinned_config_file(&self) -> Option<pill_proto::integrations_exec::PinnedConfigFileSpec> {
        let config = self.profiles.as_ref()?.pinned_config_file.as_ref()?;
        Some(pill_proto::integrations_exec::PinnedConfigFileSpec { flag: config.flag.clone(), extension: config.extension.clone(), content: config.content.clone() })
    }

    /// The variables non-secret inputs reach the program in, over every
    /// way in: each field's `env` and each port's.
    pub fn field_envs(&self) -> BTreeSet<String> {
        self.auth.ways().iter().flat_map(|way| way.fields.iter().flat_map(|field| field.env.iter().chain(field.port.iter().flat_map(|port| port.env.iter())).cloned())).collect()
    }

    /// The flags no caller may pass, at any level, that pill passes
    /// itself: the profile's own (`profiles.config_dir_flag`,
    /// `profiles.profile_flag`), so a second `--store personal` never
    /// re-points a run at another profile's folder or the member's own,
    /// and every flag `runtime.tier_runtime` pins at any level, so a caller
    /// never turns a level's switch back off (`--mode=write`). The exact
    /// declared name alone: a short alias (`-Q`), another spelling
    /// (`--configDir`, Go's `-store`) or an abbreviation a parser accepts
    /// still needs its own `runtime.blocked_flags` entry.
    /// Globally, whatever the subcommand.
    pub fn implicit_blocked_flags(&self) -> Vec<BlockedFlag> {
        let profiles = self.profile_spec();
        let mut flags: Vec<String> = Vec::new();
        let mut add = |word: &str| {
            let name = pinned_flag_name(word);
            if blocked_flag_token().is_match(name) && !flags.iter().any(|kept| same_flag(kept, name)) {
                flags.push(name.to_owned());
            }
        };
        for word in profiles.config_dir_flag.iter().chain(&profiles.profile_flag) {
            add(word);
        }
        if let Some(levels) = &self.runtime.tier_runtime {
            for tier in CapabilityTier::ALL {
                for word in levels.given(tier).map(|pins| pins.args.as_slice()).unwrap_or_default() {
                    add(word);
                }
            }
        }
        flags.into_iter().map(|flag| BlockedFlag { subcommand: None, flag, tier: None }).collect()
    }

    /// `runtime.blocked_flags` and [`Self::implicit_blocked_flags`] not
    /// already among them: every flag a caller is refused.
    pub fn caller_blocked_flags(&self) -> Vec<BlockedFlag> {
        let mut rules = self.runtime.blocked_flags.clone();
        for implicit in self.implicit_blocked_flags() {
            if !rules.iter().any(|rule| rule.subcommand.is_none() && rule.tier.is_none() && same_flag(&rule.flag, &implicit.flag)) {
                rules.push(implicit);
            }
        }
        rules
    }

    /// The variables profile isolation, secrets and inputs own, which no
    /// override may name: `config_dir_env`, `profile_env_var`,
    /// `profiles.session_scope_env`, [`Self::secret_envs`], [`Self::field_envs`],
    /// `profiles.extra_dir_envs`, `profiles.file_envs` and each
    /// `profiles.seed_files[].env`. (`HOME`, `XDG_*` and
    /// `GIT_CONFIG_GLOBAL` are refused for every override already.)
    pub fn reserved_envs(&self) -> BTreeSet<String> {
        let profiles = self.profile_spec();
        self.secret_envs()
            .into_iter()
            .chain(self.field_envs())
            .chain(profiles.config_dir_env)
            .chain(profiles.profile_env_var)
            .chain(profiles.session_scope_env)
            .chain(profiles.extra_dir_envs.into_keys())
            .chain(profiles.file_envs.into_keys())
            .chain(profiles.seed_files.into_iter().filter_map(|seed| seed.env))
            .collect()
    }

    /// Whether two or more of its ways in link a page of their own, where
    /// what they ask for is made (an input's `create_url`, a step's `url`):
    /// a built-in one then names no `setup_url`, as no one page is every
    /// way's.
    fn ways_link_their_setup(&self) -> bool {
        let links = |way: &&AuthProvider| {
            way.fields.iter().any(|field| field.create_url.is_some())
                || way.secrets.iter().any(|secret| secret.create_url.is_some())
                || way.setup_steps.iter().any(|step| step.url.is_some())
        };
        self.auth.providers.iter().filter(links).count() >= 2
    }

    /// Everything wrong with it, in words. `package_dir` is the package's
    /// folder, where the icon is looked for. `allow_built_in` is true only
    /// for the packages pill itself ships: anything else saying
    /// `built_in: true`, or wearing a tier other than `custom`, is refused.
    pub fn check(&self, package_dir: Option<&Path>, allow_built_in: bool) -> Result<(), Vec<String>> {
        let mut wrong = Vec::new();
        Header {
            spec: Some(self.spec),
            id: &self.id,
            name: &self.name,
            version: &self.version,
            kind: &self.kind,
            publisher: Some(&self.publisher),
            built_in: self.built_in,
            icon: self.icon.as_deref(),
            summary: self.summary.as_deref(),
            setup_url: self.setup_url.as_deref(),
            ways_link_setup: self.ways_link_their_setup(),
            setup_note: self.setup_note.as_deref(),
            setup_steps: &self.setup_steps,
            tips: &self.tips,
        }
        .check("integration", package_dir, allow_built_in, &mut wrong);
        if let Some(label) = &self.setup_label {
            check_hint_line("setup_label", label, SETUP_LABEL_MOST, &mut wrong);
            if self.setup_url.is_none() {
                wrong.push("setup_label names the page `setup_url` opens: give both or neither".into());
            }
        }
        if self.built_in && self.icon.as_deref().is_none_or(|icon| icon.trim().is_empty()) {
            wrong.push("a built-in integration names its icon (`icon`, an SVG file in the package)".into());
        }
        check_tags("tags", &self.tags, &mut wrong);
        self.check_catalog(&mut wrong);
        self.check_tier(allow_built_in, &mut wrong);
        if let Some(repo) = &self.upstream_repo {
            if let Err(why) = check_https("upstream_repo", repo) {
                wrong.push(why);
            }
        }
        if let Some(binary) = &self.binary_name {
            if !bare_program().is_match(binary) {
                wrong.push(format!("binary_name {binary:?} is not a bare program name"));
            } else if is_shell(binary) {
                wrong.push(format!("binary_name {binary:?} is a shell or launcher"));
            }
        }
        self.check_install(allow_built_in, &mut wrong);
        self.check_runtime(&mut wrong);
        if let Some(levels) = &self.runtime.tier_tools {
            self.check_tier_tools(levels, &mut wrong);
        }
        // A bundle sends one sign-in to every server it names, and the
        // owner's approval of a plugin of their own does not list each of
        // those hosts yet: only packages pill ships may name one.
        if !allow_built_in && !self.runtime.remote_mcp_servers.is_empty() {
            wrong.push(REMOTE_MCP_SERVERS_REFUSED.to_owned());
        }
        self.check_profiles(allow_built_in, &mut wrong);
        self.check_auth(&mut wrong);
        self.check_triggers(&mut wrong);
        // A trigger runs its program unattended on words a service sends
        // back (`{cursor}`): never a program that opens schemes and coders
        // itself (`#51068` N1).
        if self.runtime.block_coder_paths() && !self.triggers.is_empty() {
            wrong.push(TRIGGERS_WITH_CODER_PATHS.to_owned());
        }
        if self.runtime.block_ffmpeg_paths() && !self.runtime.block_coder_paths() {
            wrong.push(FFMPEG_PATHS_WITHOUT_CODER_PATHS.to_owned());
        }

        let hints = &self.agent_hints;
        if hints.summary_line.trim().is_empty() {
            wrong.push("agent_hints.summary_line is empty".into());
        } else if hints.summary_line.chars().count() > SUMMARY_LINE_MOST {
            wrong.push(format!("agent_hints.summary_line is longer than {SUMMARY_LINE_MOST} characters"));
        }
        if let Some(when) = &hints.recommend_when {
            if when.trim().is_empty() {
                wrong.push("agent_hints.recommend_when is empty: leave it out or say when to reach for it".into());
            } else if when.trim() != when || when.starts_with('\u{feff}') || when.ends_with('\u{feff}') {
                // `trim` misses a byte order mark; the schema and the audit
                // refuse it at either end too.
                wrong.push("agent_hints.recommend_when starts or ends with a space".into());
            } else if when.chars().count() > RECOMMEND_WHEN_MOST {
                wrong.push(format!("agent_hints.recommend_when is longer than {RECOMMEND_WHEN_MOST} characters"));
            } else if when.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
                // `is_control` is C0, DEL and C1; the line and paragraph
                // separators break a line too.
                wrong.push("agent_hints.recommend_when is one line: no newlines or control characters".into());
            }
        }
        check_tags("agent_hints.capability_tags", &hints.capability_tags, &mut wrong);
        check_exclude_terms(&hints.exclude_terms, &mut wrong);
        if let Some(node) = &hints.agent_managed_node {
            check_agent_managed_node(node, &mut wrong);
        }
        for (field, items) in [("agent_hints.quick_examples", &hints.quick_examples), ("agent_hints.safety_notes", &hints.safety_notes)] {
            if items.iter().any(|item| item.trim().is_empty()) {
                wrong.push(format!("{field} has an empty entry"));
            }
        }
        // Each safety note is one bullet line of an MCP server's
        // `initialize` instructions (itm_01MABXYEQEFM9C7ABS5ZA7N9M2 M2):
        // one line with no space or byte order mark at either end, as
        // `recommend_when` is. Held for a manifest as written (a built-in, a
        // plugin being added); the hub reads a custom plugin it kept before
        // this with its notes made one line first (`custom_plugins`'
        // `Leniency::Kept`), and the hub and a node make every note one line
        // again as they add it to a server's opening
        // (`pill_proto::mcp_safety_note_line`).
        let edged = |note: &String| note.trim() != note || note.starts_with('\u{feff}') || note.ends_with('\u{feff}');
        if hints.safety_notes.iter().any(|note| !note.trim().is_empty() && edged(note)) {
            wrong.push("agent_hints.safety_notes entries start or end with a space".into());
        }
        if hints.safety_notes.iter().any(|note| note.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))) {
            wrong.push("agent_hints.safety_notes entries are one line each: no newlines or control characters".into());
        }
        check_hosts(&self.permissions.network, &mut wrong);
        // A range of addresses is reached with no name checked and no TLS
        // asked for: only an audited built-in Pill ships may name one.
        if !self.permissions.network_cidrs.is_empty() && !(allow_built_in && self.built_in && self.tier != IntegrationTier::Custom) {
            wrong.push(NETWORK_CIDRS_BUILT_IN_ONLY.into());
        }
        // What a tool finds where it starts may steer it: only one Pill has
        // audited starts among a thread's own files.
        if self.runtime.run_folder.is_some() && !(allow_built_in && self.built_in && self.tier != IntegrationTier::Custom) {
            wrong.push(RUN_FOLDER_BUILT_IN_ONLY.into());
        }
        if self.runtime.remote_browser {
            self.check_remote_browser(allow_built_in, &mut wrong);
        }
        check_cidrs(&self.permissions.network_cidrs, &mut wrong);
        unique("permissions.os_permissions", &self.permissions.os_permissions, &mut wrong);
        self.check_unix_sockets(&mut wrong);
        check_public_webhook(self.permissions.public_webhook, &mut wrong);
        if let Some(retention) = &self.retention {
            check_retention(retention, &mut wrong);
            self.check_retention_cli(&mut wrong);
        }
        self.check_adapters(&mut wrong);
        done(wrong)
    }

    /// A retention-bound `cli`: its data reaches a thread only through
    /// `integration_exec`, where the hub taints the thread and purges what
    /// it kept. Refused where the bare program on its machine could reach
    /// the same account from a shell, past that: a way in that signs in
    /// with what the host already holds (`local_permission`, `none`), a
    /// profile kept only by a flag naming it in the tool's own shared
    /// configuration (`profile_flag`), one folder every profile on a
    /// machine shares (`config_dir_scope` `per_machine`), or a
    /// `local_host_only` program reaching a privileged local socket
    /// (`requires_socket_gate`). Every other isolation keeps a profile's
    /// sign-in in a folder, keychain namespace or token set the node points
    /// it at for a run alone.
    fn check_retention_cli(&self, wrong: &mut Vec<String>) {
        if self.runtime.mode != RuntimeMode::Cli {
            return;
        }
        for way in self.auth.ways() {
            if matches!(way.flow, AuthFlow::LocalPermission | AuthFlow::None) {
                let named = way.provider.map(|id| format!("auth.providers {id:?}")).unwrap_or_else(|| "auth".to_owned());
                wrong.push(format!(
                    "retention with runtime.mode cli: {named} signs in with the host's own access ({}), which a shell reaches without integration_exec: give each profile a sign-in of its own",
                    way.flow.as_str()
                ));
            }
        }
        let (isolation, scope) = self.profiles.as_ref().map(|spec| (spec.isolation, spec.config_dir_scope)).unwrap_or_default();
        if isolation == ProfileIsolationStrategy::ProfileFlag {
            wrong.push("retention with runtime.mode cli: profiles.isolation profile_flag keeps a profile in the tool's own shared configuration, which a shell reaches without integration_exec: use xdg_env, config_dir_flag, keychain_namespace or oauth_token_set".into());
        }
        if scope == ConfigDirScope::PerMachine {
            wrong.push("retention with runtime.mode cli: profiles.config_dir_scope per_machine shares one folder a shell reaches without integration_exec: keep each profile's own".into());
        }
        if self.runtime.execution_locality == ExecutionLocality::LocalHostOnly && self.runtime.requires_socket_gate == Some(true) {
            wrong.push("retention with runtime.mode cli: execution_locality local_host_only with requires_socket_gate reaches the host's own socket, which a shell reaches without integration_exec".into());
        }
    }

    fn check_tier(&self, allow_built_in: bool, wrong: &mut Vec<String>) {
        if !allow_built_in && self.tier != IntegrationTier::Custom {
            wrong.push(format!("tier {} is a badge only packages Pill ships may wear: use \"custom\"", serde_json::to_value(self.tier).unwrap_or_default()));
        }
        let license = self.license.trim();
        if license.is_empty() {
            wrong.push("license is empty: give its SPDX identifier".into());
        } else if !spdx().is_match(license) {
            wrong.push(format!("license {:?} is not an SPDX expression", self.license));
        }
        let mode = self.runtime.mode;
        match self.tier {
            IntegrationTier::OpenSourceCli if mode != RuntimeMode::Cli => wrong.push("tier open_source_cli needs runtime.mode cli".into()),
            IntegrationTier::OpenSourceMcp if mode != RuntimeMode::StdioMcp => wrong.push("tier open_source_mcp needs runtime.mode stdio_mcp".into()),
            IntegrationTier::OfficialRemoteMcp if mode != RuntimeMode::RemoteMcp => wrong.push("tier official_remote_mcp needs runtime.mode remote_mcp".into()),
            _ => {}
        }
        if matches!(self.tier, IntegrationTier::OpenSourceCli | IntegrationTier::OpenSourceMcp) && license.contains("LicenseRef-Proprietary") {
            wrong.push("an open-source tier cannot carry a proprietary license".into());
        }
    }

    fn check_install(&self, allow_built_in: bool, wrong: &mut Vec<String>) {
        let remote = self.runtime.mode == RuntimeMode::RemoteMcp;
        match &self.install {
            None if !remote => wrong.push("install is missing: only a remote_mcp integration has nothing to install".into()),
            None => {}
            Some(install) => {
                for why in crate::installer::check_install_spec(install) {
                    wrong.push(format!("install: {why}"));
                }
                // npm's install scripts and uv's source builds run the
                // package's own code at install time, before any profile or
                // gate exists: only for audited packages pill ships, never a
                // custom or untrusted manifest. (cargo's `build.rs` and a
                // Homebrew formula run code too; this switch is npm's and
                // uv's alone.)
                if install.allow_scripts && !(allow_built_in && self.tier != IntegrationTier::Custom) {
                    wrong.push("install.allow_scripts is only for audited built-in packages Pill ships: an untrusted or custom manifest installs with scripts off".into());
                }
                // A git source builds from a commit of the upstream's own
                // repository: the same audited-built-in gate, said on its own
                // so it holds even were allow_scripts ever split from it.
                if (install.git_url.is_some() || install.git_rev.is_some()) && !(allow_built_in && self.tier != IntegrationTier::Custom) {
                    wrong.push("install.git_url and install.git_rev are only for audited packages Pill ships: a custom manifest installs from PyPI".into());
                }
                // A release's own caps, past a machine's bomb bounds (up to
                // RELEASE_DOWNLOAD_CEILING / RELEASE_UNPACK_CEILING): only an
                // audited built-in Pill ships, never a custom manifest.
                if install.overrides_release_caps() && !(allow_built_in && self.built_in && self.tier != IntegrationTier::Custom) {
                    wrong.push(crate::installer::RELEASE_CAPS_BUILT_IN_ONLY.into());
                }
                // Packages installed beside the package, past what it
                // declares: only an audited built-in Pill ships, never a
                // custom manifest.
                if install.installs_with() && !(allow_built_in && self.built_in && self.tier != IntegrationTier::Custom) {
                    wrong.push(crate::installer::UV_WITH_BUILT_IN_ONLY.into());
                }
                if remote && install.strategy != InstallStrategy::RemoteMcp {
                    wrong.push("runtime.mode remote_mcp installs nothing: use install.strategy remote_mcp or leave install out".into());
                }
                if !remote && install.strategy == InstallStrategy::RemoteMcp {
                    wrong.push("install.strategy remote_mcp needs runtime.mode remote_mcp".into());
                }
            }
        }
    }

    /// `runtime.blocked_flag_value_suffixes`: a `cli`'s alone; each flag one
    /// long name or short letter, each suffix and delimiter a short word
    /// without whitespace, each delimiter once per entry, and no flag and
    /// suffix twice (a long flag and a suffix any ASCII case, a short flag
    /// in its case).
    fn check_blocked_flag_value_suffixes(&self, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        if runtime.blocked_flag_value_suffixes.is_empty() {
            return;
        }
        if runtime.mode != RuntimeMode::Cli {
            wrong.push("runtime.blocked_flag_value_suffixes is for runtime.mode cli alone: its caller's words are read per call".into());
        }
        let mut seen = BTreeSet::new();
        for (i, entry) in runtime.blocked_flag_value_suffixes.iter().enumerate() {
            if !non_path_flag_token().is_match(&entry.flag) || !pill_proto::integrations_exec::non_path_flag_ok(&entry.flag) {
                wrong.push(format!("runtime.blocked_flag_value_suffixes[{i}].flag {:?} is not one flag: -- then a whole name, or - then one letter or digit (--to, -t), with no = or whitespace", entry.flag));
            }
            if entry.suffix.is_empty() || entry.suffix.chars().count() > BLOCKED_FLAG_VALUE_SUFFIX_MAX || entry.suffix.chars().any(char::is_whitespace) {
                wrong.push(format!("runtime.blocked_flag_value_suffixes[{i}].suffix {:?} is not one suffix: 1 to {BLOCKED_FLAG_VALUE_SUFFIX_MAX} characters, no whitespace", entry.suffix));
            }
            let mut delimiters = BTreeSet::new();
            for (j, delimiter) in entry.strip_after.iter().enumerate() {
                if delimiter.is_empty() || delimiter.chars().count() > BLOCKED_FLAG_VALUE_STRIP_AFTER_MAX || delimiter.chars().any(char::is_whitespace) {
                    wrong.push(format!("runtime.blocked_flag_value_suffixes[{i}].strip_after[{j}] {delimiter:?} is not one delimiter: 1 to {BLOCKED_FLAG_VALUE_STRIP_AFTER_MAX} characters, no whitespace"));
                }
                if !delimiters.insert(delimiter.as_str()) {
                    wrong.push(format!("runtime.blocked_flag_value_suffixes[{i}].strip_after lists {delimiter:?} twice"));
                }
            }
            let flag = if entry.flag.starts_with("--") { entry.flag.to_ascii_lowercase() } else { entry.flag.clone() };
            if !seen.insert((flag, entry.suffix.to_ascii_lowercase())) {
                wrong.push(format!("runtime.blocked_flag_value_suffixes[{i}] repeats flag {:?} with suffix {:?}", entry.flag, entry.suffix));
            }
        }
    }

    /// A rule's `subcommand` (`at`: `runtime.blocked_flags[0]`): left out, or
    /// one or more plain words.
    fn check_rule_subcommand(at: &str, subcommand: Option<&[String]>, wrong: &mut Vec<String>) {
        match subcommand {
            Some([]) => wrong.push(format!("{at}.subcommand is empty; omit it for a global block")),
            Some(prefix) => {
                for token in prefix {
                    if !is_subcommand_word(token) {
                        wrong.push(format!("{at}.subcommand token {token:?} is not one subcommand word (flags are skipped when matching)"));
                    }
                }
            }
            None => {}
        }
    }

    /// A rule's own `tier`: below a level that may pass it. One that would
    /// hold at every level the integration offers says so by leaving `tier`
    /// out (`omit`: how).
    fn check_rule_tier(&self, at: &str, tier: Option<CapabilityTier>, omit: &str, wrong: &mut Vec<String>) {
        let offered = &self.runtime.capability_tiers;
        match tier {
            None => {}
            Some(CapabilityTier::Admin) => wrong.push(format!("{at}.tier is admin: {omit} to block at every level")),
            Some(tier) if !offered.is_empty() && !offered.contains(&tier) => {
                wrong.push(format!("{at}.tier {} is not a level runtime.capability_tiers offers", tier.as_str()));
            }
            Some(tier) if !offered.is_empty() && !offered.iter().any(|offered| *offered > tier) => {
                wrong.push(format!("{at}.tier {}: no higher level is offered, so it holds at every level; {omit} to block at every level", tier.as_str()));
            }
            Some(_) => {}
        }
    }

    /// A value rule's `flag` and `abbrev_from`: one long name or short
    /// letter, and an abbreviation of a long one that is shorter than it.
    fn check_value_flag(at: &str, flag: &str, abbrev_from: Option<&str>, wrong: &mut Vec<String>) {
        if !non_path_flag_token().is_match(flag) || !pill_proto::integrations_exec::non_path_flag_ok(flag) {
            wrong.push(format!("{at}.flag {flag:?} is not one flag: -- then a whole name, or - then one letter or digit (--id, -n), with no = or whitespace"));
        }
        if let Some(shortest) = abbrev_from {
            let begins = flag.starts_with("--") && shortest.len() > 2 && shortest.len() < flag.len() && flag.as_bytes()[..shortest.len()].eq_ignore_ascii_case(shortest.as_bytes());
            if !begins {
                wrong.push(format!("{at}.abbrev_from {shortest:?} is not the start of a longer flag {flag:?}: give the shortest spelling the program takes for it (--vault for --vault-name)"));
            }
        }
    }

    /// `runtime.blocked_flag_value_substrings` and `runtime.flag_value_hosts`:
    /// a `cli`'s alone, no two entries for one flag under one subcommand at
    /// one level.
    fn check_flag_value_rules(&self, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        for (field, present) in [("blocked_flag_value_substrings", !runtime.blocked_flag_value_substrings.is_empty()), ("flag_value_hosts", !runtime.flag_value_hosts.is_empty())] {
            if present && runtime.mode != RuntimeMode::Cli {
                wrong.push(format!("runtime.{field} is for runtime.mode cli alone: its caller's words are read per call"));
            }
        }
        // A long flag and a subcommand are read in any ASCII case.
        let key = |subcommand: &Option<Vec<String>>, flag: Option<&str>, tier: Option<CapabilityTier>| {
            let flag = flag.map(|flag| if flag.starts_with("--") { flag.to_ascii_lowercase() } else { flag.to_owned() });
            (subcommand.as_ref().map(|words| words.iter().map(|word| word.to_ascii_lowercase()).collect::<Vec<_>>()), flag, tier)
        };
        let mut seen = BTreeSet::new();
        for (i, entry) in runtime.blocked_flag_value_substrings.iter().enumerate() {
            let at = format!("runtime.blocked_flag_value_substrings[{i}]");
            Self::check_rule_subcommand(&at, entry.subcommand.as_deref(), wrong);
            self.check_rule_tier(&at, entry.tier, "omit tier", wrong);
            match &entry.flag {
                Some(flag) => Self::check_value_flag(&at, flag, entry.abbrev_from.as_deref(), wrong),
                None => {
                    if entry.subcommand.is_none() {
                        wrong.push(format!("{at} names no flag and no subcommand: for every word of every call use runtime.blocked_arg_substrings"));
                    }
                    if entry.abbrev_from.is_some() {
                        wrong.push(format!("{at}.abbrev_from needs a flag"));
                    }
                }
            }
            if entry.substrings.is_empty() || entry.substrings.len() > BLOCKED_FLAG_VALUE_SUBSTRINGS_MOST {
                wrong.push(format!("{at}.substrings names {}: 1 to {BLOCKED_FLAG_VALUE_SUBSTRINGS_MOST}", entry.substrings.len()));
            }
            for (j, sub) in entry.substrings.iter().enumerate() {
                if sub.is_empty() || sub.chars().count() > BLOCKED_ARG_SUBSTRING_MAX || sub.chars().any(char::is_whitespace) {
                    wrong.push(format!("{at}.substrings[{j}] {sub:?} is not one substring: 1 to {BLOCKED_ARG_SUBSTRING_MAX} characters, no whitespace"));
                }
            }
            unique(&format!("{at}.substrings"), &entry.substrings, wrong);
            if !seen.insert(key(&entry.subcommand, entry.flag.as_deref(), entry.tier)) {
                wrong.push(format!("{at} repeats an entry's subcommand, flag and tier: name its substrings together"));
            }
        }
        let mut seen = BTreeSet::new();
        for (i, entry) in runtime.flag_value_hosts.iter().enumerate() {
            let at = format!("runtime.flag_value_hosts[{i}]");
            Self::check_rule_subcommand(&at, entry.subcommand.as_deref(), wrong);
            self.check_rule_tier(&at, entry.tier, "omit tier", wrong);
            Self::check_value_flag(&at, &entry.flag, entry.abbrev_from.as_deref(), wrong);
            if entry.hosts.is_empty() || entry.hosts.len() > FLAG_VALUE_HOSTS_MOST {
                wrong.push(format!("{at}.hosts names {}: 1 to {FLAG_VALUE_HOSTS_MOST}", entry.hosts.len()));
            }
            for (j, host) in entry.hosts.iter().enumerate() {
                if pill_proto::integrations_exec::network_host_check(host).as_ref() != Ok(host) {
                    wrong.push(format!("{at}.hosts[{j}] {host:?} is not a host name in lower case, or *. and a domain (no scheme, port, path or bare wildcard)"));
                }
            }
            unique(&format!("{at}.hosts"), &entry.hosts, wrong);
            if !seen.insert(key(&entry.subcommand, Some(&entry.flag), entry.tier)) {
                wrong.push(format!("{at} repeats an entry's subcommand, flag and tier: name its hosts together"));
            }
        }
    }

    /// `runtime.tier_blocked_arg_prefixes`: a `cli`'s alone, each a
    /// `blocked_arg_prefixes` entry that names its level, once, and not one that holds at every
    /// level already.
    fn check_tier_blocked_arg_prefixes(&self, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        if !runtime.tier_blocked_arg_prefixes.is_empty() && runtime.mode != RuntimeMode::Cli {
            wrong.push("runtime.tier_blocked_arg_prefixes is for runtime.mode cli alone: its caller's words are read per call, at the caller's level".into());
        }
        for (i, entry) in runtime.tier_blocked_arg_prefixes.iter().enumerate() {
            let at = format!("runtime.tier_blocked_arg_prefixes[{i}]");
            if !is_subcommand_word(&entry.prefix) || entry.prefix.chars().count() > BLOCKED_ARG_PREFIX_MAX {
                wrong.push(format!("{at}.prefix {:?} is not one value prefix: 1 to {BLOCKED_ARG_PREFIX_MAX} characters, no whitespace, never starting with - (block a flag with blocked_flags)", entry.prefix));
            }
            self.check_rule_tier(&at, Some(entry.tier), "use runtime.blocked_arg_prefixes", wrong);
            let same = |other: &str| other.eq_ignore_ascii_case(&entry.prefix);
            if runtime.blocked_arg_prefixes.iter().any(|every| same(every)) || runtime.tier_blocked_arg_prefixes[..i].iter().any(|earlier| same(&earlier.prefix)) {
                wrong.push(format!("{at} repeats the prefix {:?}", entry.prefix));
            }
        }
    }

    fn check_runtime(&self, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        let hub_direct = runtime.execution_locality == ExecutionLocality::HubDirect;
        match runtime.mode {
            RuntimeMode::RemoteMcp => {
                match (&runtime.remote_mcp_url, runtime.remote_mcp_servers.is_empty()) {
                    (Some(_), false) => wrong.push("runtime.remote_mcp_url and runtime.remote_mcp_servers are one or the other: name one server, or the bundle behind one sign-in".into()),
                    (Some(url), true) => self.check_remote_mcp_address("runtime.remote_mcp_url", url, false, wrong),
                    (None, false) => self.check_remote_mcp_servers(wrong),
                    (None, true) => wrong.push("runtime.mode remote_mcp needs runtime.remote_mcp_url (https://) or runtime.remote_mcp_servers".into()),
                }
                if let Err(why) = check_remote_mcp_headers(&runtime.remote_mcp_headers) {
                    wrong.push(why);
                }
                if !hub_direct {
                    wrong.push("runtime.mode remote_mcp runs hub_direct: set execution_locality hub_direct".into());
                }
                for (field, present) in [
                    ("command", runtime.command.is_some()),
                    ("args", !runtime.args.is_empty()),
                    ("blocked_subcommands", !runtime.blocked_subcommands.is_empty()),
                    ("blocked_flags", !runtime.blocked_flags.is_empty()),
                    ("blocked_arg_prefixes", !runtime.blocked_arg_prefixes.is_empty()),
                    ("blocked_arg_substrings", !runtime.blocked_arg_substrings.is_empty()),
                    ("blocked_unquoted_names", !runtime.blocked_unquoted_names.is_empty()),
                    ("tier_blocked_arg_prefixes", !runtime.tier_blocked_arg_prefixes.is_empty()),
                    ("blocked_flag_value_suffixes", !runtime.blocked_flag_value_suffixes.is_empty()),
                    ("blocked_flag_value_substrings", !runtime.blocked_flag_value_substrings.is_empty()),
                    ("flag_value_hosts", !runtime.flag_value_hosts.is_empty()),
                    ("env_overrides", !runtime.env_overrides.is_empty()),
                    ("requires_socket_gate", runtime.requires_socket_gate.is_some()),
                    ("block_dotted_flags", runtime.block_dotted_flags.is_some()),
                    ("normalize_blocked_flags", runtime.normalize_blocked_flags.is_some()),
                    ("argparse_clusters", runtime.argparse_clusters.is_some()),
                    ("block_bare_env_vars", runtime.block_bare_env_vars.is_some()),
                    ("block_coder_paths", runtime.block_coder_paths.is_some()),
                    ("block_ffmpeg_paths", runtime.block_ffmpeg_paths.is_some()),
                    ("output_redaction", runtime.output_redaction.is_some()),
                    ("run_folder", runtime.run_folder.is_some()),
                    ("remote_browser", runtime.remote_browser),
                ] {
                    if present {
                        wrong.push(format!("runtime.{field} is for a local program: a remote_mcp integration runs none"));
                    }
                }
                if !self.auth.flows().iter().all(|flow| matches!(flow, AuthFlow::RemoteMcpOauth | AuthFlow::ApiKeyGuided | AuthFlow::None)) {
                    wrong.push("a remote_mcp integration signs in with remote_mcp_oauth, api_key_guided or none".into());
                }
                // A key goes to one server: a bundle's one sign-in is OAuth's.
                if self.auth.uses(AuthFlow::ApiKeyGuided) && !runtime.remote_mcp_servers.is_empty() {
                    wrong.push("an api_key_guided remote_mcp integration names one server in runtime.remote_mcp_url: a key is never sent to a bundle".into());
                }
                // The member's own server: one, every way in a key that says
                // so, its address naming the field it is typed in.
                if self.custom_host() {
                    const HERE: &str = "auth.remote_mcp_api_key.allow_custom_host";
                    if runtime.remote_mcp_url.is_none() || !runtime.remote_mcp_servers.is_empty() {
                        wrong.push(format!("{HERE} is for one server in runtime.remote_mcp_url, never a bundle"));
                    }
                    for way in self.auth.ways() {
                        if way.flow != AuthFlow::ApiKeyGuided || !way.remote_mcp_api_key.is_some_and(|spec| spec.allow_custom_host) {
                            wrong.push(format!("{HERE}: {} does not send a key with allow_custom_host, and every way in to the member's own server does", way.at()));
                        }
                        let names_server = runtime.remote_mcp_url.as_deref().is_some_and(|url| placeholders(url).iter().any(|(input, part)| part.is_none() && way.fields.iter().any(|field| &field.name == input && matches!(field.field_type, FieldType::Url | FieldType::Host))));
                        if !names_server {
                            wrong.push(format!("{HERE}: runtime.remote_mcp_url names no url or host field of {}: give the member's server as https://{{field}}", way.at()));
                        }
                    }
                }
            }
            RuntimeMode::Cli | RuntimeMode::StdioMcp => {
                match &runtime.command {
                    Some(command) => check_program("runtime.command", command, wrong),
                    None => wrong.push("runtime.command is missing: name the integration's program".into()),
                }
                let command = runtime.command();
                if is_interpreter(command) && !pins_script(command, &runtime.args) {
                    wrong.push(format!("runtime.command {command:?} is an interpreter: runtime.args must start with its script in the package (./main.js), -m <module> for Python (never a standard-library code runner such as pdb or timeit), or -jar ./<name>.jar for Java (no JVM flag before it), so callers never pass it code"));
                }
                // A built-in has no package: its JAR is the one its release
                // installs, linked by `binary_name` and found by the node by
                // that bare name in Pill's installs. Anything else
                // validates and then is never installed.
                if is_interpreter(command) && pins_script(command, &runtime.args) && runtime.args.first().is_some_and(|first| first == "-jar") && (self.built_in || self.tier != IntegrationTier::Custom) {
                    let jar = runtime.args[1].as_str();
                    let name = jar.strip_prefix("./").unwrap_or(jar);
                    if name.contains('/') {
                        wrong.push(format!("runtime.args pins {jar:?}: a built-in runs the JAR its release installs, a bare ./<name>.jar"));
                    } else if self.binary_name.as_deref() != Some(name) {
                        wrong.push(format!("binary_name must be {name:?}, the JAR runtime.args pins: a built-in's install links its JAR by that name"));
                    }
                    if !self.install.as_ref().is_some_and(|install| install.strategy == InstallStrategy::GithubRelease) {
                        wrong.push("a built-in that runs java -jar installs its JAR with install.strategy github_release".into());
                    }
                }
                if runtime.remote_mcp_url.is_some() {
                    wrong.push("runtime.remote_mcp_url is only for runtime.mode remote_mcp".into());
                }
                if !runtime.remote_mcp_servers.is_empty() {
                    wrong.push("runtime.remote_mcp_servers is only for runtime.mode remote_mcp".into());
                }
                if !runtime.remote_mcp_headers.is_empty() {
                    wrong.push("runtime.remote_mcp_headers is only for runtime.mode remote_mcp".into());
                }
                if hub_direct {
                    wrong.push("execution_locality hub_direct is only for runtime.mode remote_mcp".into());
                }
            }
        }
        check_argv("runtime.args", &runtime.args, wrong);
        let reserved = self.reserved_envs();
        for (name, value) in &runtime.env_overrides {
            if let Err(why) = check_env_override(name, value) {
                wrong.push(why);
            } else if reserved.contains(name) {
                wrong.push(format!("runtime.env_overrides {name} is a profile or secret variable: an override never moves a profile's folders or replaces a secret"));
            }
        }
        for (i, prefix) in runtime.blocked_subcommands.iter().enumerate() {
            if prefix.is_empty() {
                wrong.push(format!("runtime.blocked_subcommands[{i}] is empty: it would block everything"));
            }
            for token in prefix {
                if !is_subcommand_word(token) {
                    wrong.push(format!("runtime.blocked_subcommands[{i}] token {token:?} is not one subcommand word (flags are skipped when matching)"));
                }
            }
        }
        // Read-only standard input: a CLI's own word, at a level it offers.
        if let Some(allowed) = runtime.allow_read_only_stdin {
            if runtime.mode != RuntimeMode::Cli {
                wrong.push("runtime.allow_read_only_stdin is for runtime.mode cli alone: an MCP server is never given a call's stdin".into());
            } else if allowed && !runtime.capability_tiers.is_empty() && !runtime.capability_tiers.contains(&CapabilityTier::ReadOnly) {
                wrong.push("runtime.allow_read_only_stdin lets a read_only call pipe stdin, and runtime.capability_tiers does not offer read_only: leave it out".into());
            }
        }
        // Refused for a remote server above, with its other program fields.
        if runtime.run_folder.is_some() && runtime.mode == RuntimeMode::StdioMcp {
            wrong.push("runtime.run_folder is for runtime.mode cli alone: an MCP server is no thread's own, and starts in no thread's folder".into());
        }
        // Files given to a run: a CLI's own word, at a level above read-only,
        // and what is blocked of them only where some are taken.
        if let Some(allowed) = runtime.allow_input_files {
            if runtime.mode != RuntimeMode::Cli {
                wrong.push("runtime.allow_input_files is for runtime.mode cli alone: an MCP server is never given a call's files".into());
            } else if allowed && !runtime.capability_tiers.is_empty() && runtime.capability_tiers.iter().all(|tier| *tier == CapabilityTier::ReadOnly) {
                wrong.push("runtime.allow_input_files gives no read_only call any file, and runtime.capability_tiers offers nothing else: leave it out".into());
            }
            if allowed && runtime.run_folder.is_some() {
                wrong.push("runtime.allow_input_files is never with runtime.run_folder: a run given files starts in the folder they are put in, never a thread's or a profile's".into());
            }
        }
        if !runtime.blocked_input_files.is_empty() {
            if !runtime.allow_input_files() {
                wrong.push("runtime.blocked_input_files is only with runtime.allow_input_files true: without it no call gives its run any file".into());
            }
            if runtime.blocked_input_files.len() > pill_proto::integrations_exec::BLOCKED_INPUT_FILES_MOST {
                wrong.push(format!("runtime.blocked_input_files names {} files: at most {}", runtime.blocked_input_files.len(), pill_proto::integrations_exec::BLOCKED_INPUT_FILES_MOST));
            }
            for (i, entry) in runtime.blocked_input_files.iter().enumerate() {
                if let Err(why) = pill_proto::integrations_exec::blocked_input_file_check(entry) {
                    wrong.push(format!("runtime.blocked_input_files[{i}]: {why}"));
                }
            }
            unique("runtime.blocked_input_files", &runtime.blocked_input_files, wrong);
        }
        // No standard input at any level: a CLI's own word, never with the
        // read-only opt-in it would contradict.
        if let Some(denied) = runtime.deny_stdin {
            if runtime.mode != RuntimeMode::Cli {
                wrong.push("runtime.deny_stdin is for runtime.mode cli alone: an MCP server is never given a call's stdin".into());
            } else if denied && runtime.allow_read_only_stdin == Some(true) {
                wrong.push("runtime.deny_stdin refuses stdin at every level, and runtime.allow_read_only_stdin lets a read_only call pipe it: name one".into());
            }
        }
        if !runtime.exec_helpers.is_empty() {
            if runtime.mode != RuntimeMode::Cli {
                wrong.push("runtime.exec_helpers is for runtime.mode cli alone: a helper program a CLI runs as a child when called from elsewhere".into());
            }
            if runtime.exec_helpers.len() > pill_proto::integrations_exec::EXEC_HELPERS_MOST {
                wrong.push(format!("runtime.exec_helpers names {} programs: at most {}", runtime.exec_helpers.len(), pill_proto::integrations_exec::EXEC_HELPERS_MOST));
            }
            for (i, helper) in runtime.exec_helpers.iter().enumerate() {
                if let Err(why) = pill_proto::integrations_exec::exec_helper_check(helper) {
                    wrong.push(format!("runtime.exec_helpers[{i}]: {why}"));
                } else if runtime.exec_helpers[..i].iter().any(|earlier| earlier.eq_ignore_ascii_case(helper)) {
                    wrong.push(format!("runtime.exec_helpers[{i}] {helper:?} is named twice"));
                } else if helper != SECRET_ENV_HELPER_BIN && pill_proto::integrations_exec::is_secret_env_helper_name(helper) {
                    wrong.push(format!("runtime.exec_helpers[{i}] {helper:?} is Pill's own program: write it {SECRET_ENV_HELPER_BIN:?}"));
                }
            }
        }
        self.check_egress_ports(wrong);
        self.check_working_folder_envs(&reserved, wrong);
        for (i, entry) in runtime.blocked_flags.iter().enumerate() {
            if !blocked_flag_token().is_match(&entry.flag) {
                wrong.push(format!("runtime.blocked_flags[{i}].flag {:?} is not one flag: - or -- then a name, with no = or whitespace (-L, -rc, --webhook)", entry.flag));
            }
            let at = format!("runtime.blocked_flags[{i}]");
            Self::check_rule_subcommand(&at, entry.subcommand.as_deref(), wrong);
            self.check_rule_tier(&at, entry.tier, "omit tier", wrong);
        }
        if runtime.mode == RuntimeMode::StdioMcp && runtime.output_redaction.is_some() {
            wrong.push("runtime.output_redaction is for a program run per call: a stdio_mcp server's tool calls are not scrubbed by it".into());
        }
        if let Some(redaction) = &runtime.output_redaction {
            if let Err(why) = pill_proto::integrations_exec::output_redaction_check(&redaction.rule()) {
                wrong.push(format!("runtime.output_redaction: {why}"));
            }
            for pattern in &redaction.patterns {
                if let Err(why) = redaction_pattern(pattern) {
                    wrong.push(format!("runtime.{why}"));
                }
            }
        }
        for (i, prefix) in runtime.blocked_arg_prefixes.iter().enumerate() {
            if !is_subcommand_word(prefix) || prefix.chars().count() > BLOCKED_ARG_PREFIX_MAX {
                wrong.push(format!("runtime.blocked_arg_prefixes[{i}] {prefix:?} is not one value prefix: 1 to {BLOCKED_ARG_PREFIX_MAX} characters, no whitespace, never starting with - (block a flag with blocked_flags)"));
            }
        }
        unique("runtime.blocked_arg_prefixes", &runtime.blocked_arg_prefixes, wrong);
        if runtime.mode == RuntimeMode::StdioMcp && !runtime.blocked_arg_substrings.is_empty() {
            wrong.push("runtime.blocked_arg_substrings is for a cli: its caller's words are read per call".into());
        }
        for (i, sub) in runtime.blocked_arg_substrings.iter().enumerate() {
            if sub.is_empty() || sub.chars().count() > BLOCKED_ARG_SUBSTRING_MAX || sub.chars().any(char::is_whitespace) {
                wrong.push(format!("runtime.blocked_arg_substrings[{i}] {sub:?} is not one substring: 1 to {BLOCKED_ARG_SUBSTRING_MAX} characters, no whitespace"));
            }
        }
        unique("runtime.blocked_arg_substrings", &runtime.blocked_arg_substrings, wrong);
        if runtime.mode == RuntimeMode::StdioMcp && !runtime.blocked_unquoted_names.is_empty() {
            wrong.push("runtime.blocked_unquoted_names is for a cli: its caller's words are read per call".into());
        }
        for (i, name) in runtime.blocked_unquoted_names.iter().enumerate() {
            let quoting = |c: char| c.is_whitespace() || matches!(c, '\\' | '\'' | '"');
            if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || name.chars().count() > BLOCKED_UNQUOTED_NAME_MAX || name.contains(quoting) {
                wrong.push(format!("runtime.blocked_unquoted_names[{i}] {name:?} is not one name: 1 to {BLOCKED_UNQUOTED_NAME_MAX} characters, starting with a letter, no whitespace, quote or backslash"));
            }
        }
        unique("runtime.blocked_unquoted_names", &runtime.blocked_unquoted_names, wrong);
        self.check_tier_blocked_arg_prefixes(wrong);
        self.check_blocked_flag_value_suffixes(wrong);
        self.check_flag_value_rules(wrong);
        if runtime.mode != RuntimeMode::Cli && !runtime.non_path_flags.is_empty() {
            wrong.push("runtime.non_path_flags is for runtime.mode cli alone: a proxied call's words are read per call".into());
        }
        for (i, entry) in runtime.non_path_flags.iter().enumerate() {
            if !non_path_flag_token().is_match(&entry.flag) {
                wrong.push(format!("runtime.non_path_flags[{i}].flag {:?} is not one flag: -- then a whole name, or - then one letter or digit (--jq, -q), with no = or whitespace", entry.flag));
            }
            match &entry.subcommand {
                Some(prefix) if prefix.is_empty() => wrong.push(format!("runtime.non_path_flags[{i}].subcommand is empty; omit it for every call")),
                Some(prefix) => {
                    for token in prefix {
                        if !is_subcommand_word(token) {
                            wrong.push(format!("runtime.non_path_flags[{i}].subcommand token {token:?} is not one subcommand word"));
                        }
                    }
                }
                None if entry.allow_leading_slash || entry.multiple => {
                    wrong.push(format!("runtime.non_path_flags[{i}] sets allow_leading_slash or multiple with no subcommand: name the subcommand words it holds under"));
                }
                None => {}
            }
        }
        if runtime.mode != RuntimeMode::Cli && !runtime.non_path_positionals.is_empty() {
            wrong.push("runtime.non_path_positionals is for runtime.mode cli alone: a proxied call's words are read per call".into());
        }
        for (i, entry) in runtime.non_path_positionals.iter().enumerate() {
            if entry.subcommand.is_empty() {
                wrong.push(format!("runtime.non_path_positionals[{i}].subcommand is empty: name the subcommand words it holds under"));
            }
            for token in entry.subcommand.iter().filter(|token| !is_subcommand_word(token)) {
                wrong.push(format!("runtime.non_path_positionals[{i}].subcommand token {token:?} is not one subcommand word"));
            }
            for (j, flag) in entry.value_flags.iter().enumerate().filter(|(_, flag)| !pill_proto::integrations_exec::non_path_flag_ok(flag)) {
                wrong.push(format!("runtime.non_path_positionals[{i}].value_flags[{j}] {flag:?} is not one flag: -- then a whole name, or - then one letter or digit (--owner, -L), with no = or whitespace"));
            }
            unique(&format!("runtime.non_path_positionals[{i}].value_flags"), &entry.value_flags, wrong);
            // Two rules that hold for one call merge: each says all of it alone.
            // The hub checks a custom plugin it kept before this, or before a
            // value flag was named once, with its rules merged first
            // (`custom_plugins`' `Leniency::Kept`).
            for (k, earlier) in runtime.non_path_positionals[..i].iter().enumerate().filter(|(_, earlier)| !earlier.subcommand.is_empty() && !entry.subcommand.is_empty()) {
                if entry.subcommand.starts_with(&earlier.subcommand) || earlier.subcommand.starts_with(&entry.subcommand) {
                    wrong.push(format!("runtime.non_path_positionals[{i}].subcommand {:?} overlaps runtime.non_path_positionals[{k}].subcommand {:?}: name each subcommand once, none the start of another", entry.subcommand.join(" "), earlier.subcommand.join(" ")));
                }
            }
        }
        if let Some(levels) = &runtime.tier_subcommands {
            self.check_tier_subcommands(levels, wrong);
        }
        if let Some(levels) = &runtime.tier_runtime {
            self.check_tier_runtime(levels, wrong);
        }
        self.check_proxy_max_tier(wrong);
        if runtime.os_support.is_empty() {
            wrong.push("runtime.os_support is empty".into());
        }
        unique("runtime.os_support", &runtime.os_support, wrong);
        if runtime.execution_locality == ExecutionLocality::MacosNodeOnly && runtime.os_support != [OsKind::Macos] {
            wrong.push("execution_locality macos_node_only needs os_support [\"macos\"]".into());
        }
        unique("runtime.capability_tiers", &runtime.capability_tiers, wrong);
        if crate::runner::check_blocked_subcommands(self, &[]).is_err() {
            wrong.push("runtime.args run a blocked subcommand".into());
        }
    }

    /// `runtime.proxy_max_tier`: on a cli, at a level it offers, and
    /// with an allowlist for that level and every offered level below it,
    /// so a clamped call runs only what is listed, whatever scopes its
    /// token holds. Failing closed: any of these missing refuses it.
    fn check_proxy_max_tier(&self, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        let Some(most) = runtime.proxy_max_tier else { return };
        let field = format!("runtime.proxy_max_tier {}", most.as_str());
        if runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{field} is for a cli: only a program's subcommands are held to a level's allowlist"));
        }
        let offered = &runtime.capability_tiers;
        if !offered.is_empty() && !offered.contains(&most) {
            wrong.push(format!("{field}: runtime.capability_tiers does not offer that level"));
        }
        for tier in CapabilityTier::ALL.into_iter().filter(|tier| *tier <= most && (offered.is_empty() || offered.contains(tier))) {
            if runtime.tier_subcommands.as_ref().and_then(|levels| levels.given(tier)).is_none_or(<[Vec<String>]>::is_empty) {
                wrong.push(format!("{field} needs runtime.tier_subcommands.{} to list what a call from elsewhere may run there", tier.as_str()));
            }
        }
    }

    /// `runtime.tier_tools`: for one MCP server (`remote_mcp` or
    /// `stdio_mcp`, never a bundle, whose servers' tool names may meet)
    /// that names the levels it offers; each level listed one it offers,
    /// naming 1 to [`TIER_TOOLS_MOST`] tools, each once and each a tool's
    /// name; every level's tools among each higher listed level's; the
    /// Read-only tools said in one place (here, or a way's
    /// `remote_mcp_api_key.read_only_tools`, which every higher level
    /// listed here holds too); and every way's `test_mcp_tool`, and every
    /// `mcp_poll` trigger's `tool_name`, one a Read-only grant may call.
    fn check_tier_tools(&self, levels: &TierTools, wrong: &mut Vec<String>) {
        const FIELD: &str = "runtime.tier_tools";
        let runtime = &self.runtime;
        if !matches!(runtime.mode, RuntimeMode::RemoteMcp | RuntimeMode::StdioMcp) {
            wrong.push(format!("{FIELD} is for an MCP server (runtime.mode remote_mcp or stdio_mcp): a cli is held by runtime.tier_subcommands"));
        }
        if !runtime.remote_mcp_servers.is_empty() {
            wrong.push(format!("{FIELD} is for one server: a bundle's servers (runtime.remote_mcp_servers) may name the same tool"));
        }
        let offered = &runtime.capability_tiers;
        if offered.is_empty() {
            wrong.push(format!("{FIELD} needs runtime.capability_tiers: say which levels it offers"));
        }
        let listed: Vec<(CapabilityTier, &[String])> = CapabilityTier::ALL.into_iter().filter_map(|tier| levels.given(tier).map(|tools| (tier, tools))).collect();
        if listed.is_empty() {
            wrong.push(format!("{FIELD} lists no level: leave it out"));
        }
        for (tier, tools) in &listed {
            let field = format!("{FIELD}.{}", tier.as_str());
            if !offered.is_empty() && !offered.contains(tier) {
                wrong.push(format!("{field}: runtime.capability_tiers does not offer that level"));
            }
            if tools.is_empty() {
                wrong.push(format!("{field} lists no tool, which would refuse every call: leave the level out, or leave it out of capability_tiers"));
            }
            if tools.len() > TIER_TOOLS_MOST {
                wrong.push(format!("{field} names more than {TIER_TOOLS_MOST} tools"));
            }
            unique(&field, tools, wrong);
            for name in tools.iter().filter(|name| !is_tool_name(name)) {
                wrong.push(format!("{field} {name:?} is not a tool's name (1 to 128 letters, digits, _, - or .)"));
            }
        }
        for (at, (lower, lower_tools)) in listed.iter().enumerate() {
            for (higher, higher_tools) in &listed[at + 1..] {
                for name in lower_tools.iter().filter(|name| !higher_tools.contains(name)) {
                    wrong.push(format!("{FIELD}.{} names {name}, which {FIELD}.{} does not: a higher level may call whatever a lower one may", lower.as_str(), higher.as_str()));
                }
            }
        }
        let read_ceiling = levels.ceiling(CapabilityTier::ReadOnly);
        for way in self.auth.ways() {
            let at = way.at();
            if let Some(spec) = way.remote_mcp_api_key.filter(|spec| !spec.read_only_tools.is_empty()) {
                if levels.read_only.is_some() {
                    wrong.push(format!("{at}.remote_mcp_api_key.read_only_tools and {FIELD}.read_only both name the Read-only tools: declare Read-only tools in one place"));
                }
                for (tier, tools) in listed.iter().filter(|(tier, _)| *tier > CapabilityTier::ReadOnly) {
                    for name in spec.read_only_tools.iter().filter(|name| !tools.contains(name)) {
                        wrong.push(format!("{at}.remote_mcp_api_key.read_only_tools names {name}, which {FIELD}.{} does not: a higher level may call whatever Read-only may", tier.as_str()));
                    }
                }
            }
            // The key or server is proved at Read-only: with a tool that
            // level may call.
            if let (Some(tool), Some(tools)) = (way.test_mcp_tool, read_ceiling) {
                if !tools.contains(&tool.name) {
                    wrong.push(format!("{at}.test_mcp_tool {} is not among the tools {FIELD} lets a Read-only grant call: it is proved with a read", tool.name));
                }
            }
        }
        // A trigger only reads, and runs at whatever level its place is
        // given: every level's ceiling holds the Read-only one. Said here
        // for a `stdio_mcp` too, whose machine polls it and is told no list.
        if let Some(tools) = read_ceiling {
            for trigger in &self.triggers {
                if let Some(tool) = trigger.tool_name.as_ref().filter(|tool| !tools.contains(tool)) {
                    wrong.push(format!("trigger {}: tool_name {tool} is not among the tools {FIELD} lets a Read-only grant call: a trigger calls only what reads", trigger.id));
                }
            }
        }
    }

    /// `runtime.tier_runtime`: for a `cli` or a `stdio_mcp` server that
    /// names the levels it offers, each level listed one it offers and pinning something; its
    /// flags long, one word each, bounded and unique; its variables none a
    /// profile, a secret, an override, the isolation or the baseline holds
    /// (nor one the hosting node refuses), each value short and plain.
    fn check_tier_runtime(&self, levels: &TierRuntime, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        if !matches!(runtime.mode, RuntimeMode::Cli | RuntimeMode::StdioMcp) {
            wrong.push("runtime.tier_runtime is for a cli or a stdio_mcp server: a hosted server runs no program to pin".into());
        }
        let offered = &runtime.capability_tiers;
        if offered.is_empty() {
            wrong.push("runtime.tier_runtime needs runtime.capability_tiers: say which levels it offers".into());
        }
        let listed: Vec<CapabilityTier> = CapabilityTier::ALL.into_iter().filter(|tier| levels.given(*tier).is_some()).collect();
        if listed.is_empty() {
            wrong.push("runtime.tier_runtime lists no level: leave it out".into());
        }
        let reserved = self.reserved_envs();
        let profiles = self.profile_spec();
        let own: Vec<&str> = profiles.config_dir_flag.iter().chain(&profiles.profile_flag).map(|flag| pinned_flag_name(flag)).collect();
        for tier in listed {
            let field = format!("runtime.tier_runtime.{}", tier.as_str());
            let pins = levels.given(tier).cloned().unwrap_or_default();
            if !offered.is_empty() && !offered.contains(&tier) {
                wrong.push(format!("{field}: runtime.capability_tiers does not offer that level"));
            }
            if pins.args.is_empty() && pins.env.is_empty() {
                wrong.push(format!("{field} pins nothing: leave the level out"));
            }
            if pins.args.len() > TIER_PINS_MOST || pins.env.len() > TIER_PINS_MOST {
                wrong.push(format!("{field} pins more than {TIER_PINS_MOST} flags or variables"));
            }
            for (i, word) in pins.args.iter().enumerate() {
                if !tier_pin_arg().is_match(word) || word.len() > TIER_PIN_VALUE_MAX {
                    wrong.push(format!("{field}.args[{i}] {word:?} is not one long flag (--name or --name=value, the value letters, digits and . _ , : + - alone)"));
                    continue;
                }
                let name = pinned_flag_name(word);
                if pins.args[..i].iter().any(|earlier| same_flag(pinned_flag_name(earlier), name)) {
                    wrong.push(format!("{field}.args[{i}] {name} is pinned twice"));
                }
                if own.iter().any(|flag| same_flag(flag, name)) {
                    wrong.push(format!("{field}.args[{i}] {name} is the profile's own flag, which Pill passes itself"));
                }
                if runtime.args.iter().any(|arg| same_flag(pinned_flag_name(arg), name)) {
                    wrong.push(format!("{field}.args[{i}] {name} is in runtime.args already: pin it once, at every level or at this one"));
                }
            }
            for (name, value) in &pins.env {
                let at = format!("{field}.env {name}");
                if !env_name().is_match(name) {
                    wrong.push(format!("{at} is not an environment variable name (A-Z, 0-9, _)"));
                } else if crate::runner::TELEMETRY_BASELINE.iter().any(|(key, _)| *key == name.as_str()) {
                    wrong.push(format!("{at} is a variable Pill forces"));
                } else if env_reserved_by_node(name) {
                    wrong.push(format!("{at} changes what program runs, what it loads, where it connects or where its files live, and may not be set"));
                } else if reserved.contains(name) {
                    wrong.push(format!("{at} is a profile or secret variable: a level never moves a profile's folders or replaces a secret"));
                } else if runtime.env_overrides.contains_key(name) {
                    wrong.push(format!("{at} is in runtime.env_overrides already: set it once, at every level or at this one"));
                }
                if value.len() > TIER_PIN_VALUE_MAX || !tier_pin_value().is_match(value) {
                    wrong.push(format!("{at}={value:?} is not a plain value (at most {TIER_PIN_VALUE_MAX} letters, digits and . _ , : + -)"));
                }
            }
        }
    }

    /// `auth.providers[].env_overrides`: for a program pill runs, held as a
    /// level's variables are ([`Self::check_tier_runtime`]): none a
    /// profile, a secret, an input, `runtime.env_overrides`, a level, the
    /// isolation or the baseline holds (nor one the hosting node refuses),
    /// each value short and plain.
    fn check_way_env_overrides(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        if way.env_overrides.is_empty() {
            return;
        }
        let at = format!("{}.env_overrides", way.at());
        if self.runtime.mode == RuntimeMode::RemoteMcp {
            wrong.push(format!("{at} is for a program Pill runs: a hosted server is given no variables"));
        }
        if way.env_overrides.len() > TIER_PINS_MOST {
            wrong.push(format!("{at} sets more than {TIER_PINS_MOST} variables"));
        }
        let reserved = self.reserved_envs();
        let levels = self.runtime.tier_runtime.as_ref();
        for (name, value) in way.env_overrides {
            let here = format!("{at} {name}");
            if !env_name().is_match(name) {
                wrong.push(format!("{here} is not an environment variable name (A-Z, 0-9, _)"));
            } else if crate::runner::TELEMETRY_BASELINE.iter().any(|(key, _)| *key == name.as_str()) {
                wrong.push(format!("{here} is a variable Pill forces"));
            } else if env_reserved_by_node(name) {
                wrong.push(format!("{here} changes what program runs, what it loads, where it connects or where its files live, and may not be set"));
            } else if reserved.contains(name) {
                wrong.push(format!("{here} is a profile, secret or input variable: a way in never moves a profile's folders, replaces a secret or answers for the member"));
            } else if self.runtime.env_overrides.contains_key(name) {
                wrong.push(format!("{here} is in runtime.env_overrides already: set it once, for every way in or for this one"));
            } else if levels.is_some_and(|levels| CapabilityTier::ALL.into_iter().any(|tier| levels.given(tier).is_some_and(|pins| pins.env.contains_key(name)))) {
                wrong.push(format!("{here} is in runtime.tier_runtime too: a level's switch is never a way in's to set"));
            }
            if value.len() > TIER_PIN_VALUE_MAX || !tier_pin_value().is_match(value) {
                wrong.push(format!("{here}={value:?} is not a plain value (at most {TIER_PIN_VALUE_MAX} letters, digits and . _ , : + -)"));
            }
        }
    }

    /// `runtime.working_folder_envs`: for a `cli` alone, at most
    /// [`pill_proto::integrations_exec::WORKING_FOLDER_ENVS_MOST`], each a
    /// variable the node may point at folders
    /// ([`pill_proto::integrations_exec::working_folder_env_check`]), named
    /// once, and set by no other part of the manifest: a profile's, a
    /// secret's, an override's, a way in's or a level's.
    fn check_working_folder_envs(&self, reserved: &BTreeSet<String>, wrong: &mut Vec<String>) {
        let runtime = &self.runtime;
        if runtime.working_folder_envs.is_empty() {
            return;
        }
        if runtime.mode != RuntimeMode::Cli {
            wrong.push("runtime.working_folder_envs is for runtime.mode cli alone: a program run once per call, in a thread's working folder".into());
        }
        let most = pill_proto::integrations_exec::WORKING_FOLDER_ENVS_MOST;
        if runtime.working_folder_envs.len() > most {
            wrong.push(format!("runtime.working_folder_envs names {} variables: at most {most}", runtime.working_folder_envs.len()));
        }
        let ways = self.auth.ways();
        let levels: BTreeSet<String> = CapabilityTier::ALL.into_iter().flat_map(|tier| runtime.tier_pins(Some(tier)).env.into_keys()).collect();
        for (i, name) in runtime.working_folder_envs.iter().enumerate() {
            let at = format!("runtime.working_folder_envs[{i}] {name}");
            if let Err(why) = pill_proto::integrations_exec::working_folder_env_check(name) {
                wrong.push(format!("{at}: {why}"));
            } else if runtime.working_folder_envs[..i].contains(name) {
                wrong.push(format!("{at} is named twice"));
            } else if reserved.contains(name) {
                wrong.push(format!("{at} is a profile, secret, input or folder variable: Pill points it elsewhere"));
            } else if runtime.env_overrides.contains_key(name) {
                wrong.push(format!("{at} is in runtime.env_overrides: a variable is an opt-out or a folder list, never both"));
            } else if ways.iter().any(|way| way.env_overrides.contains_key(name)) {
                wrong.push(format!("{at} is in auth.providers[].env_overrides: a variable is a way in's or a folder list, never both"));
            } else if levels.contains(name) {
                wrong.push(format!("{at} is pinned by runtime.tier_runtime: a variable is a level's switch or a folder list, never both"));
            }
        }
    }

    /// `runtime.tier_subcommands`: levels it offers, each a non-empty
    /// list of plain subcommand words, nothing blocked, and a lower level
    /// never allowed what a higher listed level is not.
    fn check_tier_subcommands(&self, levels: &TierSubcommands, wrong: &mut Vec<String>) {
        let offered = &self.runtime.capability_tiers;
        let listed: Vec<CapabilityTier> = CapabilityTier::ALL.into_iter().filter(|tier| levels.given(*tier).is_some()).collect();
        if listed.is_empty() {
            wrong.push("runtime.tier_subcommands lists no level: leave it out".into());
        }
        for tier in &listed {
            let field = format!("runtime.tier_subcommands.{}", tier.as_str());
            let prefixes = levels.given(*tier).unwrap_or_default();
            if !offered.is_empty() && !offered.contains(tier) {
                wrong.push(format!("{field}: runtime.capability_tiers does not offer that level"));
            }
            if prefixes.is_empty() {
                wrong.push(format!("{field} lists nothing, which would refuse every call: leave the level out, or leave it out of capability_tiers"));
            }
            unique(&field, prefixes, wrong);
            for prefix in prefixes {
                if prefix.is_empty() || prefix.iter().any(|word| word.is_empty() || word.starts_with('-') || word.chars().any(char::is_whitespace)) {
                    wrong.push(format!("{field} {prefix:?} is not subcommand words (no flags, no spaces)"));
                } else if crate::runner::check_blocked_subcommands(self, prefix).is_err() {
                    wrong.push(format!("{field} allows {prefix:?}, which blocked_subcommands refuses at every level"));
                }
            }
            for higher in listed.iter().filter(|higher| *higher > tier) {
                let above = levels.given(*higher).unwrap_or_default();
                for prefix in prefixes.iter().filter(|prefix| !pill_proto::integrations_exec::allowlisted(above, prefix)) {
                    wrong.push(format!("{field} allows {prefix:?} and runtime.tier_subcommands.{} does not: a higher level may do all a lower one may", higher.as_str()));
                }
            }
        }
    }

    fn check_profiles(&self, allow_built_in: bool, wrong: &mut Vec<String>) {
        let Some(profiles) = &self.profiles else { return };
        if profiles.config_dir_scope == ConfigDirScope::PerMachine && !self.runtime.per_machine() {
            wrong.push("profiles.config_dir_scope per_machine shares one folder per machine, and runtime.per_machine is false".into());
        }
        let remote = self.runtime.mode == RuntimeMode::RemoteMcp;
        match profiles.isolation {
            ProfileIsolationStrategy::XdgEnv => {}
            ProfileIsolationStrategy::ProfileFlag if profiles.profile_flag.is_none() => wrong.push("profiles.isolation profile_flag needs profiles.profile_flag".into()),
            ProfileIsolationStrategy::ConfigDirFlag if profiles.config_dir_flag.is_none() => wrong.push("profiles.isolation config_dir_flag needs profiles.config_dir_flag".into()),
            ProfileIsolationStrategy::KeychainNamespace | ProfileIsolationStrategy::OauthTokenSet if profiles.profile_env_var.is_none() && !remote => {
                wrong.push("profiles.isolation keychain_namespace and oauth_token_set need profiles.profile_env_var".into());
            }
            _ => {}
        }
        if let Some(value) = &profiles.profile_flag {
            check_flag("profiles.profile_flag", value, wrong);
        }
        if let Some(value) = &profiles.config_dir_flag {
            check_flag("profiles.config_dir_flag", value, wrong);
        }
        if let Some(var) = &profiles.profile_env_var {
            check_env_name("profiles.profile_env_var", var, wrong);
        }
        if let Some(var) = &profiles.config_dir_env {
            check_env_name_isolated("profiles.config_dir_env", var, true, wrong);
        }
        if profiles.config_dir_env.is_some() && profiles.config_dir_env == profiles.profile_env_var {
            wrong.push("profiles.config_dir_env and profiles.profile_env_var name the same variable".into());
        }
        if let Some(name) = &profiles.default_profile {
            if !default_profile().is_match(name) {
                wrong.push(format!("profiles.default_profile {name:?} is not 1 to 64 letters, digits, spaces, . _ or -, starting with a letter or digit"));
            }
        }
        if let Some(var) = &profiles.session_scope_env {
            self.check_session_scope_env(profiles, var, wrong);
        }
        self.check_extra_dir_envs(profiles, wrong);
        self.check_file_envs(profiles, wrong);
        self.check_seed_files(profiles, wrong);
        self.check_arg_bindings(profiles, wrong);
        if let Some(config) = &profiles.secret_config_file {
            self.check_secret_config_file(profiles, config, wrong);
        }
        if let Some(config) = &profiles.pinned_config_file {
            self.check_pinned_config_file(profiles, config, allow_built_in, wrong);
        }
        if profiles.isolate_home {
            self.check_isolate_home(profiles, allow_built_in, wrong);
        }
    }

    /// `runtime.remote_browser`: an audited built-in `cli`'s alone, and beside
    /// nothing its sandbox would have to be opened further for. It runs no
    /// trigger (none of its calls is a watcher's), shares no folder with the
    /// machine's own profiles, needs nothing of the person's Keychain or of
    /// macOS's permissions, starts in no thread's folder, is given none of a
    /// call's files, and reaches no range of addresses: only names of the
    /// public web.
    fn check_remote_browser(&self, allow_built_in: bool, wrong: &mut Vec<String>) {
        let here = "runtime.remote_browser";
        if !(allow_built_in && self.built_in && self.tier != IntegrationTier::Custom) {
            wrong.push(REMOTE_BROWSER_BUILT_IN_ONLY.into());
        }
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{here} is for runtime.mode cli alone: an MCP server drives no browser held for a call"));
        }
        if self.triggers_policy != Some(TriggersPolicy::NoTriggers) {
            wrong.push(format!("{here} and triggers_policy: a trigger never drives a browser held for a call from elsewhere"));
        }
        let profiles = self.profile_spec();
        if profiles.config_dir_scope == ConfigDirScope::PerMachine {
            wrong.push(format!("{here} and profiles.config_dir_scope per_machine: a held browser shares no folder with the machine's own"));
        }
        if profiles.isolation == ProfileIsolationStrategy::KeychainNamespace {
            wrong.push(format!("{here} and profiles.isolation keychain_namespace: a held browser never reads the Keychain"));
        }
        if !self.permissions.os_permissions.is_empty() || self.auth.ways().iter().any(|way| !way.os_permissions.is_empty()) {
            wrong.push(format!("{here} and os_permissions: a held browser is given none of what macOS permits"));
        }
        if self.runtime.run_folder.is_some() {
            wrong.push(format!("{here} and runtime.run_folder: a held browser starts in no thread's folder"));
        }
        if self.runtime.allow_input_files() {
            wrong.push(format!("{here} and runtime.allow_input_files: a call that drives a held browser is given no files"));
        }
        if !self.permissions.network_cidrs.is_empty() {
            wrong.push(format!("{here} and permissions.network_cidrs: a held browser reaches names of the public web, never an address"));
        }
    }

    /// `permissions.unix_sockets`: a `cli`'s alone, built-in or a plugin's
    /// own, each one exact path
    /// ([`pill_proto::integrations_exec::unix_sockets_check`]). Never beside
    /// `runtime.remote_browser`, whose sandbox is another and opens no socket
    /// but its own; nor one in `~/` beside `profiles.isolate_home`, whose runs
    /// have another `~`.
    fn check_unix_sockets(&self, wrong: &mut Vec<String>) {
        let here = "permissions.unix_sockets";
        let sockets = &self.permissions.unix_sockets;
        if sockets.is_empty() {
            return;
        }
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{here} is for runtime.mode cli alone: the local sockets a program run per call reaches from elsewhere"));
        }
        if self.runtime.remote_browser {
            wrong.push(format!("{here} and runtime.remote_browser: a held browser opens no socket but its own"));
        }
        if self.profile_spec().isolate_home && sockets.iter().any(|path| path.starts_with("~/")) {
            wrong.push(format!("{here} and profiles.isolate_home: `~/` is the person's own home, not the profile's; name an absolute path"));
        }
        if let Err(why) = pill_proto::integrations_exec::unix_sockets_check(sockets) {
            wrong.push(format!("{here}: {why}"));
        }
    }

    /// `profiles.isolate_home`: a `cli`'s runs, or a built-in's `stdio_mcp`
    /// server, each held to a node that knows to move `HOME`; never a plugin's
    /// own server, nor a remote one, which runs no program. And nothing macOS
    /// finds from the person's own `HOME`: no Keychain namespace, no folder
    /// shared by a machine's profiles, no macOS-only integration, no OS
    /// permission, the package's or a way in's.
    fn check_isolate_home(&self, profiles: &ProfileSpec, allow_built_in: bool, wrong: &mut Vec<String>) {
        let here = "profiles.isolate_home";
        match self.runtime.mode {
            RuntimeMode::Cli => {}
            RuntimeMode::StdioMcp if allow_built_in && self.built_in && self.tier != IntegrationTier::Custom => {}
            RuntimeMode::StdioMcp => wrong.push(format!("{here} is for a cli or a built-in's stdio_mcp server: a plugin's own server keeps the person's HOME on macOS")),
            RuntimeMode::RemoteMcp => wrong.push(format!("{here} is for a cli or a built-in's stdio_mcp server: a remote MCP server runs no program")),
        }
        if profiles.isolation == ProfileIsolationStrategy::KeychainNamespace {
            wrong.push(format!("{here} and profiles.isolation keychain_namespace: macOS finds the login Keychain from the person's own HOME"));
        }
        if profiles.config_dir_scope == ConfigDirScope::PerMachine {
            wrong.push(format!("{here} and profiles.config_dir_scope per_machine: a HOME of each profile's own is not one the machine's profiles share"));
        }
        if self.runtime.execution_locality == ExecutionLocality::MacosNodeOnly {
            wrong.push(format!("{here} and runtime.execution_locality macos_node_only: a macOS-only tool needs the person's own ~/Library"));
        }
        if !self.permissions.os_permissions.is_empty() {
            wrong.push(format!("{here} and permissions.os_permissions: what macOS permits is found from the person's own HOME"));
        }
        for way in self.auth.ways().iter().filter(|way| !way.os_permissions.is_empty()) {
            wrong.push(format!("{here} and {}.os_permissions: what macOS permits is found from the person's own HOME", way.at()));
        }
    }

    /// The flag a run's own config file follows (`here`:
    /// `profiles.secret_config_file` or `profiles.pinned_config_file`), and
    /// what may have one: a `cli`'s run (never an MCP server's: the hub
    /// hands a `stdio_mcp` one to its machine with no check that it writes
    /// the file, and a remote one runs no program), its flag one
    /// `runtime.blocked_flags` keeps from every caller at every level and no
    /// other profile flag, bound argument, pinned `runtime.args` or
    /// `runtime.tier_runtime` word or word of an owner's step (by another
    /// spelling too under `runtime.normalize_blocked_flags`, and after `=`
    /// under `runtime.argparse_clusters`, as the node holds it).
    fn check_config_file_flag(&self, profiles: &ProfileSpec, here: &str, flag: &str, wrong: &mut Vec<String>) {
        use pill_proto::integrations_exec::secret_config_flag_token;
        match self.runtime.mode {
            RuntimeMode::Cli => {}
            RuntimeMode::RemoteMcp => wrong.push(format!("{here}: a remote MCP server runs no program to give a file to")),
            RuntimeMode::StdioMcp => wrong.push(format!("{here} is for a cli: a stdio MCP server's machine is not checked to write the file before it is sent one")),
        }
        check_flag(&format!("{here}.flag"), flag, wrong);
        match secret_config_flag_token(flag) {
            Err(why) => wrong.push(format!("{here}.flag: {why}")),
            Ok(token) => {
                let short = !token.starts_with("--");
                let same = |other: &str| {
                    let other = other.strip_suffix('=').unwrap_or(other);
                    if short {
                        other == token
                    } else {
                        other.eq_ignore_ascii_case(&token)
                    }
                };
                // As the node reads the run's own words, which it refuses: a
                // short flag anywhere in a cluster (`-config-dir` passes
                // `-c`), a name cut at `:`, and another spelling where the
                // run folds its flags' names.
                let folds = self.runtime.normalize_blocked_flags();
                let alike = |other: &str| pill_proto::integrations_exec::passes_flag(other, &token) || (folds && pill_proto::integrations_exec::passes_normalized_flag(other, &token));
                if !self.runtime.blocked_flags.iter().any(|blocked| blocked.subcommand.is_none() && blocked.tier.is_none() && same(&blocked.flag)) {
                    wrong.push(format!("{here}.flag {token} is not in runtime.blocked_flags for every subcommand and level: a caller could point the tool at a file of its own"));
                }
                for (field, other) in [("profiles.config_dir_flag", profiles.config_dir_flag.as_deref()), ("profiles.profile_flag", profiles.profile_flag.as_deref())] {
                    if let Some(other) = other.filter(|other| alike(other)) {
                        wrong.push(format!("{here}.flag {token} is {field} too ({other})"));
                    }
                }
                if let Some(binding) = profiles.arg_bindings.iter().find(|binding| alike(&binding.flag)) {
                    wrong.push(format!("{here}.flag {token} is a profiles.arg_bindings flag too ({})", binding.flag));
                }
                let rule = [pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: token.clone() }];
                let passes = |words: &[String]| {
                    pill_proto::integrations_exec::blocked_flag(&rule, &[], &[], words).is_some()
                        || (folds && pill_proto::integrations_exec::normalized_blocked_flag(&rule, &[], &[], words).is_some())
                        || (self.runtime.argparse_clusters() && pill_proto::integrations_exec::argparse_blocked_flag(&rule, &[], &[], words).is_some())
                };
                if passes(&self.runtime.args) {
                    wrong.push(format!("{here}.flag {token} is passed by runtime.args too"));
                }
                // A level's own pins go before every caller's words, as the
                // profile's flags do.
                for tier in CapabilityTier::ALL {
                    if self.runtime.tier_runtime.as_ref().and_then(|levels| levels.given(tier)).is_some_and(|pins| passes(&pins.args)) {
                        wrong.push(format!("{here}.flag {token} is passed by runtime.tier_runtime.{}.args too", tier.as_str()));
                    }
                }
                // The owner's own steps run the manifest's words after the
                // file's, and a tool keeps the last value it is given: a
                // step that passes the flag points every probe or sign-in
                // at another file.
                for way in self.auth.ways() {
                    let mut lists: Vec<(&str, &[String])> = vec![("login_args", way.login_args), ("login_complete_args", way.login_complete_args), ("test_args", way.test_args), ("test_cleanup_args", way.test_cleanup_args), ("logout_args", way.logout_args)];
                    if let Some(vault) = way.vault {
                        lists.push(("vault.unlock_args", vault.unlock_args.as_slice()));
                    }
                    if let Some(pair) = way.extension_pair {
                        lists.extend([
                            ("extension_pair.daemon_args", pair.daemon_args.as_slice()),
                            ("extension_pair.stop_args", pair.stop_args.as_slice()),
                            ("extension_pair.pair_args", pair.pair_args.as_slice()),
                            ("extension_pair.pair_replace_args", pair.pair_replace_args.as_slice()),
                            ("extension_pair.verify_args", pair.verify_args.as_slice()),
                            ("extension_pair.browsers_args", pair.browsers_args.as_slice()),
                            ("extension_pair.devices_args", pair.devices_args.as_slice()),
                            ("extension_pair.smoke_test_args", pair.smoke_test_args.as_slice()),
                            ("extension_pair.smoke_cleanup_args", pair.smoke_cleanup_args.as_slice()),
                            ("extension_pair.revoke_args", pair.revoke_args.as_slice()),
                            ("extension_pair.revoke_one_args", pair.revoke_one_args.as_slice()),
                        ]);
                    }
                    for (name, words) in lists {
                        if passes(words) {
                            wrong.push(format!("{here}.flag {token} is passed by {}.{name} too: the owner's own step would read another file", way.at()));
                        }
                    }
                }
            }
        }
    }

    /// `profiles.pinned_config_file`: an audited built-in's alone, for a
    /// `cli`'s run and a flag of its own, as
    /// a secret config file's is ([`Self::check_config_file_flag`]), never
    /// beside one (a run has one config file), with an extension and a text
    /// the hosting machine takes.
    fn check_pinned_config_file(&self, profiles: &ProfileSpec, config: &ProfilePinnedConfigFile, allow_built_in: bool, wrong: &mut Vec<String>) {
        use pill_proto::integrations_exec::{pinned_config_content_check, pinned_config_extension_check};
        let here = "profiles.pinned_config_file";
        if !(allow_built_in && self.built_in && self.tier != IntegrationTier::Custom) {
            wrong.push(PINNED_CONFIG_FILE_BUILT_IN_ONLY.into());
        }
        self.check_config_file_flag(profiles, here, &config.flag, wrong);
        if profiles.secret_config_file.is_some() {
            wrong.push(format!("{here} and profiles.secret_config_file: a run has one config file"));
        }
        if let Err(why) = pinned_config_extension_check(&config.extension) {
            wrong.push(format!("{here}.extension: {why}"));
        }
        if let Err(why) = pinned_config_content_check(&config.content) {
            wrong.push(format!("{here}.content: {why}"));
        }
    }

    /// `profiles.secret_config_file`: a `cli`'s run and a flag of its own
    /// ([`Self::check_config_file_flag`]), and 1 to
    /// [`pill_proto::integrations_exec::SECRET_CONFIG_ENTRIES_MOST`] flat
    /// keys, no two the same in any case, at least one of them a text
    /// secret, every field one the ways in declare and never a secret.
    fn check_secret_config_file(&self, profiles: &ProfileSpec, config: &ProfileSecretConfigFile, wrong: &mut Vec<String>) {
        use pill_proto::integrations_exec::{secret_config_key_check, SECRET_CONFIG_ENTRIES_MOST};
        let here = "profiles.secret_config_file";
        self.check_config_file_flag(profiles, here, &config.flag, wrong);
        if config.entries.is_empty() || config.entries.len() > SECRET_CONFIG_ENTRIES_MOST {
            wrong.push(format!("{here}.entries names {} keys: 1 to {SECRET_CONFIG_ENTRIES_MOST}", config.entries.len()));
        }
        let ways = self.auth.ways();
        // Every way's secrets by name: one kept as a file under any way is
        // refused, never hidden behind a text one of the same name.
        let mut secrets: BTreeMap<&str, Vec<&AuthSecret>> = BTreeMap::new();
        for secret in ways.iter().flat_map(|way| way.secrets.iter()) {
            secrets.entry(secret.name.as_str()).or_default().push(secret);
        }
        let secret_envs = self.secret_envs();
        let inputs: BTreeSet<&str> = ways
            .iter()
            .flat_map(|way| way.fields.iter().flat_map(|field| std::iter::once(field.name.as_str()).chain(field.port.iter().map(|port| port.name.as_str()))).chain(way.preset.keys().map(String::as_str)))
            .collect();
        let mut seen = BTreeSet::new();
        let mut secret_entries = 0;
        for (key, source) in &config.entries {
            let at = format!("{here}.entries {key:?}");
            if let Err(why) = secret_config_key_check(key) {
                wrong.push(format!("{here}.entries: {why}"));
            }
            if !seen.insert(key.to_ascii_lowercase()) {
                wrong.push(format!("{at} is another key in another case"));
            }
            match source {
                SecretConfigSource::Secret(name) => {
                    secret_entries += 1;
                    if !snake().is_match(name) {
                        wrong.push(format!("{at}.secret {name:?} is not snake_case"));
                    } else {
                        match secrets.get(name.as_str()) {
                            None => wrong.push(format!("{at}.secret {name} is not one of auth.secrets")),
                            Some(kept) if kept.iter().any(|secret| secret.kind == SecretKind::File) => wrong.push(format!("{at}.secret {name} is kept as a file: only a text secret goes into a config file")),
                            Some(_) => {}
                        }
                    }
                }
                SecretConfigSource::Field(name) => {
                    if !snake().is_match(name) {
                        wrong.push(format!("{at}.field {name:?} is not snake_case"));
                    } else if secrets.contains_key(name.as_str()) || secret_envs.contains(name) {
                        wrong.push(format!("{at}.field {name} is a secret: name it as secret"));
                    } else if !inputs.contains(name.as_str()) {
                        wrong.push(format!("{at}.field {name} is no field, port or preset of auth"));
                    }
                }
            }
        }
        if secret_entries == 0 && !config.entries.is_empty() {
            wrong.push(format!("{here} names no secret: a file of fields alone is a seed file (profiles.seed_files)"));
        }
    }

    /// `profiles.arg_bindings`: each on a subcommand agents may run, with a
    /// flag `runtime.blocked_flags` keeps from them there, taking a value
    /// the profile keeps (never a secret).
    fn check_arg_bindings(&self, profiles: &ProfileSpec, wrong: &mut Vec<String>) {
        if profiles.arg_bindings.len() > ARG_BINDINGS_MOST {
            wrong.push(format!("profiles.arg_bindings names {} bindings: at most {ARG_BINDINGS_MOST}", profiles.arg_bindings.len()));
        }
        let secrets: BTreeSet<String> = self.auth.ways().iter().flat_map(|way| way.secrets.iter().map(|secret| secret.name.clone())).collect();
        for (i, binding) in profiles.arg_bindings.iter().enumerate() {
            let here = format!("profiles.arg_bindings[{i}]");
            if binding.subcommand.is_empty() || !binding.subcommand.iter().all(|word| is_subcommand_word(word)) {
                wrong.push(format!("{here}.subcommand is not subcommand words (no flags, no spaces)"));
            } else if crate::runner::check_blocked_subcommands(self, &binding.subcommand).is_err() {
                wrong.push(format!("{here}.subcommand is blocked: nothing would ever be bound"));
            }
            if !blocked_flag_token().is_match(&binding.flag) {
                wrong.push(format!("{here}.flag {:?} is not one flag: - or -- then a name, with no = or whitespace", binding.flag));
            } else {
                let mut call = binding.subcommand.clone();
                call.extend([binding.flag.clone(), "x".to_owned()]);
                if !matches!(crate::runner::check_blocked_flags(self, &call), Err(crate::runner::RunnerError::BlockedFlag { .. })) {
                    wrong.push(format!("{here}.flag {} is not in runtime.blocked_flags: a caller could pass another profile's value", binding.flag));
                }
            }
            if let Some(unless) = &binding.unless_flag {
                if !blocked_flag_token().is_match(unless) {
                    wrong.push(format!("{here}.unless_flag {unless:?} is not one flag: - or -- then a name, with no = or whitespace"));
                } else if unless.eq_ignore_ascii_case(&binding.flag) {
                    wrong.push(format!("{here}.unless_flag is its own flag"));
                }
            }
            if !snake().is_match(&binding.field) {
                wrong.push(format!("{here}.field {:?} is not snake_case", binding.field));
            } else if secrets.contains(&binding.field) {
                wrong.push(format!("{here}.field {} is a secret: a secret never goes into an argument", binding.field));
            }
        }
    }

    /// `profiles.session_scope_env`: a `cli`'s alone (an MCP server's calls
    /// are not each a run with an environment of their own), a variable no
    /// one else owns. What may override it is held off by
    /// [`Self::reserved_envs`].
    fn check_session_scope_env(&self, profiles: &ProfileSpec, var: &str, wrong: &mut Vec<String>) {
        let here = format!("profiles.session_scope_env {var}");
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{here} is for a cli: only each of its calls runs with its own environment"));
        }
        let owned = self
            .secret_envs()
            .into_iter()
            .chain(self.field_envs())
            .chain(profiles.config_dir_env.clone())
            .chain(profiles.profile_env_var.clone())
            .chain(profiles.extra_dir_envs.keys().cloned())
            .chain(profiles.file_envs.keys().cloned())
            .chain(profiles.seed_files.iter().filter_map(|seed| seed.env.clone()))
            .collect::<BTreeSet<String>>();
        if let Err(why) = extra_dir_env_ok(var) {
            wrong.push(format!("{here}: {why}"));
        } else if owned.contains(var) {
            wrong.push(format!("{here} is already a profile, secret, input, folder or file variable"));
        }
    }

    /// `profiles.extra_dir_envs`: each a variable no one else owns, pointed
    /// at a folder of the profile's own.
    fn check_extra_dir_envs(&self, profiles: &ProfileSpec, wrong: &mut Vec<String>) {
        if profiles.extra_dir_envs.len() > EXTRA_DIR_ENVS_MOST {
            wrong.push(format!("profiles.extra_dir_envs names {} variables: at most {EXTRA_DIR_ENVS_MOST}", profiles.extra_dir_envs.len()));
        }
        let spec = self.profile_spec();
        let reserved: BTreeSet<String> = self.secret_envs().into_iter().chain(self.field_envs()).chain(spec.config_dir_env).chain(spec.profile_env_var).collect();
        let mut paths = BTreeSet::new();
        for (name, path) in &profiles.extra_dir_envs {
            let here = format!("profiles.extra_dir_envs {name}");
            if let Err(why) = extra_dir_env_ok(name) {
                wrong.push(format!("{here}: {why}"));
            } else if reserved.contains(name) {
                wrong.push(format!("{here} is already a profile, secret or input variable"));
            }
            match profile_relative_path(path) {
                Err(why) => wrong.push(format!("{here} {path:?}: {why}")),
                Ok(()) if !paths.insert(path.to_ascii_lowercase()) => wrong.push(format!("{here} {path:?} is another variable's folder too")),
                Ok(()) => {}
            }
        }
    }

    /// `profiles.file_envs`: each a variable no one else owns, pointed at a
    /// file of the profile's own that no other file or folder variable
    /// names, holds or sits in.
    fn check_file_envs(&self, profiles: &ProfileSpec, wrong: &mut Vec<String>) {
        if profiles.file_envs.len() > FILE_ENVS_MOST {
            wrong.push(format!("profiles.file_envs names {} variables: at most {FILE_ENVS_MOST}", profiles.file_envs.len()));
        }
        let spec = self.profile_spec();
        let reserved: BTreeSet<String> = self
            .secret_envs()
            .into_iter()
            .chain(self.field_envs())
            .chain(spec.config_dir_env)
            .chain(spec.profile_env_var)
            .chain(profiles.extra_dir_envs.keys().cloned())
            .chain(self.runtime.env_overrides.keys().cloned())
            .collect();
        let folders: Vec<String> = profiles.extra_dir_envs.values().map(|path| path.to_ascii_lowercase()).collect();
        let mut files: Vec<String> = Vec::new();
        for (name, path) in &profiles.file_envs {
            let here = format!("profiles.file_envs {name}");
            if let Err(why) = extra_dir_env_ok(name) {
                wrong.push(format!("{here}: {why}"));
            } else if reserved.contains(name) {
                wrong.push(format!("{here} is already a profile, secret, input or folder variable, or an override"));
            }
            match seed_path(path).and_then(|()| pill_proto::integrations_exec::profile_file_check(path)) {
                Err(why) => wrong.push(format!("{here} {path:?}: {why}")),
                Ok(()) => {
                    let lower = path.to_ascii_lowercase();
                    let near = |other: &String| *other == lower || other.starts_with(&format!("{lower}/")) || lower.starts_with(&format!("{other}/"));
                    if files.iter().any(near) {
                        wrong.push(format!("{here} {path:?} is another file variable's file, or a folder of one"));
                    } else if folders.iter().any(near) {
                        wrong.push(format!("{here} {path:?} is an extra_dir_envs folder, inside one, or holds one"));
                    }
                    files.push(lower);
                }
            }
        }
    }

    /// `profiles.seed_files`: few, small, each a file of the profile's own
    /// at a path no other a profile gets names, for ways in the manifest
    /// has, its variable one no one else owns, and a template naming only
    /// non-secret values of those ways ([`Self::seed_pieces_for`]).
    fn check_seed_files(&self, profiles: &ProfileSpec, wrong: &mut Vec<String>) {
        if profiles.seed_files.len() > SEED_FILES_MOST {
            wrong.push(format!("profiles.seed_files lists {} files: at most {SEED_FILES_MOST}", profiles.seed_files.len()));
        }
        let ways: BTreeSet<&str> = self.auth.providers.iter().map(|way| way.id.as_str()).collect();
        let owned: BTreeSet<String> = self
            .secret_envs()
            .into_iter()
            .chain(self.field_envs())
            .chain(profiles.config_dir_env.clone())
            .chain(profiles.profile_env_var.clone())
            .chain(profiles.extra_dir_envs.keys().cloned())
            .chain(profiles.file_envs.keys().cloned())
            .chain(self.runtime.env_overrides.keys().cloned())
            .collect();
        let mut before: Vec<(String, &ProfileSeedFile)> = Vec::new();
        // A file pill never makes (`file_envs`): no seed is written at it,
        // over it or under it.
        let files: Vec<String> = profiles.file_envs.values().map(|path| path.to_ascii_lowercase()).collect();
        for seed in &profiles.seed_files {
            let here = format!("profiles.seed_files {:?}", seed.path);
            let mut named = BTreeSet::new();
            for id in &seed.providers {
                if !ways.contains(id.as_str()) {
                    wrong.push(format!("{here} is for {id:?}, which is not one of auth.providers"));
                }
                if !named.insert(id.as_str()) {
                    wrong.push(format!("{here} names the way in {id:?} twice"));
                }
            }
            let lower = seed.path.to_ascii_lowercase();
            if let Err(why) = seed_path(&seed.path) {
                wrong.push(format!("{here}: {why}"));
            } else {
                // One path once for any one profile, and never a folder of
                // another's, whichever ways each is for.
                if before.iter().any(|(other, seeded)| (*other == lower && !seed.never_with(seeded)) || other.starts_with(&format!("{lower}/")) || lower.starts_with(&format!("{other}/"))) {
                    wrong.push(format!("{here} is named twice for one way in, or is a folder of another seed file"));
                }
                if files.iter().any(|file| *file == lower || file.starts_with(&format!("{lower}/")) || lower.starts_with(&format!("{file}/"))) {
                    wrong.push(format!("{here} is a profiles.file_envs file, holds one or sits in one: that file is the tool's own to write"));
                }
            }
            if let Some(env) = &seed.env {
                if let Err(why) = extra_dir_env_ok(env) {
                    wrong.push(format!("{here} env {env}: {why}"));
                } else if owned.contains(env) {
                    wrong.push(format!("{here} env {env} is already a profile, secret, input, folder or file variable, or an override"));
                }
                // One variable names one path, whichever way a profile
                // signs in: the runner, which knows no way, sets it too.
                if before.iter().any(|(_, other)| other.env.as_ref() == Some(env) && (other.path != seed.path || !seed.never_with(other))) {
                    wrong.push(format!("{here} env {env} is another seed file's too: only the same path, for other ways in, may share it"));
                }
            }
            before.push((lower, seed));
            if seed.content.len() > SEED_FILE_MOST {
                wrong.push(format!("{here} is {} bytes: at most {SEED_FILE_MOST}", seed.content.len()));
            }
            if seed.content.contains('\0') {
                wrong.push(format!("{here} holds a NUL byte"));
            }
            if seed.mode == SeedMode::Template {
                match self.seed_pieces_for(seed) {
                    Err(why) => wrong.push(format!("{here}: {why}")),
                    Ok(pieces) => {
                        for key in value_fields(&pieces) {
                            if !self.seed_value_is_held(seed, &key) {
                                wrong.push(format!("{here}: {{{{field.{key}}}}} is free text with no pattern: a template writes it as it is, never quoted, so its field must say what it may hold"));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether what a template writes for the field `key` is held to a form
    /// in every way `seed` is for: a select's option, a port, or a value its
    /// `pattern` takes. A template quotes nothing, so a value that is not
    /// could end its string and add a setting of its own.
    fn seed_value_is_held(&self, seed: &ProfileSeedFile, key: &str) -> bool {
        self.auth
            .ways()
            .iter()
            .filter(|way| seed.is_for(way.provider))
            .flat_map(|way| way.fields)
            .filter(|field| field.name == key)
            .all(|field| field.field_type == FieldType::Select || field.pattern.as_deref().is_some_and(|pattern| !pattern.is_empty()))
    }

    /// The fields whose values are written into a profile's seed files
    /// (`{{field.<key>}}` of a template), for the way in `provider` names:
    /// what the files a tool keeps beside them were made for.
    pub fn seed_template_fields(&self, provider: Option<&str>) -> BTreeSet<String> {
        let seeds = self.profile_spec().seed_files;
        seeds.iter().filter(|seed| seed.mode == SeedMode::Template && seed.is_for(provider)).filter_map(|seed| self.seed_pieces_for(seed).ok()).flat_map(|pieces| value_fields(&pieces)).collect()
    }

    /// The variables that point at a seed file (`profiles.seed_files[].env`)
    /// for a profile signing in the way `provider` names, each with the
    /// file's path under the profile's folder. With no way named, only
    /// those of files every way gets: a profile that has not chosen one is
    /// never pointed at a file written for another.
    pub fn seed_file_envs(&self, provider: Option<&str>) -> BTreeMap<String, String> {
        self.profile_spec().seed_files.into_iter().filter(|seed| seed.is_for(provider)).filter_map(|seed| Some((seed.env?, seed.path))).collect()
    }

    /// The presets a template seed file names (`{{preset.<key>}}`): a way's
    /// fixed values its config is written with (Email's SASL mechanism per
    /// provider), which no other way need ask for.
    pub fn seed_template_presets(&self) -> BTreeSet<String> {
        self.profile_spec().seed_files.iter().flat_map(template_presets).collect()
    }

    /// The pieces of a template seed file, each `{{...}}` a value it may
    /// say: a field or preset of a way it is for (`providers`; every way
    /// where it names none), never any way's secret by name or variable,
    /// never one not known. A file for several named ways names only what
    /// each of them gives, as a field or a preset: never blank for one.
    fn seed_pieces_for(&self, seed: &ProfileSeedFile) -> Result<Vec<SeedPiece>, String> {
        let ways = self.auth.ways();
        let secret_names: BTreeSet<&str> = ways.iter().flat_map(|way| way.secrets.iter().map(|secret| secret.name.as_str())).collect();
        let secret_envs = self.secret_envs();
        let secret = |key: &str| secret_names.contains(key) || secret_envs.contains(key) || secret_envs.contains(&key.to_ascii_uppercase());
        let own = || ways.iter().filter(|way| seed.is_for(way.provider));
        let fields: BTreeSet<&str> = own().flat_map(|way| WayInputs::of(way).non_secret).collect();
        let presets: BTreeSet<&str> = own().flat_map(|way| way.preset.keys().map(String::as_str)).collect();
        let given_by_each = |key: &str| seed.providers.len() < 2 || own().all(|way| way.preset.contains_key(key) || WayInputs::of(way).non_secret.contains(key));
        // `field.<key>` or `preset.<key>`, by its key.
        let known = |token: &str, name: &str| -> Result<String, String> {
            let (kind, key) = name.split_once('.').unwrap_or(("", name));
            if secret(key) {
                return Err(format!("{{{{{token}}}}} names a secret: a seeded file never holds one"));
            }
            match kind {
                "field" | "preset" if (if kind == "field" { &fields } else { &presets }).contains(key) => {
                    if given_by_each(key) {
                        Ok(key.to_owned())
                    } else {
                        Err(format!("{{{{{token}}}}} is not given by every way in it is for ({})", seed.providers.join(", ")))
                    }
                }
                "field" | "preset" => Err(format!("{{{{{token}}}}} names no {kind} this integration has{}", if seed.providers.is_empty() { "" } else { " in the ways it is for" })),
                _ => Err(format!("{{{{{token}}}}} is not a placeholder a seed file takes ({}, field.<key>, preset.<key>)", SEED_DIR_PLACEHOLDERS.join(", "))),
            }
        };
        let mut found = Vec::new();
        // The block being read: its field, and the pieces before it.
        let mut open_if: Option<(String, Vec<SeedPiece>)> = None;
        let mut rest = seed.content.as_str();
        while let Some(open) = rest.find("{{") {
            if open > 0 {
                found.push(SeedPiece::Text(rest[..open].to_owned()));
            }
            let after = &rest[open + 2..];
            let close = after.find("}}").ok_or("a {{ placeholder is not closed with }}")?;
            let token = after[..close].trim();
            rest = &after[close + 2..];
            if let Some(test) = token.strip_prefix("#if ") {
                let test = test.trim();
                let key = known(token, test)?;
                if !test.starts_with("field.") {
                    return Err(format!("{{{{{token}}}}} tests no field: a block is {{{{#if field.<key>}}}}"));
                }
                if open_if.is_some() {
                    return Err(format!("{{{{{token}}}}} is inside another {{{{#if}}}}: blocks do not nest"));
                }
                open_if = Some((key, std::mem::take(&mut found)));
            } else if token == "/if" {
                let (key, outer) = open_if.take().ok_or("a {{/if}} closes no {{#if field.<key>}}")?;
                let pieces = std::mem::replace(&mut found, outer);
                found.push(SeedPiece::If { key, pieces });
            } else if SEED_DIR_PLACEHOLDERS.contains(&token) {
                // Only a CLI names helpers: a call from elsewhere may run the
                // program its file names, and a server's file never does.
                if token == "secret_env_helper" && !self.runtime.exec_helpers.iter().any(|helper| helper == SECRET_ENV_HELPER_BIN) {
                    return Err(format!("{{{{{token}}}}} is {SECRET_ENV_HELPER_BIN}, which runtime.exec_helpers does not name: only a runtime.mode cli that names it there may run it"));
                }
                found.push(SeedPiece::Dir(token.to_owned()));
            } else {
                let (name, modifier) = token.split_once('|').map_or((token, None), |(name, modifier)| (name.trim_end(), Some(modifier.trim_start())));
                let key = known(token, name)?;
                if modifier.is_some_and(|modifier| modifier != SEED_TRIM_END_SLASH) {
                    return Err(format!("{{{{{token}}}}} has a modifier a seed file does not take: only |{SEED_TRIM_END_SLASH}"));
                }
                found.push(SeedPiece::Value(SeedValue { token: name.to_owned(), key, trim_end_slash: modifier.is_some() }));
            }
        }
        if let Some((key, _)) = open_if {
            return Err(format!("{{{{#if field.{key}}}}} is not closed with {{{{/if}}}}"));
        }
        if !rest.is_empty() {
            found.push(SeedPiece::Text(rest.to_owned()));
        }
        Ok(found)
    }

    /// The values a profile of `way` may keep beyond its fields: those its
    /// `arg_bindings` take, and, for an `extension_pair` sign-in, what it
    /// keeps of its paired browser ([`BOUND_BROWSER_FIELDS`]).
    fn bound_fields(&self, way: &AuthWay<'_>) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = self.profile_spec().arg_bindings.iter().map(|binding| binding.field.clone()).collect();
        if way.flow == AuthFlow::ExtensionPair {
            names.extend(BOUND_BROWSER_FIELDS.iter().map(|name| (*name).to_owned()));
        }
        names
    }

    /// The way in `provider` names (none: the only one, `auth.flow`'s), or
    /// why not.
    pub fn way(&self, provider: Option<&str>) -> Result<AuthWay<'_>, String> {
        let ways = self.auth.ways();
        match provider {
            Some(id) => ways.into_iter().find(|way| way.provider == Some(id)).ok_or_else(|| format!("{id:?} is not one of this integration's ways in")),
            None if self.auth.providers.is_empty() => ways.into_iter().next().ok_or_else(|| "this integration names no way in".to_owned()),
            // A profile from before its ways in were given signs in the
            // one way it did then.
            None => match self.auth.legacy_provider.as_deref() {
                Some(id) => ways.into_iter().find(|way| way.provider == Some(id)).ok_or_else(|| format!("auth.legacy_provider {id:?} is not one of this integration's ways in")),
                None => Err("name the way in (`provider`): this integration has more than one".into()),
            },
        }
    }

    /// A profile's non-secret values, checked against the way it signs in
    /// with (`#11767`): only the fields and ports it asks for, every value
    /// free of control characters (`\r` and `\n` too), a select one of its
    /// options, a port 1 to 65535, a `url` a public `https://` address, a
    /// `pattern` matched whole; each required field given.
    pub fn check_profile_fields(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
        self.check_given_fields(provider, fields)?;
        let way = self.way(provider)?;
        // Given, or filled by a default, a chosen option's `set` or a preset.
        let values = self.profile_values(provider, fields)?;
        for field in way.fields {
            if field.required && !values.get(&field.name).is_some_and(|value| !value.trim().is_empty()) {
                return Err(format!("{} is required", field.name));
            }
        }
        Ok(())
    }

    /// A kept profile's values as this manifest reads them now: those its
    /// way in declares (its fields, their ports and what the profile is
    /// bound to), the rest left out. A manifest that moved on (Sentry's CLI
    /// kept an organization slug, its hosted server asks for nothing) never
    /// locks out a profile made before it. For what the record keeps alone:
    /// a value given now is checked whole ([`Self::check_given_fields`]). A
    /// way in it cannot name leaves them as they are, for that to be said.
    pub fn declared_profile_fields(&self, provider: Option<&str>, kept: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let Ok(way) = self.way(provider) else { return kept.clone() };
        let bound = self.bound_fields(&way);
        let declared = |key: &str| bound.contains(key) || way.fields.iter().any(|field| field.name == key || field.port.as_ref().is_some_and(|port| port.name == key));
        kept.iter().filter(|(key, _)| declared(key)).map(|(key, value)| (key.clone(), value.clone())).collect()
    }

    /// [`Self::check_profile_fields`] for the values given alone: a profile
    /// kept from before its fields were asked for still runs.
    pub fn check_given_fields(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
        let way = self.way(provider)?;
        let declared: BTreeMap<&str, &AuthField> = way.fields.iter().map(|field| (field.name.as_str(), field)).collect();
        let ports: BTreeSet<&str> = way.fields.iter().filter_map(|field| field.port.as_ref().map(|port| port.name.as_str())).collect();
        let secrets: BTreeSet<&str> = way.secrets.iter().map(|secret| secret.name.as_str()).collect();
        for (key, value) in fields {
            if let Some((at, _)) = value.char_indices().find(|(_, c)| pill_proto::breaks_line(*c)) {
                return Err(format!("{key} holds a control character (byte {at}): a field is one line of plain text"));
            }
            if secrets.contains(key.as_str()) {
                return Err(format!("{key} is a secret: it is kept on the machine, never as a profile's field"));
            }
            if ports.contains(key.as_str()) {
                if !value.parse::<u16>().is_ok_and(|port| port >= 1) {
                    return Err(format!("{key} is a port: 1 to 65535"));
                }
                continue;
            }
            let Some(field) = declared.get(key.as_str()) else {
                // What the profile keeps of what it is bound to (its paired
                // browser), never a field the member types.
                if self.bound_fields(&way).contains(key.as_str()) {
                    check_bound_value(key, value)?;
                    continue;
                }
                return Err(format!("{key} is not a field of this way in"));
            };
            // A member's own server's address is read as the hub fills it
            // in ([`normalize_custom_host_url`]): `https://` may be left out.
            if field.field_type == FieldType::Url && !value.trim().is_empty() && self.custom_host_url_field(key) {
                check_field_value(field, &normalize_custom_host_url(key, value)?)?;
            } else {
                check_field_value(field, value)?;
            }
            if self.profile_spec().arg_bindings.iter().any(|binding| binding.field == *key) {
                check_bound_value(key, value)?;
            }
        }
        Ok(())
    }

    /// The variables a profile's non-secret values reach the program in
    /// (`auth.fields[].env`, their ports' `env`): its own values first, else
    /// a field's default, a chosen option's `set` and the way's `preset`
    /// (under the names other ways ask with), and what the way itself sets
    /// ([`AuthProvider::env_overrides`]). Checked as
    /// [`Self::check_given_fields`] does, and every variable one no one
    /// else owns.
    pub fn profile_field_envs(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
        self.check_given_fields(provider, fields)?;
        let values = self.profile_values(provider, fields)?;
        let ways = self.auth.ways();
        // Every input's variable, over every way: a preset names another
        // way's input.
        let mut envs: BTreeMap<&str, &str> = BTreeMap::new();
        for way in &ways {
            for field in way.fields {
                if let Some(env) = &field.env {
                    envs.entry(field.name.as_str()).or_insert(env.as_str());
                }
                if let Some(port) = &field.port {
                    if let Some(env) = &port.env {
                        envs.entry(port.name.as_str()).or_insert(env.as_str());
                    }
                }
            }
        }
        let spec = self.profile_spec();
        let owned: BTreeSet<String> = self.secret_envs().into_iter().chain(spec.config_dir_env).chain(spec.profile_env_var).chain(spec.session_scope_env).chain(spec.extra_dir_envs.into_keys()).chain(spec.file_envs.into_keys()).chain(spec.seed_files.into_iter().filter_map(|seed| seed.env)).collect();
        let mut out = BTreeMap::new();
        for (name, value) in &values {
            let Some(env) = envs.get(name.as_str()) else { continue };
            if !env_name().is_match(env) || env_reserved_by_node(env) || owned.contains(*env) {
                return Err(format!("{env} may not carry a profile's value"));
            }
            if value.chars().any(pill_proto::breaks_line) {
                return Err(format!("{name} holds a control character"));
            }
            out.insert((*env).to_owned(), value.clone());
        }
        let inputs = self.field_envs();
        for (env, value) in self.way(provider)?.env_overrides {
            if !env_name().is_match(env) || env_reserved_by_node(env) || owned.contains(env) || inputs.contains(env) || self.runtime.env_overrides.contains_key(env) {
                return Err(format!("{env} may not be set by a way in"));
            }
            if value.chars().any(pill_proto::breaks_line) {
                return Err(format!("{env}'s value holds a control character"));
            }
            out.insert(env.clone(), value.clone());
        }
        Ok(out)
    }

    /// `runtime.egress_ports`: a `cli`'s alone, each a port a call from
    /// elsewhere may name ([`pill_proto::integrations_exec::egress_port_check`])
    /// or a `host` field's own, each once and held one way.
    fn check_egress_ports(&self, wrong: &mut Vec<String>) {
        use pill_proto::integrations_exec::{EGRESS_PORTS_MOST, egress_port_check, egress_ports_check};
        let rules = &self.runtime.egress_ports;
        if rules.is_empty() {
            return;
        }
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push("runtime.egress_ports is for runtime.mode cli alone: the ports a program run per call reaches from elsewhere".into());
        }
        if rules.len() > EGRESS_PORTS_MOST {
            wrong.push(format!("runtime.egress_ports names {} ports: at most {EGRESS_PORTS_MOST}", rules.len()));
        }
        let ways = self.auth.ways();
        let found = wrong.len();
        for (i, rule) in rules.iter().enumerate() {
            let here = format!("runtime.egress_ports[{i}]");
            if rules[..i].iter().any(|earlier| (&earlier.port, &earlier.port_field) == (&rule.port, &rule.port_field)) {
                wrong.push(format!("{here} is named twice"));
            }
            match (rule.port, &rule.port_field) {
                (Some(port), None) => {
                    if let Err(why) = egress_port_check(port) {
                        wrong.push(format!("{here}: {why}"));
                    }
                }
                (None, Some(name)) => {
                    let mut ports = ways.iter().flat_map(|way| way.fields).filter(|field| field.field_type == FieldType::Host).filter_map(|field| field.port.as_ref());
                    if !ports.any(|port| &port.name == name) {
                        wrong.push(format!("{here}.port_field {name:?} is not a host field's port"));
                    }
                }
                _ => wrong.push(format!("{here} names either port or port_field")),
            }
        }
        if wrong.len() > found {
            return;
        }
        // What a profile that gives no port of its own is held to.
        for way in &ways {
            if let Err(why) = egress_ports_check(&self.egress_ports(way.provider, &BTreeMap::new())) {
                wrong.push(format!("runtime.egress_ports, as {} starts with: {why}", way.at()));
            }
        }
    }

    /// The ports a call from elsewhere as a profile may tunnel to besides
    /// 443 (`runtime.egress_ports`): the manifest's own, then those the
    /// profile's way in gives beside a `host` field, each once. One a
    /// profile gives as 443 over TLS is reached already, and left out. As
    /// given: whether a call may name them is checked where one is sent
    /// ([`pill_proto::integrations_exec::egress_ports_check`]).
    pub fn egress_ports(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Vec<pill_proto::integrations_exec::EgressPort> {
        use pill_proto::integrations_exec::{EgressPort, EgressPortSecurity};
        let way = self.way(provider).ok();
        let values = self.profile_values(provider, fields).unwrap_or_default();
        let given = |name: &str| {
            way.as_ref()?.fields.iter().filter(|field| field.field_type == FieldType::Host).filter_map(|field| field.port.as_ref()).find(|port| port.name == name)?;
            values.get(name)?.trim().parse::<u16>().ok()
        };
        let mut ports: Vec<EgressPort> = Vec::new();
        for rule in &self.runtime.egress_ports {
            let Some(port) = rule.port.or_else(|| given(rule.port_field.as_deref()?)) else { continue };
            let one = EgressPort { port, security: rule.security };
            if one != (EgressPort { port: 443, security: EgressPortSecurity::Tls }) && !ports.contains(&one) {
                ports.push(one);
            }
        }
        ports
    }

    /// A profile's non-secret values by input name: its own, else the
    /// way's `preset`, a chosen select's `set`, a field's default, a port's
    /// default.
    pub fn profile_values(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
        let way = self.way(provider)?;
        let mut values: BTreeMap<String, String> = way.preset.iter().filter_map(|(key, value)| input_text(value).map(|v| (key.clone(), v))).collect();
        for field in way.fields {
            if let Some(default) = &field.default {
                values.entry(field.name.clone()).or_insert_with(|| default.clone());
            }
            if let Some(port) = &field.port {
                values.entry(port.name.clone()).or_insert_with(|| port.default.to_string());
            }
        }
        for (key, value) in fields {
            // An optional field left blank takes its default, where it has
            // one: cleared, it says nothing of its own.
            let left_blank = value.is_empty() && way.fields.iter().any(|field| field.name == *key && !field.required && field.default.is_some());
            if !left_blank {
                values.insert(key.clone(), value.clone());
            }
        }
        // A chosen option's `set` fills what the member left to it.
        for field in way.fields.iter().filter(|field| field.field_type == FieldType::Select) {
            let Some(chosen) = values.get(&field.name).cloned() else { continue };
            if let Some(option) = field.options.iter().find(|option| option.value == chosen) {
                for (target, value) in &option.set {
                    if !fields.contains_key(target) {
                        if let Some(value) = input_text(value) {
                            values.insert(target.clone(), value);
                        }
                    }
                }
            }
        }
        Ok(values)
    }

    /// The profile's seed files, rendered for `profile`, as the hosting
    /// machine writes them: those for the way in `provider` names (with none
    /// named, only those every way gets); a static file's content as it is
    /// (nothing in it read); a template's pieces in order, each filled once
    /// (a value holding `{...}` is never read again), its fields and presets
    /// with the profile's non-secret values, an `{{#if}}` block left out
    /// where its field is blank, and its folders and `{{secret_env_helper}}`
    /// left for the hosting machine to name
    /// ([`pill_proto::integrations_exec::SeedPart::Dir`],
    /// [`pill_proto::integrations_exec::SeedPart::SecretEnvHelper`]).
    /// A secret is never named, and a value holding any control character or
    /// line separator ([`pill_proto::breaks_line`]) is refused.
    pub fn render_seed_files(&self, provider: Option<&str>, fields: &BTreeMap<String, String>, profile: &str) -> Result<Vec<pill_proto::integrations_exec::SeedFile>, String> {
        use pill_proto::integrations_exec::SeedFile;
        let spec = self.profile_spec();
        if spec.seed_files.is_empty() {
            return Ok(Vec::new());
        }
        // The way's values, its preset among them (a way never asks for
        // what its preset fixes); none for a way not known.
        let values = self.profile_values(provider, fields).unwrap_or_default();
        let mut out = Vec::new();
        for seed in spec.seed_files.iter().filter(|seed| seed.is_for(provider)) {
            let at = |why: String| format!("profiles.seed_files {:?}: {why}", seed.path);
            seed_path(&seed.path).map_err(at)?;
            let mut file = SeedFile { path: seed.path.clone(), overwrite: seed.overwrite, ..SeedFile::default() };
            match seed.mode {
                SeedMode::Static => file.content = seed.content.clone(),
                SeedMode::Template => fill_seed_pieces(self.seed_pieces_for(seed).map_err(at)?, &values, profile, &mut file.parts).map_err(at)?,
            }
            out.push(file);
        }
        Ok(out)
    }

    /// `auth.oauth`'s addresses for one profile (`authorize_url`,
    /// `token_url`, `device_url`, `revoke_url`, `discovery_url`), each `{field}` and
    /// `{select.part}` filled with the profile's values and then checked
    /// again whole ([`check_runtime_public_https`]): a value is a plain
    /// name (letters, digits, `.`, `_`, `-`), so none adds a path, a query, a
    /// fragment, a user or another host.
    pub fn oauth_urls(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<BTreeMap<&'static str, String>, String> {
        let way = self.way(provider)?;
        let Some(oauth) = way.oauth else { return Ok(BTreeMap::new()) };
        self.check_given_fields(provider, fields)?;
        let values = self.profile_values(provider, fields)?;
        let mut out = BTreeMap::new();
        for (key, url) in [("authorize_url", oauth.authorize_url.as_ref()), ("token_url", Some(&oauth.token_url)), ("device_url", oauth.device_url.as_ref()), ("revoke_url", oauth.revoke_url.as_ref()), ("discovery_url", oauth.discovery_url.as_ref())] {
            let Some(url) = url else { continue };
            let mut filled = url.clone();
            for (input, part) in placeholders(url) {
                if let Some(chosen) = values.get(&input).filter(|chosen| !chosen.is_empty()) {
                    way.check_select_value(&input, chosen).map_err(|why| format!("auth.oauth.{key}: {why}"))?;
                }
                let (token, value) = match &part {
                    None => (format!("{{{input}}}"), values.get(&input).cloned()),
                    Some(part) => {
                        let chosen = values.get(&input).cloned().unwrap_or_default();
                        let value = way.fields.iter().find(|field| field.name == input).and_then(|field| field.options.iter().find(|option| option.value == chosen)).and_then(|option| option.vars.get(part).cloned());
                        (format!("{{{input}.{part}}}"), value)
                    }
                };
                let value = value.ok_or_else(|| format!("auth.oauth.{key} names {input}, and this profile gives it no value"))?;
                // A `url` field's value is said as its host.
                let value = value.strip_prefix("https://").unwrap_or(&value).trim_end_matches('/').to_owned();
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) || value.contains("..") {
                    return Err(format!("auth.oauth.{key}: {input} is not a plain name (letters, digits, `.`, `_`, `-`), so it never goes into an address"));
                }
                filled = filled.replace(&token, &value);
            }
            check_runtime_public_https(&format!("auth.oauth.{key}"), &filled)?;
            if key == "authorize_url" {
                check_oauth_authorize_url("auth.oauth.authorize_url", &filled)?;
            }
            out.insert(key, filled);
        }
        Ok(out)
    }

    /// The hosted MCP server's address for one profile: `runtime.remote_mcp_url`
    /// with each `{select}` or `{select.part}` filled, in one pass (a value
    /// is never read again for placeholders), from the option the profile
    /// chose (its default where it chose none). Every value is a plain
    /// DNS-safe piece, and the whole address is checked again as the hub
    /// calls it ([`check_runtime_public_https`]). A `text` field is only
    /// ever the one name before a pinned domain ([`PinnedSubdomain`]).
    ///
    /// For a bundle (`runtime.remote_mcp_servers`): its first server's, the
    /// one its sign-in is found at.
    pub fn remote_mcp_url(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<String, String> {
        self.remote_mcp_endpoints(provider, fields)?.into_iter().next().map(|endpoint| endpoint.url).ok_or_else(|| "runtime.remote_mcp_url is missing".to_owned())
    }

    /// Every hosted MCP server one profile reaches, in the manifest's order,
    /// each address filled as [`Self::remote_mcp_url`] fills it: the one of
    /// `runtime.remote_mcp_url` (no id), or each of
    /// `runtime.remote_mcp_servers` (by its id), all behind the profile's
    /// one sign-in, each with the manifest's fixed headers, checked here too
    /// ([`check_remote_mcp_headers`]).
    pub fn remote_mcp_endpoints(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<Vec<RemoteMcpEndpoint>, String> {
        if self.runtime.mode != RuntimeMode::RemoteMcp {
            return Err("this integration is not a hosted MCP server (runtime.mode remote_mcp)".into());
        }
        let headers = &self.runtime.remote_mcp_headers;
        check_remote_mcp_headers(headers)?;
        if let Some(url) = self.runtime.remote_mcp_url.as_deref() {
            return Ok(vec![RemoteMcpEndpoint { id: None, name: None, headers: headers.clone(), url: self.fill_remote_mcp_url("runtime.remote_mcp_url", url, provider, fields)? }]);
        }
        if self.runtime.remote_mcp_servers.is_empty() {
            return Err("runtime.remote_mcp_url is missing".into());
        }
        self.runtime
            .remote_mcp_servers
            .iter()
            .enumerate()
            .map(|(at, server)| {
                let name = server.name.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
                Ok(RemoteMcpEndpoint { id: Some(server.id.clone()), name, headers: headers.clone(), url: self.fill_remote_mcp_url(&format!("runtime.remote_mcp_servers[{at}].url"), &server.url, provider, fields)? })
            })
            .collect()
    }

    /// One hosted server's address (`field`, `url`) for one profile, each
    /// `{select}` or `{select.part}` filled ([`Self::remote_mcp_url`]).
    fn fill_remote_mcp_url(&self, field: &str, url: &str, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<String, String> {
        let way = self.way(provider)?;
        self.check_given_fields(provider, fields)?;
        let values = self.profile_values(provider, fields)?;
        let custom = self.custom_host();
        // The member's own server is said by the field they typed it in
        // (`MCP server URL`), never by the manifest's key: its refusal is
        // shown to them as it is.
        if !custom && self.names_typed_text(url) {
            return self.fill_pinned_subdomain(field, url, &way, &values);
        }
        let server_label = custom.then(|| way.fields.iter().find(|input| matches!(input.field_type, FieldType::Url | FieldType::Host) && placeholders(url).iter().any(|(name, part)| *name == input.name && part.is_none())).map(|input| input.label.trim().to_owned())).flatten().filter(|label| !label.is_empty());
        let said = server_label.as_deref().unwrap_or(field);
        let mut filled = String::with_capacity(url.len());
        let mut last = 0;
        let text = |piece: &str, filled: &mut String| -> Result<(), String> {
            if piece.contains(['{', '}']) {
                return Err(format!("{field} has a brace that is not a {{select}} or {{select.part}} placeholder"));
            }
            filled.push_str(piece);
            Ok(())
        };
        for found in placeholder().captures_iter(url) {
            let Some(whole) = found.get(0) else { continue };
            text(&url[last..whole.start()], &mut filled)?;
            last = whole.end();
            let input = &found[1];
            let part = found.get(2).map(|part| part.as_str());
            // The member's own server (`allow_custom_host`): a `url` or
            // `host` field right after `https://`, a host's port after it.
            if custom && part.is_none() {
                let given = || values.get(input).map(|value| value.trim()).filter(|value| !value.is_empty()).ok_or_else(|| format!("{field} names {input}, and this profile gives it no value"));
                let named = way.fields.iter().find(|field| field.name == input);
                match named.map(|field| field.field_type) {
                    Some(FieldType::Url | FieldType::Host) if filled != "https://" => return Err(format!("{field} names {input} where only a select may go: a server's own address goes right after https://")),
                    Some(FieldType::Url) => {
                        let normal = normalize_custom_host_url(said, given()?)?;
                        filled.push_str(&normal["https://".len()..]);
                        continue;
                    }
                    Some(FieldType::Host) => {
                        let host = given()?;
                        // The address adds its own port (`{host}:{port}`,
                        // `{host}:8089`): one written into the host too
                        // would stack a second.
                        if host.contains(':') && url[whole.end()..].starts_with(':') {
                            return Err(format!("{said} names a port, and the address gives its own: give the host alone"));
                        }
                        filled.push_str(host);
                        continue;
                    }
                    None if way.fields.iter().any(|field| field.field_type == FieldType::Host && field.port.as_ref().is_some_and(|port| port.name == input)) => {
                        let port = given()?;
                        if !(port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port >= 1)) {
                            return Err(format!("{input} is a port: 1 to 65535"));
                        }
                        filled.push_str(port);
                        continue;
                    }
                    _ => {}
                }
            }
            let select = way.fields.iter().find(|field| field.name == input && field.field_type == FieldType::Select).ok_or_else(|| format!("{field} names {input}, which is not a select of this way in"))?;
            let chosen = values.get(input).filter(|value| !value.is_empty()).ok_or_else(|| format!("{field} names {input}, and this profile gives it no value"))?;
            let option = select.options.iter().find(|option| &option.value == chosen).ok_or_else(|| format!("{input} is not one of its options"))?;
            let value = match part {
                Some(part) => option.vars.get(part).ok_or_else(|| format!("{field} names {input}.{part}, and the option {} gives no {part}", option.value))?,
                None => &option.value,
            };
            if !is_dns_token(value) {
                return Err(format!("{field}: {input} is not a plain DNS name piece (letters, digits, `.`, `_`, `-`), so it never goes into the address"));
            }
            filled.push_str(value);
        }
        text(&url[last..], &mut filled)?;
        if custom {
            check_custom_remote_mcp_url(said, &filled)?;
        } else {
            check_runtime_public_https(field, &filled)?;
        }
        Ok(filled)
    }

    /// Whether `url` names a `text` field of any way in whole (`{subdomain}`):
    /// such an address is a [`PinnedSubdomain`] one or refused.
    fn names_typed_text(&self, url: &str) -> bool {
        let found = placeholders(url);
        self.auth.ways().iter().any(|way| way.fields.iter().any(|field| field.field_type == FieldType::Text && found.iter().any(|(input, part)| part.is_none() && *input == field.name)))
    }

    /// Whether `permissions.network` names every host under `parent`, by
    /// that very wildcard (`*.example.com`), never by a wider one.
    fn names_wildcard(&self, parent: &str) -> bool {
        self.permissions.network.iter().any(|host| host.strip_prefix("*.") == Some(parent))
    }

    /// A pinned-subdomain address for one profile: everything the manifest's
    /// check holds ([`Self::check_pinned_subdomain_template`]) that decides
    /// where a call goes is held again here, whatever let the value in (a
    /// field, a default, a preset, an option's `set`).
    fn fill_pinned_subdomain(&self, field: &str, url: &str, way: &AuthWay<'_>, values: &BTreeMap<String, String>) -> Result<String, String> {
        let pinned = pinned_subdomain(url).filter(|pinned| self.names_wildcard(pinned.parent)).ok_or_else(|| format!("{field} is not one typed name before a domain permissions.network names"))?;
        let input = way.fields.iter().find(|input| input.name == pinned.input && input.field_type == FieldType::Text).ok_or_else(|| format!("{field} names {}, which is not a text field of this way in", pinned.input))?;
        let label = values.get(pinned.input).filter(|value| !value.is_empty()).ok_or_else(|| format!("{field} names {}, and this profile gives it no value", pinned.input))?;
        let said = Some(input.label.trim()).filter(|label| !label.is_empty()).unwrap_or(pinned.input);
        pinned.fill(said, label)
    }

    /// The hosts a hosted server's sign-in may name beside the server's own,
    /// where its address is a [`PinnedSubdomain`] one: those
    /// `permissions.network` writes out whole, never one only a `*.` covers
    /// (another company's address under the same domain). None for any other
    /// address, whose hosts the manifest pins.
    pub fn tenant_sign_in_hosts(&self) -> Option<Vec<String>> {
        let url = self.runtime.remote_mcp_url.as_deref().filter(|url| !self.custom_host() && self.names_typed_text(url));
        url.map(|_| self.permissions.network.iter().filter(|host| !host.starts_with("*.")).map(|host| host.to_ascii_lowercase()).collect())
    }

    /// The hosts a hosted server's `remote_mcp_oauth` sign-in may use besides
    /// the server's own, as the owner is shown them: just what the hub holds
    /// it to. At a company's typed subdomain, [`Self::tenant_sign_in_hosts`];
    /// at any other address, what `permissions.network` names, a `*.` as it
    /// is written, less each host the address itself leads to.
    pub fn sign_in_hosts(&self) -> Vec<String> {
        self.tenant_sign_in_hosts().unwrap_or_else(|| {
            let own = self.server_hosts();
            self.permissions.network.iter().map(|host| host.to_ascii_lowercase()).filter(|host| !own.contains(host)).collect()
        })
    }

    /// Every host the manifest's own words put a hosted server at: its
    /// address's, read once for each option of each `select` it names. Parts
    /// of one select are one option's, never mixed: a host no choice leads to
    /// is not the server's.
    fn server_hosts(&self) -> BTreeSet<String> {
        let runtime = &self.runtime;
        let mut hosts = BTreeSet::new();
        for url in runtime.remote_mcp_url.iter().chain(runtime.remote_mcp_servers.iter().map(|server| &server.url)) {
            let found = &placeholders(url);
            let inputs: BTreeSet<&str> = found.iter().map(|(input, _)| input.as_str()).collect();
            let ways = self.auth.ways();
            let mut read = vec![url.clone()];
            for input in inputs {
                let options: &Vec<&FieldOption> = &ways.iter().flat_map(|way| way.fields).filter(|field| field.name == input && field.field_type == FieldType::Select).flat_map(|field| &field.options).collect();
                read = read
                    .iter()
                    .flat_map(|url| {
                        options.iter().filter_map(move |option| {
                            found.iter().filter(|(name, _)| name == input).try_fold(url.clone(), |url, (_, part)| match part {
                                Some(part) => option.vars.get(part).map(|value| url.replace(&format!("{{{input}.{part}}}"), value)),
                                None => Some(url.replace(&format!("{{{input}}}"), &option.value)),
                            })
                        })
                    })
                    .collect();
            }
            hosts.extend(read.iter().map(|url| url_host(url)));
        }
        hosts
    }

    /// Whether the hosted server is the member's own
    /// ([`RemoteMcpApiKeySpec::allow_custom_host`]): a `remote_mcp`
    /// integration one of whose ways in says so. The check holds every way
    /// in to it, and a single server.
    pub fn custom_host(&self) -> bool {
        self.runtime.mode == RuntimeMode::RemoteMcp && self.auth.ways().iter().any(|way| way.remote_mcp_api_key.is_some_and(|spec| spec.allow_custom_host))
    }

    /// Whether `name` is a field a custom-host `runtime.remote_mcp_url`
    /// names whole (`{endpoint}`), its value read as
    /// [`normalize_custom_host_url`] reads it.
    fn custom_host_url_field(&self, name: &str) -> bool {
        self.custom_host() && self.runtime.remote_mcp_url.as_deref().is_some_and(|url| placeholders(url).iter().any(|(input, part)| input == name && part.is_none()))
    }

    /// The OAuth scopes a `remote_mcp_oauth` sign-in at `tier` asks for
    /// (`auth.remote_mcp_oauth.scopes`): none where it names none, and the
    /// server's own are asked for instead. A level the integration does not
    /// offer is refused.
    pub fn remote_mcp_oauth_scopes(&self, provider: Option<&str>, tier: CapabilityTier) -> Result<Vec<String>, String> {
        let way = self.way(provider)?;
        if way.flow != AuthFlow::RemoteMcpOauth {
            return Err("this way in does not sign in with remote_mcp_oauth".into());
        }
        let offered = &self.runtime.capability_tiers;
        if !offered.is_empty() && !offered.contains(&tier) {
            return Err(format!("{} is not a level this integration offers", tier.as_str()));
        }
        Ok(way.remote_mcp_oauth.map(|spec| spec.scopes.for_tier(tier)).unwrap_or_default())
    }

    /// How a `remote_mcp` integration's `api_key_guided` way sends its key
    /// and holds a Read-only grant (`auth.remote_mcp_api_key`, its defaults
    /// filled): never a secret's value, only its name.
    pub fn remote_mcp_api_key(&self, provider: Option<&str>) -> Result<RemoteMcpApiKey, String> {
        let way = self.way(provider)?;
        if self.runtime.mode != RuntimeMode::RemoteMcp || way.flow != AuthFlow::ApiKeyGuided {
            return Err("this way in does not send a hosted MCP server an API key".into());
        }
        let spec = way.remote_mcp_api_key.cloned().unwrap_or_default();
        let secret = match &spec.secret {
            Some(name) => way.secrets.iter().find(|secret| &secret.name == name && secret.kind == SecretKind::Text),
            None => way.secrets.first().filter(|secret| way.secrets.len() == 1 && secret.kind == SecretKind::Text),
        }
        .ok_or("auth.remote_mcp_api_key.secret is not one text secret of this way")?;
        let header = spec.header().ok_or("auth.remote_mcp_api_key.header is not one a key may be sent in")?;
        // The way's own allowlist, else the manifest's Read-only tools
        // (`runtime.tier_tools.read_only`): the check refuses both at once.
        let read_only_tools = if spec.read_only_enforcement() == ApiKeyReadOnlyEnforcement::ToolAllowlist {
            Some(spec.read_only_tools.clone())
        } else {
            self.runtime.tier_tools.as_ref().and_then(|levels| levels.read_only.clone())
        };
        Ok(RemoteMcpApiKey { secret: secret.name.clone(), env: secret.env.clone(), header, auth_scheme: spec.auth_scheme(), read_only_tools, test_tool: way.test_mcp_tool.cloned(), test_reaches_only: spec.test_reaches_only })
    }

    /// One profile's remote-MCP OAuth client: `auth.remote_mcp_oauth` with
    /// its `{field}`s filled from the profile's values and its
    /// `{secret}` from the profile's sealed `secrets` (never from a field),
    /// the redirect address checked ([`check_remote_mcp_redirect_uri`]) and,
    /// left out, its `fallback_redirect_uri`, else `http://127.0.0.1:<port>/`. No error ever repeats a
    /// secret's value.
    pub fn resolve_remote_mcp_oauth_client(&self, provider: Option<&str>, fields: &BTreeMap<String, String>, secrets: &BTreeMap<String, String>, port: u16) -> Result<RemoteMcpOauthClient, String> {
        let way = self.way(provider)?;
        if way.flow != AuthFlow::RemoteMcpOauth {
            return Err("this way in does not sign in with remote_mcp_oauth".into());
        }
        self.check_given_fields(provider, fields)?;
        let values = self.profile_values(provider, fields)?;
        let spec = way.remote_mcp_oauth.cloned().unwrap_or_default();
        let field_value = |written: &str, what: &str| -> Result<String, String> {
            let value = match whole_placeholder(written) {
                Some(input) if way.fields.iter().any(|field| field.name == input) => values.get(&input).cloned().filter(|value| !value.trim().is_empty()).ok_or_else(|| format!("{what} names {input}, and this profile gives it no value"))?,
                Some(input) => return Err(format!("{what} names {input}, which is not a field of this way in")),
                None if written.contains(['{', '}']) => return Err(format!("{what} has a brace that is not one field whole")),
                None => written.to_owned(),
            };
            if value.trim().is_empty() || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(format!("{what} is empty or holds whitespace or a control character"));
            }
            if let Some(input) = whole_placeholder(written) {
                way.check_select_value(&input, &value).map_err(|why| format!("{what}: {why}"))?;
            }
            Ok(value)
        };
        let client_id = spec.client_id.as_deref().map(|written| field_value(written, "auth.remote_mcp_oauth.client_id")).transpose()?;
        let redirect_uri = match spec.redirect_uri.as_deref() {
            Some(written) => field_value(written, "auth.remote_mcp_oauth.redirect_uri")?,
            None if spec.fallback_redirect_uri.is_some() => spec.fallback_redirect_uri.clone().unwrap_or_default(),
            None if port == 0 => return Err("a loopback redirect address needs a port from 1 to 65535".into()),
            None => format!("http://127.0.0.1:{port}/"),
        };
        check_remote_mcp_redirect_uri("auth.remote_mcp_oauth.redirect_uri", &redirect_uri)?;
        let client_secret = match spec.client_secret.as_deref() {
            None => None,
            Some(written) => {
                let name = whole_placeholder(written).filter(|name| way.secrets.iter().any(|secret| &secret.name == name && secret.kind == SecretKind::Text)).ok_or("auth.remote_mcp_oauth.client_secret is not one text secret of this way whole")?;
                let value = secrets.get(&name).filter(|value| !value.is_empty()).ok_or_else(|| format!("the client secret ({name}) is not set for this profile"))?;
                if value.chars().any(|c| c.is_control()) {
                    return Err(format!("the client secret ({name}) holds a control character"));
                }
                Some(value.clone())
            }
        };
        if spec.registration == RemoteMcpClientRegistration::ByoClient && client_id.is_none() {
            return Err("registration byo_client needs a client id".into());
        }
        if let Some(cimd) = &spec.cimd_url {
            check_cimd_url("auth.remote_mcp_oauth.cimd_url", cimd)?;
        }
        Ok(RemoteMcpOauthClient {
            registration: spec.registration,
            cimd_url: spec.cimd_url.clone(),
            client_id,
            client_secret,
            redirect_uri,
            token_endpoint_auth_method: spec.token_endpoint_auth_method,
            read_only_enforcement: spec.read_only_enforcement(),
            token_audiences: spec.token_audiences.clone(),
            allow_issuer_subdomain_audiences: self.built_in,
            allow_named_audiences: self.built_in,
            allow_resource_origin_audiences: self.built_in,
            allow_uuid_audiences: self.built_in,
            sibling_audiences: if self.ships_with_pill() { spec.sibling_audiences.clone() } else { Vec::new() },
            require_granted_scope: spec.require_granted_scope,
            extra_params: spec.extra_params.clone(),
        })
    }

    /// One hosted server's address (`field`): a public `https://` one, or
    /// one whose placeholders name `select` fields alone
    /// ([`Self::check_remote_mcp_url_template`]), or one `text` field as
    /// the one name before a pinned domain
    /// ([`Self::check_pinned_subdomain_template`]; never a bundle's).
    ///
    /// A bundle's (`bundle`) is sent the one sign-in too, so every host it
    /// can be, each of a template's filled in, is one `permissions.network`
    /// names ([`Self::check_bundle_host`]).
    fn check_remote_mcp_address(&self, field: &str, url: &str, bundle: bool, wrong: &mut Vec<String>) {
        if url.contains(['{', '}']) && self.custom_host() && !bundle {
            self.check_custom_remote_mcp_url_template(field, url, wrong);
        } else if !bundle && self.names_typed_text(url) {
            self.check_pinned_subdomain_template(field, url, wrong);
        } else if url.contains(['{', '}']) {
            self.check_remote_mcp_url_template(field, url, bundle, wrong);
        } else if let Err(why) = check_public_https(field, url) {
            wrong.push(why);
        } else if let Err(why) = self.check_bundle_host(field, url, bundle) {
            wrong.push(why);
        }
    }

    /// A bundle's server's address (`bundle`) is on a host
    /// `permissions.network` names: the one sign-in goes to every one of
    /// them, and each host is one the owner reads there. Anything else
    /// passes.
    fn check_bundle_host(&self, field: &str, url: &str, bundle: bool) -> Result<(), String> {
        if !bundle {
            return Ok(());
        }
        let host = url_host(url);
        if self.permissions.allows(&host) {
            Ok(())
        } else {
            Err(format!("{field} is on {host}, which permissions.network does not name: every server of a bundle is sent its sign-in"))
        }
    }

    /// `runtime.remote_mcp_servers`: one to [`REMOTE_MCP_SERVERS_MOST`]
    /// servers, each id a plain one ([`is_remote_mcp_server_id`]) and
    /// named once, each address checked as `runtime.remote_mcp_url` is and
    /// named once, each name a short line.
    fn check_remote_mcp_servers(&self, wrong: &mut Vec<String>) {
        const FIELD: &str = "runtime.remote_mcp_servers";
        let servers = &self.runtime.remote_mcp_servers;
        if servers.len() > REMOTE_MCP_SERVERS_MOST {
            wrong.push(format!("{FIELD} names {} servers: at most {REMOTE_MCP_SERVERS_MOST}", servers.len()));
        }
        let mut ids: Vec<&str> = Vec::new();
        let mut urls: Vec<&str> = Vec::new();
        for (at, server) in servers.iter().enumerate() {
            if !is_remote_mcp_server_id(&server.id) {
                wrong.push(format!("{FIELD}[{at}].id {:?} is not a lowercase letter, then lowercase letters and digits (no `-` or `_`), at most 24", server.id));
            } else if ids.contains(&server.id.as_str()) {
                wrong.push(format!("{FIELD}[{at}].id {:?} is named twice", server.id));
            }
            ids.push(&server.id);
            if let Some(name) = &server.name {
                if name.trim().is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
                    wrong.push(format!("{FIELD}[{at}].name is one line of 1 to 64 characters"));
                }
            }
            if urls.contains(&server.url.as_str()) {
                wrong.push(format!("{FIELD}[{at}].url names a server already named"));
            }
            urls.push(&server.url);
            // The one sign-in goes to every one of them: each host it can
            // be is one the owner reads in permissions.network.
            self.check_remote_mcp_address(&format!("{FIELD}[{at}].url"), &server.url, true, wrong);
        }
    }

    /// A `runtime.remote_mcp_url` with placeholders: each one a `select`
    /// of every way in (`{region}`, `{region.tld}`), never a free-text,
    /// `url`, `host`, `email` or secret input, so every host it can reach
    /// is pinned by the manifest; every value a plain DNS-safe piece; and
    /// every address it can read as a public `https://` one, held as the
    /// hub holds it when it calls ([`check_runtime_public_https`]).
    ///
    /// A bundle's (`bundle`): every address it can read as is on a host
    /// `permissions.network` names ([`Self::check_bundle_host`]).
    fn check_remote_mcp_url_template(&self, field: &str, url: &str, bundle: bool, wrong: &mut Vec<String>) {
        let ways = self.auth.ways();
        if ways.is_empty() {
            return wrong.push(format!("{field} names inputs, and auth names no way in to ask for them"));
        }
        let found = placeholders(url);
        if found.is_empty() || url.matches('{').count() != found.len() || url.matches('}').count() != found.len() {
            return wrong.push(format!("{field} {url:?} has a brace that is not a {{select}} or {{select.part}} placeholder"));
        }
        for way in &ways {
            let at = way.at();
            let mut bad = false;
            for (input, part) in &found {
                let named = match part {
                    Some(part) => format!("{input}.{part}"),
                    None => input.clone(),
                };
                let Some(select) = way.fields.iter().find(|field| &field.name == input) else {
                    wrong.push(format!("{field} names {named}, which {at} does not ask for as a field"));
                    bad = true;
                    continue;
                };
                if select.field_type != FieldType::Select {
                    wrong.push(format!("{field} names {named}, and {input} is not a select: a remote MCP's address is filled only from the options a select offers, so every host it reaches is pinned"));
                    bad = true;
                    continue;
                }
                for option in &select.options {
                    let value = match part {
                        Some(part) => option.vars.get(part),
                        None => Some(&option.value),
                    };
                    if let Some(value) = value.filter(|value| !is_dns_token(value)) {
                        wrong.push(format!("{field} names {named}, and option {} gives {value:?}: each is a plain DNS name piece (letters, digits, `.`, `_`, `-`, no `..`, no `.` at either end)", option.value));
                        bad = true;
                    }
                }
            }
            if bad {
                continue;
            }
            let before = wrong.len();
            WayInputs::of(way).check_url(field, url, true, wrong);
            if wrong.len() != before {
                continue;
            }
            // Every address it reads as: bounded by check_url's caps above.
            let mut candidates = vec![url.to_owned()];
            let mut distinct: Vec<&(String, Option<String>)> = Vec::new();
            for token in &found {
                if !distinct.contains(&token) {
                    distinct.push(token);
                }
            }
            for (input, part) in distinct {
                let Some(select) = way.fields.iter().find(|field| &field.name == input) else { continue };
                let (token, values): (String, Vec<&str>) = match part {
                    Some(part) => (format!("{{{input}.{part}}}"), select.options.iter().filter_map(|option| option.vars.get(part).map(String::as_str)).collect()),
                    None => (format!("{{{input}}}"), select.options.iter().map(|option| option.value.as_str()).collect()),
                };
                candidates = candidates.iter().flat_map(|candidate| values.iter().map(|value| candidate.replace(&token, value)).collect::<Vec<_>>()).collect();
            }
            for candidate in candidates {
                if let Err(why) = check_runtime_public_https(field, &candidate).and_then(|()| self.check_bundle_host(field, &candidate, bundle)) {
                    wrong.push(format!("{why} (as {url:?} reads with its placeholders filled in)"));
                    break;
                }
            }
        }
    }

    /// A `runtime.remote_mcp_url` that names a `text` field: a vendor that
    /// gives each company its own subdomain
    /// (`https://{subdomain}.example.com/mcp`, [`pinned_subdomain`]). For
    /// every way in, the field is required and has a `pattern` that takes
    /// one DNS label alone ([`NOT_ONE_LABEL`]), and `permissions.network`
    /// names `*.` and that very domain, so the owner reads there that a
    /// profile picks the subdomain.
    fn check_pinned_subdomain_template(&self, field: &str, url: &str, wrong: &mut Vec<String>) {
        let Some(pinned) = pinned_subdomain(url) else {
            return wrong.push(format!("{field} {url:?} names a text field, which is not a select: a typed value goes in once, as the one name right after https:// and before a fixed domain of two or more names (https://{{subdomain}}.example.com/mcp), with a fixed path and no other placeholder"));
        };
        let input = pinned.input;
        if !self.names_wildcard(pinned.parent) {
            wrong.push(format!("{field} is on any name under {}, and permissions.network does not name *.{}", pinned.parent, pinned.parent));
        }
        if let Err(why) = pinned.fill(field, "example") {
            wrong.push(why);
        }
        for way in self.auth.ways() {
            let at = way.at();
            let Some(named) = way.fields.iter().find(|field| field.name == input) else {
                wrong.push(format!("{field} names {input}, which {at} does not ask for as a field"));
                continue;
            };
            if named.field_type != FieldType::Text {
                wrong.push(format!("{field} names {input}, which is not a text field of {at}: every way in types the same name"));
                continue;
            }
            if !named.required {
                wrong.push(format!("{field} names {input}, an optional field of {at}: the server's address is required"));
            }
            if named.default.as_deref().is_some_and(|default| !is_dns_label(default)) {
                wrong.push(format!("{field} names {input}, whose default in {at} is not one DNS label"));
            }
            if named.pattern.is_none() {
                wrong.push(format!("{field} names {input}, and {at} gives it no pattern: it takes one DNS label alone (^[a-z0-9](?:[a-z0-9-]{{0,61}}[a-z0-9])?$)"));
                continue;
            }
            let long = "a".repeat(64);
            let taken = NOT_ONE_LABEL.iter().copied().chain([long.as_str()]).find(|value| check_field_value(named, value).is_ok());
            if let Some(taken) = taken {
                wrong.push(format!("{field} names {input}, whose pattern in {at} takes {taken:?}: it takes one DNS label alone (^[a-z0-9](?:[a-z0-9-]{{0,61}}[a-z0-9])?$)"));
            }
        }
    }

    /// A custom-host `runtime.remote_mcp_url`
    /// ([`RemoteMcpApiKeySpec::allow_custom_host`]), for every way in: a
    /// literal `https://`, then one required `url` or `host` field whole
    /// (`https://{endpoint}`, `https://{server}/fixed/path`), a host
    /// followed by its own port (`https://{host}:{port}/services/mcp`) or a
    /// written one, then a fixed path; any other placeholder a `select`
    /// (never `text`, an `email` or a secret). Every address it can read as,
    /// a sample host in place of the member's, is held as the hub holds the
    /// one it calls ([`check_custom_remote_mcp_url`]).
    fn check_custom_remote_mcp_url_template(&self, field: &str, url: &str, wrong: &mut Vec<String>) {
        if url.len() > URL_LENGTH_MOST {
            return wrong.push(format!("{field} is {} bytes long: an address is at most {URL_LENGTH_MOST}", url.len()));
        }
        if !url.starts_with("https://") {
            return wrong.push(format!("{field} {url:?} is not an https:// address"));
        }
        let found = placeholders(url);
        if url.matches('{').count() != found.len() || url.matches('}').count() != found.len() {
            return wrong.push(format!("{field} {url:?} has a brace that is not a {{input}} or {{select.part}} placeholder"));
        }
        let mut distinct: Vec<(String, Option<String>)> = Vec::new();
        for token in found {
            if !distinct.contains(&token) {
                distinct.push(token);
            }
        }
        if distinct.len() > URL_PLACEHOLDERS_MOST {
            return wrong.push(format!("{field} {url:?} names more than {URL_PLACEHOLDERS_MOST} inputs: at most {URL_PLACEHOLDERS_MOST}"));
        }
        for way in self.auth.ways() {
            let at = way.at();
            let before = wrong.len();
            let mut servers = 0;
            let mut fills: Vec<(String, Vec<String>)> = Vec::new();
            for (input, part) in &distinct {
                let token = match part {
                    Some(part) => format!("{{{input}.{part}}}"),
                    None => format!("{{{input}}}"),
                };
                let named = way.fields.iter().find(|field| &field.name == input);
                let values: Vec<String> = match (named, part) {
                    (Some(select), Some(part)) if select.field_type == FieldType::Select && !select.options.is_empty() && select.options.iter().all(|option| option.vars.contains_key(part)) => select.options.iter().map(|option| option.vars[part].clone()).collect(),
                    (_, Some(part)) => {
                        wrong.push(format!("{field} names {input}.{part}, and {input} is not a select of {at} whose every option gives {part} in vars"));
                        continue;
                    }
                    (Some(select), None) if select.field_type == FieldType::Select => select.options.iter().map(|option| option.value.clone()).collect(),
                    (Some(server), None) if matches!(server.field_type, FieldType::Url | FieldType::Host) => {
                        servers += 1;
                        if !server.required {
                            wrong.push(format!("{field} names {input}, an optional field of {at}: the server's address is required"));
                        }
                        if url.matches(token.as_str()).count() != 1 || !url["https://".len()..].starts_with(&token) {
                            wrong.push(format!("{field} names {input} other than once, right after https://: the member's server goes there alone, never into a subdomain, a path or a query"));
                            continue;
                        }
                        let after = &url["https://".len() + token.len()..];
                        let port_given = server.port.as_ref().map(|port| format!(":{{{}}}", port.name));
                        let rest = match (server.field_type, after.strip_prefix(':')) {
                            (FieldType::Host, Some(_)) => match port_given.as_deref().and_then(|own| after.strip_prefix(own)) {
                                Some(rest) => rest,
                                None => after[1..].trim_start_matches(|c: char| c.is_ascii_digit()),
                            },
                            _ => after,
                        };
                        if !(rest.is_empty() || rest.starts_with('/')) {
                            wrong.push(format!("{field} {url:?} follows {input} with something other than {}a path", if server.field_type == FieldType::Host { "its port or " } else { "" }));
                        }
                        vec!["mcp.example.com".into()]
                    }
                    (Some(other), None) => {
                        wrong.push(format!("{field} names {input}, a {} field of {at}: the member's server is a url or host field, anything else a select", match other.field_type {
                            FieldType::Email => "email",
                            _ => "text",
                        }));
                        continue;
                    }
                    (None, None) => match way.fields.iter().find(|field| field.field_type == FieldType::Host && field.port.as_ref().is_some_and(|port| &port.name == input)) {
                        Some(host) if url.matches(token.as_str()).count() == 1 && url.contains(&format!("{{{}}}:{token}", host.name)) => vec!["8443".into()],
                        Some(host) => {
                            wrong.push(format!("{field} names {input}, the port of {}, other than once right after it ({{{}}}:{token})", host.name, host.name));
                            continue;
                        }
                        None if way.input_names().contains(&input.as_str()) => {
                            wrong.push(format!("{field} names {input}, a secret or a port of no host field: only a field's value goes into an address"));
                            continue;
                        }
                        None => {
                            wrong.push(format!("{field} names {input}, which {at} does not ask for as a field"));
                            continue;
                        }
                    },
                };
                if let Some(value) = values.iter().find(|value| !is_dns_token(value)) {
                    wrong.push(format!("{field} names {input}, and it gives {value:?}: each is a plain DNS name piece (letters, digits, `.`, `_`, `-`, no `..`, no `.` at either end)"));
                    continue;
                }
                if values.len() > SELECT_OPTIONS_MOST {
                    wrong.push(format!("{field} names {input}, a select of {} options: at most {SELECT_OPTIONS_MOST}", values.len()));
                    continue;
                }
                fills.push((token, values));
            }
            if servers != 1 {
                wrong.push(format!("{field} {url:?} names {servers} url or host fields of {at}: a custom-host address names one, right after https://"));
            }
            if wrong.len() != before {
                continue;
            }
            let mut candidates = vec![url.to_owned()];
            for (token, values) in &fills {
                candidates = candidates.iter().flat_map(|candidate| values.iter().map(|value| candidate.replace(token.as_str(), value)).collect::<Vec<_>>()).collect();
                if candidates.len() > URL_CANDIDATES_MOST {
                    wrong.push(format!("{field} {url:?} reads more than {URL_CANDIDATES_MOST} ways with its placeholders filled in"));
                    break;
                }
            }
            if wrong.len() != before {
                continue;
            }
            for candidate in candidates {
                if let Err(why) = check_custom_remote_mcp_url(field, &candidate) {
                    wrong.push(format!("{why} (as {url:?} reads with its placeholders filled in)"));
                    break;
                }
            }
        }
    }

    /// `auth.remote_mcp_api_key`, and an `api_key_guided` way of a
    /// `remote_mcp` integration whether it says one or not: only there; a
    /// secret sent that is one text secret of the way (its only one where
    /// none is named), a header on [`REMOTE_MCP_API_KEY_HEADERS`], a scheme
    /// only in `authorization`, a Read-only grant held by an allowlist only where it names its tools,
    /// and a probe a Read-only grant may call. Nothing that runs a program:
    /// no `test_args`, `login_args` or `logout_args`.
    fn check_remote_mcp_api_key(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let remote_key = self.runtime.mode == RuntimeMode::RemoteMcp && way.flow == AuthFlow::ApiKeyGuided;
        let at = way.at();
        let here = format!("{at}.remote_mcp_api_key");
        if !remote_key {
            if way.remote_mcp_api_key.is_some() {
                wrong.push(format!("{here} is only for flow api_key_guided on runtime.mode remote_mcp"));
            }
            return;
        }
        for (field, present) in [("test_args", !way.test_args.is_empty()), ("test_cleanup_args", !way.test_cleanup_args.is_empty()), ("login_args", !way.login_args.is_empty()), ("logout_args", !way.logout_args.is_empty())] {
            if present {
                wrong.push(format!("{at}.{field} runs a program: a remote_mcp integration runs none (prove the key with test_mcp_tool)"));
            }
        }
        let spec = way.remote_mcp_api_key.cloned().unwrap_or_default();
        let text = |secret: &&AuthSecret| secret.kind == SecretKind::Text;
        match &spec.secret {
            Some(name) => match way.secrets.iter().find(|secret| &secret.name == name) {
                Some(secret) if text(&secret) && secret.required => {}
                Some(_) => wrong.push(format!("{here}.secret {name} is a file or an optional secret: the key sent is a required text secret")),
                None => wrong.push(format!("{here}.secret names {name}, which is not a secret of this way")),
            },
            None if way.secrets.len() == 1 && way.secrets.iter().all(|secret| text(&secret) && secret.required) => {}
            None => wrong.push(format!("{here}.secret: name the secret sent (this way does not have one required text secret alone)")),
        }
        if spec.header().is_none() {
            wrong.push(format!("{here}.header {:?} is not a header a key may be sent in: one of {}, in lower case", spec.header.as_deref().unwrap_or_default(), REMOTE_MCP_API_KEY_HEADERS.join(", ")));
        }
        if spec.auth_scheme.is_some() && spec.header() != Some("authorization") {
            wrong.push(format!("{here}.auth_scheme is only for header authorization: every other header carries the key bare"));
        }
        let allowlist = spec.read_only_enforcement() == ApiKeyReadOnlyEnforcement::ToolAllowlist;
        if allowlist && spec.read_only_tools.is_empty() {
            wrong.push(format!("{here}.read_only_enforcement tool_allowlist needs read_only_tools: the tools a Read-only grant may call"));
        }
        if !allowlist && !spec.read_only_tools.is_empty() {
            wrong.push(format!("{here}.read_only_tools is only for read_only_enforcement tool_allowlist"));
        }
        if spec.read_only_tools.len() > READ_ONLY_TOOLS_MOST {
            wrong.push(format!("{here}.read_only_tools names more than {READ_ONLY_TOOLS_MOST} tools"));
        }
        unique(&format!("{here}.read_only_tools"), &spec.read_only_tools, wrong);
        for name in spec.read_only_tools.iter().filter(|name| !is_tool_name(name)) {
            wrong.push(format!("{here}.read_only_tools {name:?} is not a tool's name (1 to 128 letters, digits, _, - or .)"));
        }
        if allowlist && !self.runtime.capability_tiers.is_empty() && !self.runtime.capability_tiers.contains(&CapabilityTier::ReadOnly) {
            wrong.push(format!("{here}.read_only_tools holds a Read-only grant, and runtime.capability_tiers does not offer read_only"));
        }
        // The probe runs at every level, Read-only too: a tool a Read-only
        // grant may call, never one that changes anything.
        if let (Some(tool), true) = (way.test_mcp_tool, allowlist) {
            if !spec.read_only_tools.contains(&tool.name) {
                wrong.push(format!("{at}.test_mcp_tool {} is not among {here}.read_only_tools: the key is proved with a read", tool.name));
            }
        }
    }

    /// `auth.remote_mcp_oauth`: only for `remote_mcp_oauth`; a client id
    /// written out or one field whole; a client secret only ever one text
    /// secret whole; a redirect address on this machine or a public
    /// `https://` one; a registration that has what it needs; scopes that
    /// are scope tokens, per level only at levels offered; plain
    /// `extra_params` that are never the sign-in's own; and a Read-only
    /// grant held by scopes only where the integration offers Read-only and
    /// names its scopes.
    fn check_remote_mcp_oauth(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let Some(spec) = way.remote_mcp_oauth else { return };
        let here = format!("{}.remote_mcp_oauth", way.at());
        if way.flow != AuthFlow::RemoteMcpOauth {
            return wrong.push(format!("{here} is only for flow remote_mcp_oauth"));
        }
        let field_named = |input: &str| way.fields.iter().any(|field| field.name == input);
        if let Some(url) = &spec.cimd_url {
            if let Err(why) = check_cimd_url(&format!("{here}.cimd_url"), url) {
                wrong.push(why);
            }
        }
        if let Some(client) = &spec.client_id {
            match whole_placeholder(client) {
                Some(input) if field_named(&input) => {}
                Some(input) => wrong.push(format!("{here}.client_id names {input}, which is not a non-secret field of this way")),
                None if client.contains(['{', '}']) => wrong.push(format!("{here}.client_id: a client id is written out, or is one field of this way, whole: {{client_id}}")),
                None if client.trim().is_empty() || client.chars().any(|c| c.is_control() || c.is_whitespace()) => wrong.push(format!("{here}.client_id is empty or holds whitespace or a control character")),
                None => {}
            }
        }
        if let Some(secret) = &spec.client_secret {
            match whole_placeholder(secret) {
                Some(input) if way.secrets.iter().any(|s| s.name == input && s.kind == SecretKind::Text) => {}
                Some(input) => wrong.push(format!("{here}.client_secret names {input}, which is not a text secret of this way")),
                None => wrong.push(format!("{here}.client_secret is a secret written in the manifest: name one text secret of this way whole ({{client_secret}})")),
            }
            if spec.client_id.is_none() {
                wrong.push(format!("{here}.client_secret belongs to a client: give client_id too"));
            }
        }
        if let Some(uri) = &spec.redirect_uri {
            match whole_placeholder(uri) {
                Some(input) if field_named(&input) => {}
                Some(input) => wrong.push(format!("{here}.redirect_uri names {input}, which is not a non-secret field of this way")),
                None if uri.contains(['{', '}']) => wrong.push(format!("{here}.redirect_uri is written out, or is one field of this way whole")),
                None => {
                    if let Err(why) = check_remote_mcp_redirect_uri(&format!("{here}.redirect_uri"), uri) {
                        wrong.push(why);
                    }
                }
            }
        }
        if let Some(uri) = &spec.fallback_redirect_uri {
            if let Err(why) = check_fallback_redirect_uri(&format!("{here}.fallback_redirect_uri"), uri) {
                wrong.push(why);
            }
            if spec.redirect_uri.is_some() {
                wrong.push(format!("{here}.fallback_redirect_uri stands in for the hub's own callback, and {here}.redirect_uri is the only address used: name one"));
            }
            if !self.ships_with_pill() {
                wrong.push(format!("{here}.fallback_redirect_uri is a built-in's alone: leave it out, and http://127.0.0.1:51180/ stands in"));
            }
            if spec.client_id.is_none() {
                wrong.push(format!("{here}.fallback_redirect_uri is for a client the member registers it with: give client_id too"));
            }
        }
        match spec.token_endpoint_auth_method {
            Some(TokenEndpointAuthMethod::None) if spec.client_secret.is_some() => wrong.push(format!("{here}.token_endpoint_auth_method none sends no secret: leave client_secret out, or name how it is sent")),
            Some(method) if method.uses_secret() && spec.client_secret.is_none() => wrong.push(format!("{here}.token_endpoint_auth_method {} sends a client secret, and client_secret is not given", method.as_str())),
            _ => {}
        }
        match spec.registration {
            RemoteMcpClientRegistration::ByoClient => {
                if spec.client_id.is_none() {
                    wrong.push(format!("{here}.registration byo_client needs client_id"));
                }
                if spec.cimd_url.is_some() {
                    wrong.push(format!("{here}.registration byo_client uses its own client: leave cimd_url out"));
                }
            }
            RemoteMcpClientRegistration::Cimd => {
                if spec.cimd_url.is_none() {
                    wrong.push(format!("{here}.registration cimd needs cimd_url"));
                }
                if spec.client_secret.is_some() {
                    wrong.push(format!("{here}.registration cimd is a public client: it takes no client_secret"));
                }
                if spec.client_id.is_some() {
                    wrong.push(format!("{here}.registration cimd: the document's address is the client id, so leave client_id out"));
                }
                if spec.token_endpoint_auth_method.is_some_and(|method| method != TokenEndpointAuthMethod::None) {
                    wrong.push(format!("{here}.registration cimd is a public client: token_endpoint_auth_method is none (PKCE alone)"));
                }
            }
            RemoteMcpClientRegistration::Dcr => {
                if spec.client_id.is_some() || spec.client_secret.is_some() {
                    wrong.push(format!("{here}.registration dcr registers a client of its own: leave client_id and client_secret out"));
                }
            }
            RemoteMcpClientRegistration::Auto => {}
        }
        match &spec.scopes {
            OauthScopes::List(scopes) => unique(&format!("{here}.scopes"), scopes, wrong),
            OauthScopes::Levels(levels) => self.check_levels(&format!("{here}.scopes"), levels, wrong),
        }
        let all_scopes: Vec<&String> = match &spec.scopes {
            OauthScopes::List(scopes) => scopes.iter().collect(),
            OauthScopes::Levels(levels) => CapabilityTier::ALL.iter().flat_map(|tier| levels.at(*tier)).collect(),
        };
        unique(&format!("{here}.token_audiences"), &spec.token_audiences, wrong);
        for audience in &spec.token_audiences {
            // Neither is on a host for permissions.network to hold.
            if self.built_in && (is_named_token_audience(audience) || is_uuid_token_audience(audience)) {
                continue;
            }
            match check_token_audience(&format!("{here}.token_audiences"), audience) {
                Ok(host) if !self.permissions.allows(&host) => wrong.push(format!("{here}.token_audiences {audience:?} is on {host}, which permissions.network does not name")),
                Ok(_) => {}
                Err(why) => wrong.push(why),
            }
        }
        self.check_sibling_audiences(&format!("{here}.sibling_audiences"), &spec.sibling_audiences, wrong);
        if let Some(scope) = all_scopes.iter().find(|scope| !is_scope_token(scope)) {
            wrong.push(format!("{here}.scopes has {scope:?}, which is not one OAuth scope (printable, no space, quote or backslash)"));
        }
        wrong.extend(check_oauth_extra_params(&format!("{here}.extra_params"), &spec.extra_params, REMOTE_MCP_OAUTH_OWN_PARAMS));
        let enforcement = serde_json::to_value(spec.read_only_enforcement()).ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default();
        if spec.require_granted_scope && !matches!(spec.read_only_enforcement(), ReadOnlyEnforcement::OauthScopes | ReadOnlyEnforcement::Both) {
            wrong.push(format!("{here}.require_granted_scope is for a Read-only grant held by scopes: read_only_enforcement {enforcement} checks no granted scope (use oauth_scopes or both)"));
        }
        if matches!(spec.read_only_enforcement(), ReadOnlyEnforcement::OauthScopes | ReadOnlyEnforcement::Both) {
            if !self.runtime.capability_tiers.contains(&CapabilityTier::ReadOnly) {
                wrong.push(format!("{here}.read_only_enforcement {enforcement} holds a Read-only grant, and runtime.capability_tiers does not offer read_only"));
            }
            if !matches!(&spec.scopes, OauthScopes::Levels(levels) if levels.given(CapabilityTier::ReadOnly).is_some()) {
                wrong.push(format!("{here}.read_only_enforcement {enforcement} needs scopes per level with read_only's own list"));
            }
        }
    }

    /// Whether this is an integration Pill ships: marked `built_in`, and of
    /// a tier no plugin of the owner's wears.
    fn ships_with_pill(&self) -> bool {
        self.built_in && self.tier != IntegrationTier::Custom
    }

    /// `auth.remote_mcp_oauth.sibling_audiences`: a built-in's alone, each
    /// address written out whole on a host `permissions.network` names, no
    /// pair twice, and one pinned issuer at most for a server. Servers and
    /// audiences are told apart as the hub compares them
    /// ([`canonical_audience`]), so another spelling of one is no way past
    /// either; a pinned issuer is told apart byte for byte, as the hub
    /// matches it.
    fn check_sibling_audiences(&self, field: &str, pairs: &[SiblingAudience], wrong: &mut Vec<String>) {
        if pairs.is_empty() {
            return;
        }
        if !self.ships_with_pill() {
            wrong.push(format!("{field} is a built-in's alone: leave it out"));
        }
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        let mut pinned: BTreeMap<String, &str> = BTreeMap::new();
        for pair in pairs {
            for (name, url) in [("resource", Some(&pair.resource)), ("audience", Some(&pair.audience)), ("issuer", pair.issuer.as_ref())] {
                let Some(url) = url else { continue };
                match check_token_audience(&format!("{field}.{name}"), url) {
                    Ok(host) if !self.permissions.allows(&host) => wrong.push(format!("{field}.{name} {url:?} is on {host}, which permissions.network does not name")),
                    Ok(_) => {}
                    Err(why) => wrong.push(why),
                }
            }
            let resource = canonical_audience(&pair.resource);
            if !seen.insert((resource.clone(), canonical_audience(&pair.audience))) {
                wrong.push(format!("{field} lists {:?} for {:?} twice", pair.audience, pair.resource));
            }
            if let Some(issuer) = pair.issuer.as_deref() {
                if *pinned.entry(resource).or_insert(issuer) != issuer {
                    wrong.push(format!("{field} pins two issuers for {:?}: a server has one at most", pair.resource));
                }
            }
        }
    }

    /// Its place in the catalog (wiki `architecture/integrations` 2.2): a
    /// shelf of its category, a name that reads in a sentence, other names
    /// that are true, and, for a built-in, a line held to the catalog's
    /// rules. A custom plugin is named and listed the same way, and keeps
    /// the schema's 90-character line.
    fn check_catalog(&self, wrong: &mut Vec<String>) {
        let shelves = self.category.subcategories();
        match &self.subcategory {
            Some(sub) if shelves.is_empty() => wrong.push(format!("subcategory {sub:?}: {} has no shelves, leave it out", self.category.as_str())),
            Some(sub) if !shelves.iter().any(|(id, _)| id == sub) => {
                wrong.push(format!("subcategory {sub:?} is not a shelf of {} ({})", self.category.as_str(), shelves.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", ")))
            }
            _ => {}
        }
        if let Some(display) = &self.display_name {
            if display.trim().is_empty() || display.trim() != display {
                wrong.push("display_name is empty or starts or ends with a space".into());
            } else if display.chars().count() > DISPLAY_NAME_MOST {
                wrong.push(format!("display_name {display:?} is longer than {DISPLAY_NAME_MOST} characters"));
            }
        }
        if self.aliases.len() > ALIASES_MOST {
            wrong.push(format!("aliases lists {}: at most {ALIASES_MOST}", self.aliases.len()));
        }
        let mut seen = BTreeSet::new();
        let names: Vec<String> = std::iter::once(&self.name).chain(self.display_name.iter()).map(|name| name.to_lowercase()).collect();
        for alias in &self.aliases {
            if alias.trim().is_empty() || alias.trim() != alias {
                wrong.push(format!("aliases {alias:?} is empty or starts or ends with a space"));
            } else if alias.chars().count() > ALIAS_MOST {
                wrong.push(format!("aliases {alias:?} is longer than {ALIAS_MOST} characters"));
            }
            let lower = alias.to_lowercase();
            if names.contains(&lower) {
                wrong.push(format!("aliases {alias:?} repeats its name"));
            }
            if !seen.insert(lower) {
                wrong.push(format!("aliases lists {alias:?} twice (case aside)"));
            }
        }
        if let Some(about) = &self.about {
            if about.trim().is_empty() {
                wrong.push("about is empty: leave it out or say what sets it apart".into());
            } else if about.trim() != about {
                wrong.push("about starts or ends with a space".into());
            } else if about.chars().count() > ABOUT_MOST {
                wrong.push(format!("about is longer than {ABOUT_MOST} characters"));
            } else if !about.ends_with(['.', '?', '!']) {
                wrong.push("about is one whole sentence: end it with a stop".into());
            }
        }
        if let Some(instead) = &self.instead {
            if !reverse_dns().is_match(&instead.id) {
                wrong.push(format!("instead.id {:?} is not an integration id", instead.id));
            } else if instead.id == self.id {
                wrong.push("instead.id names this integration: it names the one this is taken for".into());
            }
            if instead.says.trim().is_empty() {
                wrong.push("instead.says is empty".into());
            } else if instead.says.trim() != instead.says {
                wrong.push("instead.says starts or ends with a space".into());
            } else if instead.says.ends_with(['.', ',', ':']) {
                wrong.push("instead.says stops before the other entry's name, which is added as its link: no stop at its end".into());
            }
        }
        if self.built_in {
            self.check_built_in_words(wrong);
        }
    }

    /// A built-in's line and name, as a member reads them (wiki 2.2.1).
    fn check_built_in_words(&self, wrong: &mut Vec<String>) {
        let Some(summary) = self.summary.as_deref().filter(|summary| !summary.trim().is_empty()) else {
            return wrong.push("a built-in integration has a summary: the line under its name".into());
        };
        check_line("summary of a built-in", summary, BUILT_IN_SUMMARY_MOST, wrong);
        for (field, text) in [("summary", Some(summary)), ("display_name", self.display_name.as_deref())] {
            for word in text.map(banned_words).unwrap_or_default() {
                wrong.push(format!("{field} of a built-in says {word:?}: a tool, protocol or kind of program goes in aliases and under What runs, never in what a member reads"));
            }
        }
        // Named by its job: the tool's own name is said under "What runs"
        // and in search, never in the line under the job's name.
        if self.display_name.is_some() {
            for tool in std::iter::once(self.name.as_str()).chain(self.binary_name.as_deref()) {
                if contains_word(summary, tool) {
                    wrong.push(format!("summary names {tool:?}: an integration named by its job never names its tool in what a member reads"));
                }
            }
        }
    }

    fn check_auth(&self, wrong: &mut Vec<String>) {
        let auth = &self.auth;
        let profiles = self.profile_spec();
        let profile_vars: BTreeSet<String> = profiles.config_dir_env.iter().chain(profiles.profile_env_var.iter()).chain(profiles.session_scope_env.iter()).cloned().collect();
        match (auth.providers.is_empty(), auth.flow.is_some()) {
            (true, false) => wrong.push("auth names no flow: give auth.flow, or two or more auth.providers".into()),
            (false, _) if auth.says_a_way() => wrong.push("auth gives both a way in (flow and its keys) and auth.providers: with providers, flow and its keys move into each provider".into()),
            (false, _) if auth.providers.len() < 2 => wrong.push("auth.providers lists one way in: give two or more, or use auth.flow".into()),
            _ => {}
        }
        if auth.providers.is_empty() && auth.providers_label.is_some() {
            wrong.push("auth.providers_label labels a choice of auth.providers, and there are none".into());
        }
        if let Some(legacy) = auth.legacy_provider.as_deref() {
            if auth.providers.is_empty() {
                wrong.push("auth.legacy_provider names the way a profile from before auth.providers signs in with, and there are none".into());
            } else if !auth.providers.iter().any(|provider| provider.id == legacy) {
                wrong.push(format!("auth.legacy_provider {legacy:?} is not one of auth.providers"));
            }
        }
        check_nonblank("auth.providers_label", auth.providers_label.as_deref(), wrong);
        let mut ids = BTreeSet::new();
        for provider in &auth.providers {
            if !provider_id().is_match(&provider.id) {
                wrong.push(format!("auth.providers id {:?} is not lower-case words joined by - or _", provider.id));
            } else if !ids.insert(provider.id.as_str()) {
                wrong.push(format!("auth.providers lists {} twice", provider.id));
            }
            if provider.name.trim().is_empty() {
                wrong.push(format!("auth.providers[{}] has no name", provider.id));
            }
            check_nonblank(&format!("auth.providers[{}] note", provider.id), provider.note.as_deref(), wrong);
            if let Some(instead) = &provider.instead {
                let at = format!("auth.providers[{}].instead", provider.id);
                if !reverse_dns().is_match(&instead.id) {
                    wrong.push(format!("{at}.id {:?} is not an integration id", instead.id));
                } else if instead.id == self.id {
                    wrong.push(format!("{at}.id names this integration: it names another one to recommend"));
                }
                let before = wrong.len();
                check_hint_line(&format!("{at}.says"), &instead.says, PROVIDER_INSTEAD_SAYS_MOST, wrong);
                if wrong.len() == before && !instead.says.ends_with(['.', '?', '!']) {
                    wrong.push(format!("{at}.says is one whole sentence: end it with a stop"));
                }
            }
        }

        let ways = auth.ways();
        // A variable is a secret's in every way it is named, or a field's
        // in every way: never a secret in one way and plain in another.
        let secret_envs = self.secret_envs();
        let field_envs = self.field_envs();
        for env in secret_envs.intersection(&field_envs) {
            wrong.push(format!("{env} is a secret's variable in one way in and a field's in another"));
        }
        // The same for an input's name: a profile keeps a field's value
        // and never a secret's, so one name is one or the other everywhere.
        let secret_names: BTreeSet<&str> = ways.iter().flat_map(|way| way.secrets.iter().map(|secret| secret.name.as_str())).collect();
        let field_names: BTreeSet<&str> = ways.iter().flat_map(|way| WayInputs::of(way).non_secret).collect();
        for name in secret_names.intersection(&field_names) {
            wrong.push(format!("{name} is a secret in one way in and a plain field in another: a name is one or the other in every way"));
        }
        if self.runtime.mode == RuntimeMode::RemoteMcp && !auth.providers.is_empty() {
            wrong.push("a remote_mcp integration signs in one way, with the server's own sign-in: it takes no auth.providers".into());
        }
        for way in &ways {
            self.check_way(way, &ways, &profile_vars, wrong);
        }
    }

    /// An `aws_sso` way: a `device_code` sign-in the hosting machine runs
    /// itself, of a program run once per call, with AWS's own parameters
    /// as its fields, the two steps it takes over named as they are, a
    /// test that proves the role's credentials, and no secret typed (the
    /// session is the machine's own).
    fn check_aws_sso(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let Some(sso) = way.aws_sso else { return };
        let at = way.at();
        if way.flow != AuthFlow::DeviceCode {
            wrong.push(format!("{at}.aws_sso is only for flow device_code"));
        }
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{at}.aws_sso signs a program run once per call in (runtime.mode cli)"));
        }
        if way.oauth.is_some() {
            wrong.push(format!("{at}.aws_sso is its own device sign-in: it takes no oauth"));
        }
        for name in AWS_SSO_FIELDS {
            if !way.fields.iter().any(|field| field.name == name) {
                wrong.push(format!("{at}.aws_sso needs the field {name}"));
            }
        }
        if way.login_args != AWS_SSO_LOGIN_ARGS {
            wrong.push(format!("{at}.aws_sso: login_args are {AWS_SSO_LOGIN_ARGS:?}, the step the hosting machine runs itself"));
        }
        if way.logout_args != AWS_SSO_LOGOUT_ARGS {
            wrong.push(format!("{at}.aws_sso: logout_args are {AWS_SSO_LOGOUT_ARGS:?}, the step the hosting machine runs itself"));
        }
        if way.test_args.is_empty() {
            wrong.push(format!("{at}.aws_sso needs test_args (a call that proves the role's credentials)"));
        }
        if !way.secrets.is_empty() {
            wrong.push(format!("{at}.aws_sso takes no secrets: the session is kept on the hosting machine"));
        }
        // Its credentials are minted for one run and last as long: each poll
        // is a run, a stream would outlive them.
        let read_only = self.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.as_deref()).unwrap_or_default();
        for trigger in &self.triggers {
            if trigger.kind != TriggerKind::Poll {
                wrong.push(format!("{at}.aws_sso: trigger {} is no poll, and an IAM Identity Center role's credentials are minted for one run at a time", trigger.id));
            } else if !pill_proto::integrations_exec::allowlisted(read_only, &trigger.command_args) {
                wrong.push(format!("{at}.aws_sso: trigger {} runs a command that is not among runtime.tier_subcommands.read_only", trigger.id));
            }
        }
        if sso.registration_scopes.len() > AWS_SSO_SCOPES_MOST {
            wrong.push(format!("{at}.aws_sso names more than {AWS_SSO_SCOPES_MOST} registration_scopes"));
        }
        unique(&format!("{at}.aws_sso.registration_scopes"), &sso.registration_scopes, wrong);
        for scope in &sso.registration_scopes {
            if let Err(why) = pill_proto::integrations_exec::aws_sso_scope_check(scope) {
                wrong.push(format!("{at}.aws_sso: {why}"));
            }
        }
    }

    /// A `telegram_auth` way: the built-in Telegram's own `qr_code`
    /// sign-in, which the hosting machine runs whole, so it names no
    /// arguments or other sign-in and asks for nothing (it uses Pill's own
    /// Telegram app); and a test tool that proves it.
    fn check_telegram_auth(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let Some(telegram) = way.telegram_auth else { return };
        let at = way.at();
        if !self.built_in || self.id != TELEGRAM_PLUGIN_ID {
            wrong.push(format!("{at}.telegram_auth is the built-in {TELEGRAM_PLUGIN_ID}'s alone"));
        }
        if way.flow != AuthFlow::QrCode {
            wrong.push(format!("{at}.telegram_auth is only for flow qr_code"));
        }
        if self.runtime.mode != RuntimeMode::StdioMcp {
            wrong.push(format!("{at}.telegram_auth signs a stdio MCP server in (runtime.mode stdio_mcp)"));
        }
        if telegram.modes.is_empty() {
            wrong.push(format!("{at}.telegram_auth.modes is empty: give qr, phone or both"));
        }
        if telegram.modes.iter().enumerate().any(|(i, mode)| telegram.modes[..i].contains(mode)) {
            wrong.push(format!("{at}.telegram_auth.modes lists a mode twice"));
        }
        if !way.login_args.is_empty() || !way.logout_args.is_empty() || way.oauth.is_some() || way.vault.is_some() {
            wrong.push(format!("{at}.telegram_auth is the whole sign-in: no login_args, logout_args, oauth or vault beside it"));
        }
        if way.test_mcp_tool.is_none() {
            wrong.push(format!("{at}.telegram_auth needs test_mcp_tool (a read-only tool call that proves the session)"));
        }
        if !way.fields.is_empty() || !way.secrets.is_empty() {
            wrong.push(format!("{at}.telegram_auth signs in with Pill's own Telegram app: no fields or secrets beside it"));
        }
    }

    /// How a `device_code` way's own `login_args` sign in: at a terminal,
    /// with a key to give it, or with a page and no code. Each only there.
    fn check_login_shape(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let at = way.at();
        let runs_login = way.flow == AuthFlow::DeviceCode && !way.login_args.is_empty() && way.aws_sso.is_none();
        for (field, said) in [("login_terminal", way.login_terminal), ("login_terminal_enter_on", way.login_terminal_enter_on.is_some()), ("login_url_only", way.login_url_only), ("login_same_network", way.login_same_network)] {
            if said && !runs_login {
                wrong.push(format!("{at}.{field} is only for flow device_code with login_args of the tool's own"));
            }
        }
        if let Some(words) = way.login_terminal_enter_on {
            if !way.login_terminal {
                wrong.push(format!("{at}.login_terminal_enter_on needs login_terminal: a tool waits for a key only at a terminal"));
            }
            if let Err(why) = pill_proto::integrations_exec::terminal_enter_on_check(words) {
                wrong.push(format!("{at}.login_terminal_enter_on {why}"));
            }
        }
    }

    /// An OAuth device sign-in the hosting machine runs itself
    /// ([`AuthWay::oauth_device`]): of a program run once per call, its
    /// addresses, client and scopes written out and on hosts
    /// `permissions.network` names, a test that proves the token, and no
    /// step or secret of another kind beside it.
    fn check_oauth_device(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let Some(run) = way.oauth_device_run() else { return };
        let at = way.at();
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{at}.oauth: a device sign-in the hosting machine runs is for a program run once per call (runtime.mode cli)"));
        }
        if way.aws_sso.is_some() {
            wrong.push(format!("{at}.oauth and {at}.aws_sso are each a device sign-in of its own: give one"));
        }
        if !way.logout_args.is_empty() {
            wrong.push(format!("{at}.logout_args: the hosting machine signs an OAuth device sign-in out itself (oauth.revoke_url)"));
        }
        if !way.secrets.is_empty() {
            wrong.push(format!("{at}.oauth: a device sign-in the hosting machine runs takes no secrets beside its token"));
        }
        if way.test_args.is_empty() {
            wrong.push(format!("{at}.oauth: a device sign-in the hosting machine runs needs test_args (a call that proves the token)"));
        }
        if way.oauth.is_some_and(|oauth| matches!(oauth.scopes, OauthScopes::Levels(_))) {
            wrong.push(format!("{at}.oauth.scopes is one list for a device sign-in: a profile signs in once, whatever its level"));
        }
        if let Err(why) = pill_proto::integrations_exec::oauth_device_run_check(&run, &self.permissions.network) {
            wrong.push(format!("{at}.oauth: {why}"));
        }
    }

    /// A way's own systems: each one the integration runs on.
    fn check_way_os_support(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let at = way.at();
        unique(&format!("{at}.os_support"), way.os_support, wrong);
        let runs_on = &self.runtime.os_support;
        if !runs_on.is_empty() {
            for os in way.os_support.iter().filter(|os| !runs_on.contains(os)) {
                wrong.push(format!("{at}.os_support names {}, which runtime.os_support does not", os_name(*os)));
            }
        }
    }

    /// A way whose one secret the hosting machine reads itself
    /// ([`LocalSecretImport`]): a built-in's alone, `api_key_guided` with
    /// one secret kept as the importer's own variable, on the importer's
    /// one system alone.
    fn check_local_secret_import(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let Some(import) = way.local_secret_import else { return };
        let at = way.at();
        if !self.built_in {
            wrong.push(format!("{at}.local_secret_import is a built-in's alone: a plugin of your own never reads another app's data"));
        }
        if import.integration_id() != self.id {
            wrong.push(format!("{at}.local_secret_import {} is {}'s alone", import.as_str(), import.integration_id()));
        }
        if way.flow != AuthFlow::ApiKeyGuided {
            wrong.push(format!("{at}.local_secret_import is only for flow api_key_guided"));
        }
        match way.secrets {
            [secret] => {
                if secret.env != import.env() {
                    wrong.push(format!("{at}.local_secret_import {} keeps its secret as {}, not {}", import.as_str(), import.env(), secret.env));
                }
                if secret.kind == SecretKind::File {
                    wrong.push(format!("{at}.local_secret_import reads a text secret, not a file"));
                }
            }
            _ => wrong.push(format!("{at}.local_secret_import reads one secret: give exactly one in {at}.secrets")),
        }
        if way.os_support != [import.os()] {
            wrong.push(format!("{at}.local_secret_import {} reads on {} alone: os_support is [\"{}\"]", import.as_str(), os_name(import.os()), os_name(import.os())));
        }
        if !way.fields.is_empty() || !way.login_args.is_empty() || way.login_stdin_code || !way.login_complete_args.is_empty() || way.oauth.is_some() || way.vault.is_some() {
            wrong.push(format!("{at}.local_secret_import is the whole sign-in: no fields, login_args, oauth or vault beside it"));
        }
    }

    /// A way set up from another built-in's profile
    /// ([`ProfileImportSource`]): a built-in's alone, of a way whose machine
    /// keeps its secrets, each name its own, and everything it requires
    /// copied, so one click is the whole of it. What it names at the other
    /// integration is held by the built-ins' own tests: a manifest is
    /// checked by itself.
    fn check_import_from(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        if way.import_from.is_empty() {
            return;
        }
        let at = format!("{}.import_from", way.at());
        if !self.built_in {
            wrong.push(format!("{at} is a built-in's alone: a plugin of your own never reads another integration's sign-in"));
        }
        if !matches!(way.flow, AuthFlow::ApiKeyGuided | AuthFlow::OauthPkce) {
            wrong.push(format!("{at} is only for flow api_key_guided or oauth_pkce"));
        }
        if self.runtime.mode == RuntimeMode::RemoteMcp || way.hub_pkce() {
            wrong.push(format!("{at} copies to a machine's kept secrets: the hub keeps this way's"));
        }
        let mut seen = BTreeSet::new();
        for (i, source) in way.import_from.iter().enumerate() {
            let here = format!("{at}[{i}]");
            if !source.integration_id.strip_prefix("dev.pill.").is_some_and(|id| pill_proto::integration_id_check(id).is_ok_and(|said| said == id)) {
                wrong.push(format!("{here}.integration_id {:?} is not a built-in's id (`dev.pill.<id>`)", source.integration_id));
            }
            if source.integration_id == self.id {
                wrong.push(format!("{here}.integration_id names this integration itself"));
            }
            check_nonblank(&format!("{here}.provider_id"), source.provider_id.as_deref(), wrong);
            if !seen.insert((source.integration_id.as_str(), source.provider_id.as_deref())) {
                wrong.push(format!("{at} names one way of {} twice", source.integration_id));
            }
            if source.secrets.is_empty() {
                wrong.push(format!("{here}.secrets is empty: name the secret to copy"));
            }
            for (own, theirs) in &source.fields {
                if !way.fields.iter().any(|field| field.name == *own) {
                    wrong.push(format!("{here}.fields names {own}, which this way does not ask for"));
                }
                check_nonblank(&format!("{here}.fields.{own}"), Some(theirs), wrong);
            }
            for (own, theirs) in &source.secrets {
                match way.secrets.iter().find(|secret| secret.name == *own) {
                    None => wrong.push(format!("{here}.secrets names {own}, which this way does not keep")),
                    Some(secret) if secret.kind == SecretKind::File => wrong.push(format!("{here}.secrets.{own} is a file: only a text secret is copied")),
                    Some(_) => {}
                }
                check_nonblank(&format!("{here}.secrets.{own}"), Some(theirs), wrong);
            }
            for name in way.fields.iter().filter(|field| field.required && !source.fields.contains_key(&field.name)).map(|field| &field.name) {
                wrong.push(format!("{here}.fields leaves out {name}, which this way requires"));
            }
            for name in way.secrets.iter().filter(|secret| secret.required && !source.secrets.contains_key(&secret.name)).map(|secret| &secret.name) {
                wrong.push(format!("{here}.secrets leaves out {name}, which this way requires"));
            }
            if let Some(hint) = &source.scope_mismatch_hint {
                if hint.trim().is_empty() || hint.chars().any(char::is_control) || hint.chars().count() > SCOPE_HINT_MOST {
                    wrong.push(format!("{here}.scope_mismatch_hint is one line of at most {SCOPE_HINT_MOST} characters"));
                }
            }
        }
    }

    /// A way's own steps: words, and an `https://` page where it has one.
    fn check_way_setup_steps(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        for (i, step) in way.setup_steps.iter().enumerate() {
            let here = format!("{}.setup_steps[{i}]", way.at());
            check_nonblank(&format!("{here}.text"), Some(&step.text), wrong);
            if let Some(url) = &step.url {
                if let Err(why) = check_https(&format!("{here}.url"), url) {
                    wrong.push(why);
                }
            }
        }
    }

    /// A sign-in the member finishes with a code pasted back
    /// (`login_stdin_code`, `login_complete_args`): one or the other, of a
    /// program's own `oauth_pkce` sign-in, the code in exactly one argument;
    /// or `login_complete_args` beside a page alone (`device_code` with
    /// `login_url_only`), which may finish without it.
    fn check_login_code(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let at = way.at();
        check_argv(&format!("{at}.login_complete_args"), way.login_complete_args, wrong);
        let mut named = Vec::new();
        if way.login_stdin_code {
            named.push("login_stdin_code");
        }
        if !way.login_complete_args.is_empty() {
            named.push("login_complete_args");
        }
        if named.len() == 2 {
            wrong.push(format!("{at} gives both login_stdin_code and login_complete_args: the pasted code goes to the program one way"));
        }
        for field in named {
            if way.flow == AuthFlow::DeviceCode && field == "login_complete_args" {
                if !way.login_url_only {
                    wrong.push(format!("{at}.login_complete_args under flow device_code needs login_url_only: a page that may show a code to paste back, never one to type there"));
                }
                if way.login_terminal {
                    wrong.push(format!("{at}.login_complete_args takes over from a sign-in on pipes: {at}.login_terminal gives it a terminal"));
                }
            } else if way.flow != AuthFlow::OauthPkce {
                wrong.push(format!("{at}.{field} is only for flow oauth_pkce{}", if field == "login_complete_args" { ", or device_code with login_url_only" } else { "" }));
            }
            if way.login_args.is_empty() {
                wrong.push(format!("{at}.{field} finishes the sign-in login_args starts, and {at}.login_args is empty"));
            }
            if way.hub_pkce() {
                wrong.push(format!("{at}.{field} is for a program that signs itself in, and the hub signs this way in itself"));
            }
        }
        if !way.login_complete_args.is_empty() {
            let codes = way.login_complete_args.iter().filter(|arg| *arg == LOGIN_CODE_ARG).count();
            if codes != 1 || way.login_complete_args.iter().any(|arg| arg != LOGIN_CODE_ARG && arg.contains(LOGIN_CODE_ARG)) {
                wrong.push(format!("{at}.login_complete_args names {LOGIN_CODE_ARG} as exactly one whole argument, where the pasted code goes"));
            }
        }
    }

    /// One way in: its inputs, its flow's needs, and its arguments.
    fn check_way(&self, way: &AuthWay<'_>, ways: &[AuthWay<'_>], profile_vars: &BTreeSet<String>, wrong: &mut Vec<String>) {
        let at = way.at();
        let inputs = WayInputs::of(way);
        let (mut names, mut envs) = (BTreeSet::new(), BTreeSet::new());
        let mut name = |name: &str, what: &str, wrong: &mut Vec<String>| {
            if !snake().is_match(name) {
                wrong.push(format!("{at}.{what} name {name:?} is not snake_case (it is the input's key; the variable is `env`)"));
            } else if !names.insert(name.to_string()) {
                wrong.push(format!("{at} names the input {name} twice (fields, their ports and secrets share one set of names)"));
            }
        };
        let mut env = |field: String, var: &str, wrong: &mut Vec<String>| {
            check_env_name(&field, var, wrong);
            if !envs.insert(var.to_string()) {
                wrong.push(format!("{at} gives {var} twice"));
            }
            if profile_vars.contains(var) {
                wrong.push(format!("{field} {var} is a profile variable"));
            }
        };

        for field in way.fields {
            let here = format!("{at}.fields {}", field.name);
            name(&field.name, "fields", wrong);
            if let Some(var) = &field.env {
                env(format!("{here} env"), var, wrong);
            }
            if field.label.trim().is_empty() {
                wrong.push(format!("{here} has no label"));
            }
            for (key, text) in [("default", &field.default), ("placeholder", &field.placeholder), ("hint", &field.hint), ("none", &field.none), ("create_label", &field.create_label), ("create_note", &field.create_note)] {
                check_nonblank(&format!("{here} {key}"), text.as_deref(), wrong);
            }
            check_pattern(&format!("{here} pattern"), field.pattern.as_deref(), wrong);
            if let Some(url) = &field.create_url {
                inputs.check_url(&format!("{here} create_url"), url, false, wrong);
            }
            if let Some(permissions) = &field.permissions {
                self.check_levels(&format!("{here} permissions"), permissions, wrong);
            }
            if field.field_type == FieldType::Url {
                if let Some(default) = &field.default {
                    if let Err(why) = check_https(&format!("{here} default"), default) {
                        wrong.push(why);
                    }
                }
            }
            match (field.field_type, &field.port) {
                (FieldType::Host, Some(port)) => {
                    name(&port.name, "fields port", wrong);
                    if let Some(var) = &port.env {
                        env(format!("{here} port env"), var, wrong);
                    }
                    if port.default == 0 {
                        wrong.push(format!("{here} port default is 0: give a port from 1 to 65535"));
                    }
                }
                (_, Some(_)) => wrong.push(format!("{here} has a port, and only a host field takes one")),
                _ => {}
            }
            if field.field_type == FieldType::Select {
                if field.options.is_empty() {
                    wrong.push(format!("{here} is a select with no options"));
                } else if field.options.len() > SELECT_OPTIONS_MOST {
                    wrong.push(format!("{here} offers {} options: at most {SELECT_OPTIONS_MOST}", field.options.len()));
                }
                let mut values = BTreeSet::new();
                for option in &field.options {
                    if option.value.is_empty() || option.label.trim().is_empty() {
                        wrong.push(format!("{here} has an option without a value or a label"));
                    }
                    if !values.insert(option.value.as_str()) {
                        wrong.push(format!("{here} lists the option {} twice", option.value));
                    }
                    check_nonblank(&format!("{here} option {} hint", option.value), option.hint.as_deref(), wrong);
                    for (target, value) in &option.set {
                        if target == &field.name || !inputs.non_secret.contains(target.as_str()) {
                            wrong.push(format!("{here} option {} sets {target:?}, which is not another field or port of {at}", option.value));
                        }
                        if !(value.is_string() || value.is_number() || value.is_boolean()) {
                            wrong.push(format!("{here} option {} sets {target} to something that is not a string, a number or true/false", option.value));
                        } else if let Some(Err(why)) = input_text(value).map(|value| way.check_select_value(target, &value)) {
                            wrong.push(format!("{here} option {} sets {target} to {value}: {why}", option.value));
                        }
                    }
                    for (var, value) in &option.vars {
                        if !snake().is_match(var) || value.trim().is_empty() {
                            wrong.push(format!("{here} option {} has a var {var:?} that is not snake_case or is empty", option.value));
                        }
                    }
                }
                if let Some(default) = &field.default {
                    if !values.contains(default.as_str()) {
                        wrong.push(format!("{here} default {default:?} is not one of its options"));
                    }
                }
            } else if !field.options.is_empty() || field.none.is_some() {
                wrong.push(format!("{here} has options or none, and only a select takes them"));
            }
        }

        for secret in way.secrets {
            let here = format!("{at}.secrets {}", secret.name);
            name(&secret.name, "secrets", wrong);
            env(format!("{here} env"), &secret.env, wrong);
            if secret.label.trim().is_empty() {
                wrong.push(format!("{here} has no label"));
            }
            if let Some(url) = &secret.create_url {
                inputs.check_url(&format!("{here} create_url"), url, false, wrong);
            }
            for (key, text) in [("hint", &secret.hint), ("placeholder", &secret.placeholder), ("create_label", &secret.create_label), ("create_note", &secret.create_note)] {
                check_nonblank(&format!("{here} {key}"), text.as_deref(), wrong);
            }
            check_pattern(&format!("{here} pattern"), secret.pattern.as_deref(), wrong);
            if let Some(permissions) = &secret.permissions {
                self.check_levels(&format!("{here} permissions"), permissions, wrong);
            }
            if secret.kind == SecretKind::File && secret.pattern.is_some() {
                wrong.push(format!("{here} is a file: a pattern matches pasted text, not a file"));
            }
        }

        // A preset fixes, under another way's input names, what this way
        // does not ask: never an input of its own, never a secret.
        let others: BTreeSet<&str> = ways.iter().filter(|other| other.provider != way.provider).flat_map(|other| WayInputs::of(other).non_secret).collect();
        let secrets_anywhere: BTreeSet<&str> = ways.iter().flat_map(|w| w.secrets.iter().map(|secret| secret.name.as_str())).collect();
        for (key, value) in way.preset {
            if !snake().is_match(key) {
                wrong.push(format!("{at}.preset {key:?} is not snake_case"));
            } else if secrets_anywhere.contains(key.as_str()) {
                wrong.push(format!("{at}.preset fixes {key}, a secret: a secret is never written in a manifest"));
            } else if inputs.all.contains(key.as_str()) {
                wrong.push(format!("{at}.preset fixes {key}, which this way also asks for"));
            } else if way.provider.is_some() && !others.contains(key.as_str()) && !self.profile_spec().seed_files.iter().any(|seed| seed.is_for(way.provider) && template_presets(seed).contains(key)) {
                wrong.push(format!("{at}.preset fixes {key}, which no other way in asks for: a preset gives a way's fixed values under the names another way asks under, or a value a template seed file names ({{{{preset.{key}}}}})"));
            }
            if !(value.is_string() || value.is_number() || value.is_boolean()) {
                wrong.push(format!("{at}.preset {key} is not a string, a number or true/false"));
            }
        }

        if let Some(oauth) = way.oauth {
            for (field, url) in [("token_url", Some(&oauth.token_url)), ("authorize_url", oauth.authorize_url.as_ref()), ("device_url", oauth.device_url.as_ref()), ("revoke_url", oauth.revoke_url.as_ref()), ("discovery_url", oauth.discovery_url.as_ref())] {
                if let Some(url) = url {
                    inputs.check_url(&format!("{at}.oauth.{field}"), url, true, wrong);
                }
            }
            if let Some(Err(why)) = oauth.authorize_url.as_ref().map(|url| check_oauth_authorize_url(&format!("{at}.oauth.authorize_url"), url)) {
                wrong.push(why);
            }
            if let Some(client) = &oauth.client_id {
                check_nonblank(&format!("{at}.oauth.client_id"), Some(client), wrong);
                // One complaint at most, and the id quoted only when short:
                // a long run of placeholders costs one line, not one each.
                // A field alone, as the hosted one: a host's port is no client.
                for (input, part) in placeholders(client) {
                    if part.is_some() || !inputs.fields.contains_key(input.as_str()) || client != &format!("{{{input}}}") {
                        let shown = if client.len() <= CLIENT_ID_QUOTED_MOST { format!(" {client:?}") } else { format!(" ({} bytes)", client.len()) };
                        wrong.push(format!("{at}.oauth.client_id{shown}: a client id is written out, or is one field of this way, whole: {{client_id}}"));
                        break;
                    }
                }
            }
            match &oauth.scopes {
                OauthScopes::List(scopes) => {
                    unique(&format!("{at}.oauth.scopes"), scopes, wrong);
                    if scopes.iter().any(|scope| scope.trim().is_empty()) {
                        wrong.push(format!("{at}.oauth.scopes has an empty scope"));
                    }
                }
                OauthScopes::Levels(levels) => self.check_levels(&format!("{at}.oauth.scopes"), levels, wrong),
            }
            if let Some(secret) = &oauth.client_secret {
                let named = whole_placeholder(secret);
                if way.flow != AuthFlow::OauthPkce {
                    wrong.push(format!("{at}.oauth.client_secret is for flow oauth_pkce"));
                } else if !named.as_deref().is_some_and(|name| way.secrets.iter().any(|s| s.name == name && s.kind == SecretKind::Text)) {
                    wrong.push(format!("{at}.oauth.client_secret is one text secret of this way whole: {{client_secret}}"));
                }
            }
            if oauth.redirect.is_some() && way.flow != AuthFlow::OauthPkce {
                wrong.push(format!("{at}.oauth.redirect is for flow oauth_pkce"));
            }
            if let Some(uri) = &oauth.fallback_redirect_uri {
                if let Err(why) = check_fallback_redirect_uri(&format!("{at}.oauth.fallback_redirect_uri"), uri) {
                    wrong.push(why);
                }
                if !way.hub_pkce() || oauth.broker_url.is_some() || oauth.redirect == Some(OauthRedirect::Loopback) {
                    wrong.push(format!("{at}.oauth.fallback_redirect_uri is for a way Pill signs in itself with the member's own client: flow oauth_pkce with an authorize_url and a token_env, no login_args, no broker_url and no redirect loopback"));
                }
            }
            if let Some(format) = oauth.token_format {
                if !way.hub_pkce() {
                    wrong.push(format!("{at}.oauth.token_format is for a way Pill signs in itself: flow oauth_pkce with an authorize_url and a token_env, and no login_args"));
                }
                if format == OauthTokenFormat::WhoopTokensFile && oauth.client_id.is_none() {
                    wrong.push(format!("{at}.oauth.token_format whoop_tokens_file needs oauth.client_id"));
                }
                if format == OauthTokenFormat::GoogleAuthorizedUserFile {
                    if oauth.client_id.is_none() {
                        wrong.push(format!("{at}.oauth.token_format google_authorized_user_file needs oauth.client_id"));
                    }
                    let named = oauth.client_secret.as_deref().and_then(whole_placeholder);
                    if !named.is_some_and(|name| way.secrets.iter().any(|secret| secret.name == name && secret.kind == SecretKind::Text && secret.required)) {
                        wrong.push(format!("{at}.oauth.token_format google_authorized_user_file needs oauth.client_secret to name one required text secret of this way whole: {{client_secret}}"));
                    }
                }
            }
            if let Some(delimiter) = &oauth.scope_delimiter {
                if way.flow != AuthFlow::OauthPkce {
                    wrong.push(format!("{at}.oauth.scope_delimiter is for flow oauth_pkce"));
                } else if delimiter != " " && delimiter != "," {
                    wrong.push(format!("{at}.oauth.scope_delimiter is \" \" or \",\""));
                }
            }
            if oauth.scope_in_token_request {
                if way.flow != AuthFlow::OauthPkce {
                    wrong.push(format!("{at}.oauth.scope_in_token_request is for flow oauth_pkce"));
                } else {
                    let offered = &self.runtime.capability_tiers;
                    for tier in CapabilityTier::ALL.into_iter().filter(|tier| offered.is_empty() || offered.contains(tier)) {
                        if oauth.scopes.for_tier(tier).iter().all(|scope| scope.trim().is_empty()) {
                            wrong.push(format!("{at}.oauth.scope_in_token_request sends {at}.oauth.scopes, and there are none at {}", tier.as_str()));
                        }
                    }
                }
            }
            if !oauth.extra_params.is_empty() {
                if way.flow != AuthFlow::OauthPkce {
                    wrong.push(format!("{at}.oauth.extra_params is for flow oauth_pkce"));
                }
                wrong.extend(check_oauth_extra_params(&format!("{at}.oauth.extra_params"), &oauth.extra_params, OAUTH_OWN_PARAMS));
            }
            if let Some(token_env) = &oauth.token_env {
                check_env_name(&format!("{at}.oauth.token_env"), token_env, wrong);
                if envs.contains(token_env) || profile_vars.contains(token_env) {
                    wrong.push(format!("{at}.oauth.token_env {token_env} is already an input or profile variable"));
                }
                if way.vault.is_some_and(|vault| &vault.session_env == token_env) {
                    wrong.push(format!("{at}.oauth.token_env {token_env} is also {at}.vault.session_env"));
                }
            }
            check_confidential_oauth(way, oauth, |env| envs.contains(env) || profile_vars.contains(env), wrong);
            // Each moves a sign-in off the addresses the manifest writes out,
            // which are what an owner is shown before a plugin of their own is
            // approved: the document's replace them, and a broker is sent the
            // code. Only a package pill ships, audited, may.
            if !self.built_in || self.tier == IntegrationTier::Custom {
                for (key, given) in [("discovery_url", oauth.discovery_url.is_some()), ("broker_url", oauth.broker_url.is_some()), ("broker_env", oauth.broker_env.is_some())] {
                    if given {
                        wrong.push(format!("{at}.oauth.{key} is a built-in's alone: a plugin of your own signs in at the authorize_url and token_url it names"));
                    }
                }
                // It would go unsaid there too, and leave a sign-in one check short.
                if oauth.use_pkce == Some(false) {
                    wrong.push(format!("{at}.oauth.use_pkce false is a built-in's alone: a plugin of your own signs in with PKCE"));
                }
                // Nor is the owner told that the program would be given what
                // renews the sign-in, and the client's secret, to keep.
                if oauth.token_format == Some(OauthTokenFormat::GoogleAuthorizedUserFile) {
                    wrong.push(format!("{at}.oauth.token_format google_authorized_user_file is a built-in's alone: a plugin of your own is given the access token alone"));
                }
                if oauth.fallback_redirect_uri.is_some() {
                    wrong.push(format!("{at}.oauth.fallback_redirect_uri is a built-in's alone: leave it out, and http://127.0.0.1:51180/ stands in"));
                }
                if oauth.token_format == Some(OauthTokenFormat::WhoopTokensFile) {
                    wrong.push(format!("{at}.oauth.token_format whoop_tokens_file is a built-in's alone: a plugin of your own is given the access token alone"));
                }
            }
        }
        if let Some(vault) = way.vault {
            if vault.unlock_args.is_empty() {
                wrong.push(format!("{at}.vault.unlock_args is empty"));
            }
            check_argv(&format!("{at}.vault.unlock_args"), &vault.unlock_args, wrong);
            check_env_name(&format!("{at}.vault.session_env"), &vault.session_env, wrong);
            if envs.contains(&vault.session_env) || profile_vars.contains(&vault.session_env) {
                wrong.push(format!("{at}.vault.session_env {} is already an input or profile variable", vault.session_env));
            }
            if !(VAULT_TTL_LEAST_SECS..=VAULT_TTL_MOST_SECS).contains(&vault.unlock_ttl_secs()) {
                wrong.push(format!("{at}.vault.unlock_ttl_secs is {}: keep it between {VAULT_TTL_LEAST_SECS} and {VAULT_TTL_MOST_SECS}", vault.unlock_ttl_secs()));
            }
        }
        check_argv(&format!("{at}.login_args"), way.login_args, wrong);
        self.check_login_code(way, wrong);
        check_argv(&format!("{at}.test_args"), way.test_args, wrong);
        // Setup-only, like extension_pair's lists: not checked against
        // blocked_subcommands, which keep it from agents.
        check_argv(&format!("{at}.test_cleanup_args"), way.test_cleanup_args, wrong);
        if !way.test_cleanup_args.is_empty() && way.test_args.is_empty() {
            wrong.push(format!("{at}.test_cleanup_args undoes a test call, and {at}.test_args is empty"));
        }
        // Setup-only too: the owner's sign-out, never an agent's.
        check_argv(&format!("{at}.logout_args"), way.logout_args, wrong);
        if !way.test_json_match.is_empty() {
            // What `test_args` print, or what `test_mcp_tool` answers (a
            // server that returns its own error as an ordinary answer,
            // `{"status": "error"}` with `isError: false`). Never a site's
            // or a bare handshake's: neither has JSON of its own to check.
            if way.test_args.is_empty() && way.test_mcp_tool.is_none() {
                wrong.push(format!("{at}.test_json_match checks what test_args print or what test_mcp_tool answers, and {at} has neither"));
            }
            if let Err(why) = pill_proto::integrations_exec::expect_json_check(way.test_json_match) {
                wrong.push(format!("{at}.{why}"));
            }
        }
        if let Some(tool) = way.test_mcp_tool {
            let remote_key = self.runtime.mode == RuntimeMode::RemoteMcp && way.flow == AuthFlow::ApiKeyGuided;
            if self.runtime.mode != RuntimeMode::StdioMcp && !remote_key {
                wrong.push(format!("{at}.test_mcp_tool is an MCP server's own check: only for runtime.mode stdio_mcp, or an api_key_guided remote_mcp"));
            }
            if !way.test_args.is_empty() {
                wrong.push(format!("{at} gives both test_args and test_mcp_tool: a way in proves itself one way"));
            }
            if let Err(why) = pill_proto::integrations_exec::mcp_probe_tool_check(&tool.probe()) {
                wrong.push(format!("{at}.test_mcp_tool: {why}"));
            }
        }
        unique(&format!("{at}.os_permissions"), way.os_permissions, wrong);

        // What a flow is missing, named where it goes: `auth.secrets`, or
        // `auth.providers[token].secrets`.
        let needs = |what: &str, wrong: &mut Vec<String>| wrong.push(format!("{at}.flow {} needs {what}", way.flow.as_str()));
        match way.flow {
            AuthFlow::ApiKeyGuided => {
                if way.secrets.is_empty() {
                    needs(&format!("{at}.secrets"), wrong);
                }
                // One of several ways may leave its proof to the hub's own
                // probe (a CalDAV server, asked who the password signs in
                // as), since the program has no call that proves it.
                // A stdio MCP server proves it with a tool call instead
                // (`test_mcp_tool`): its program may ignore its arguments.
                if self.runtime.mode == RuntimeMode::RemoteMcp {
                    // The hub proves the key itself: one read-only tool
                    // call, since a server may list its tools to anyone
                    // (Browser Use Cloud's does).
                    if way.test_mcp_tool.is_none() {
                        needs(&format!("{at}.test_mcp_tool (a read-only tool call that proves the key works)"), wrong);
                    }
                } else if way.test_args.is_empty() && way.test_mcp_tool.is_none() && way.provider.is_none() {
                    if self.runtime.mode == RuntimeMode::StdioMcp {
                        needs(&format!("{at}.test_mcp_tool (a read-only tool call that proves the key works) or {at}.test_args"), wrong);
                    } else {
                        needs(&format!("{at}.test_args (a call that proves the key works)"), wrong);
                    }
                }
            }
            // A program that signs itself in with a pasted code brings its own
            // OAuth client and addresses: nothing of them is the manifest's.
            AuthFlow::OauthPkce if way.pastes_code() => {}
            AuthFlow::OauthPkce if !way.oauth.is_some_and(|oauth| oauth.authorizes() && (oauth.client_id.is_some() || oauth.broker_url.is_some())) => needs(&format!("{at}.oauth with authorize_url and client_id"), wrong),
            AuthFlow::DeviceCode => match way.oauth {
                Some(oauth) if oauth.device_url.is_none() => needs(&format!("{at}.oauth.device_url"), wrong),
                None if way.login_args.is_empty() => needs(&format!("{at}.oauth (with device_url) or {at}.login_args"), wrong),
                _ => {}
            },
            AuthFlow::QrCode if way.login_args.is_empty() && way.telegram_auth.is_none() => needs(&format!("{at}.login_args"), wrong),
            AuthFlow::LocalPermission if way.os_permissions.is_empty() => needs(&format!("{at}.os_permissions"), wrong),
            AuthFlow::SessionVault if way.vault.is_none() => needs(&format!("{at}.vault"), wrong),
            AuthFlow::BrowserSession if way.requires_integrations.is_empty() => needs(&format!("{at}.requires_integrations (the browser integration it signs in with)"), wrong),
            AuthFlow::RemoteMcpOauth => {
                if self.runtime.mode != RuntimeMode::RemoteMcp {
                    needs("runtime.mode remote_mcp", wrong);
                }
                // Never read by such a sign-in: written, it would only say
                // addresses and scopes that are not the sign-in's.
                if way.oauth.is_some() {
                    wrong.push(format!("{at}.oauth is not for flow remote_mcp_oauth: its server's addresses are found from it, and the rest goes in {at}.remote_mcp_oauth"));
                }
            }
            AuthFlow::ExtensionPair => self.check_extension_pair(way, wrong),
            // No sign-in: a secret is only ever optional (a local server's
            // own token, given when the member set one), never one the
            // program cannot start without.
            AuthFlow::None => {
                for secret in way.secrets.iter().filter(|secret| secret.required) {
                    wrong.push(format!("{at}.secrets {} is required under flow none: mark an optional secret \"required\": false, or use flow api_key_guided", secret.name));
                }
            }
            _ => {}
        }
        self.check_remote_mcp_oauth(way, wrong);
        self.check_aws_sso(way, wrong);
        self.check_telegram_auth(way, wrong);
        self.check_login_shape(way, wrong);
        self.check_oauth_device(way, wrong);
        self.check_remote_mcp_api_key(way, wrong);
        self.check_way_os_support(way, wrong);
        self.check_way_env_overrides(way, wrong);
        self.check_local_secret_import(way, wrong);
        self.check_import_from(way, wrong);
        self.check_way_setup_steps(way, wrong);
        if way.flow != AuthFlow::ExtensionPair && way.extension_pair.is_some() {
            wrong.push(format!("{at}.extension_pair is only for flow extension_pair"));
        }
        if let Some(permissions) = way.permissions {
            self.check_levels(&format!("{at}.permissions"), permissions, wrong);
        }
        if let Some(hint) = way.scan_hint {
            if way.flow != AuthFlow::QrCode {
                wrong.push(format!("{at}.scan_hint is only for flow qr_code"));
            }
            if hint.trim().is_empty() {
                wrong.push(format!("{at}.scan_hint is blank"));
            } else if hint.contains(['\n', '\r']) {
                wrong.push(format!("{at}.scan_hint is one line"));
            }
            if hint.chars().count() > SCAN_HINT_MOST {
                wrong.push(format!("{at}.scan_hint is longer than {SCAN_HINT_MOST} characters"));
            }
        }
        unique(&format!("{at}.requires_integrations"), way.requires_integrations, wrong);
        for id in way.requires_integrations {
            if !reverse_dns().is_match(id) {
                wrong.push(format!("{at}.requires_integrations {id:?} is not an integration id"));
            } else if *id == self.id {
                wrong.push(format!("{at}.requires_integrations names itself"));
            }
        }
        // `login_args`, `test_args`, `test_cleanup_args`, `logout_args` and
        // `vault.unlock_args` are setup-only, like extension_pair's lists:
        // the hosting machine runs them for the owner (`OwnerStep`) and no
        // agent ever does, so they may name what `blocked_subcommands` and
        // `blocked_flags` keep from agents (Microsoft 365 blocks `login` for
        // agents and signs its owner in with `login --authType deviceCode`).
    }

    /// The blocked flag `args`, as a caller's, would pass, if any.
    fn blocked_flag_passed(&self, args: &[String]) -> Option<String> {
        match crate::runner::check_blocked_flags(self, args) {
            Err(crate::runner::RunnerError::BlockedFlag { flag, .. }) => Some(flag),
            _ => None,
        }
    }

    /// A level map's levels are ones the integration offers.
    fn check_levels(&self, field: &str, levels: &LevelMap, wrong: &mut Vec<String>) {
        if levels.levels().is_empty() {
            wrong.push(format!("{field} lists nothing at any level"));
        }
        let offered = &self.runtime.capability_tiers;
        for tier in levels.levels() {
            if !offered.is_empty() && !offered.contains(&tier) {
                wrong.push(format!("{field} lists {} for a level runtime.capability_tiers does not offer", serde_json::to_value(tier).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()));
            }
            let items = levels.at(tier);
            if items.is_empty() {
                wrong.push(format!("{field} lists nothing at {}: leave the level out instead", tier.as_str()));
            }
            if items.iter().any(|item| item.trim().is_empty()) {
                wrong.push(format!("{field} has an empty entry"));
            }
            unique(field, items, wrong);
        }
    }

    /// `extension_pair`: its own program, on its own machine, every
    /// argument list argv-only and never a blocked subcommand.
    fn check_extension_pair(&self, way: &AuthWay<'_>, wrong: &mut Vec<String>) {
        let at = way.at();
        let Some(pair) = way.extension_pair else {
            return wrong.push(format!("{at}.flow extension_pair needs {at}.extension_pair"));
        };
        let here = format!("{at}.extension_pair");
        if self.runtime.mode != RuntimeMode::Cli {
            wrong.push(format!("{here}: an extension pairs with a local helper program, runtime.mode cli"));
        }
        if self.runtime.execution_locality != ExecutionLocality::LocalHostOnly {
            wrong.push(format!("{here}: the browser is one machine's, execution_locality local_host_only"));
        }
        if !self.runtime.per_machine() {
            wrong.push(format!("{here}: each machine pairs its own browser, so runtime.per_machine may not be false"));
        }
        if pair.extension_name.trim().is_empty() {
            wrong.push(format!("{here}.extension_name is empty"));
        }
        if pair.trust_disclosure.is_empty() || pair.trust_disclosure.iter().any(|paragraph| paragraph.trim().is_empty()) {
            wrong.push(format!("{here}.trust_disclosure is empty or has an empty paragraph: say what the member is trusting"));
        }
        // What the sheet says: only `{browser}` and `{machine}` filled in,
        // and only where the sheet fills them; a row's note takes none.
        let sheet_words = pair.trust_disclosure.iter().map(|paragraph| ("trust_disclosure", paragraph.as_str(), SHEET_PLACEHOLDERS)).chain([
            ("enable_instructions", pair.enable_instructions.as_str(), SHEET_PLACEHOLDERS),
            ("pair_instructions", pair.pair_instructions.as_str(), SHEET_PLACEHOLDERS),
            ("pair_note", pair.pair_note.as_str(), &[][..]),
        ]);
        for (field, text, allowed) in sheet_words.chain(pair.test_note.as_deref().map(|note| ("test_note", note, &[][..]))) {
            check_sheet_placeholders(&format!("{here}.{field}"), text, allowed, wrong);
        }
        for (field, text) in [("enable_instructions", pair.enable_instructions.as_str()), ("pair_instructions", pair.pair_instructions.as_str())] {
            if text.trim().is_empty() {
                wrong.push(format!("{here}.{field} is empty: the sheet says it under the rows"));
            }
        }
        for (field, text) in std::iter::once(("pair_note", pair.pair_note.as_str())).chain(pair.test_note.as_deref().map(|note| ("test_note", note))) {
            check_line(&format!("{here}.{field}"), text, ROW_NOTE_MOST, wrong);
        }
        match (pair.smoke_test_args.is_empty(), pair.smoke_cleanup_args.is_empty()) {
            (false, true) => wrong.push(format!("{here}.smoke_test_args starts a session and smoke_cleanup_args is empty: the session is always stopped after the test")),
            (true, false) => wrong.push(format!("{here}.smoke_cleanup_args undoes a smoke test, and smoke_test_args is empty")),
            _ => {}
        }
        match (pair.smoke_test_args.is_empty(), pair.test_note.is_some()) {
            (false, false) => wrong.push(format!("{here}.test_note is missing: the test row says what the smoke test does")),
            (true, true) => wrong.push(format!("{here}.test_note says what a smoke test does, and smoke_test_args is empty")),
            _ => {}
        }
        check_nonblank(&format!("{here}.stores_label"), pair.stores_label.as_deref(), wrong);
        if pair.stores.is_empty() {
            wrong.push(format!("{here}.stores is empty: give each store the extension is installed from"));
        }
        let mut browsers = BTreeSet::new();
        for store in &pair.stores {
            if !browsers.insert(store.browser) {
                wrong.push(format!("{here}.stores lists {} twice", serde_json::to_value(store.browser).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()));
            }
            if store.label.trim().is_empty() || store.name.trim().is_empty() {
                wrong.push(format!("{here}.stores has a store with no name or no label"));
            }
            if let Err(why) = check_public_https(&format!("{here}.stores url"), &store.url) {
                wrong.push(why);
            } else if !store.browser.allows_store_url(&store.url) {
                wrong.push(format!("{here}.stores url {:?} is not on {}, where {} extensions are published", store.url, store.browser.store_prefixes().join(" or "), store.name));
            }
        }
        match Regex::new(&pair.pair_link_regex) {
            Err(err) => wrong.push(format!("{here}.pair_link_regex does not compile: {err}")),
            Ok(found) if pair.pair_link_regex.is_empty() || found.is_match("") => wrong.push(format!("{here}.pair_link_regex matches the empty string, so it would take any output for the link")),
            Ok(_) => {}
        }
        if !(PAIR_TTL_LEAST_SECS..=PAIR_TTL_MOST_SECS).contains(&pair.pair_ttl_secs()) {
            wrong.push(format!("{here}.pair_ttl_secs is {}: keep it between {PAIR_TTL_LEAST_SECS} and {PAIR_TTL_MOST_SECS}", pair.pair_ttl_secs()));
        }
        if !(VERIFY_POLL_LEAST_MS..=VERIFY_POLL_MOST_MS).contains(&pair.verify_poll_ms()) {
            wrong.push(format!("{here}.verify_poll_ms is {}: keep it between {VERIFY_POLL_LEAST_MS} and {VERIFY_POLL_MOST_MS}", pair.verify_poll_ms()));
        }
        for (field, args, required) in [
            ("daemon_args", &pair.daemon_args, false),
            ("stop_args", &pair.stop_args, false),
            ("pair_args", &pair.pair_args, true),
            ("verify_args", &pair.verify_args, true),
            ("browsers_args", &pair.browsers_args, false),
            ("devices_args", &pair.devices_args, false),
            ("smoke_test_args", &pair.smoke_test_args, false),
            ("smoke_cleanup_args", &pair.smoke_cleanup_args, false),
            ("revoke_args", &pair.revoke_args, false),
            ("revoke_one_args", &pair.revoke_one_args, false),
            ("pair_replace_args", &pair.pair_replace_args, false),
        ] {
            if required && args.is_empty() {
                wrong.push(format!("{here}.{field} is empty"));
            }
            check_argv(&format!("{here}.{field}"), args, wrong);
            // Each list takes at most one placeholder, whole: the session a
            // smoke test started, or the browser a pairing (or a test of one
            // browser) is for.
            let allowed = match field {
                "smoke_cleanup_args" => Some(SESSION_ID_PLACEHOLDER),
                "revoke_one_args" | "pair_replace_args" | "smoke_test_args" => Some(BROWSER_ID_PLACEHOLDER),
                _ => None,
            };
            // A smoke test may name one browser, or none (it tests them all).
            let must_name = field != "smoke_test_args";
            match allowed {
                None if args.iter().any(|arg| arg.contains('{')) => {
                    wrong.push(format!("{here}.{field} holds a placeholder: only smoke_cleanup_args takes {SESSION_ID_PLACEHOLDER}, and revoke_one_args, pair_replace_args and smoke_test_args {BROWSER_ID_PLACEHOLDER}"))
                }
                Some(token) if args.iter().any(|arg| arg.contains('{') && arg != token) => wrong.push(format!("{here}.{field} holds a placeholder other than a whole {token}")),
                Some(token) if must_name && token == BROWSER_ID_PLACEHOLDER && !args.is_empty() && !args.iter().any(|arg| arg == token) => wrong.push(format!("{here}.{field} names no browser: give it {BROWSER_ID_PLACEHOLDER}")),
                _ => {}
            }
            // Setup-only: the hosting machine's setup runs these lists and
            // nothing else does, so they may (and for pairing and revoking,
            // should) name subcommands `blocked_subcommands` keeps from
            // agents. They are not checked against it.
        }
    }

    /// `triggers_policy` says what `triggers` does.
    fn check_triggers_policy(&self, wrong: &mut Vec<String>) {
        match (self.triggers_policy, self.triggers_none_reason) {
            (Some(TriggersPolicy::Enabled), _) if self.triggers.is_empty() => wrong.push("triggers_policy is \"enabled\", and it declares no triggers".into()),
            (Some(TriggersPolicy::NoTriggers), _) if !self.triggers.is_empty() => wrong.push("triggers_policy is \"none\", and it declares triggers".into()),
            _ => {}
        }
        match (self.triggers_policy, self.triggers_none_reason) {
            (Some(TriggersPolicy::NoTriggers), None) => wrong.push("triggers_policy \"none\" needs triggers_none_reason: why it has none".into()),
            (Some(TriggersPolicy::Enabled) | None, Some(_)) => wrong.push("triggers_none_reason goes with triggers_policy \"none\" alone".into()),
            _ => {}
        }
    }

    fn check_triggers(&self, wrong: &mut Vec<String>) {
        self.check_triggers_policy(wrong);
        let mut ids = BTreeSet::new();
        for trigger in &self.triggers {
            let at = if trigger.id.is_empty() { "a trigger".to_string() } else { format!("trigger {}", trigger.id) };
            if trigger.id.trim().is_empty() {
                wrong.push("a trigger has an empty id".into());
            } else if !trigger_id().is_match(&trigger.id) {
                wrong.push(format!("{at}: id is not dotted lower-case words (e.g. messages.new)"));
            } else if !ids.insert(trigger.id.as_str()) {
                wrong.push(format!("{at} is declared twice"));
            }
            if trigger.name.trim().is_empty() {
                wrong.push(format!("{at} has no name"));
            }
            check_trigger_runtime(&at, self.runtime.mode, trigger, wrong);
            if trigger.kind == TriggerKind::McpPoll {
                self.check_mcp_poll(&at, trigger, wrong);
            } else if trigger.command_args.is_empty() {
                wrong.push(format!("{at} has no command_args"));
            }
            check_argv(&format!("{at} command_args"), &trigger.command_args, wrong);
            match (trigger.kind, trigger.poll_interval_secs) {
                (TriggerKind::Poll | TriggerKind::McpPoll, None) => wrong.push(format!("{at}: a poll trigger needs poll_interval_secs")),
                (TriggerKind::Poll | TriggerKind::McpPoll, Some(secs)) if secs < POLL_INTERVAL_LEAST_SECS => wrong.push(format!("{at}: poll_interval_secs {secs} is under {POLL_INTERVAL_LEAST_SECS}")),
                (TriggerKind::Stream, Some(_)) => wrong.push(format!("{at}: a stream trigger takes no poll_interval_secs")),
                _ => {}
            }
            if trigger.kind == TriggerKind::Poll && trigger.cursor_field.is_none() && !trigger.is_diff() {
                wrong.push(format!("{at}: a poll trigger needs cursor_field"));
            }
            check_trigger_params_declared(&at, trigger, wrong);
            check_trigger_fields(&at, trigger, wrong);
            check_trigger_how(&at, trigger, wrong);
            check_nonblank(&format!("{at} cursor_field"), trigger.cursor_field.as_deref(), wrong);
            check_nonblank(&format!("{at} dedupe_key"), trigger.dedupe_key.as_deref(), wrong);
            if let Some(key) = trigger.dedupe_key.as_deref().filter(|key| pill_proto::is_composite_key(key)) {
                let parts: Vec<&str> = key.split(pill_proto::TRIGGER_KEY_PARTS).collect();
                let apart = parts.iter().collect::<BTreeSet<_>>().len() == parts.len();
                if parts.len() > pill_proto::TRIGGER_KEY_PARTS_MAX || !apart || !parts.iter().all(|path| pill_proto::integrations_exec::trigger_items_path_ok(path)) {
                    wrong.push(format!("{at}: dedupe_key {key:?} joins 2 to {} dotted paths with +, each once (id+updated_at)", pill_proto::TRIGGER_KEY_PARTS_MAX));
                }
            }
            if trigger.event_schema.as_ref().is_some_and(|schema| !schema.is_object()) {
                wrong.push(format!("{at}: event_schema is not a JSON Schema object"));
            }
            match (trigger.kind, trigger.items_path.as_deref()) {
                (TriggerKind::Stream, Some(_)) => wrong.push(format!("{at}: a stream trigger takes no items_path (it prints one JSON event per line)")),
                (TriggerKind::Poll | TriggerKind::McpPoll, Some(path)) if !pill_proto::integrations_exec::trigger_items_path_ok(path) => wrong.push(format!(
                    "{at}: items_path {path:?} is not a dotted path of letters, digits, `_` and `-` (e.g. data), at most {} parts",
                    pill_proto::TRIGGER_PATH_DEPTH_MAX
                )),
                _ => {}
            }
            if trigger.kind == TriggerKind::Stream && !trigger.order.is_oldest_first() {
                wrong.push(format!("{at}: a stream trigger takes no order (its events are read as it prints them)"));
            }
            match (trigger.kind, trigger.empty_exit.as_ref()) {
                (TriggerKind::Stream, Some(_)) => wrong.push(format!("{at}: a stream trigger takes no empty_exit (a poll's quiet ending)")),
                (TriggerKind::McpPoll, Some(_)) => wrong.push(format!("{at}: an mcp_poll trigger takes no empty_exit (a tool has no exit code): say empty_text_match")),
                (TriggerKind::Poll, Some(quiet)) if !quiet.is_ok() => wrong.push(format!(
                    "{at}: empty_exit needs a code of 1 to 255 and stderr_contains of one line, not blank, at most {} bytes",
                    pill_proto::integrations_exec::TRIGGER_EMPTY_EXIT_SAYS_MAX
                )),
                _ => {}
            }
            if crate::runner::check_blocked_subcommands(self, &trigger.command_args).is_err() {
                wrong.push(format!("{at}: command_args run a blocked subcommand"));
            }
            // One error a flag: an exact pass is said as such, never again
            // as another spelling of itself.
            if let Some(flag) = self.blocked_flag_passed(&trigger.command_args) {
                wrong.push(format!("{at}: command_args pass blocked flag {flag:?}"));
            } else if let Err(crate::runner::RunnerError::BlockedFlag { flag, .. }) = crate::runner::check_blocked_flag_spellings(self, &trigger.command_args) {
                wrong.push(format!("{at}: command_args pass blocked flag {flag:?} by another spelling, and runtime.normalize_blocked_flags refuses it"));
            }
            if crate::runner::check_blocked_dotted_flags(self, &trigger.command_args).is_err() {
                wrong.push(format!("{at}: command_args pass a dotted flag, and runtime.block_dotted_flags refuses one"));
            }
        }
    }
}

/// Whether a trigger is of a kind its runtime can run: an MCP server's calls
/// one of its tools, any other runs a command.
fn check_trigger_runtime(at: &str, mode: RuntimeMode, trigger: &TriggerSpec, wrong: &mut Vec<String>) {
    match (mode, trigger.kind) {
        (RuntimeMode::Cli, TriggerKind::McpPoll) => wrong.push(format!("{at}: kind mcp_poll calls an MCP server's tool, and runtime.mode is cli")),
        (RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp, TriggerKind::Stream | TriggerKind::Poll) => wrong.push(format!("{at}: an MCP server runs no command: its triggers are of kind mcp_poll, calling a tool that only reads")),
        _ => {}
    }
    if trigger.kind == TriggerKind::McpPoll {
        return;
    }
    for (field, present) in [
        ("tool_name", trigger.tool_name.is_some()),
        ("server_id", trigger.server_id.is_some()),
        ("tool_args", !trigger.tool_args.is_empty()),
        ("empty_text_match", !trigger.empty_text_match.is_empty()),
        ("error_text_match", !trigger.error_text_match.is_empty()),
        ("error_field", trigger.error_field.is_some()),
        ("text_format", trigger.text_format.is_some()),
    ] {
        if present {
            wrong.push(format!("{at}: {field} is an mcp_poll trigger's alone"));
        }
    }
}

impl IntegrationManifest {
    /// What an `mcp_poll` trigger calls and how its answer reads.
    fn check_mcp_poll(&self, at: &str, trigger: &TriggerSpec, wrong: &mut Vec<String>) {
        use pill_proto::integrations_exec as exec;
        if !trigger.command_args.is_empty() {
            wrong.push(format!("{at}: an mcp_poll trigger takes no command_args: it calls tool_name with tool_args"));
        }
        match trigger.tool_name.as_deref() {
            None => wrong.push(format!("{at}: an mcp_poll trigger needs tool_name")),
            Some(tool) if !is_tool_name(tool) => wrong.push(format!("{at}: tool_name {tool:?} is not a tool's name (1 to 128 letters, digits, _, - or .)")),
            Some(tool) => {
                let lists = self.read_only_tool_lists();
                if !lists.is_empty() && !self.names_read_only(tool) {
                    wrong.push(format!("{at}: tool_name {tool} is not among auth.remote_mcp_api_key.read_only_tools: a trigger calls only what reads"));
                } else if lists.is_empty() && writes_by_name(tool) && !AUDITED_READS.contains(&(self.id.as_str(), tool)) {
                    wrong.push(format!("{at}: tool_name {tool} reads as one that changes something: a trigger calls only a tool that reads"));
                }
            }
        }
        let servers = &self.runtime.remote_mcp_servers;
        match (trigger.server_id.as_deref(), servers.is_empty()) {
            (None, false) => wrong.push(format!("{at}: runtime.remote_mcp_servers names several servers: say which with server_id")),
            (Some(_), true) => wrong.push(format!("{at}: server_id is for runtime.remote_mcp_servers alone: this integration is one server")),
            (Some(id), false) if !servers.iter().any(|server| server.id == id) => wrong.push(format!("{at}: server_id {id:?} is none of runtime.remote_mcp_servers")),
            _ => {}
        }
        if serde_json::to_string(&trigger.tool_args).map_or(usize::MAX, |text| text.len()) > exec::MCP_TOOL_ARGUMENTS_MOST {
            wrong.push(format!("{at}: tool_args are at most {} bytes", exec::MCP_TOOL_ARGUMENTS_MOST));
        }
        let cursor = exec::McpPollRun { tool_args: trigger.tool_args.clone(), ..Default::default() }.reads_cursor();
        if !trigger.is_diff() {
            if cursor && trigger.cursor_field.is_none() {
                wrong.push(format!("{at}: tool_args read {}, and no cursor_field says where it comes from", exec::CURSOR_PLACEHOLDER));
            }
            // A tool with no way to ask for what is new gives its newest
            // page each time: what is known there is told by its id.
            if trigger.cursor_field.is_none() && trigger.dedupe_key.is_none() {
                wrong.push(format!("{at}: an mcp_poll trigger needs cursor_field, dedupe_key or diff_fields"));
            }
        }
        for (what, texts) in [("empty_text_match", &trigger.empty_text_match), ("error_text_match", &trigger.error_text_match)] {
            let ok = |text: &String| !text.trim().is_empty() && text.len() <= exec::TRIGGER_TEXT_MATCH_LEN_MAX && !text.chars().any(char::is_control);
            if texts.len() > exec::TRIGGER_TEXT_MATCHES_MAX || !texts.iter().all(ok) {
                wrong.push(format!("{at}: {what} is at most {} texts of one line, not blank, at most {} bytes each", exec::TRIGGER_TEXT_MATCHES_MAX, exec::TRIGGER_TEXT_MATCH_LEN_MAX));
            }
        }
        if trigger.error_field.as_deref().is_some_and(|field| !exec::trigger_items_path_ok(field)) {
            wrong.push(format!("{at}: error_field is not a dotted path of letters, digits, `_` and `-`"));
        }
        // A machine on an older Pill would read its answers as JSON alone, and
        // no wire feature tells the two apart: only what the hub itself calls.
        if self.runtime.mode == RuntimeMode::StdioMcp && trigger.text_format.is_some_and(|format| !format.is_json()) {
            wrong.push(format!("{at}: text_format is json on a stdio_mcp: a machine on an older Pill reads no other"));
        }
    }
}

/// An `mcp_poll` trigger's `params`, each used in `tool_args`: a value whole
/// keeps its type, and a string put within a longer one, where the tool may
/// read it as part of a query, needs a `pattern`.
fn check_tool_params_used(at: &str, trigger: &TriggerSpec, wrong: &mut Vec<String>) {
    let names = match pill_proto::integrations_exec::tool_args_params(&trigger.tool_args, trigger.cursor_start.is_some()) {
        Ok(names) => names,
        Err(why) => {
            wrong.push(format!("{at}: tool_args: {why}"));
            return;
        }
    };
    check_json_params(at, "tool_args", &names, trigger, wrong);
    for (name, spec) in &trigger.params {
        if spec.flag.is_some() {
            wrong.push(format!("{at}: param {name:?} names a flag, and a tool has none"));
        }
        if !names.iter().any(|(used, _)| used == name) {
            wrong.push(format!("{at}: param {name:?} fills nothing in tool_args"));
        }
    }
}

/// The parameters a trigger's JSON (`what`) fills: each declared, and a
/// string within a longer text held to a `pattern` where it is no literal of
/// its own.
fn check_json_params(at: &str, what: &str, names: &[(String, bool)], trigger: &TriggerSpec, wrong: &mut Vec<String>) {
    for (name, whole) in names {
        match trigger.params.get(name) {
            None => wrong.push(format!("{at}: {what} fill {{param:{name}}}, which params does not declare")),
            Some(spec) if !whole && spec.kind == TriggerParamKind::String && spec.pattern.is_none() => {
                wrong.push(format!("{at}: {{param:{name}}} is part of a longer text in {what}: it needs a pattern, so no value says more than it should there"));
            }
            Some(_) => {}
        }
    }
}

/// How a trigger's answer is read and kept (`accepted_exit_codes`,
/// `empty_stdout`, `items_key_field`, `missing_items_empty`,
/// `field_allowlist`, `emit_removed`), and
/// what fills a query or a JSON argument (`json_args`, `cursor_start`): as
/// [`pill_proto::integrations_exec::TriggerHow::check`] holds it, and only on
/// a trigger it says something of.
fn check_trigger_how(at: &str, trigger: &TriggerSpec, wrong: &mut Vec<String>) {
    use pill_proto::integrations_exec as exec;
    if let Err(why) = trigger.how(None).check() {
        wrong.push(format!("{at}: {why}"));
    }
    if trigger.kind != TriggerKind::Poll {
        for (field, present) in [("accepted_exit_codes", !trigger.accepted_exit_codes.is_empty()), ("empty_stdout", !trigger.empty_stdout.is_empty()), ("json_args", !trigger.json_args.is_empty())] {
            if present {
                wrong.push(format!("{at}: {field} is a poll trigger's alone"));
            }
        }
    }
    if trigger.accepted_exit_codes.iter().any(|code| trigger.empty_exit.as_ref().is_some_and(|quiet| quiet.code == *code)) {
        wrong.push(format!("{at}: one code is both empty_exit's and among accepted_exit_codes"));
    }
    if trigger.accepted_exit_codes.iter().collect::<BTreeSet<_>>().len() != trigger.accepted_exit_codes.len() {
        wrong.push(format!("{at}: accepted_exit_codes names one twice"));
    }
    if !trigger.is_diff() && (trigger.items_key_field.is_some() || !trigger.emit_removed) {
        wrong.push(format!("{at}: items_key_field and emit_removed go with diff_fields"));
    }
    if trigger.items_key_field.is_some() && (trigger.items_path.is_none() || trigger.dedupe_key.is_none()) {
        wrong.push(format!("{at}: items_key_field needs items_path, which holds the map, and dedupe_key, which tells its items apart"));
    }
    if !trigger.emit_removed && trigger.dedupe_key.is_none() {
        wrong.push(format!("{at}: emit_removed goes with a list, told apart by dedupe_key"));
    }
    if trigger.missing_items_empty && (trigger.kind == TriggerKind::Stream || trigger.items_path.is_none()) {
        wrong.push(format!("{at}: missing_items_empty goes with a poll's items_path, which an empty answer leaves out"));
    }
    if trigger.missing_items_empty && trigger.is_diff() && trigger.dedupe_key.is_none() {
        wrong.push(format!("{at}: missing_items_empty goes with a list, told apart by dedupe_key"));
    }
    // What is read of an item is read once only its allowed fields are left.
    let keys = trigger.dedupe_key.iter().flat_map(|key| key.split(pill_proto::TRIGGER_KEY_PARTS)).chain(trigger.cursor_field.as_deref()).chain(trigger.diff_fields.iter().map(String::as_str));
    let filtered = trigger.filter_fields.iter().filter_map(|field| if trigger.is_diff() { field.strip_prefix("snapshot.") } else { Some(field.as_str()) });
    let mut said = BTreeSet::new();
    for field in keys.chain(filtered).filter(|field| !exec::field_allowed(&trigger.field_allowlist, field)) {
        if said.insert(field) {
            wrong.push(format!("{at}: field_allowlist does not name {field:?}, which this trigger reads"));
        }
    }
    let reads_cursor = trigger.command_args.iter().any(|word| exec::text_reads_cursor(word)) || trigger.json_args.values().any(exec::json_reads_cursor) || trigger.tool_args.values().any(exec::json_reads_cursor);
    if trigger.cursor_start.is_some() && !reads_cursor {
        wrong.push(format!("{at}: cursor_start starts a cursor nothing reads"));
    }
    for (name, _) in trigger.json_args.iter().filter(|(name, _)| !trigger.command_args.iter().any(|word| word.contains(&format!("{}{name}}}", exec::JSON_PLACEHOLDER_START)))) {
        wrong.push(format!("{at}: json_args {name:?} fills nothing in command_args"));
    }
    if trigger.params.contains_key(exec::CURSOR_NAME) && (trigger.fills_structured() || trigger.tool_args.values().any(|value| value.to_string().contains(exec::QUOTED_PLACEHOLDER_START) || value.to_string().contains(exec::SQL_PLACEHOLDER_START))) {
        wrong.push(format!("{at}: a parameter named cursor cannot be told from the cursor within a query"));
    }
    let texts = trigger.command_args.iter().cloned().chain(trigger.json_args.values().chain(trigger.tool_args.values()).flat_map(json_texts));
    let strings: BTreeSet<&str> = trigger.params.iter().filter(|(_, spec)| spec.kind == TriggerParamKind::String).map(|(name, _)| name.as_str()).collect();
    for text in texts {
        if let Some(why) = query_problem(&text, &strings) {
            wrong.push(format!("{at}: {text:?} {why}"));
        }
    }
}

/// Every text in a JSON value.
fn json_texts(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items.iter().flat_map(json_texts).collect(),
        Value::Object(map) => map.values().flat_map(json_texts).collect(),
        _ => Vec::new(),
    }
}

/// Why a text that fills a value within a query (`{quoted:...}`, `{sql:...}`)
/// could let one add to it, if it could; none for a text that fills none.
/// `strings`: the parameters that are text of any kind.
///
/// Each brings its own quotes, so it stands where the query is in no string
/// and touches nothing that would make another of it. Which text is a string
/// is read the one way every query language reads it, and what they read apart
/// is refused wherever in the query it is: a backslash before the quote a
/// string is in (an escape, or itself as in a KQL `@"..."`), a quote in a line
/// comment (one, or text, by whether `#`, `//` or `--` starts one there), a
/// block string, a dollar-quoted one and a `/*` comment. The audit script's
/// `queryProblem` reads the same.
fn query_problem(text: &str, strings: &BTreeSet<&str>) -> Option<&'static str> {
    use pill_proto::integrations_exec::{fill_pieces, FillAs, FillPiece};
    const QUOTED: &str = "puts quotes around {quoted:...} or {sql:...}, which bring their own";
    const COMMENTED: &str = "has a quote or a value in a line comment (#, // or --), which not every query language reads as one: write it without";
    let pieces = fill_pieces(text).ok()?;
    let literal = |piece: &FillPiece<'_>| matches!(piece, FillPiece::Cursor(how) | FillPiece::Param(_, how) if *how != FillAs::Text);
    if !pieces.iter().any(literal) {
        return None;
    }
    let written: String = pieces.iter().filter_map(|piece| if let FillPiece::Text(text) = piece { Some(*text) } else { None }).collect::<Vec<_>>().join(" ");
    if ["\"\"\"", "'''", "```", "/*"].iter().any(|mark| written.contains(mark)) || dollar_quoted(&written) {
        return Some("fills a value in a query that holds a block string, a $$ string or a /* comment: write it without");
    }
    // The quote it is within, and whether a line comment began and its line
    // has not ended.
    let (mut open, mut comment): (Option<char>, bool) = (None, false);
    for (n, piece) in pieces.iter().enumerate() {
        match piece {
            FillPiece::Text(text) => {
                // An odd backslash came last; and what came before it at all.
                let (mut escaped, mut last) = (false, ' ');
                for c in text.chars() {
                    let quote = matches!(c, '"' | '\'' | '`');
                    if comment {
                        if quote {
                            return Some(COMMENTED);
                        }
                        comment = c != '\n';
                    } else if let Some(within) = open {
                        if c == within {
                            if escaped {
                                return Some("has a backslash before a quote in a string, which query languages read apart: write it another way");
                            }
                            open = None;
                        }
                        escaped = c == '\\' && !escaped;
                    } else if quote {
                        (open, escaped) = (Some(c), false);
                    } else {
                        comment = c == '#' || (matches!(c, '/' | '-') && last == c);
                    }
                    last = c;
                }
            }
            piece if literal(piece) => {
                let ends = |text: &str| text.chars().next_back().is_some_and(|c| c.is_alphanumeric() || matches!(c, '"' | '\'' | '`' | '\\' | '@' | '_'));
                let starts = |text: &str| text.starts_with(['"', '\'', '`', '\\']);
                let before = n.checked_sub(1).and_then(|n| pieces.get(n)).is_some_and(|piece| !matches!(piece, FillPiece::Text(text) if !ends(text)));
                let after = pieces.get(n + 1).is_some_and(|piece| !matches!(piece, FillPiece::Text(text) if !starts(text)));
                if comment {
                    return Some(COMMENTED);
                }
                if open.is_some() || before || after {
                    return Some(QUOTED);
                }
            }
            FillPiece::Cursor(_) => return Some("puts {cursor} into a query as it is: write {quoted:cursor} or {sql:cursor}"),
            FillPiece::Param(name, _) if strings.contains(name) => return Some("puts a text parameter into a query as it is: write {quoted:<name>} or {sql:<name>}"),
            FillPiece::Param(..) | FillPiece::Json(_) => {}
        }
    }
    None
}

/// Whether a query holds what may start or end a dollar-quoted string: `$$`,
/// or `$tag$`.
fn dollar_quoted(text: &str) -> bool {
    // Only letters, digits and `_` came since a `$`.
    let mut tag = false;
    for c in text.chars() {
        if c == '$' && tag {
            return true;
        }
        tag = c == '$' || (tag && (c.is_alphanumeric() || c == '_'));
    }
    false
}

/// A trigger's `params`: each well formed, each used, and each only ever
/// the value of a flag, or a word of its own that its type or `pattern`
/// keeps from naming a subcommand.
fn check_trigger_params_declared(at: &str, trigger: &TriggerSpec, wrong: &mut Vec<String>) {
    use pill_proto::integrations_exec as exec;
    if trigger.params.len() > exec::TRIGGER_PARAMS_MAX {
        wrong.push(format!("{at}: more than {} params", exec::TRIGGER_PARAMS_MAX));
    }
    for (name, spec) in &trigger.params {
        let at = format!("{at}: param {name:?}");
        if !exec::trigger_param_name_ok(name) {
            wrong.push(format!("{at} is not lower-case letters, digits and `_`, starting with a letter"));
        }
        if spec.description.trim().is_empty() || spec.description.chars().any(char::is_control) {
            wrong.push(format!("{at} needs a description of one line"));
        }
        if spec.kind != TriggerParamKind::String && (spec.pattern.is_some() || spec.max_len.is_some()) {
            wrong.push(format!("{at}: only a string takes pattern and max_len"));
        }
        if spec.max_len.is_some_and(|most| most == 0 || most > exec::TRIGGER_PARAM_LEN_MAX) {
            wrong.push(format!("{at}: max_len is 1 to {}", exec::TRIGGER_PARAM_LEN_MAX));
        }
        if let Some(pattern) = &spec.pattern {
            if pattern.is_empty() || pattern.len() > exec::TRIGGER_PARAM_PATTERN_MAX {
                wrong.push(format!("{at}: pattern is 1 to {} bytes", exec::TRIGGER_PARAM_PATTERN_MAX));
            } else if let Err(why) = param_matches(pattern, "") {
                wrong.push(format!("{at}: pattern cannot be read: {why}"));
            }
        }
        if spec.flag.as_deref().is_some_and(|flag| !is_flag_word(flag)) {
            wrong.push(format!("{at}: flag is not one flag (--repo)"));
        }
    }
    if trigger.kind == TriggerKind::McpPoll {
        check_tool_params_used(at, trigger, wrong);
        return;
    }
    let mut used: BTreeSet<&str> = BTreeSet::new();
    let mut in_json = Vec::new();
    for template in trigger.json_args.values() {
        match exec::json_params(template, trigger.cursor_start.is_some()) {
            Ok(names) => in_json.extend(names),
            // Said by `check_trigger_how`.
            Err(_) => return,
        }
    }
    check_json_params(at, "json_args", &in_json, trigger, wrong);
    used.extend(in_json.iter().map(|(name, _)| name.as_str()));
    for (n, word) in trigger.command_args.iter().enumerate() {
        let pieces = match exec::fill_pieces(word) {
            Ok(pieces) => pieces,
            Err(why) => {
                wrong.push(format!("{at}: command_args: {why}"));
                continue;
            }
        };
        let reads_cursor = pieces.iter().any(|piece| matches!(piece, exec::FillPiece::Cursor(_)));
        let names: Vec<(&str, exec::FillAs)> = pieces.iter().filter_map(|piece| if let exec::FillPiece::Param(name, how) = piece { Some((*name, *how)) } else { None }).collect();
        let before = n.checked_sub(1).and_then(|n| trigger.command_args.get(n)).map(String::as_str);
        // A flag's value within its own word, never part of its name.
        let in_a_flags_name = word.starts_with('-') && word.split_once('=').is_none_or(|(flag, _)| flag.contains('{'));
        if let Some(exec::FillPiece::Json(name)) = pieces.iter().find(|piece| matches!(piece, exec::FillPiece::Json(_))) {
            let whole = match pieces.as_slice() {
                [_] => n > 0,
                [exec::FillPiece::Text(flag), exec::FillPiece::Json(_)] => flag.strip_suffix('=').is_some_and(is_flag_word),
                _ => false,
            };
            if !whole {
                wrong.push(format!("{at}: {{json:{name}}} is a word of its own, or all of a flag's value (--data={{json:{name}}}): {word:?}"));
            }
            if !trigger.json_args.contains_key(*name) {
                wrong.push(format!("{at}: command_args fill {{json:{name}}}, which json_args does not declare"));
            }
            continue;
        }
        // Part of a query: its literal alone is filled, and the query is
        // always asked whole.
        let in_a_query = pieces.iter().any(|piece| matches!(piece, exec::FillPiece::Cursor(how) | exec::FillPiece::Param(_, how) if *how != exec::FillAs::Text));
        if in_a_query {
            if n == 0 || in_a_flags_name {
                wrong.push(format!("{at}: {word:?} is no query a flag or a command takes: {{quoted:...}} and {{sql:...}} fill a value in one"));
            }
            if reads_cursor && trigger.cursor_start.is_none() {
                wrong.push(format!("{at}: {word:?} reads the cursor within a query, which a first poll would leave out whole: say cursor_start"));
            }
        }
        // With no cursor yet its word is left out whole, and what narrows
        // the call would go with it.
        if !names.is_empty() && reads_cursor && trigger.cursor_start.is_none() {
            wrong.push(format!("{at}: {word:?} fills both {} and a parameter: give each a word of its own, or a first poll, which has no cursor, runs without the parameter", exec::CURSOR_PLACEHOLDER));
        }
        for (name, _) in names {
            let Some(spec) = trigger.params.get(name) else {
                wrong.push(format!("{at}: command_args fill {{param:{name}}}, which params does not declare"));
                continue;
            };
            used.insert(name);
            if in_a_query {
                if !spec.required {
                    wrong.push(format!("{at}: {{param:{name}}} is part of a query, which would go whole where it is not set: make it required"));
                }
            } else if let Some(flag) = &spec.flag {
                if before != Some(flag.as_str()) {
                    wrong.push(format!("{at}: {{param:{name}}} does not follow its flag {flag} in command_args"));
                }
            } else if word.starts_with('-') {
                // `--repo={param:repo}`: one word, left out whole. A name the
                // value could finish (`--{param:x}`) is no value of a flag.
                if in_a_flags_name {
                    wrong.push(format!("{at}: {{param:{name}}} is part of a flag's name in {word:?}: it only ever fills a value"));
                }
            } else if before.is_some_and(is_flag_word) {
                wrong.push(format!("{at}: {{param:{name}}} follows {}: name it as its flag, so both go when it is not set", before.unwrap_or_default()));
            } else if n == 0 || (spec.kind == TriggerParamKind::String && spec.pattern.is_none()) {
                wrong.push(format!("{at}: {{param:{name}}} is a word of its own: never the first, and a string needs a pattern, so no value names a subcommand"));
            }
        }
    }
    for name in trigger.params.keys().filter(|name| !used.contains(name.as_str())) {
        wrong.push(format!("{at}: param {name:?} fills nothing in command_args"));
    }
}

/// Whether a word is a flag by itself, its value the next word: `-R`,
/// `--repo`, never `--repo=x`, `-` or `--`.
fn is_flag_word(word: &str) -> bool {
    word.strip_prefix("--").or_else(|| word.strip_prefix('-')).is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

/// A trigger's `filter_fields` and `diff_fields`: dotted paths, each once,
/// and what a poll for a change of state may not also say.
fn check_trigger_fields(at: &str, trigger: &TriggerSpec, wrong: &mut Vec<String>) {
    for (what, fields) in [("filter_fields", &trigger.filter_fields), ("diff_fields", &trigger.diff_fields)] {
        if fields.len() > pill_proto::TRIGGER_FIELDS_MAX {
            wrong.push(format!("{at}: more than {} {what}", pill_proto::TRIGGER_FIELDS_MAX));
        }
        let mut seen = BTreeSet::new();
        for field in fields {
            if !pill_proto::integrations_exec::trigger_items_path_ok(field) {
                wrong.push(format!("{at}: {what} {field:?} is not a dotted path of letters, digits, `_` and `-`, at most {} parts", pill_proto::TRIGGER_PATH_DEPTH_MAX));
            } else if !seen.insert(field.as_str()) {
                wrong.push(format!("{at}: {what} names {field:?} twice"));
            }
        }
    }
    if !trigger.is_diff() {
        return;
    }
    if trigger.kind == TriggerKind::Stream {
        wrong.push(format!("{at}: a stream trigger takes no diff_fields (a poll's, for a change of state)"));
    }
    if trigger.cursor_field.is_some() || !trigger.order.is_oldest_first() || trigger.command_args.iter().any(|arg| pill_proto::integrations_exec::text_reads_cursor(arg)) || trigger.json_args.values().chain(trigger.tool_args.values()).any(pill_proto::integrations_exec::json_reads_cursor) {
        wrong.push(format!("{at}: a poll with diff_fields reads a state, not a list: it takes no cursor_field, no {{cursor}} and no order"));
    }
    // Its event is `{change, previous, current, changed_fields, snapshot}`,
    // `previous` and `current` keyed by the whole path: a dotted one is read
    // in the snapshot.
    for field in &trigger.filter_fields {
        let reads = match field.split_once('.') {
            Some(("snapshot", _)) => true,
            Some(("previous" | "current", watched)) => !watched.contains('.') && trigger.diff_fields.iter().any(|f| f == watched),
            _ => field == "change" || field == "changed_fields",
        };
        if !reads {
            wrong.push(format!("{at}: filter_fields {field:?} is no field of a change of state: change, changed_fields, current.<diff field>, previous.<diff field> (one with no dot) or snapshot.<path>"));
        }
    }
}

impl PlaceManifest {
    /// Reads one, refusing any key that names a webhook.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|err| format!("not JSON: {err}"))?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<Self, String> {
        parse(value, "place")
    }

    /// Everything wrong with it, in words, as [`IntegrationManifest::check`].
    pub fn check(&self, package_dir: Option<&Path>, allow_built_in: bool) -> Result<(), Vec<String>> {
        let mut wrong = Vec::new();
        Header {
            spec: Some(self.spec),
            id: &self.id,
            name: &self.name,
            version: &self.version,
            kind: &self.kind,
            publisher: Some(&self.publisher),
            built_in: self.built_in,
            icon: Some(&self.icon),
            summary: self.summary.as_deref(),
            setup_url: self.setup_url.as_deref(),
            ways_link_setup: false,
            setup_note: self.setup_note.as_deref(),
            setup_steps: &self.setup_steps,
            tips: &self.tips,
        }
        .check("place", package_dir, allow_built_in, &mut wrong);
        check_program("run.command", &self.run.command, &mut wrong);
        check_argv("run.args", &self.run.args, &mut wrong);
        if is_interpreter(&self.run.command) && !pins_script(&self.run.command, &self.run.args) {
            wrong.push("run.command is an interpreter: run.args must start with its script in the package (./main.js), -m <module> for Python, or -jar ./<name>.jar for Java".into());
        }
        let mut names = BTreeSet::new();
        for secret in &self.secrets {
            check_env_name("secrets", secret, &mut wrong);
            if !names.insert(secret.as_str()) {
                wrong.push(format!("secrets names {secret} twice"));
            }
        }
        match &self.capabilities {
            Some(capabilities) => check_place_capabilities(capabilities, &mut wrong),
            None if self.place_kind == PlaceKind::SandboxProvider => wrong.push("a sandbox provider says its capabilities (with fields)".into()),
            None => {}
        }
        if self.place_kind == PlaceKind::SandboxProvider && self.capabilities.as_ref().is_some_and(|c| c.fields.is_none()) {
            wrong.push("a sandbox provider's capabilities say its fields".into());
        }
        let mut auth = BTreeSet::new();
        for field in &self.auth {
            if !snake().is_match(&field.name) {
                wrong.push(format!("auth name {:?} is not snake_case", field.name));
            } else if !auth.insert(field.name.as_str()) {
                wrong.push(format!("auth names {} twice", field.name));
            }
            check_nonblank(&format!("auth {} hint", field.name), field.hint.as_deref(), &mut wrong);
            check_nonblank(&format!("auth {} placeholder", field.name), field.placeholder.as_deref(), &mut wrong);
            check_pattern(&format!("auth {} pattern", field.name), field.pattern.as_deref(), &mut wrong);
        }
        let mut settings = BTreeSet::new();
        for setting in &self.settings {
            if !snake().is_match(&setting.name) {
                wrong.push(format!("settings name {:?} is not snake_case", setting.name));
            } else if !settings.insert(setting.name.as_str()) {
                wrong.push(format!("settings names {} twice", setting.name));
            }
            if setting.options.iter().any(|option| option.value.is_empty() || option.label.trim().is_empty()) {
                wrong.push(format!("setting {} has an option without a value or a label", setting.name));
            }
            check_nonblank(&format!("setting {} hint", setting.name), setting.hint.as_deref(), &mut wrong);
            check_nonblank(&format!("setting {} placeholder", setting.name), setting.placeholder.as_deref(), &mut wrong);
            check_pattern(&format!("setting {} pattern", setting.name), setting.pattern.as_deref(), &mut wrong);
        }
        check_hosts(&self.permissions.network, &mut wrong);
        check_public_webhook(self.permissions.public_webhook, &mut wrong);
        done(wrong)
    }
}

fn check_place_capabilities(capabilities: &PlaceCapabilities, wrong: &mut Vec<String>) {
    for key in capabilities.fields.iter().flat_map(BTreeMap::keys).filter(|key| !SANDBOX_FIELDS.contains(&key.as_str())) {
        wrong.push(format!("capabilities.fields {key:?} is not a sandbox provider field ({})", SANDBOX_FIELDS.join(", ")));
    }
    for item in capabilities.create.iter().filter(|item| !SANDBOX_CREATE.contains(&item.as_str())) {
        wrong.push(format!("capabilities.create {item:?} is not one of {}", SANDBOX_CREATE.join(", ")));
    }
    unique("capabilities.create", &capabilities.create, wrong);
    if !capabilities.endpoint && capabilities.create.iter().any(|item| item == "endpoint_port") {
        wrong.push("capabilities.create endpoint_port needs capabilities.endpoint".into());
    }
    if let Some(closed) = &capabilities.closed_inbound {
        if !closed_inbound().is_match(closed) {
            wrong.push(format!("capabilities.closed_inbound {closed:?} is not a short name"));
        }
        if !capabilities.create.iter().any(|item| item == "inbound") {
            wrong.push("capabilities.closed_inbound needs inbound in capabilities.create".into());
        }
    }
}

impl SandboxManifest {
    /// Reads one, refusing any key that names a webhook.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|err| format!("not JSON: {err}"))?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<Self, String> {
        parse(value, "sandbox")
    }

    /// What the hub's own check says (`SandboxPluginManifest::check`), and
    /// the shared metadata's rules.
    pub fn check(&self, package_dir: Option<&Path>, allow_built_in: bool) -> Result<(), Vec<String>> {
        let mut wrong = self.to_proto().check();
        Header {
            spec: None,
            id: &self.id,
            name: &self.name,
            version: &self.version,
            kind: &self.kind,
            publisher: self.publisher.as_deref(),
            built_in: self.built_in,
            icon: self.icon.as_deref(),
            summary: self.summary.as_deref(),
            setup_url: None,
            ways_link_setup: false,
            setup_note: self.setup_note.as_deref(),
            setup_steps: &self.setup_steps,
            tips: &self.tips,
        }
        .check("sandbox", package_dir, allow_built_in, &mut wrong);
        if self.built_in && self.setup_url.is_none() {
            wrong.push("a built-in plugin says where it is set up (`setup_url`, an https:// page)".into());
        }
        if is_shell(&self.run.command) || is_interpreter(&self.run.command) {
            wrong.push(format!("run.command {:?} is a shell, launcher or interpreter: name the provider's own program", self.run.command));
        }
        if let Err(why) = pill_proto::places::program_in(Path::new("."), &self.run.command) {
            wrong.push(why);
        }
        if let Some(bad) = self.secrets.iter().find(|secret| !sandbox_secret().is_match(secret)) {
            wrong.push(format!("secrets {bad:?} is not a variable name"));
        }
        // A secret becomes a variable of the provider's: never one that
        // makes the loader run something else.
        if let Some(bad) = self.secrets.iter().find(|secret| ["LD_", "DYLD_"].iter().any(|prefix| secret.to_ascii_uppercase().starts_with(prefix))) {
            wrong.push(format!("secrets {bad:?} is a loader variable (LD_*, DYLD_*): it would make the provider load other code"));
        }
        if let Some(permissions) = &self.permissions {
            check_hosts(&permissions.network, &mut wrong);
            check_public_webhook(permissions.public_webhook, &mut wrong);
        }
        let mut seen = BTreeSet::new();
        wrong.retain(|why| seen.insert(why.clone()));
        done(wrong)
    }
}

// ------------------------------------------------- contract adapters (F3)

/// The most characters (Unicode scalar values, as JSON Schema's
/// `maxLength` counts them) a JSON pointer of an adapter's projection is.
/// Every adapter length limit counts characters, never bytes.
pub const ADAPTER_POINTER_MOST: usize = 256;
/// The most words an adapter op's argv is.
pub const ADAPTER_ARGV_MOST: usize = 48;
/// The most characters one literal word of an adapter op's argv (or one
/// literal text argument of an MCP op) is.
pub const ADAPTER_LITERAL_MOST: usize = 4096;
/// The most entries one `value_map` holds.
pub const ADAPTER_VALUE_MAP_MOST: usize = 64;
/// The `list` op's name, which every adapter has.
pub const ADAPTER_LIST_OP: &str = "list";

/// Whether an adapter only reads, or writes too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterMode {
    ReadOnly,
    ReadWrite,
}

/// How an adapter keeps its slot's rows fresh: the manifest's own
/// triggers, one of each kind at most ([`TriggerSpec`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterRefresh {
    /// A `triggers[].id` of kind `stream`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// A `triggers[].id` of kind `poll`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<String>,
}

/// `adapters.<contract>`: how an integration serves one typed data
/// contract (Foundations F3). Declarative alone: fixed argv words or a
/// fixed MCP tool, inputs passed through strict scalar encoders, and a
/// closed projection of the output onto the contract's own fields. No
/// script, no shell, no free-form transform (Wave 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractAdapterSpec {
    /// The adapter's own version, `MAJOR.MINOR.PATCH`.
    pub version: String,
    pub mode: AdapterMode,
    /// `list` always; the contract's write too when `read_write`, and
    /// never when `read_only`.
    pub ops: BTreeMap<String, ContractAdapterOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<AdapterRefresh>,
}

/// How an adapter's write tightens what its contract says of it: it
/// never loosens one. Any of these asks the member through a one-use
/// Inbox Ask before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterEffect {
    /// It removes or overwrites what cannot be put back.
    Destructive,
    /// It reaches someone outside (a message sent, a notification).
    External,
    /// It touches data the member would want to see first.
    Sensitive,
    /// It spends money or a metered quota.
    Costly,
}

/// One op of an adapter, by how it runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContractAdapterOp {
    /// A run of the integration's own program (`runtime.mode: cli`).
    Cli {
        argv: Vec<CliArgToken>,
        result: ContractResultProjection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect_override: Option<AdapterEffect>,
        #[serde(default, skip_serializing_if = "is_false")]
        requires_ask: bool,
        /// How the provider says a write lost its compare-and-set (a write
        /// passing `/expected_rev` alone): answered `conflict`, never an
        /// unknown outcome.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conflict: Option<AdapterConflictMatch>,
    },
    /// A call of one MCP tool (`runtime.mode: stdio_mcp | remote_mcp`).
    Mcp {
        /// `default`, or a `runtime.remote_mcp_servers[].id`.
        server: String,
        tool: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        args: BTreeMap<String, McpArgValue>,
        /// The tool's input schema as approved (`sha256:<hex>` of its
        /// canonical JSON): a tool whose schema drifted is never called.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_schema_sha256: Option<String>,
        result: ContractResultProjection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect_override: Option<AdapterEffect>,
        #[serde(default, skip_serializing_if = "is_false")]
        requires_ask: bool,
        /// As a CLI op's `conflict`: the tool's error codes, words or
        /// result that say its compare-and-set was lost.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conflict: Option<AdapterConflictMatch>,
    },
}

/// The most entries each list of an [`AdapterConflictMatch`] holds.
pub const ADAPTER_CONFLICT_MOST: usize = 8;
/// The most characters one `text_contains` word or `json_values` value is.
pub const ADAPTER_CONFLICT_TEXT_MOST: usize = 128;

/// How a provider says a write's own compare-and-set was lost (its row's
/// revision or ETag moved since `/expected_rev`): checked by the hub alone,
/// on the provider's answer, so nothing of that answer reaches a View. Any
/// one matcher that holds is a conflict.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterConflictMatch {
    /// A CLI op's non-zero exit codes that mean a conflict.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exit_codes: Vec<i32>,
    /// An MCP op's JSON-RPC error codes that mean a conflict.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub error_codes: Vec<i64>,
    /// Words (case aside) the failure's text holds: a CLI's standard error
    /// or output on a non-zero exit, an MCP error's message or an
    /// `isError` result's text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_contains: Vec<String>,
    /// Where in the answer's JSON a provider's own error envelope says
    /// why, with `json_values` the words there that mean a conflict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_pointer: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub json_values: Vec<String>,
}

impl AdapterConflictMatch {
    /// Whether a failed or answered run says a conflict: `exit_code` a
    /// CLI's (non-zero), `error_code` an MCP error's, `texts` what it said,
    /// `json` its answer as JSON.
    pub fn matches(&self, exit_code: Option<i32>, error_code: Option<i64>, texts: &[&str], json: Option<&Value>) -> bool {
        if exit_code.is_some_and(|code| code != 0 && self.exit_codes.contains(&code)) {
            return true;
        }
        if error_code.is_some_and(|code| self.error_codes.contains(&code)) {
            return true;
        }
        if !self.text_contains.is_empty() {
            let lower: Vec<String> = texts.iter().map(|t| t.to_lowercase()).collect();
            if self.text_contains.iter().any(|word| {
                let word = word.to_lowercase();
                lower.iter().any(|t| t.contains(&word))
            }) {
                return true;
            }
        }
        if let (Some(pointer), Some(json)) = (&self.json_pointer, json) {
            let said = match json.pointer(pointer) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                Some(Value::Bool(b)) => Some(b.to_string()),
                _ => None,
            };
            if said.is_some_and(|said| self.json_values.iter().any(|v| v == &said)) {
                return true;
            }
        }
        false
    }

    fn check(&self, at: &str, cli: bool, wrong: &mut Vec<String>) {
        let field = format!("{at}.conflict");
        if self.exit_codes.is_empty() && self.error_codes.is_empty() && self.text_contains.is_empty() && self.json_pointer.is_none() {
            wrong.push(format!("{field} names at least one of `exit_codes`, `error_codes`, `text_contains` or `json_pointer`"));
        }
        if !self.exit_codes.is_empty() {
            if !cli {
                wrong.push(format!("{field}.exit_codes are a CLI op's alone"));
            }
            if self.exit_codes.len() > ADAPTER_CONFLICT_MOST || self.exit_codes.contains(&0) || self.exit_codes.iter().collect::<BTreeSet<_>>().len() != self.exit_codes.len() {
                wrong.push(format!("{field}.exit_codes are 1 to {ADAPTER_CONFLICT_MOST} non-zero exit codes, none twice"));
            }
        }
        if !self.error_codes.is_empty() {
            if cli {
                wrong.push(format!("{field}.error_codes are an MCP op's alone"));
            }
            if self.error_codes.len() > ADAPTER_CONFLICT_MOST || self.error_codes.iter().collect::<BTreeSet<_>>().len() != self.error_codes.len() {
                wrong.push(format!("{field}.error_codes are at most {ADAPTER_CONFLICT_MOST}, none twice"));
            }
        }
        let word_ok = |w: &String| !w.is_empty() && w.chars().count() <= ADAPTER_CONFLICT_TEXT_MOST && !w.chars().any(char::is_control);
        if self.text_contains.len() > ADAPTER_CONFLICT_MOST || !self.text_contains.iter().all(word_ok) {
            wrong.push(format!("{field}.text_contains is at most {ADAPTER_CONFLICT_MOST} words of 1 to {ADAPTER_CONFLICT_TEXT_MOST} characters, no control character"));
        }
        match (&self.json_pointer, self.json_values.is_empty()) {
            (Some(pointer), false) => {
                if pointer.is_empty() || !adapter_pointer_ok(pointer, false) {
                    wrong.push(format!("{field}.json_pointer `{pointer}` is no JSON pointer an adapter may name"));
                }
                if self.json_values.len() > ADAPTER_CONFLICT_MOST || !self.json_values.iter().all(word_ok) {
                    wrong.push(format!("{field}.json_values is 1 to {ADAPTER_CONFLICT_MOST} values of 1 to {ADAPTER_CONFLICT_TEXT_MOST} characters, no control character"));
                }
            }
            (None, true) => {}
            _ => wrong.push(format!("{field}.json_pointer and json_values go together")),
        }
    }
}

impl ContractAdapterOp {
    pub fn result(&self) -> &ContractResultProjection {
        match self {
            ContractAdapterOp::Cli { result, .. } | ContractAdapterOp::Mcp { result, .. } => result,
        }
    }

    pub fn effect_override(&self) -> Option<AdapterEffect> {
        match self {
            ContractAdapterOp::Cli { effect_override, .. } | ContractAdapterOp::Mcp { effect_override, .. } => *effect_override,
        }
    }

    pub fn requires_ask(&self) -> bool {
        match self {
            ContractAdapterOp::Cli { requires_ask, .. } | ContractAdapterOp::Mcp { requires_ask, .. } => *requires_ask,
        }
    }

    /// How the provider says a write's compare-and-set was lost, where the
    /// manifest says so.
    pub fn conflict(&self) -> Option<&AdapterConflictMatch> {
        match self {
            ContractAdapterOp::Cli { conflict, .. } | ContractAdapterOp::Mcp { conflict, .. } => conflict.as_ref(),
        }
    }

    /// Whether running it asks the member in their Inbox first.
    pub fn asks_first(&self) -> bool {
        self.requires_ask() || self.effect_override().is_some()
    }

    /// Every input it reads, by pointer.
    pub fn input_pointers(&self) -> Vec<&ArgRef> {
        match self {
            ContractAdapterOp::Cli { argv, .. } => argv
                .iter()
                .filter_map(|t| match t {
                    CliArgToken::Arg(arg) => Some(arg),
                    CliArgToken::Literal(_) => None,
                })
                .collect(),
            ContractAdapterOp::Mcp { args, .. } => args
                .values()
                .filter_map(|v| match v {
                    McpArgValue::Arg(arg) => Some(arg),
                    McpArgValue::Literal(_) => None,
                })
                .collect(),
        }
    }
}

/// How an input becomes one argument: each encoder takes one scalar shape
/// and refuses anything else, so no input becomes a flag, a path or two
/// words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgEncoding {
    /// A row id: 1 to 64 of `A-Za-z0-9_-`, never starting with `-`.
    Id,
    /// A whole number.
    Int,
    /// One of the contract's words, mapped by `map` where given.
    Enum,
    /// An opaque revision, cursor or ETag: 1 to 512 of `A-Za-z0-9._:+=-`,
    /// `"` (an RFC 9110 entity tag, `W/"…"` included) and `/` (never
    /// first, never `..` anywhere), never starting with `-`.
    Cursor,
    /// `true` or `false`.
    Bool,
    /// Text of one line: no control character, never starting with `-`.
    Text,
    /// Structured JSON, for an MCP tool's argument alone.
    Json,
}

/// An input an op reads: `/limit`, `/id`, `/expected_rev` or one of the
/// write's params (`/state`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgRef {
    pub arg: String,
    #[serde(rename = "as")]
    pub encoding: ArgEncoding,
    /// Fixed text the value is joined to, one word (`id=`, `--state=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// An `enum` input's contract word to the provider's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub map: BTreeMap<String, String>,
}

/// One word of a CLI op's argv: fixed, or one input encoded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CliArgToken {
    Literal(String),
    Arg(ArgRef),
}

/// One argument of an MCP op: fixed scalar, or one input encoded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum McpArgValue {
    Arg(ArgRef),
    Literal(Value),
}

/// Where in an op's output the contract's rows and fields are: JSON
/// pointers alone (`items` may name `*` for every element, to flatten).
/// Nothing it does not name crosses.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractResultProjection {
    /// `list`'s rows (`""`: the output is the array).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<String>,
    /// `list`'s next page's cursor, where it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// A row's id, within each item (a write's: within its output).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A row's revision; left out, the hub's digest of its fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, FieldProjection>,
}

/// One contract field, from the output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FieldProjection {
    /// A JSON pointer, read as it is.
    Pointer(String),
    Mapped(MappedField),
}

/// A field read through a map, or a constant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappedField {
    /// Left out: always `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<String>,
    /// The provider's word to the contract's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub value_map: BTreeMap<String, String>,
    /// What it reads where the pointer finds nothing (or null), or a word
    /// the map does not name. An explicit `null` is kept as one (a
    /// nullable field's), never read as left out.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "explicit_value")]
    pub default: Option<Value>,
}

/// A value that is there, `null` included: `Some(Value::Null)` for an
/// explicit `null` (left out, the field's `default` gives `None`).
fn explicit_value<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

impl FieldProjection {
    pub fn pointer(&self) -> Option<&str> {
        match self {
            FieldProjection::Pointer(p) => Some(p),
            FieldProjection::Mapped(m) => m.pointer.as_deref(),
        }
    }

    /// The field read from one item: mapped, defaulted, numbers as text
    /// where the contract keeps text. None: nothing there.
    pub fn read(&self, item: &Value, text_kind: bool) -> Option<Value> {
        let found = self.pointer().and_then(|p| item.pointer(p)).filter(|v| !v.is_null()).cloned();
        let found = match (found, text_kind) {
            (Some(Value::Number(n)), true) => Some(Value::String(n.to_string())),
            (found, _) => found,
        };
        match self {
            FieldProjection::Pointer(_) => found,
            FieldProjection::Mapped(m) => match found {
                Some(Value::String(word)) if !m.value_map.is_empty() => m.value_map.get(&word).map(|w| Value::String(w.clone())).or_else(|| m.default.clone()),
                Some(Value::Bool(b)) if !m.value_map.is_empty() => m.value_map.get(&b.to_string()).map(|w| Value::String(w.clone())).or_else(|| m.default.clone()),
                Some(other) => Some(other),
                None => m.default.clone(),
            },
        }
    }
}

/// Reads `pointer` of `value`, `*` taking every element of an array:
/// flattened, in order. A pointer that finds nothing reads nothing.
pub fn pointer_all<'a>(value: &'a Value, pointer: &str) -> Vec<&'a Value> {
    let mut at: Vec<&Value> = vec![value];
    if pointer.is_empty() {
        return at;
    }
    for raw in pointer[1..].split('/') {
        let token = raw.replace("~1", "/").replace("~0", "~");
        let mut next = Vec::new();
        for v in at {
            if token == "*" {
                if let Value::Array(items) = v {
                    next.extend(items.iter());
                }
                continue;
            }
            let child = match v {
                Value::Object(map) => map.get(&token),
                Value::Array(items) => token.parse::<usize>().ok().and_then(|i| items.get(i)),
                _ => None,
            };
            next.extend(child);
        }
        at = next;
    }
    at
}

/// Whether `pointer` is a JSON pointer an adapter may name: `""` or
/// `/`-led tokens, escapes `~0`/`~1` alone, no control character, at most
/// [`ADAPTER_POINTER_MOST`] characters; `*` tokens only where `wildcard`.
pub fn adapter_pointer_ok(pointer: &str, wildcard: bool) -> bool {
    if pointer.chars().count() > ADAPTER_POINTER_MOST || pointer.chars().any(char::is_control) {
        return false;
    }
    if pointer.is_empty() {
        return true;
    }
    let Some(rest) = pointer.strip_prefix('/') else { return false };
    rest.split('/').all(|token| {
        let mut chars = token.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '~' && !matches!(chars.next(), Some('0' | '1')) {
                return false;
            }
        }
        wildcard || token != "*"
    })
}

/// Whether `text` is `MAJOR.MINOR.PATCH`, no leading zeroes.
pub fn is_semver(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().count() <= 9 && p.bytes().all(|b| b.is_ascii_digit()) && (p.len() == 1 || !p.starts_with('0')))
}

fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), canonical(v))).collect::<BTreeMap<_, _>>().into_iter().collect()),
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// `sha256:<hex>` of a JSON value's canonical text (keys sorted at every
/// level): an MCP tool's input schema, as `tool_schema_sha256` pins it.
pub fn canonical_sha256(value: &Value) -> String {
    use sha2::Digest;
    let text = serde_json::to_string(&canonical(value)).unwrap_or_default();
    let hash = sha2::Sha256::digest(text.as_bytes());
    format!("sha256:{}", hash.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

impl ContractAdapterSpec {
    /// Its digest (`sha256:<hex>`): its whole canonical JSON. A binding
    /// keeps the one it was approved under: any change to the adapter is
    /// another digest, and its slots read unbound until bound again.
    pub fn digest(&self) -> String {
        canonical_sha256(&serde_json::to_value(self).unwrap_or(Value::Null))
    }

    /// The contract write it offers, when `read_write`.
    pub fn write_op(&self) -> Option<(&str, &ContractAdapterOp)> {
        self.ops.iter().find(|(name, _)| name.as_str() != ADAPTER_LIST_OP).map(|(n, op)| (n.as_str(), op))
    }
}

/// Whether a field's kind keeps text (a number the provider gives is read
/// as its digits).
pub fn contract_field_is_text(kind: pill_proto::view_contracts::FieldKind) -> bool {
    use pill_proto::view_contracts::FieldKind as K;
    matches!(kind, K::Text { .. } | K::Enum(_) | K::IntString | K::Date | K::UtcTime | K::Currency | K::Mime | K::OpaqueRef)
}

/// What an input pointer of `op` (of `spec`'s contract) may be, and which
/// encodings it takes: `None` when it names no input of that op.
fn input_encodings(op: &pill_proto::view_contracts::ContractOp, pointer: &str) -> Option<&'static [ArgEncoding]> {
    use pill_proto::view_contracts::FieldKind as K;
    let name = pointer.strip_prefix('/')?;
    if op.reads() {
        return match name {
            "limit" => Some(&[ArgEncoding::Int]),
            _ => None,
        };
    }
    match name {
        "id" => return Some(&[ArgEncoding::Id]),
        "expected_rev" => return Some(&[ArgEncoding::Cursor]),
        _ => {}
    }
    let param = op.params.iter().find(|p| p.name == name)?;
    Some(match param.kind {
        K::Enum(_) => &[ArgEncoding::Enum],
        K::Bool => &[ArgEncoding::Bool],
        K::Text { .. } => &[ArgEncoding::Text],
        K::IntString => &[ArgEncoding::Int],
        K::OpaqueRef => &[ArgEncoding::Id, ArgEncoding::Cursor],
        K::Date | K::UtcTime | K::Currency | K::Mime => &[ArgEncoding::Cursor, ArgEncoding::Text],
        K::Cells | K::Json => &[ArgEncoding::Json],
    })
}

fn check_arg_ref(field: &str, op: &pill_proto::view_contracts::ContractOp, arg: &ArgRef, cli: bool, wrong: &mut Vec<String>) {
    let Some(allowed) = input_encodings(op, &arg.arg) else {
        wrong.push(format!("{field}.arg `{}` is no input of `{}`: {}", arg.arg, op.name, if op.reads() { "`/limit`".to_owned() } else { format!("`/id`, `/expected_rev` or one of its params ({})", op.params.iter().map(|p| format!("`/{}`", p.name)).collect::<Vec<_>>().join(", ")) }));
        return;
    };
    if !allowed.contains(&arg.encoding) {
        wrong.push(format!("{field}.as `{}` does not fit `{}`", serde_json::to_value(arg.encoding).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(), arg.arg));
    }
    if cli && arg.encoding == ArgEncoding::Json {
        wrong.push(format!("{field}: a CLI word never takes `json`"));
    }
    if let Some(prefix) = &arg.prefix {
        if !cli {
            wrong.push(format!("{field}.prefix is for a CLI word alone"));
        }
        let fine = !prefix.is_empty() && prefix.chars().count() <= 32 && prefix.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:=-".contains(&b)) && (!prefix.starts_with('-') || prefix.ends_with('='));
        if !fine {
            wrong.push(format!("{field}.prefix `{prefix}` is 1 to 32 of `A-Za-z0-9_.:=-`, and a flag's (`--state=`) ends in `=`"));
        }
    }
    if !arg.map.is_empty() {
        let words: &[&str] = match (arg.encoding, op.params.iter().find(|p| Some(p.name) == arg.arg.strip_prefix('/')).map(|p| p.kind)) {
            (ArgEncoding::Enum, Some(pill_proto::view_contracts::FieldKind::Enum(words))) => words,
            _ => {
                wrong.push(format!("{field}.map is for an `enum` input alone"));
                return;
            }
        };
        if arg.map.len() > ADAPTER_VALUE_MAP_MOST {
            wrong.push(format!("{field}.map names at most {ADAPTER_VALUE_MAP_MOST}"));
        }
        for (from, to) in &arg.map {
            if !words.contains(&from.as_str()) {
                wrong.push(format!("{field}.map names `{from}`, no word of `{}`", arg.arg));
            }
            if to.is_empty() || to.chars().count() > 128 || to.chars().any(char::is_control) || (arg.prefix.is_none() && to.starts_with('-')) {
                wrong.push(format!("{field}.map[{from}] is 1 to 128 characters, no control character, never a flag"));
            }
        }
    }
}

fn check_projection(field: &str, spec: &pill_proto::view_contracts::ContractSpec, list: bool, result: &ContractResultProjection, wrong: &mut Vec<String>) {
    let pointer = |name: &str, value: &Option<String>, wildcard: bool, wrong: &mut Vec<String>| {
        if let Some(p) = value {
            if !adapter_pointer_ok(p, wildcard) {
                wrong.push(format!("{field}.{name} `{p}` is no JSON pointer an adapter may name"));
            }
        }
    };
    pointer("items", &result.items, true, wrong);
    pointer("next", &result.next, false, wrong);
    pointer("id", &result.id, false, wrong);
    pointer("rev", &result.rev, false, wrong);
    if list {
        if result.items.is_none() {
            wrong.push(format!("{field}.items names where `list`'s rows are"));
        }
        if result.id.is_none() {
            wrong.push(format!("{field}.id names each row's id"));
        }
    } else if result.items.is_some() || result.next.is_some() {
        wrong.push(format!("{field}: a write gives one row, never `items` or `next`"));
    }
    for (name, projection) in &result.fields {
        let at = format!("{field}.fields.{name}");
        let Some(f) = spec.fields.iter().find(|f| f.name == name) else {
            wrong.push(format!("{at} is no field of {}", spec.contract));
            continue;
        };
        if let Some(p) = projection.pointer() {
            if !adapter_pointer_ok(p, false) {
                wrong.push(format!("{at} `{p}` is no JSON pointer an adapter may name"));
            }
        }
        if let FieldProjection::Mapped(m) = projection {
            if m.pointer.is_none() && m.default.is_none() {
                wrong.push(format!("{at} names a `pointer`, a `default` or both"));
            }
            if m.value_map.len() > ADAPTER_VALUE_MAP_MOST {
                wrong.push(format!("{at}.value_map names at most {ADAPTER_VALUE_MAP_MOST}"));
            }
            for (from, to) in &m.value_map {
                if from.is_empty() || from.chars().count() > 128 {
                    wrong.push(format!("{at}.value_map has a key of 1 to 128 characters"));
                }
                if let Err(why) = f.kind.check(&Value::String(to.clone())) {
                    wrong.push(format!("{at}.value_map[{from}] {why}"));
                }
            }
            match &m.default {
                Some(Value::Null) if f.nullable => {}
                Some(value) => {
                    if let Err(why) = f.kind.check(value) {
                        wrong.push(format!("{at}.default {why}"));
                    }
                }
                None => {}
            }
        }
    }
    if list {
        for f in spec.fields.iter().filter(|f| !f.nullable) {
            if !result.fields.contains_key(f.name) {
                wrong.push(format!("{field}.fields names `{}`: {} requires it of every row", f.name, spec.contract));
            }
        }
    }
}

fn mcp_arg_name_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 64 && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn mcp_tool_ok(tool: &str) -> bool {
    !tool.is_empty() && tool.chars().count() <= 64 && tool.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

impl IntegrationManifest {
    /// `provides` and `adapters`, checked (Foundations F3): both left out,
    /// or the same contracts exactly, each a starter major this hub
    /// serves, each adapter's ops closed and runnable as its runtime runs.
    fn check_adapters(&self, wrong: &mut Vec<String>) {
        unique("provides", &self.provides, wrong);
        let provided: BTreeSet<&str> = self.provides.iter().map(String::as_str).collect();
        let adapted: BTreeSet<&str> = self.adapters.keys().map(String::as_str).collect();
        for missing in provided.difference(&adapted) {
            wrong.push(format!("provides names `{missing}` but adapters has no `{missing}`"));
        }
        for orphan in adapted.difference(&provided) {
            wrong.push(format!("adapters has `{orphan}` but provides does not name it"));
        }
        for (contract, adapter) in &self.adapters {
            let field = format!("adapters.{contract}");
            let Some(spec) = pill_proto::view_contracts::contract_spec(contract) else {
                wrong.push(format!("{field}: `{contract}` is no contract this hub serves ({})", pill_proto::view_contracts::STARTER_CONTRACTS.iter().map(|s| s.contract).collect::<Vec<_>>().join(", ")));
                continue;
            };
            if !is_semver(&adapter.version) {
                wrong.push(format!("{field}.version `{}` is `MAJOR.MINOR.PATCH`", adapter.version));
            }
            let write = spec.write_op();
            if adapter.mode == AdapterMode::ReadWrite && write.is_none() {
                wrong.push(format!("{field}.mode is read_only: {contract} has no write"));
            }
            if !adapter.ops.contains_key(ADAPTER_LIST_OP) {
                wrong.push(format!("{field}.ops has `list`"));
            }
            for name in adapter.ops.keys() {
                match spec.op(name) {
                    None => wrong.push(format!("{field}.ops.{name} is no op of {contract}")),
                    Some(op) if !op.reads() && adapter.mode == AdapterMode::ReadOnly => wrong.push(format!("{field}.ops.{name}: a read_only adapter has no write")),
                    Some(_) => {}
                }
            }
            if let (AdapterMode::ReadWrite, Some(write)) = (adapter.mode, write) {
                if !adapter.ops.contains_key(write.name) {
                    wrong.push(format!("{field}.ops has `{}`: a read_write adapter writes", write.name));
                }
            }
            if let Some(refresh) = &adapter.refresh {
                if refresh.stream.is_none() && refresh.poll.is_none() {
                    wrong.push(format!("{field}.refresh names a `stream`, a `poll` or both"));
                }
                for (want, id) in [(TriggerKind::Stream, &refresh.stream), (TriggerKind::Poll, &refresh.poll)] {
                    let Some(id) = id else { continue };
                    match self.triggers.iter().find(|t| &t.id == id) {
                        None => wrong.push(format!("{field}.refresh.{} `{id}` is no trigger of this integration", want.as_str())),
                        Some(t) if t.subscription_only => wrong.push(format!("{field}.refresh.{} `{id}` is only for a live subscription", want.as_str())),
                        // An MCP server's poll is one: it is asked all the same.
                        Some(t) if t.kind != want && !(want == TriggerKind::Poll && t.kind == TriggerKind::McpPoll) => wrong.push(format!("{field}.refresh.{} `{id}` is a {} trigger", want.as_str(), t.kind.as_str())),
                        Some(_) => {}
                    }
                }
            }
            for (name, op) in &adapter.ops {
                let Some(contract_op) = spec.op(name) else { continue };
                let at = format!("{field}.ops.{name}");
                if contract_op.reads() && op.asks_first() {
                    wrong.push(format!("{at}: `list` only reads: no `effect_override` or `requires_ask`"));
                }
                match (op, self.runtime.mode) {
                    (ContractAdapterOp::Cli { argv, .. }, RuntimeMode::Cli) => {
                        if argv.is_empty() || argv.len() > ADAPTER_ARGV_MOST {
                            wrong.push(format!("{at}.argv is 1 to {ADAPTER_ARGV_MOST} words"));
                        }
                        if !matches!(argv.first(), Some(CliArgToken::Literal(_))) {
                            wrong.push(format!("{at}.argv starts with a fixed word (its subcommand)"));
                        }
                        let mut words = Vec::new();
                        for (i, token) in argv.iter().enumerate() {
                            match token {
                                CliArgToken::Literal(word) => {
                                    if word.is_empty() || word.chars().count() > ADAPTER_LITERAL_MOST || word.chars().any(char::is_control) {
                                        wrong.push(format!("{at}.argv[{i}] is 1 to {ADAPTER_LITERAL_MOST} characters, no control character"));
                                    }
                                    words.push(word.clone());
                                }
                                CliArgToken::Arg(arg) => {
                                    check_arg_ref(&format!("{at}.argv[{i}]"), contract_op, arg, true, wrong);
                                    words.push("x".into());
                                }
                            }
                        }
                        // Runnable at the least tier it needs: a read at
                        // read-only, a write at standard.
                        let tier = if contract_op.reads() { CapabilityTier::ReadOnly } else { CapabilityTier::Standard };
                        let offered = self.runtime.capability_tiers.is_empty() || self.runtime.capability_tiers.contains(&tier);
                        if !offered {
                            wrong.push(format!("{at}: the runtime offers no {} level for it", tier.as_str()));
                        } else if !self.runtime.tier_allows(tier, &words) {
                            wrong.push(format!("{at}.argv is not allowed at {} (`runtime.tier_subcommands`)", tier.as_str()));
                        }
                        if crate::runner::check_blocked_subcommands(self, &words).is_err() {
                            wrong.push(format!("{at}.argv runs a blocked subcommand"));
                        }
                    }
                    (ContractAdapterOp::Mcp { server, tool, args, tool_schema_sha256, .. }, RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp) => {
                        let known = server == "default" || (self.runtime.mode == RuntimeMode::RemoteMcp && self.runtime.remote_mcp_servers.iter().any(|s| &s.id == server));
                        if !known {
                            wrong.push(format!("{at}.server `{server}` is `default` or one of `runtime.remote_mcp_servers`"));
                        }
                        if !mcp_tool_ok(tool) {
                            wrong.push(format!("{at}.tool `{tool}` is 1 to 64 of `A-Za-z0-9_.-`"));
                        }
                        match tool_schema_sha256 {
                            Some(pin) if pin.len() == 71 && pin.starts_with("sha256:") && pin[7..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => {}
                            Some(pin) => wrong.push(format!("{at}.tool_schema_sha256 `{pin}` is `sha256:` and 64 lowercase hex")),
                            None => wrong.push(format!("{at}.tool_schema_sha256 pins the tool's input schema: a tool whose schema drifts is never called")),
                        }
                        for (key, value) in args {
                            if !mcp_arg_name_ok(key) {
                                wrong.push(format!("{at}.args.{key} is no argument name"));
                            }
                            match value {
                                McpArgValue::Arg(arg) => check_arg_ref(&format!("{at}.args.{key}"), contract_op, arg, false, wrong),
                                McpArgValue::Literal(Value::Object(_) | Value::Array(_)) => wrong.push(format!("{at}.args.{key} is a scalar or one input")),
                                McpArgValue::Literal(Value::String(s)) if s.chars().count() > ADAPTER_LITERAL_MOST || s.chars().any(char::is_control) => wrong.push(format!("{at}.args.{key} is at most {ADAPTER_LITERAL_MOST} characters, no control character")),
                                McpArgValue::Literal(_) => {}
                            }
                        }
                    }
                    (ContractAdapterOp::Cli { .. }, _) => wrong.push(format!("{at} is `cli`, but the runtime is no program run once per call")),
                    (ContractAdapterOp::Mcp { .. }, _) => wrong.push(format!("{at} is `mcp`, but the runtime is no MCP server")),
                }
                if let Some(conflict) = op.conflict() {
                    if contract_op.reads() {
                        wrong.push(format!("{at}.conflict: `list` only reads, and has no compare-and-set to lose"));
                    } else if !op.input_pointers().iter().any(|a| a.arg == "/expected_rev") {
                        wrong.push(format!("{at}.conflict: a write says a lost compare-and-set only where it passes `/expected_rev`"));
                    }
                    conflict.check(&at, matches!(op, ContractAdapterOp::Cli { .. }), wrong);
                }
                // Every input a write takes reaches the provider: none is
                // dropped silently.
                if !contract_op.reads() {
                    let named: BTreeSet<&str> = op.input_pointers().iter().map(|a| a.arg.as_str()).collect();
                    for needed in std::iter::once("/id".to_owned()).chain(contract_op.params.iter().map(|p| format!("/{}", p.name))) {
                        if !named.contains(needed.as_str()) {
                            wrong.push(format!("{at} never passes `{needed}`: every input of `{name}` reaches the provider"));
                        }
                    }
                }
                check_projection(&format!("{at}.result"), spec, contract_op.reads(), op.result(), wrong);
            }
        }
    }
}

/// The manifest of a built-in the tests below name.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
#[cfg(test)]
fn shipped_manifest(id: &str) -> std::path::PathBuf {
    match id {
        "alpha-vantage" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/alpha-vantage/pill-plugin.json"),
        "buildkite" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/buildkite/pill-plugin.json"),
        "docker" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/docker/pill-plugin.json"),
        "github" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/github/pill-plugin.json"),
        "linear" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/linear/pill-plugin.json"),
        "sentry" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/sentry/pill-plugin.json"),
        "trivy" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/trivy/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

#[cfg(test)]
mod non_path_flag_tests {
    use super::*;
    use serde_json::json;

    fn read(folder: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(shipped_manifest(folder)).unwrap()).unwrap()
    }

    fn wrong(value: Value) -> Vec<String> {
        IntegrationManifest::from_value(value).unwrap().check(None, true).unwrap_err()
    }

    /// `#34580`: GitHub's manifest names `--jq`/`-q` everywhere and
    /// `--template`/`-t` only on `api` and the read subcommands that take
    /// an in-memory Go template, never on `pr create`/`issue create` (a
    /// template file) or `auth status` (`-t` is `--show-token`), and it is
    /// checked clean.
    #[test]
    fn githubs_non_path_flags_are_its_in_memory_filters_alone() {
        let github = IntegrationManifest::from_value(read("github")).unwrap();
        assert_eq!(github.check(None, true), Ok(()));
        let rules = &github.runtime.non_path_flags;
        let global: Vec<&str> = rules.iter().filter(|rule| rule.subcommand.is_none()).map(|rule| rule.flag.as_str()).collect();
        assert_eq!(global, ["--jq", "-q"]);
        let scoped: Vec<Vec<String>> = rules.iter().filter(|rule| rule.flag == "--template").filter_map(|rule| rule.subcommand.clone()).collect();
        let expected: Vec<Vec<String>> = [
            &["api"][..], &["pr", "list"], &["pr", "view"], &["pr", "status"], &["pr", "checks"], &["issue", "list"], &["issue", "view"], &["issue", "status"], &["run", "list"], &["run", "view"], &["repo", "list"], &["repo", "view"], &["release", "list"],
            &["release", "view"], &["search", "code"], &["search", "commits"], &["search", "issues"], &["search", "prs"], &["search", "repos"],
        ]
        .iter()
        .map(|sub| sub.iter().map(|w| (*w).to_owned()).collect())
        .collect();
        assert_eq!(scoped, expected);
        let short: Vec<Vec<String>> = rules.iter().filter(|rule| rule.flag == "-t").filter_map(|rule| rule.subcommand.clone()).collect();
        assert_eq!(short, expected, "-t beside every --template");
        assert_eq!(rules.len(), 2 + 2 * expected.len(), "nothing else");
        for excluded in [&["pr", "create"][..], &["issue", "create"], &["auth", "status"]] {
            assert!(!rules.iter().any(|rule| rule.subcommand.as_ref().is_some_and(|sub| sub == excluded)), "{excluded:?}");
        }
        for rule in rules {
            assert!(pill_proto::integrations_exec::non_path_flag_ok(&rule.flag), "{rule:?}");
            assert!(!rule.allow_leading_slash && !rule.multiple, "{rule:?}");
            assert_eq!(rule.rule(), pill_proto::integrations_exec::NonPathFlagRule { subcommand: rule.subcommand.clone(), flag: rule.flag.clone(), ..Default::default() });
        }
    }

    /// A malformed flag, an empty or flag-like subcommand, an unknown key,
    /// and any mode but `cli` are refused; the pattern is the proto's own
    /// reading of a flag.
    #[test]
    fn a_non_path_flag_is_one_flag_on_a_cli_alone() {
        let with = |folder: &str, rules: Value| {
            let mut raw = read(folder);
            raw["runtime"]["non_path_flags"] = rules;
            raw
        };
        for flag in ["-", "--", "-qx", "--jq=", "--a.b", "jq", "---jq", "--_x", "-_", "--j q", "-q="] {
            assert!(!non_path_flag_token().is_match(flag) && !pill_proto::integrations_exec::non_path_flag_ok(flag), "{flag}");
            let said = wrong(with("github", json!([{ "flag": flag }])));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_flags[0].flag")), "{flag}: {said:?}");
        }
        for flag in ["--jq", "-q", "-t", "--template", "--a_b-c", "-9", "--9x"] {
            assert!(non_path_flag_token().is_match(flag) && pill_proto::integrations_exec::non_path_flag_ok(flag), "{flag}");
        }
        let said = wrong(with("github", json!([{ "subcommand": [], "flag": "--jq" }])));
        assert!(said.iter().any(|why| why.contains("runtime.non_path_flags[0].subcommand is empty")), "{said:?}");
        for token in ["-R", "", "a b"] {
            let said = wrong(with("github", json!([{ "subcommand": ["api", token], "flag": "--jq" }])));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_flags[0].subcommand token")), "{token:?}: {said:?}");
        }
        assert!(IntegrationManifest::from_value(with("github", json!([{ "flag": "--jq", "tier": "read_only" }]))).is_err(), "no unknown key");
        for folder in ["buildkite", "alpha-vantage"] {
            let said = wrong(with(folder, json!([{ "flag": "--jq" }])));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_flags is for runtime.mode cli alone")), "{folder}: {said:?}");
        }
        // A leading `/` or several values holds under a subcommand alone.
        for relaxed in [json!({ "flag": "--name", "allow_leading_slash": true }), json!({ "flag": "--names", "multiple": true }), json!({ "flag": "--names", "allow_leading_slash": true, "multiple": true })] {
            let said = wrong(with("github", json!([relaxed])));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_flags[0] sets allow_leading_slash or multiple with no subcommand")), "{relaxed}: {said:?}");
            let mut scoped = relaxed.clone();
            scoped["subcommand"] = json!(["ssm", "get-parameters"]);
            assert_eq!(IntegrationManifest::from_value(with("github", json!([scoped]))).unwrap().check(None, true), Ok(()), "{scoped}");
        }
        let off = IntegrationManifest::from_value(with("github", json!([{ "flag": "--jq", "allow_leading_slash": false, "multiple": false }]))).unwrap();
        assert_eq!(off.check(None, true), Ok(()));
        assert_eq!(serde_json::to_value(&off.runtime.non_path_flags).unwrap(), json!([{ "flag": "--jq" }]), "left out when off");
        let mut left_out = read("github");
        left_out["runtime"].as_object_mut().unwrap().remove("non_path_flags");
        let left_out = IntegrationManifest::from_value(left_out).unwrap();
        assert!(left_out.runtime.non_path_flags.is_empty());
        assert!(serde_json::to_value(&left_out.runtime).unwrap().get("non_path_flags").is_none(), "left out when empty");
    }
}

#[cfg(test)]
mod non_path_positional_tests {
    use super::*;
    use pill_proto::integrations_exec::{proxied_escaping_word_with, EscapeOptions, NonPathFlagRule, NonPathPositionalRule};
    use serde_json::json;

    fn read(folder: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(shipped_manifest(folder)).unwrap()).unwrap()
    }

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    /// GitHub names its five searches, whose words are the query, and only
    /// the flags of each that take one value: never a switch (one read as a
    /// value flag would hide the word after it), nor `--jq` and
    /// `--template`, which `non_path_flags` names.
    #[test]
    fn githubs_non_path_positionals_are_its_searches_alone() {
        let github = IntegrationManifest::from_value(read("github")).unwrap();
        assert_eq!(github.check(None, true), Ok(()));
        let rules = &github.runtime.non_path_positionals;
        let expected = [
            ("code", "--extension --filename --json --language --limit -L --match --owner --repo -R --size"),
            ("commits", "--author --author-date --author-email --author-name --committer --committer-date --committer-email --committer-name --hash --json --limit -L --order --owner --parent --repo -R --sort --tree --visibility"),
            ("issues", "--app --assignee --author --closed --commenter --comments --created --interactions --involves --json --label --language --limit -L --match --mentions --milestone --order --owner --project --reactions --repo -R --search-type --sort --state --team-mentions --updated --visibility"),
            ("prs", "--app --assignee --author --base -B --checks --closed --commenter --comments --created --head -H --interactions --involves --json --label --language --limit -L --match --mentions --merged-at --milestone --order --owner --project --reactions --repo -R --review --review-requested --reviewed-by --sort --state --team-mentions --updated --visibility"),
            ("repos", "--created --followers --forks --good-first-issues --help-wanted-issues --include-forks --json --language --license --limit -L --match --number-topics --order --owner --size --sort --stars --topic --updated --visibility"),
        ];
        assert_eq!(rules.len(), expected.len(), "nothing else");
        for (rule, (sub, flags)) in rules.iter().zip(expected) {
            assert_eq!(rule.subcommand, ["search", sub]);
            assert!(rule.allow_leading_slash, "{sub}");
            assert_eq!(rule.value_flags, words(flags), "{sub}");
            for never in ["--web", "-w", "--archived", "--draft", "--locked", "--merge", "--merged", "--include-prs", "--no-assignee", "--no-label", "--no-milestone", "--no-project", "--jq", "-q", "--template", "-t"] {
                assert!(!rule.value_flags.iter().any(|flag| flag == never), "{sub} {never}");
            }
            assert_eq!(rule.rule(), NonPathPositionalRule { subcommand: rule.subcommand.clone(), allow_leading_slash: true, value_flags: rule.value_flags.clone() });
        }
        // As the hub and the node read them.
        let flags: Vec<NonPathFlagRule> = github.runtime.non_path_flags.iter().map(NonPathFlag::rule).collect();
        let carried: Vec<NonPathPositionalRule> = rules.iter().map(NonPathPositional::rule).collect();
        let check = |line: &str| proxied_escaping_word_with(&words(line), EscapeOptions::default(), &flags, &carried).cloned();
        for (sub, _) in expected {
            assert_eq!(check(&format!("search {sub} /tx/info --owner Equicom-Crypto --limit 30 --json repository,path")), None);
            assert_eq!(check(&format!("search {sub} --web /etc/passwd")).as_deref(), Some("/etc/passwd"));
            assert_eq!(check(&format!("search {sub} --owner /etc/passwd")).as_deref(), Some("/etc/passwd"));
        }
        assert_eq!(check("gist create /etc/passwd").as_deref(), Some("/etc/passwd"));
    }

    /// An empty or flag-like subcommand, a malformed value flag, an unknown
    /// key, a missing subcommand and any mode but `cli` are refused.
    #[test]
    fn a_non_path_positional_is_scoped_to_a_subcommand_on_a_cli_alone() {
        let with = |folder: &str, rules: Value| {
            let mut raw = read(folder);
            raw["runtime"]["non_path_positionals"] = rules;
            IntegrationManifest::from_value(raw)
        };
        let wrong = |folder: &str, rules: Value| with(folder, rules).unwrap().check(None, true).unwrap_err();
        let said = wrong("github", json!([{ "subcommand": [] }]));
        assert!(said.iter().any(|why| why.contains("runtime.non_path_positionals[0].subcommand is empty")), "{said:?}");
        for token in ["-R", "", "a b"] {
            let said = wrong("github", json!([{ "subcommand": ["search", token] }]));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_positionals[0].subcommand token")), "{token:?}: {said:?}");
        }
        for flag in ["-", "--", "-qx", "--owner=", "--a.b", "owner", "---x", "--a b", ""] {
            let said = wrong("github", json!([{ "subcommand": ["search"], "value_flags": ["--ok", flag] }]));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_positionals[0].value_flags[1]")), "{flag:?}: {said:?}");
        }
        let said = wrong("github", json!([{ "subcommand": ["search"], "value_flags": ["--owner", "-L", "--owner"] }]));
        assert!(said.iter().any(|why| why.contains("runtime.non_path_positionals[0].value_flags lists an entry twice")), "{said:?}");
        // Rules that would merge: the same words, or one the start of another's, either way round.
        for (a, b) in [(json!(["search", "code"]), json!(["search", "code"])), (json!(["search"]), json!(["search", "code"])), (json!(["search", "code"]), json!(["search"]))] {
            let said = wrong("github", json!([{ "subcommand": ["api"] }, { "subcommand": a }, { "subcommand": b }]));
            let overlaps: Vec<_> = said.iter().filter(|why| why.contains("overlaps")).collect();
            assert_eq!(overlaps.len(), 1, "{a} {b}: {said:?}");
            assert!(overlaps[0].starts_with("runtime.non_path_positionals[2].subcommand") && overlaps[0].contains("runtime.non_path_positionals[1].subcommand"), "{a} {b}: {said:?}");
        }
        let apart = with("github", json!([{ "subcommand": ["search", "code"], "value_flags": ["-L"] }, { "subcommand": ["search", "codespaces"], "value_flags": ["-L"] }])).unwrap();
        assert_eq!(apart.check(None, true), Ok(()), "whole words, each rule's flags its own");
        for folder in ["buildkite", "alpha-vantage"] {
            let said = wrong(folder, json!([{ "subcommand": ["search"] }]));
            assert!(said.iter().any(|why| why.contains("runtime.non_path_positionals is for runtime.mode cli alone")), "{folder}: {said:?}");
        }
        assert!(with("github", json!([{ "allow_leading_slash": true }])).is_err(), "a subcommand is required");
        assert!(with("github", json!([{ "subcommand": ["search"], "flag": "--jq" }])).is_err(), "no unknown key");
        let off = with("github", json!([{ "subcommand": ["search"], "allow_leading_slash": false, "value_flags": [] }])).unwrap();
        assert_eq!(off.check(None, true), Ok(()));
        assert_eq!(serde_json::to_value(&off.runtime.non_path_positionals).unwrap(), json!([{ "subcommand": ["search"] }]), "left out when off");
        let none = with("github", json!([])).unwrap();
        assert!(serde_json::to_value(&none.runtime).unwrap().get("non_path_positionals").is_none(), "left out when empty");
    }
}

#[cfg(test)]
mod aws_non_path_flag_tests {
    use super::*;

    fn aws() -> IntegrationManifest {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/aws/pill-plugin.json");
        IntegrationManifest::from_value(serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()).unwrap()
    }

    fn words(sub: &[&str]) -> Vec<String> {
        sub.iter().map(|w| (*w).to_owned()).collect()
    }

    /// AWS names its Parameter Store, CloudWatch Logs, IAM and Secrets
    /// Manager resource keys, what a remote machine's document is given, and
    /// the JSON and template payloads of ECS, Batch, Systems Manager, IAM and
    /// CloudFormation, each under the one operation that takes it, never
    /// everywhere, never `put-parameter --value`; it is checked clean, and the
    /// rules ride the run as the manifest says them.
    #[test]
    fn aws_names_its_resource_key_flags_under_their_operations_alone() {
        let aws = aws();
        assert_eq!(aws.check(None, true), Ok(()));
        let rules = &aws.runtime.non_path_flags;
        assert!(rules.iter().all(|rule| rule.subcommand.as_ref().is_some_and(|sub| sub.len() == 2)), "every one under one operation");
        let has = |sub: &[&str], flag: &str, slash: bool, multiple: bool| {
            rules.iter().any(|rule| rule.subcommand.as_deref() == Some(&words(sub)[..]) && rule.flag == flag && rule.allow_leading_slash == slash && rule.multiple == multiple)
        };
        for (sub, flag, multiple) in [
            (&["ssm", "get-parameter"][..], "--name", false),
            (&["ssm", "get-parameters"], "--names", true),
            (&["ssm", "get-parameters-by-path"], "--path", false),
            (&["ssm", "get-parameter-history"], "--name", false),
            (&["ssm", "put-parameter"], "--name", false),
            (&["ssm", "delete-parameter"], "--name", false),
            (&["ssm", "delete-parameters"], "--names", true),
            (&["ssm", "label-parameter-version"], "--name", false),
            (&["ssm", "unlabel-parameter-version"], "--name", false),
            (&["ssm", "add-tags-to-resource"], "--resource-id", false),
            (&["ssm", "list-tags-for-resource"], "--resource-id", false),
            (&["ssm", "remove-tags-from-resource"], "--resource-id", false),
            (&["logs", "describe-log-groups"], "--log-group-name-prefix", false),
            (&["logs", "describe-log-groups"], "--log-group-name-pattern", false),
            (&["logs", "describe-log-streams"], "--log-group-name", false),
            (&["logs", "get-log-events"], "--log-group-name", false),
            (&["logs", "filter-log-events"], "--log-group-name", false),
            (&["logs", "create-log-group"], "--log-group-name", false),
            (&["logs", "delete-log-group"], "--log-group-name", false),
            (&["logs", "put-retention-policy"], "--log-group-name", false),
            (&["logs", "delete-retention-policy"], "--log-group-name", false),
            (&["logs", "describe-metric-filters"], "--log-group-name", false),
            (&["logs", "describe-subscription-filters"], "--log-group-name", false),
            (&["logs", "start-query"], "--log-group-name", false),
            (&["logs", "start-query"], "--log-group-names", true),
            (&["iam", "list-roles"], "--path-prefix", false),
            (&["iam", "list-users"], "--path-prefix", false),
            (&["iam", "list-groups"], "--path-prefix", false),
            (&["iam", "list-policies"], "--path-prefix", false),
            (&["iam", "list-instance-profiles"], "--path-prefix", false),
            (&["iam", "create-role"], "--path", false),
            (&["iam", "create-user"], "--path", false),
            (&["iam", "create-group"], "--path", false),
            (&["iam", "create-policy"], "--path", false),
            (&["iam", "create-instance-profile"], "--path", false),
            (&["secretsmanager", "get-secret-value"], "--secret-id", false),
            (&["secretsmanager", "describe-secret"], "--secret-id", false),
            (&["secretsmanager", "list-secret-version-ids"], "--secret-id", false),
        ] {
            assert!(has(sub, flag, true, multiple), "{sub:?} {flag}");
        }
        assert!(has(&["ssm", "describe-parameters"], "--parameter-filters", false, true), "several shorthand values, no leading /");
        assert!(has(&["ssm", "send-command"], "--parameters", false, false), "one value, no leading /");
        for (sub, flag) in [
            (&["ecs", "run-task"][..], "--overrides"),
            (&["ecs", "start-task"], "--overrides"),
            (&["ecs", "register-task-definition"], "--container-definitions"),
            (&["ecs", "register-task-definition"], "--volumes"),
            (&["batch", "submit-job"], "--container-overrides"),
            (&["batch", "register-job-definition"], "--container-properties"),
            (&["ssm", "create-document"], "--content"),
            (&["ssm", "update-document"], "--content"),
            (&["iam", "create-policy"], "--policy-document"),
            (&["iam", "create-policy-version"], "--policy-document"),
            (&["iam", "put-role-policy"], "--policy-document"),
            (&["iam", "put-user-policy"], "--policy-document"),
            (&["iam", "put-group-policy"], "--policy-document"),
            (&["iam", "update-assume-role-policy"], "--policy-document"),
            (&["iam", "create-role"], "--assume-role-policy-document"),
            (&["cloudformation", "validate-template"], "--template-body"),
            (&["cloudformation", "create-stack"], "--template-body"),
            (&["cloudformation", "update-stack"], "--template-body"),
            (&["cloudformation", "create-change-set"], "--template-body"),
        ] {
            assert!(has(sub, flag, false, false), "one payload, no leading /: {sub:?} {flag}");
        }
        assert_eq!(rules.len(), 59, "nothing else");
        assert!(!rules.iter().any(|rule| rule.flag == "--value" || rule.flag == "--cli-input-json" || rule.flag.starts_with("--cli")), "never a value or a paramfile flag");
        for excluded in [&["s3", "cp"][..], &["s3api", "put-object"], &["lambda", "invoke"]] {
            assert!(!rules.iter().any(|rule| rule.subcommand.as_deref() == Some(&words(excluded)[..])), "{excluded:?}");
        }
        for rule in rules {
            assert!(pill_proto::integrations_exec::non_path_flag_ok(&rule.flag), "{rule:?}");
            let carried = rule.rule();
            assert_eq!((carried.subcommand.as_ref(), carried.flag.as_str(), carried.allow_leading_slash, carried.multiple), (rule.subcommand.as_ref(), rule.flag.as_str(), rule.allow_leading_slash, rule.multiple));
        }
        // The rules as the node reads them: the reported call passes, a path
        // behind another flag does not.
        let carried: Vec<_> = rules.iter().map(NonPathFlag::rule).collect();
        let o = pill_proto::integrations_exec::EscapeOptions::default();
        let reported = words(&["ssm", "get-parameters", "--names", "/crpko/dev/release-git-shas/reporting", "/crpko/dev/release-image-digests/reporting", "/crpko/dev/release-tags/reporting", "--region", "ap-south-1"]);
        assert_eq!(pill_proto::integrations_exec::proxied_escaping_word(&reported, o, &carried), None);
        let overrides = words(&["ecs", "run-task", "--overrides", r#"{"containerOverrides":[{"name":"app","command":["sh","-c","OUT=/dev/null"]}]}"#]);
        assert_eq!(pill_proto::integrations_exec::proxied_escaping_word(&overrides, o, &carried), None);
        let bad = words(&["ssm", "get-parameters", "--names", "/ok", "--cli-input-json", "file:///etc/passwd"]);
        assert_eq!(pill_proto::integrations_exec::proxied_escaping_word(&bad, o, &carried).map(String::as_str), Some("file:///etc/passwd"));
    }
}

#[cfg(test)]
mod url_field_tests {
    use super::check_url_field;

    /// A3b-2 Review M6: an unbracketed host holds no `:`, so one past a
    /// single port is refused, never read as the host's own.
    #[test]
    fn a_url_fields_host_holds_no_colon_unless_bracketed() {
        for url in ["https://host", "https://host:8443", "https://host:8443/x?y#z", "https://[2001:db8::1]:443", "https://[2001:db8::1]", "https://[fd00::1]:8443/x"] {
            assert_eq!(check_url_field("site", url), Ok(()), "{url}");
        }
        for url in ["https://a:b:443", "https://a:b", "https://a:443:443", "https://2001:db8::1", "https://2001:db8::1/x", "https://host:", "https://:443", "https://[2001:db8::1]x", "https://[2001:db8::1]:443:1", "https://[2001:db8::1]::443"] {
            assert!(check_url_field("site", url).is_err(), "{url}");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::open_no_follow;
    use std::path::PathBuf;
    use std::time::Duration;

    fn scratch(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("pill-a2a-{label}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The hard-coded `O_NOFOLLOW` and `O_NONBLOCK` are this platform's:
    /// a link is refused at open, and a FIFO opens at once (the handle is
    /// then seen not to be a file) instead of waiting for a writer.
    #[test]
    fn opening_never_follows_a_link_nor_waits_on_a_fifo() {
        let dir = scratch("nofollow");
        let file = dir.join("icon.svg");
        std::fs::write(&file, "<svg/>").unwrap();
        assert!(open_no_follow(&file).unwrap().metadata().unwrap().is_file());
        let link = dir.join("link.svg");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(open_no_follow(&link).is_err(), "a link at the last component is refused");

        let fifo = dir.join("fifo.svg");
        if std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|status| status.success()) {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(open_no_follow(&fifo).map(|opened| opened.metadata().map(|meta| meta.is_file())));
            });
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(Ok(is_file))) => assert!(!is_file, "a FIFO is not a file"),
                Ok(other) => panic!("opening a FIFO failed: {other:?}"),
                Err(_) => panic!("opening a FIFO blocked: O_NONBLOCK is wrong for this platform"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod adapter_tests {
    use super::*;
    use serde_json::json;

    /// Two CLI providers written out here, beside GitHub, the one built-in
    /// that provides a contract: `tracker` (`work.items@1`, read and write,
    /// its write in plain words) and `monitor` (`security.findings@1`, read
    /// alone, `auth` blocked). No check here leans on another built-in
    /// staying a CLI.
    fn fixture(name: &str) -> Option<Value> {
        let (title, contract, trigger, adapter) = match name {
            "tracker" => (
                "Issue Tracker",
                "work.items@1",
                json!({
                    "kind": "poll", "id": "issues.created", "name": "Issue created", "description": "Issues created since the last poll.",
                    "command_args": ["issue", "query", "--created-after", "{cursor}", "--json"], "poll_interval_secs": 60, "cursor_field": "createdAt", "dedupe_key": "id",
                    "event_schema": { "type": "object", "properties": { "id": { "type": "string" }, "createdAt": { "type": "string" } } }
                }),
                json!({
                    "version": "1.0.0", "mode": "read_write", "refresh": { "poll": "issues.created" },
                    "ops": {
                        "list": {
                            "kind": "cli",
                            "argv": ["issue", "query", "--all-teams", "--assignee", "@me", "--limit", "250", "--json"],
                            "result": { "items": "", "id": "/identifier", "rev": "/updatedAt", "fields": {
                                "title": "/title",
                                "state": { "pointer": "/state/type", "value_map": { "backlog": "open", "unstarted": "open", "started": "in_progress", "completed": "done", "canceled": "done" } }
                            } }
                        },
                        "set_state": {
                            "kind": "cli",
                            "argv": ["issue", "update", { "arg": "/id", "as": "id" }, "--state", { "arg": "/state", "as": "enum", "map": { "open": "unstarted", "in_progress": "started", "done": "completed" } }],
                            "result": {}
                        }
                    }
                }),
            ),
            "monitor" => (
                "Error Monitor",
                "security.findings@1",
                json!({
                    "kind": "poll", "id": "errors.new", "name": "New error", "description": "Issues first seen since the last poll.",
                    "command_args": ["issue", "list", "--query", "is:unresolved", "--json"], "poll_interval_secs": 60, "cursor_field": "firstSeen", "dedupe_key": "id",
                    "event_schema": { "type": "object", "properties": { "id": { "type": "string" }, "firstSeen": { "type": "string" } } }
                }),
                json!({
                    "version": "1.0.0", "mode": "read_only", "refresh": { "poll": "errors.new" },
                    "ops": { "list": {
                        "kind": "cli",
                        "argv": ["issue", "list", "--query", "is:unresolved", "--limit", "100", "--json"],
                        "result": { "items": "/data", "id": "/id", "rev": "/lastSeen", "fields": {
                            "title": "/title",
                            "severity": { "pointer": "/level", "value_map": { "fatal": "critical", "error": "high", "warning": "medium" }, "default": "info" },
                            "state": { "pointer": "/status", "value_map": { "unresolved": "new", "resolved": "resolved", "ignored": "accepted" }, "default": "new" },
                            "evidence_ref": "/shortId"
                        } }
                    } }
                }),
            ),
            _ => return None,
        };
        Some(json!({
            "spec": 1,
            "id": format!("dev.pill.{name}"),
            "name": title,
            "version": "1.0.0",
            "kind": "integration",
            "publisher": "pill.dev",
            "built_in": true,
            "icon": "icon.svg",
            "summary": "An offline provider",
            "setup_url": "https://example.com/setup",
            "category": "projects_tasks",
            "tier": "open_source_cli",
            "license": "MIT",
            "upstream_repo": format!("https://github.com/example/{name}"),
            "binary_name": name,
            "install": {
                "strategy": "github_release",
                "version": "1.0.0",
                "download_urls": { "linux_x86_64": format!("https://github.com/example/{name}/releases/download/v1.0.0/{name}-linux-x64") },
                "sha256": { "linux_x86_64": "a".repeat(64) },
                "no_auto_update": true
            },
            "runtime": {
                "mode": "cli",
                "command": name,
                "blocked_subcommands": [["auth"]],
                "os_support": ["macos", "linux"],
                "execution_locality": "any_node",
                "capability_tiers": ["read_only", "standard", "admin"]
            },
            "profiles": { "multi_profile": true, "isolation": "xdg_env", "default_profile": "default" },
            "auth": {
                "flow": "api_key_guided",
                "secrets": [{ "name": "api_key", "env": "FIXTURE_API_KEY", "label": "API key", "create_url": "https://example.com/keys" }],
                "test_args": ["whoami"]
            },
            "triggers": [trigger],
            "agent_hints": {
                "summary_line": "An offline provider.",
                "recommend_when": "Never: a test's own provider.",
                "capability_tags": ["fixture"],
                "quick_examples": [format!("{name} issue list")],
                "safety_notes": ["Runs nowhere: it is only checked."]
            },
            "permissions": { "network": ["api.example.com"] },
            "provides": [contract],
            "adapters": { contract: adapter }
        }))
    }

    /// A provider's manifest as written: a [`fixture`], else a built-in's.
    fn raw(name: &str) -> Value {
        fixture(name).unwrap_or_else(|| {
            serde_json::from_str(&std::fs::read_to_string(shipped_manifest(name)).unwrap()).unwrap()
        })
    }

    fn manifest(name: &str) -> IntegrationManifest {
        IntegrationManifest::from_value(raw(name)).unwrap()
    }

    /// F3: GitHub, the one built-in CLI provider, provides its contract,
    /// checks clean, and digests deterministically; so does a provider of
    /// each mode and contract written out here. trivy no longer has an
    /// adapter; Linear and Sentry, hosted MCP servers now, have none.
    #[test]
    fn the_priority_built_ins_provide_their_contracts() {
        for (name, contract, mode, poll) in [("github", "work.items@1", AdapterMode::ReadWrite, "issues.created"), ("tracker", "work.items@1", AdapterMode::ReadWrite, "issues.created"), ("monitor", "security.findings@1", AdapterMode::ReadOnly, "errors.new")] {
            let m = manifest(name);
            assert_eq!(m.check(None, true), Ok(()), "{name}");
            assert_eq!(m.provides, vec![contract.to_owned()], "{name}");
            let adapter = &m.adapters[contract];
            assert_eq!(adapter.mode, mode, "{name}");
            // F3 follow-up: each keeps its slot fresh by its own poll.
            assert_eq!(adapter.refresh, Some(AdapterRefresh { stream: None, poll: Some(poll.to_owned()) }), "{name}");
            assert_eq!(adapter.digest(), adapter.digest());
            assert!(adapter.digest().starts_with("sha256:") && adapter.digest().len() == 71);
            // Round-trips exactly: what is approved is what is read.
            let again: ContractAdapterSpec = serde_json::from_value(serde_json::to_value(adapter).unwrap()).unwrap();
            assert_eq!(&again, adapter);
            assert_eq!(again.digest(), adapter.digest());
        }
        // A manifest with neither reads as before: nothing inferred.
        for name in ["docker", "trivy", "linear", "sentry"] {
            let legacy = manifest(name);
            assert!(legacy.provides.is_empty() && legacy.adapters.is_empty(), "{name}");
        }
    }

    fn with(name: &str, change: impl Fn(&mut Value)) -> Result<(), Vec<String>> {
        let mut raw = raw(name);
        change(&mut raw);
        let m = IntegrationManifest::from_value(raw).map_err(|why| vec![why])?;
        m.check(None, true)
    }

    #[test]
    fn adapters_fail_closed_on_every_mismatch() {
        let refused = |what: &str, name: &str, change: &dyn Fn(&mut Value)| {
            let got = with(name, change);
            assert!(got.is_err(), "{what} was taken");
        };
        refused("provides without an adapter", "github", &|m| m["provides"] = json!(["work.items@1", "security.findings@1"]));
        refused("an orphan adapter", "github", &|m| m["provides"] = json!([]));
        refused("provides twice", "github", &|m| m["provides"] = json!(["work.items@1", "work.items@1"]));
        refused("an unknown major", "github", &|m| {
            m["provides"] = json!(["work.items@2"]);
            let a = m["adapters"]["work.items@1"].take();
            m["adapters"] = json!({ "work.items@2": a });
        });
        refused("a bad version", "github", &|m| m["adapters"]["work.items@1"]["version"] = json!("1.0"));
        refused("no list", "github", &|m| {
            m["adapters"]["work.items@1"]["ops"].as_object_mut().unwrap().remove("list");
        });
        refused("read_write without its write", "github", &|m| {
            m["adapters"]["work.items@1"]["ops"].as_object_mut().unwrap().remove("set_state");
        });
        refused("a write on read_only", "github", &|m| m["adapters"]["work.items@1"]["mode"] = json!("read_only"));
        refused("an unknown op", "github", &|m| m["adapters"]["work.items@1"]["ops"]["delete"] = m["adapters"]["work.items@1"]["ops"]["set_state"].clone());
        refused("an unapproved transform", "github", &|m| m["adapters"]["work.items@1"]["transform"] = json!("x => x"));
        refused("a transform on an op", "github", &|m| m["adapters"]["work.items@1"]["ops"]["list"]["transform"] = json!("x"));
        refused("refresh naming no trigger", "github", &|m| m["adapters"]["work.items@1"]["refresh"] = json!({ "poll": "nope" }));
        refused("refresh of the wrong kind", "github", &|m| m["adapters"]["work.items@1"]["refresh"] = json!({ "stream": "issues.created" }));
        refused("an empty refresh", "github", &|m| m["adapters"]["work.items@1"]["refresh"] = json!({}));
        refused("an mcp op on a cli runtime", "github", &|m| {
            m["adapters"]["work.items@1"]["ops"]["list"] = json!({ "kind": "mcp", "server": "default", "tool": "list", "tool_schema_sha256": format!("sha256:{}", "0".repeat(64)), "result": { "items": "", "id": "/id", "fields": { "title": "/t", "state": "/s" } } });
        });
        refused("an input a list has not", "github", &|m| m["adapters"]["work.items@1"]["ops"]["list"]["argv"][5] = json!({ "arg": "/id", "as": "id" }));
        refused("a write dropping a param", "github", &|m| {
            let argv = m["adapters"]["work.items@1"]["ops"]["set_state"]["argv"].as_array_mut().unwrap();
            argv.truncate(5);
        });
        refused("a flag a map gives bare", "tracker", &|m| m["adapters"]["work.items@1"]["ops"]["set_state"]["argv"][4]["map"]["done"] = json!("--force"));
        refused("an encoding that does not fit", "tracker", &|m| m["adapters"]["work.items@1"]["ops"]["set_state"]["argv"][2]["as"] = json!("text"));
        refused("a list missing a required field", "monitor", &|m| {
            m["adapters"]["security.findings@1"]["ops"]["list"]["result"]["fields"].as_object_mut().unwrap().remove("severity");
        });
        refused("a wildcard outside items", "monitor", &|m| m["adapters"]["security.findings@1"]["ops"]["list"]["result"]["id"] = json!("/x/*"));
        refused("a default the field cannot hold", "monitor", &|m| m["adapters"]["security.findings@1"]["ops"]["list"]["result"]["fields"]["state"] = json!({ "default": "later" }));
        refused("a null default on a required field", "monitor", &|m| m["adapters"]["security.findings@1"]["ops"]["list"]["result"]["fields"]["state"] = json!({ "pointer": "/s", "default": null }));
        refused("a list that asks first", "monitor", &|m| m["adapters"]["security.findings@1"]["ops"]["list"]["requires_ask"] = json!(true));
        refused("a blocked subcommand", "monitor", &|m| m["adapters"]["security.findings@1"]["ops"]["list"]["argv"] = json!(["auth", "login"]));
        let off_the_list = with("github", |m| m["adapters"]["work.items@1"]["ops"]["list"]["argv"] = json!(["issue", "close", "7"]));
        assert!(off_the_list.is_err_and(|wrong| wrong.iter().any(|w| w.contains("is not allowed at read_only"))), "a subcommand not allowed read-only was taken");
        // A null default is kept as one where the field is nullable.
        assert_eq!(with("monitor", |m| m["adapters"]["security.findings@1"]["ops"]["list"]["result"]["fields"]["evidence_ref"] = json!({ "pointer": "/shortId", "default": null })), Ok(()));
        // A write tightened to ask first stays valid.
        assert_eq!(with("github", |m| m["adapters"]["work.items@1"]["ops"]["set_state"]["effect_override"] = json!("external")), Ok(()));
    }

    /// F3 follow-up: a write that passes `/expected_rev` may say how its
    /// provider tells a lost compare-and-set (`conflict`); nothing else may,
    /// and every matcher is closed and bounded.
    #[test]
    fn a_conflict_matcher_is_a_cas_writes_alone_and_closed() {
        let cas = |m: &mut Value| {
            let argv = m["adapters"]["work.items@1"]["ops"]["set_state"]["argv"].as_array_mut().unwrap();
            argv.push(json!("-f"));
            argv.push(json!({ "arg": "/expected_rev", "as": "cursor", "prefix": "rev=" }));
        };
        let with_conflict = |conflict: Value| {
            move |m: &mut Value| {
                cas(m);
                m["adapters"]["work.items@1"]["ops"]["set_state"]["conflict"] = conflict.clone();
            }
        };
        assert_eq!(with("github", with_conflict(json!({ "exit_codes": [1], "text_contains": ["was modified"], "json_pointer": "/errors/0/type", "json_values": ["STALE"] }))), Ok(()));
        // Left out, the adapter digests as it did: approved bindings hold.
        let plain = manifest("github");
        let again: IntegrationManifest = IntegrationManifest::from_value(serde_json::to_value(&plain).unwrap()).unwrap();
        assert_eq!(again.adapters["work.items@1"].digest(), plain.adapters["work.items@1"].digest());
        assert!(!serde_json::to_string(&plain.adapters["work.items@1"]).unwrap().contains("conflict"));
        let refused = |what: &str, change: &dyn Fn(&mut Value)| assert!(with("github", change).is_err(), "{what} was taken");
        refused("a conflict on a list", &|m| m["adapters"]["work.items@1"]["ops"]["list"]["conflict"] = json!({ "exit_codes": [1] }));
        refused("a conflict on a write without /expected_rev", &|m| m["adapters"]["work.items@1"]["ops"]["set_state"]["conflict"] = json!({ "exit_codes": [1] }));
        refused("an empty conflict", &with_conflict(json!({})));
        refused("exit code 0", &with_conflict(json!({ "exit_codes": [0] })));
        refused("too many exit codes", &with_conflict(json!({ "exit_codes": [1, 2, 3, 4, 5, 6, 7, 8, 9] })));
        refused("an MCP error code on a CLI op", &with_conflict(json!({ "error_codes": [-32000] })));
        refused("an empty word", &with_conflict(json!({ "text_contains": [""] })));
        refused("a word too long", &with_conflict(json!({ "text_contains": ["x".repeat(129)] })));
        refused("a control character", &with_conflict(json!({ "text_contains": ["a\nb"] })));
        refused("a pointer with no values", &with_conflict(json!({ "json_pointer": "/error" })));
        refused("values with no pointer", &with_conflict(json!({ "json_values": ["STALE"] })));
        refused("a wildcard pointer", &with_conflict(json!({ "json_pointer": "/errors/*/type", "json_values": ["STALE"] })));
        refused("an unknown matcher", &with_conflict(json!({ "regex": ".*" })));
        // Matching: case aside, by code, by word, by envelope.
        let m: AdapterConflictMatch = serde_json::from_value(json!({ "exit_codes": [4], "error_codes": [-32009], "text_contains": ["Precondition Failed"], "json_pointer": "/error/code", "json_values": ["412"] })).unwrap();
        assert!(m.matches(Some(4), None, &[], None));
        assert!(!m.matches(Some(1), None, &["boom"], None));
        assert!(m.matches(None, Some(-32009), &[], None));
        assert!(m.matches(Some(1), None, &["HTTP 412 precondition failed"], None));
        assert!(m.matches(None, None, &[], Some(&json!({ "error": { "code": 412 } }))));
        assert!(!m.matches(None, None, &[], Some(&json!({ "error": { "code": 500 } }))));
    }

    #[test]
    fn pointers_and_wildcards_read_closed() {
        let v = json!({ "Results": [{ "V": [{ "id": 1 }, { "id": 2 }] }, { "x": 1 }, { "V": [{ "id": 3 }] }], "a/b": { "~": 4 } });
        assert_eq!(pointer_all(&v, "/Results/*/V/*").len(), 3);
        assert_eq!(pointer_all(&v, "/a~1b/~0"), vec![&json!(4)]);
        assert!(pointer_all(&v, "/missing").is_empty());
        for ok in ["", "/a", "/a~0b~1c", "/0"] {
            assert!(adapter_pointer_ok(ok, false), "{ok}");
        }
        for bad in ["a", "/a~2", "/a\nb", "/*"] {
            assert!(!adapter_pointer_ok(bad, false), "{bad}");
        }
        assert!(adapter_pointer_ok("/*/x", true));
        assert!(is_semver("1.0.0") && is_semver("10.20.30") && !is_semver("01.0.0") && !is_semver("1.0") && !is_semver("1.0.0-rc"));
    }

    /// Review M6: every adapter length limit counts characters (as the
    /// schema's `maxLength` does), never bytes: a non-ASCII text at the
    /// limit passes, one character over is refused.
    #[test]
    fn adapter_limits_count_characters_not_bytes() {
        let literal = |n: usize| move |m: &mut Value| m["adapters"]["security.findings@1"]["ops"]["list"]["argv"][3] = json!("é".repeat(n));
        assert_eq!(with("monitor", literal(ADAPTER_LITERAL_MOST)), Ok(()));
        assert!(with("monitor", literal(ADAPTER_LITERAL_MOST + 1)).is_err_and(|wrong| wrong.iter().any(|w| w.contains("argv[3] is 1 to 4096 characters"))));
        let pointer = |n: usize| format!("/{}", "é".repeat(n - 1));
        assert!(adapter_pointer_ok(&pointer(ADAPTER_POINTER_MOST), false));
        assert!(!adapter_pointer_ok(&pointer(ADAPTER_POINTER_MOST + 1), false));
        let key = |n: usize| move |m: &mut Value| m["adapters"]["security.findings@1"]["ops"]["list"]["result"]["fields"]["severity"]["value_map"] = Value::Object([("é".repeat(n), json!("high"))].into_iter().collect());
        assert_eq!(with("monitor", key(128)), Ok(()));
        assert!(with("monitor", key(129)).is_err_and(|wrong| wrong.iter().any(|w| w.contains("has a key of 1 to 128 characters"))));
        let mapped = |n: usize| move |m: &mut Value| m["adapters"]["work.items@1"]["ops"]["set_state"]["argv"][4]["map"]["done"] = json!("é".repeat(n));
        assert_eq!(with("tracker", mapped(128)), Ok(()));
        assert!(with("tracker", mapped(129)).is_err_and(|wrong| wrong.iter().any(|w| w.contains("is 1 to 128 characters"))));
    }
}

#[cfg(test)]
mod remote_mcp_header_tests {
    use super::*;

    fn one(name: &str, value: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(name.to_owned(), value.to_owned())])
    }

    #[test]
    fn a_vendors_own_switch_is_taken() {
        let (name, value) = ("x".repeat(REMOTE_MCP_HEADER_NAME_MOST), "v".repeat(REMOTE_MCP_HEADER_VALUE_MOST));
        for (name, value) in [("x-split-writes", "true"), ("x-vendor-mode", "a b; c=\"d|e~\""), ("x", "1"), ("x2-y3", "!"), (name.as_str(), value.as_str())] {
            assert_eq!(check_remote_mcp_header(name, value), Ok(()), "{name}: {value}");
        }
        assert_eq!(check_remote_mcp_headers(&BTreeMap::new()), Ok(()));
        let many = |n: usize| (0..n).map(|i| (format!("x-vendor-{i}"), "on".to_owned())).collect::<BTreeMap<_, _>>();
        assert_eq!(check_remote_mcp_headers(&many(REMOTE_MCP_HEADERS_MOST)), Ok(()));
        assert!(check_remote_mcp_headers(&many(REMOTE_MCP_HEADERS_MOST + 1)).unwrap_err().contains("at most 16"));
    }

    #[test]
    fn a_name_is_a_plain_lowercase_one() {
        let long = "x".repeat(REMOTE_MCP_HEADER_NAME_MOST + 1);
        for name in ["", "X-Vendor-Mode", "x-Vendor", "1x", "-x", "x-", "x vendor", " x", "x ", "x:y", "x_y", "x.y", "x\r\ny", "x\n", "x\0", "x\t", "x\u{7f}", "\u{e9}", "x{y}", long.as_str()] {
            assert!(check_remote_mcp_headers(&one(name, "on")).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_value_is_one_written_out_printable_line_and_never_said_back() {
        let long = "v".repeat(REMOTE_MCP_HEADER_VALUE_MOST + 1);
        for value in ["", " ", " hunter2", "hunter2 ", "hunter2\r\nx-evil: 1", "hunter2\n", "hunter2\r", "\thunter2", "hunter\t2", "hunter2\0", "hunter2\u{1b}", "hunter2\u{7f}", "hunter2\u{85}", "hunter2\u{a0}", "hunter2\u{e9}", "{hunter2}", "hunter2{", "}hunter2", long.as_str()] {
            let why = check_remote_mcp_headers(&one("x-vendor-mode", value)).expect_err(value);
            assert!(why.contains("runtime.remote_mcp_headers.x-vendor-mode") && !why.contains("hunter2") && !why.contains("vvv"), "{why}");
        }
    }

    /// Refused in any case, each for what it is, and by a reserved prefix.
    #[test]
    fn a_header_a_sign_in_the_connection_or_the_transport_sets_is_refused() {
        let reserved = ["mcp-session-id", "mcp-protocol-version", "mcp-x", "proxy-x", "sec-fetch-mode", "sec-websocket-key"];
        for name in REMOTE_MCP_API_KEY_HEADERS.iter().chain(REMOTE_MCP_FORBIDDEN_HEADERS).copied().chain(reserved) {
            for name in [name.to_owned(), name.to_ascii_uppercase()] {
                let why = check_remote_mcp_header(&name, "on").expect_err(&name);
                assert!(why.contains("may not name"), "{name}: {why}");
            }
        }
        // Each is written as it is compared: lower case, once.
        let listed: std::collections::BTreeSet<&str> = REMOTE_MCP_FORBIDDEN_HEADERS.iter().copied().collect();
        assert_eq!(listed.len(), REMOTE_MCP_FORBIDDEN_HEADERS.len());
        assert!(listed.iter().all(|name| *name == name.to_ascii_lowercase()));
        // A name that only holds a refused word is another header.
        for name in ["x-host", "x-mcp-mode", "x-sec-mode", "hosted", "x-accept"] {
            assert_eq!(check_remote_mcp_header(name, "on"), Ok(()), "{name}");
        }
    }
}
