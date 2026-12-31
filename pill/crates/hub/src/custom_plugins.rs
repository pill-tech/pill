//! The owner's own plugins (`architecture/integrations` §5.3, §7.3): a
//! `pill-plugin.json` of the integration kind on one of the owner's
//! machines, read there ([`pill_proto::integrations_exec::IntegrationOp::PluginCheck`]),
//! checked again here in full, and kept by the hub.
//!
//! - **Kept by the hub, not the record.** `<data>/integrations/custom_plugins.json`,
//!   `0600`, written whole to a file beside it and moved into place. Each
//!   plugin is kept with the exact text that passed its checks
//!   ([`StoredCustomPlugin::manifest_json`]) and its hash: every run is
//!   planned from that snapshot, never from the file on the machine, so an
//!   edit there after it was approved changes nothing until the owner
//!   updates it ([`CustomPlugins::reload`]) or adds it again. The text is
//!   checked again whenever it is read back or written; one that no longer
//!   passes (or no longer reads) is left out and said, and the hub starts
//!   all the same.
//! - **In test until approved.** A plugin added is `test`: no agent may
//!   run it, find it, ask for it or set a routine off it
//!   ([`CustomPlugins::for_agents`] holds only `ok` ones). The owner's own
//!   setup (a profile's secrets, its check, an install) sees it either way
//!   ([`CustomPlugins::for_owner`]).
//! - **Never a built-in's.** `dev.pill` or an id starting `dev.pill.`, one a built-in
//!   integration already uses, one that says it is built in or wears a
//!   badge only pill ships, an install with scripts on, and an install
//!   whose program would take a built-in's name in Pill's one `bin/` folder
//!   (or another plugin's, when added) are refused ([`custom_entry`],
//!   [`crate::integrations::bin_collision`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use pill_plugin::integration::{placeholders, AuthFlow, AuthWay, FieldType, IntegrationInstead, IntegrationManifest, NonPathPositional, OauthScopes, RemoteMcpClientRegistration, RuntimeMode};
use pill_proto::integrations_exec::{is_reserved_built_in_id, reserved_id_refused, MAX_PLUGIN_MANIFEST_BYTES};
use pill_proto::{CapabilityTier, NodeId, PluginAskPreview, PluginDownload, PluginEgressPort, PluginExecution, PluginInstallPlan, PluginSetupStep, PluginSetupValue, PluginSignIn, PluginSignInScopes, PluginTriggerRun};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::integrations::{catalog, Catalog, Entry};

pub mod update;

/// The file the hub keeps them in, in its own `integrations` folder.
pub const FILE: &str = "custom_plugins.json";
/// The shape of that file.
const VERSION: u32 = 1;

/// Where a plugin stands: in test (no agent may use it), or approved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomPluginState {
    Test,
    Ok,
}

impl CustomPluginState {
    pub fn as_str(self) -> &'static str {
        match self {
            CustomPluginState::Test => "test",
            CustomPluginState::Ok => "ok",
        }
    }
}

/// One of the owner's plugins, as the hub keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCustomPlugin {
    /// Its manifest's id, exactly: also its id in the catalog and the
    /// record (`com.example.weatherdesk`).
    pub id: String,
    /// The machine its file is on, and where it runs.
    pub node: NodeId,
    /// Its file's real path on that machine.
    pub file: String,
    pub state: CustomPluginState,
    /// Where it came from: `file`, or the agent that wrote it.
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_by: Option<String>,
    /// `sha256:` of [`Self::manifest_json`].
    pub manifest_sha256: String,
    /// The text that passed its checks, as read on its machine.
    pub manifest_json: String,
    /// The SVG its `icon` named, read on its machine when it was added
    /// and held to [`pill_proto::integrations_exec::plugin_icon_svg_check`]:
    /// pinned with the manifest, never read again. None for a plugin that
    /// names no icon (screens show the default one) or kept before icons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_svg: Option<String>,
    pub added_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_at: Option<i64>,
}

impl StoredCustomPlugin {
    /// Its entry, from its kept text, checked again in full
    /// ([`custom_entry`]) as a plugin kept already: its safety notes made
    /// one line each and its other one-line texts rid of invisible characters
    /// first, and its `runtime.non_path_positionals` checked merged
    /// ([`Leniency::Kept`]), so one kept before they had to be still loads.
    /// A new one is held to [`StoredCustomPlugin::new_entry`].
    pub fn entry(&self, built_ins: &Catalog) -> Result<Entry, String> {
        self.entry_as(built_ins, Leniency::Kept)
    }

    /// Its entry as a plugin being added: every check as written
    /// ([`custom_entry`]), a safety note of several lines refused.
    pub fn new_entry(&self, built_ins: &Catalog) -> Result<Entry, String> {
        self.entry_as(built_ins, Leniency::New)
    }

    fn entry_as(&self, built_ins: &Catalog, leniency: Leniency) -> Result<Entry, String> {
        // The hash is of the text as kept, before any note is made one line.
        if sha256_of(&self.manifest_json) != self.manifest_sha256 {
            return Err(format!("{}'s kept manifest does not match its hash", self.id));
        }
        let mut entry = custom_entry_as(&self.manifest_json, built_ins, leniency)?;
        if entry.id != self.id {
            return Err(format!("{}'s kept manifest names another id, {}", self.id, entry.id));
        }
        entry.package_dir = package_dir_of(&self.file);
        Ok(entry)
    }
}

/// The folder a kept plugin's file is in, on its own machine (`file` is its
/// real path there, as that machine read it): where its pinned `./script`
/// is. None for a file with no folder of its own.
pub fn package_dir_of(file: &str) -> Option<String> {
    let (dir, _) = file.rsplit_once(['/', '\\'])?;
    let dir = if dir.is_empty() { &file[..1] } else { dir };
    (dir != "/" && dir != "\\").then(|| dir.to_owned())
}

/// `sha256:<hex>` of a manifest's text.
pub fn sha256_of(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

/// Whether `pinned` (a `manifest_sha256` from `integration.plugin_check`,
/// `sha256:<hex>` or the bare hex, any case) is the hash of `text`.
pub fn pin_matches(pinned: &str, text: &str) -> bool {
    let pinned = pinned.trim().to_ascii_lowercase();
    let pinned = pinned.strip_prefix("sha256:").unwrap_or(&pinned);
    sha256_of(text).strip_prefix("sha256:") == Some(pinned)
}

/// An enum the manifest writes as one word, as it writes it.
fn word<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|said| said.as_str().map(str::to_owned)).unwrap_or_default()
}

/// Its setup steps, each way in's in turn: sign-in, check and its cleanup,
/// sign-out, a vault's unlock, an extension's steps and an MCP server's
/// check tool. Each list the manifest leaves empty is left out.
fn setup_of(manifest: &IntegrationManifest) -> Vec<PluginSetupStep> {
    let mut steps = Vec::new();
    for way in manifest.auth.ways() {
        let provider = way.provider.map(str::to_owned);
        let mut push = |step: &str, args: &[String]| {
            if !args.is_empty() {
                steps.push(PluginSetupStep { step: step.to_owned(), provider: provider.clone(), args: args.to_vec(), mcp_tool: None });
            }
        };
        push("login", way.login_args);
        push("test", way.test_args);
        push("test_cleanup", way.test_cleanup_args);
        push("logout", way.logout_args);
        if let Some(vault) = way.vault {
            push("vault_unlock", &vault.unlock_args);
        }
        if let Some(pair) = way.extension_pair {
            for (step, args) in [
                ("extension_daemon", &pair.daemon_args),
                ("extension_stop", &pair.stop_args),
                ("extension_pair", &pair.pair_args),
                ("extension_pair_replace", &pair.pair_replace_args),
                ("extension_verify", &pair.verify_args),
                ("extension_browsers", &pair.browsers_args),
                ("extension_devices", &pair.devices_args),
                ("extension_smoke_test", &pair.smoke_test_args),
                ("extension_smoke_cleanup", &pair.smoke_cleanup_args),
                ("extension_revoke", &pair.revoke_args),
                ("extension_revoke_one", &pair.revoke_one_args),
            ] {
                push(step, args);
            }
        }
        if let Some(tool) = way.test_mcp_tool {
            let args = if tool.arguments.is_empty() { Vec::new() } else { vec![spaced(&tool.arguments)] };
            steps.push(PluginSetupStep { step: "test".to_owned(), provider: provider.clone(), args, mcp_tool: Some(tool.name.clone()) });
        }
    }
    steps
}

/// The variables a run is given beyond `runtime.env_overrides` that hold
/// no secret, by name: the profile's own (its folder, its namespace or
/// token folder, its other folders and files) and each field's (and its
/// port's), every way's, once each, sorted, and what a way in sets itself
/// (`auth.providers[].env_overrides`). Never a preset's keys: those
/// are input names (`imap_port`), whose variables are their fields'. Its
/// `profile_env_var` only where its isolation sets it (`keychain_namespace`,
/// `oauth_token_set`), as the runner and the hub do.
fn extra_envs_of(manifest: &IntegrationManifest) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    if let Some(profiles) = &manifest.profiles {
        names.extend(profiles.config_dir_env.iter().cloned());
        if profiles.isolation.sets_profile_env_var() {
            names.extend(profiles.profile_env_var.iter().cloned());
        }
        names.extend(profiles.session_scope_env.iter().cloned());
        names.extend(profiles.extra_dir_envs.keys().cloned());
        names.extend(profiles.file_envs.keys().cloned());
        names.extend(profiles.seed_files.iter().filter_map(|seed| seed.env.clone()));
    }
    names.extend(manifest.field_envs());
    names.extend(manifest.auth.providers.iter().flat_map(|provider| provider.env_overrides.keys().cloned()));
    names.into_iter().collect()
}

/// The files each profile is seeded with, by path, in the manifest's order.
/// Files for different ways in may share a path: it is listed once.
fn seed_paths_of(manifest: &IntegrationManifest) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for seed in manifest.profiles.iter().flat_map(|profiles| &profiles.seed_files) {
        if !paths.contains(&seed.path) {
            paths.push(seed.path.clone());
        }
    }
    paths
}

/// What the manifest gives each setup field that `named` (a sign-in's
/// addresses, client id and redirect address, or a hosted server's address)
/// say in braces, once each: a select's options (or the part of each that is
/// named), else what fills a field, or a host field's port, in: its default
/// and what a chosen option sets it to. An address says no host of its own
/// where one of these does, so the owner is shown them.
fn setup_values_of(way: &AuthWay<'_>, named: &[Option<&str>]) -> Vec<PluginSetupValue> {
    let mut out: Vec<PluginSetupValue> = Vec::new();
    for (input, part) in named.iter().copied().flatten().flat_map(placeholders) {
        let name = part.as_ref().map_or_else(|| input.clone(), |part| format!("{input}.{part}"));
        if out.iter().any(|said| said.name == name) {
            continue;
        }
        let field = way.fields.iter().find(|field| field.name == input);
        let port = way.fields.iter().filter_map(|field| field.port.as_ref()).find(|port| port.name == input);
        if field.is_none() && port.is_none() {
            continue;
        }
        let select = field.filter(|field| field.field_type == FieldType::Select);
        let mut values: Vec<String> = Vec::new();
        if let Some(field) = select {
            values.extend(field.options.iter().filter_map(|option| part.as_ref().map_or_else(|| Some(option.value.clone()), |part| option.vars.get(part).cloned())));
        } else {
            values.extend(field.map_or_else(|| port.map(|port| port.default.to_string()), |field| field.default.clone()));
            let sets = way.fields.iter().flat_map(|other| &other.options).filter_map(|option| option.set.get(&input));
            values.extend(sets.map(|value| value.as_str().map_or_else(|| value.to_string(), str::to_owned)));
        }
        let mut once = std::collections::BTreeSet::new();
        values.retain(|value| !value.is_empty() && once.insert(value.clone()));
        if !values.is_empty() {
            out.push(PluginSetupValue { name, chosen: select.is_some(), values });
        }
    }
    out
}

/// What the manifest gives each setup field a hosted server's address names
/// ([`setup_values_of`]), so the owner is shown every host a choice sends it
/// to. Its one way in asks for them: a hosted server has no
/// `auth.providers` (`IntegrationManifest::check`).
fn remote_mcp_values_of(manifest: &IntegrationManifest) -> Vec<PluginSetupValue> {
    let runtime = &manifest.runtime;
    let urls: Vec<Option<&str>> = std::iter::once(runtime.remote_mcp_url.as_deref()).chain(runtime.remote_mcp_servers.iter().map(|server| Some(server.url.as_str()))).collect();
    manifest.auth.ways().first().map(|way| setup_values_of(way, &urls)).unwrap_or_default()
}

/// What the manifest sets of each browser sign-in Pill makes, each way in's
/// in turn: `auth.oauth`'s addresses, added parameters, scopes and client,
/// or all of `auth.remote_mcp_oauth` but its `client_secret` (a secret's
/// name, among [`PluginExecution::secret_envs`] already).
///
/// The way's flow alone decides which is read. An `auth.oauth` is said only
/// where Pill signs in with it: the hub ([`AuthWay::hub_pkce`]), or the
/// hosting machine with a device code ([`AuthWay::oauth_device_run`]), as
/// that machine is sent it. One beside a hosted sign-in or a program's own
/// `login_args` is never used, and saying it would show the owner addresses
/// and scopes that are not the sign-in's. `device_url` and `revoke_url` are
/// a device sign-in's alone: nothing else calls them. A level offered that
/// names no scopes is said with none, never passed over. The hosts a hosted
/// server may sign in at besides its own are said as the hub holds the
/// sign-in to them ([`IntegrationManifest::sign_in_hosts`]).
fn sign_ins_of(manifest: &IntegrationManifest) -> Vec<PluginSignIn> {
    let scopes_of = |scopes: Option<&OauthScopes>| match scopes {
        None => vec![PluginSignInScopes::default()],
        Some(OauthScopes::List(list)) => vec![PluginSignInScopes { level: None, scopes: list.clone() }],
        Some(OauthScopes::Levels(levels)) => {
            let offered = pill_plugin::integration::CapabilityTier::ALL.into_iter().filter(|tier| manifest.runtime.capability_tiers.contains(tier) || levels.given(*tier).is_some());
            offered.map(|tier| PluginSignInScopes { level: Some(tier.as_str().to_owned()), scopes: levels.at(tier).to_vec() }).collect()
        }
    };
    let mut sign_ins = Vec::new();
    for way in manifest.auth.ways() {
        let mut said = if way.flow == AuthFlow::RemoteMcpOauth {
            let mut said = PluginSignIn { hosted: true, scopes: scopes_of(way.remote_mcp_oauth.map(|hosted| &hosted.scopes)), sign_in_hosts: manifest.sign_in_hosts(), ..PluginSignIn::default() };
            if let Some(hosted) = way.remote_mcp_oauth {
                said.extra_params = hosted.extra_params.clone();
                said.registration = (hosted.registration != RemoteMcpClientRegistration::Auto).then(|| hosted.registration.as_str().to_owned());
                said.client_id = hosted.client_id.clone();
                said.cimd_url = hosted.cimd_url.clone();
                said.redirect_uri = hosted.redirect_uri.clone();
                said.token_endpoint_auth_method = hosted.token_endpoint_auth_method.map(|method| method.as_str().to_owned());
                said.read_only_enforcement = hosted.read_only_enforcement.as_ref().map(word);
                said.require_granted_scope = hosted.require_granted_scope;
                said.token_audiences = hosted.token_audiences.clone();
            }
            said
        } else if let Some(oauth) = way.oauth.filter(|_| way.hub_pkce()) {
            PluginSignIn {
                authorize_url: oauth.authorize_url.clone(),
                token_url: Some(oauth.token_url.clone()),
                extra_params: oauth.extra_params.clone(),
                scopes: scopes_of(Some(&oauth.scopes)),
                client_id: oauth.client_id.clone(),
                ..PluginSignIn::default()
            }
        } else if let Some(run) = way.oauth_device_run() {
            PluginSignIn {
                device_url: Some(run.device_url),
                token_url: Some(run.token_url),
                revoke_url: run.revoke_url,
                scopes: vec![PluginSignInScopes { level: None, scopes: run.scopes }],
                client_id: Some(run.client_id),
                ..PluginSignIn::default()
            }
        } else {
            continue;
        };
        said.setup_values = setup_values_of(&way, &[said.authorize_url.as_deref(), said.token_url.as_deref(), said.client_id.as_deref(), said.redirect_uri.as_deref()]);
        said.provider = way.provider.map(str::to_owned);
        sign_ins.push(said);
    }
    sign_ins
}

/// The ports besides 443 the manifest declares (`runtime.egress_ports`), in
/// its order. One a profile gives (`port_field`) says every port the
/// manifest itself may fill it with, in each way in that asks for it beside
/// a server's name: its default, the way's preset and what a choice sets it
/// to ([`IntegrationManifest::profile_values`]), so none is hidden behind
/// the field's name; but none a call from elsewhere is refused or has
/// already ([`pill_proto::integrations_exec::egress_port_check`]: 443, 0,
/// any other system port). A command-line tool's alone: nothing else is
/// held to them.
fn egress_ports_of(manifest: &IntegrationManifest) -> Vec<PluginEgressPort> {
    if manifest.runtime.mode != RuntimeMode::Cli {
        return Vec::new();
    }
    // A port as a manifest writes one for an input: a number, or its digits.
    let port_in = |value: &Value| value.as_u64().and_then(|port| u16::try_from(port).ok()).or_else(|| value.as_str()?.trim().parse().ok());
    let ways = manifest.auth.ways();
    let given = |name: &str| {
        let mut ports: Vec<u16> = Vec::new();
        for way in &ways {
            let mut asked = way.fields.iter().filter(|field| field.field_type == FieldType::Host).filter_map(|field| field.port.as_ref()).filter(|port| port.name == name).peekable();
            if asked.peek().is_none() {
                continue;
            }
            let sets = way.fields.iter().filter(|field| field.field_type == FieldType::Select).flat_map(|field| &field.options).filter_map(|option| option.set.get(name));
            for port in asked.map(|port| port.default).chain(way.preset.get(name).into_iter().chain(sets).filter_map(port_in)) {
                if pill_proto::integrations_exec::egress_port_check(port).is_ok() && !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
        ports
    };
    manifest
        .runtime
        .egress_ports
        .iter()
        .map(|rule| {
            let security = word(&rule.security);
            // As a run reads it: the manifest's own port before a field's.
            match (rule.port, &rule.port_field) {
                (None, Some(name)) => PluginEgressPort { port: None, port_field: Some(name.clone()), default_ports: given(name), security },
                (port, _) => PluginEgressPort { port, port_field: None, default_ports: Vec::new(), security },
            }
        })
        .collect()
}

/// What a plugin runs, from its checked manifest: its program and fixed
/// arguments, a hosted server's address, what fills it in and the fixed
/// headers sent to it, the variables set on every run, what of its machine's
/// own it uses (a Mac alone, files outside its own folders, what macOS has
/// to permit) and whether that takes it out of the sandbox, whether other
/// machines may call it, which hosts and ports they may reach, which local
/// sockets and which helper programs a command-line tool may connect to and
/// start for them, whether no call
/// of it reaches the network (as a built-in's `runtime.offline`), what
/// installing it downloads or
/// installs, each trigger's arguments, its setup steps, what each
/// profile adds (seed files, more variables), the variables its secrets
/// reach it in (names alone) and what it sets of each browser sign-in.
/// Shown to the owner before it is added and approved.
pub fn execution_of(manifest: &IntegrationManifest) -> PluginExecution {
    let runtime = &manifest.runtime;
    let install = manifest.install.as_ref().map(|install| PluginInstallPlan {
        strategy: word(&install.strategy),
        version: install.version.clone(),
        package: install.package_spec.clone(),
        downloads: install.download_urls.iter().map(|(platform, url)| PluginDownload { platform: word(platform), url: url.clone(), sha256: install.sha256.get(platform).cloned() }).collect(),
        constraints: install.constraints.clone(),
        python: install.python.clone(),
    });
    PluginExecution {
        mode: word(&runtime.mode),
        command: runtime.command.clone(),
        args: runtime.args.clone(),
        remote_mcp_url: runtime.remote_mcp_url.clone().or_else(|| runtime.remote_mcp_servers.first().map(|server| server.url.clone())),
        remote_mcp_servers: runtime.remote_mcp_servers.iter().map(|server| server.url.clone()).collect(),
        remote_mcp_values: remote_mcp_values_of(manifest),
        remote_mcp_headers: runtime.remote_mcp_headers.clone(),
        env_overrides: runtime.env_overrides.clone(),
        provider_env_overrides: manifest.auth.providers.iter().filter(|provider| !provider.env_overrides.is_empty()).map(|provider| (provider.id.clone(), provider.env_overrides.clone())).collect(),
        proxy_allowed: runtime.proxy_allowed(),
        local_host_only: runtime.execution_locality == pill_plugin::integration::ExecutionLocality::LocalHostOnly,
        macos_node_only: runtime.execution_locality == pill_plugin::integration::ExecutionLocality::MacosNodeOnly,
        files: manifest.permissions.files.clone(),
        os_permissions: manifest.permissions.os_permissions.iter().map(word).collect(),
        unconfined: crate::integrations::unconfined(manifest),
        network_hosts: manifest.permissions.network.clone(),
        egress_ports: egress_ports_of(manifest),
        exec_helpers: if runtime.mode == RuntimeMode::Cli { runtime.exec_helpers.clone() } else { Vec::new() },
        unix_sockets: if runtime.mode == RuntimeMode::Cli { manifest.permissions.unix_sockets.clone() } else { Vec::new() },
        offline: crate::integrations::runs_offline(manifest),
        install,
        triggers: manifest
            .triggers
            .iter()
            .map(|trigger| PluginTriggerRun { id: trigger.id.clone(), name: trigger.name.clone(), kind: word(&trigger.kind), args: trigger_words(trigger), every_secs: trigger.poll_interval_secs })
            .collect(),
        setup: setup_of(manifest),
        seed_files: seed_paths_of(manifest),
        extra_envs: extra_envs_of(manifest),
        secret_envs: manifest.secret_envs().into_iter().collect(),
        sign_ins: sign_ins_of(manifest),
    }
}

/// JSON on one line as a person reads it: a space after each `,`, so a long
/// one breaks between its fields, each with its value.
struct Spaced;

impl serde_json::ser::Formatter for Spaced {
    fn begin_array_value<W: ?Sized + std::io::Write>(&mut self, out: &mut W, first: bool) -> std::io::Result<()> {
        if first {
            Ok(())
        } else {
            out.write_all(b", ")
        }
    }

    fn begin_object_key<W: ?Sized + std::io::Write>(&mut self, out: &mut W, first: bool) -> std::io::Result<()> {
        if first {
            Ok(())
        } else {
            out.write_all(b", ")
        }
    }
}

/// What a tool is passed, as [`Spaced`] writes it.
fn spaced(passes: &serde_json::Map<String, Value>) -> String {
    let mut out = Vec::new();
    // A map of JSON written to memory: neither can fail.
    let _ = serde::Serialize::serialize(passes, &mut serde_json::Serializer::with_formatter(&mut out, Spaced));
    String::from_utf8(out).unwrap_or_default()
}

/// What a trigger runs, for whoever approves the plugin: its command's own
/// words, or the tool it calls (on which of a bundle's servers) and what it
/// passes, as JSON. JSON a command passes (`json_args`) is said where it goes.
/// The ask (`trigger_call`, `plain.rs`) and Settings (`triggerCall`,
/// `PluginRuns.tsx`) read a tool's back in this order.
fn trigger_words(trigger: &pill_plugin::integration::TriggerSpec) -> Vec<String> {
    match &trigger.tool_name {
        Some(tool) => ["tools/call".to_owned()].into_iter().chain(trigger.server_id.clone()).chain([tool.clone(), spaced(&trigger.tool_args)]).collect(),
        None => trigger.command_args.iter().map(|word| trigger.json_args.iter().fold(word.clone(), |word, (name, json)| word.replace(&format!("{}{name}}}", pill_proto::integrations_exec::JSON_PLACEHOLDER_START), &json.to_string()))).collect(),
    }
}

/// What kind of plugin it is, as the screens say it: an MCP server
/// (`mcp`) or a command-line tool (`cli`).
pub fn plugin_kind(manifest: &IntegrationManifest) -> &'static str {
    match manifest.runtime.mode {
        RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp => "mcp",
        _ => "cli",
    }
}

/// A custom plugin's manifest text, checked as the hub keeps one: no
/// bigger than [`MAX_PLUGIN_MANIFEST_BYTES`], read by the plugin's own
/// reader, passing every check a custom manifest is held to
/// (`IntegrationManifest::check(None, false)`: reverse-DNS id, the
/// integration kind, not built in, the `custom` tier, no install scripts,
/// no shell or unpinned interpreter, safe variables, sign-ins, profiles
/// and triggers), its id one of the owner's (never `dev.pill.`, never a
/// built-in's), and the program its install links into Pill's own installs
/// none a built-in looks for there ([`crate::integrations::bin_collision`]).
/// A manifest that offers no level is held to the levels its
/// `tier_subcommands` lists, else to `standard`.
pub fn custom_entry(text: &str, built_ins: &Catalog) -> Result<Entry, String> {
    custom_entry_as(text, built_ins, Leniency::New)
}

/// How a custom plugin's manifest is read: one being added ([`Leniency::New`])
/// is held to every check as written; one kept already ([`Leniency::Kept`],
/// read again at every start and change) has its `agent_hints.safety_notes`
/// made one line each ([`pill_proto::mcp_safety_note_line`], blank ones
/// dropped) and the texts that may hold no invisible character rid of any
/// ([`rid_of_format_marks`]) before its checks, and its
/// `runtime.non_path_positionals` checked with what they repeat merged
/// ([`merged_positionals`]), so a plugin kept before they were held to that
/// (itm_01MABXYEQEFM9C7ABS5ZA7N9M2, itm_01MAV019NZ1PY8E7QM2RJD89J6,
/// itm_01MB2B73YPF1NEYPVBZNY8P3MV) is never let go as broken for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leniency {
    New,
    Kept,
}

/// A kept plugin's one-line texts (`setup_label`, each way's `instead.says`,
/// the `agent_managed_node` hint's) with every invisible format character
/// ([`pill_proto::outward::is_format`]) taken out and the ends trimmed.
/// Nothing is put in its place: a space would change what a command says. A
/// text left blank is dropped, a step left the same as one before it too, and
/// the whole hint where no step is left.
fn rid_of_format_marks(manifest: &mut IntegrationManifest) {
    let shown = |text: String| {
        let kept: String = text.chars().filter(|c| !pill_proto::outward::is_format(*c)).collect();
        Some(kept.trim().to_owned()).filter(|kept| !kept.is_empty())
    };
    manifest.setup_label = manifest.setup_label.take().and_then(shown);
    for way in &mut manifest.auth.providers {
        way.instead = way.instead.take().and_then(|instead| Some(IntegrationInstead { id: instead.id, says: shown(instead.says)? }));
    }
    if let Some(node) = &mut manifest.agent_hints.agent_managed_node {
        let mut steps: Vec<String> = Vec::new();
        for step in std::mem::take(&mut node.provisioning_steps).into_iter().filter_map(shown) {
            if !steps.contains(&step) {
                steps.push(step);
            }
        }
        node.provisioning_steps = steps;
        for text in [&mut node.ssh_key_setup, &mut node.firewall_guidance, &mut node.session_guidance, &mut node.teardown_command] {
            *text = text.take().and_then(shown);
        }
    }
    manifest.agent_hints.agent_managed_node = manifest.agent_hints.agent_managed_node.take().filter(|node| !node.provisioning_steps.is_empty());
}

/// What a kept plugin's `runtime.non_path_positionals` are checked as: each
/// value flag once, and rules of which one's subcommand is the other's or the
/// start of it made one, under the longer. Every word and flag of theirs is
/// in it, so a malformed one is still refused. Only the check reads it: a
/// call is read by the rules as written, which
/// [`pill_proto::integrations_exec::proxied_escaping_word_with`] merges for
/// it alone. Run merged, `search` beside `search code` would either lend
/// `search issues` what only `search code` may do, or lose its own.
fn merged_positionals(rules: &[NonPathPositional]) -> Vec<NonPathPositional> {
    let mut merged: Vec<NonPathPositional> = Vec::new();
    for rule in rules {
        // An empty subcommand starts every other: left alone, to be refused.
        let same = |other: &NonPathPositional| !rule.subcommand.is_empty() && !other.subcommand.is_empty() && (rule.subcommand.starts_with(&other.subcommand) || other.subcommand.starts_with(&rule.subcommand));
        let at = merged.iter().position(same).unwrap_or_else(|| {
            merged.push(NonPathPositional { value_flags: Vec::new(), ..rule.clone() });
            merged.len() - 1
        });
        let into = &mut merged[at];
        if rule.subcommand.len() > into.subcommand.len() {
            into.subcommand.clone_from(&rule.subcommand);
        }
        into.allow_leading_slash |= rule.allow_leading_slash;
        for flag in &rule.value_flags {
            if !into.value_flags.contains(flag) {
                into.value_flags.push(flag.clone());
            }
        }
    }
    merged
}

/// Why a manifest does not read, with the field it is about first
/// (`triggers_none_reason: unknown variant ...`): serde's own words quote the
/// value alone. `why` as it is where it is no field's (a webhook named).
/// The value is said as the file has it, never made plain as a tool call's
/// is: whoever checks the file wrote it, and looks for it there.
fn with_field(raw: &Value, why: String) -> String {
    const WHAT: &str = "integration manifest: ";
    let Some(said) = why.strip_prefix(WHAT) else { return why };
    match crate::tool_args::error_path_for::<IntegrationManifest>(raw, said) {
        Some(at) => format!("{WHAT}{at}: {said}"),
        None => why,
    }
}

/// Every rule a manifest breaks. One being added says each on a line of its
/// own (a rule may hold `; ` itself), as the screen its file is checked on
/// shows them. One kept already says them in one line: its list, its ask and
/// the log each hold one.
fn rules_refused(wrong: &[String], leniency: Leniency) -> String {
    let between = match leniency {
        Leniency::New => "\n",
        Leniency::Kept => "; ",
    };
    let rules: Vec<String> = wrong.iter().map(|why| why.replace(['\r', '\n'], " ")).collect();
    format!("the plugin does not pass its checks: {}", rules.join(between))
}

/// [`custom_entry`], read as `leniency` says.
pub fn custom_entry_as(text: &str, built_ins: &Catalog, leniency: Leniency) -> Result<Entry, String> {
    if text.len() as u64 > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(format!("the plugin's file is bigger than {} KiB", MAX_PLUGIN_MANIFEST_BYTES / 1024));
    }
    let raw: Value = serde_json::from_str(text).map_err(|err| format!("the plugin's file is not JSON: {err}"))?;
    if !raw.is_object() {
        return Err("the plugin's file is not a JSON object".into());
    }
    let mut manifest = IntegrationManifest::from_json(text).map_err(|why| format!("the plugin's file does not read: {}", with_field(&raw, why)))?;
    let checked = if leniency == Leniency::Kept {
        let notes = std::mem::take(&mut manifest.agent_hints.safety_notes);
        manifest.agent_hints.safety_notes = notes.iter().filter_map(|note| pill_proto::mcp_safety_note_line(note)).collect();
        rid_of_format_marks(&mut manifest);
        let as_written = manifest.runtime.non_path_positionals.clone();
        manifest.runtime.non_path_positionals = merged_positionals(&as_written);
        let checked = manifest.check(None, false);
        manifest.runtime.non_path_positionals = as_written;
        checked
    } else {
        manifest.check(None, false)
    };
    checked.map_err(|wrong| rules_refused(&wrong, leniency))?;
    let id = pill_proto::integration_id_check(&manifest.id)?;
    if id != manifest.id {
        return Err(format!("{:?} is not an id of its own: no spaces around it", manifest.id));
    }
    if is_reserved_built_in_id(&id) {
        return Err(reserved_id_refused());
    }
    if manifest.built_in || raw.get("built_in").and_then(Value::as_bool) == Some(true) {
        return Err(format!("{id} says it is built in, and only a package Pill ships may"));
    }
    if manifest.tier != pill_plugin::integration::IntegrationTier::Custom {
        return Err("a plugin of your own is of the custom tier".into());
    }
    if manifest.install.as_ref().is_some_and(|install| install.allow_scripts) {
        return Err("install.allow_scripts is only for audited packages Pill ships: a plugin of your own installs with scripts off".into());
    }
    // Held again here, whatever the checks above come to say: a plugin of the
    // owner's own is never given the whole web and a service of its own.
    if manifest.runtime.remote_browser {
        return Err(pill_plugin::integration::REMOTE_BROWSER_BUILT_IN_ONLY.into());
    }
    if built_ins.get(&id).is_some() || built_ins.iter().any(|entry| entry.manifest.id == id) {
        return Err(format!("{id} is a built-in integration's id: give your plugin an id of its own"));
    }
    // Never a built-in's program in Pill's one `bin/` folder (N1, #33296):
    // its install would re-point the built-in at the plugin's file.
    if let Some(why) = crate::integrations::bin_collision(&manifest, built_ins.iter()) {
        return Err(why);
    }
    // No level offered: the levels its `tier_subcommands` lists, and no
    // other (a manifest that lists only `read_only` is never also run at an
    // unrestricted level); neither said: `standard`, never any.
    if manifest.runtime.capability_tiers.is_empty() {
        manifest.runtime.capability_tiers = match &manifest.runtime.tier_subcommands {
            Some(levels) => pill_plugin::integration::CapabilityTier::ALL.into_iter().filter(|tier| levels.given(*tier).is_some()).collect(),
            None => vec![pill_plugin::integration::CapabilityTier::Standard],
        };
        if manifest.runtime.capability_tiers.is_empty() {
            return Err("runtime.tier_subcommands lists no level: say which levels it offers (runtime.capability_tiers)".into());
        }
    }
    Ok(Entry { id, manifest, raw: crate::integrations::RawManifest::new(text.to_owned()), package_dir: None })
}

/// The catalog as one surface sees it: the built-ins alone (none of the
/// owner's plugins kept, or none of them for this surface), or joined with
/// the owner's.
#[derive(Clone)]
pub enum Known {
    BuiltIn,
    Joined(Arc<Catalog>),
}

impl std::ops::Deref for Known {
    type Target = Catalog;

    fn deref(&self) -> &Catalog {
        match self {
            Known::BuiltIn => catalog(),
            Known::Joined(joined) => joined,
        }
    }
}

/// Who is told that a plugin's program is another kept plugin's
/// ([`CustomPlugins::program_taken`]), and so what of that other one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashTold {
    /// The owner, on his own screen: any of them, by name.
    Owner,
    /// A thread, as it checks a file or asks for it to be added: an approved
    /// one alone, by name. One in test is never said to be there.
    Thread,
    /// Whoever reads what became of an add a thread asked for, run as the
    /// owner on his yes or his direct word: any of them, for the add is
    /// refused, but none by name.
    ThreadsAdd,
}

impl ClashTold {
    /// Of an add run as the owner: a thread's (`by_thread`), or his own.
    pub fn of_add(by_thread: bool) -> ClashTold {
        if by_thread {
            ClashTold::ThreadsAdd
        } else {
            ClashTold::Owner
        }
    }
}

/// What the hub keeps of the owner's plugins, and the catalogs read from
/// them.
pub struct CustomPlugins {
    /// The file they are kept in; none: kept in memory alone (tests).
    path: Option<PathBuf>,
    inner: RwLock<Inner>,
    /// One change at a time, from reading what is kept to writing it.
    changing: std::sync::Mutex<()>,
    /// One owner's step at a time (`integration.plugin_add`, `.plugin_approve`,
    /// `.plugin_update`, `.plugin_remove`), across the record commands each sends: an approve
    /// and a remove never interleave to leave a connection behind.
    pub(crate) steps: tokio::sync::Mutex<()>,
    /// The file did not read as a whole when the hub started: it is moved
    /// aside, never written over, before the first write.
    corrupt: std::sync::Mutex<bool>,
    /// Told the id of each plugin added, changed or removed, once it is kept
    /// and after the change's turn is let go (the hub's: Views' leases on
    /// it let go, `ViewContracts::integration_changed`).
    on_change: std::sync::OnceLock<OnChange>,
}

/// What [`CustomPlugins::set_on_change`] is told: a plugin's id.
pub type OnChange = Arc<dyn Fn(&str) + Send + Sync>;

/// What is kept, and what is read from it.
#[derive(Clone, Default)]
struct Kept {
    /// The plugins that pass their checks, by id.
    stored: BTreeMap<String, StoredCustomPlugin>,
    /// Each one's entry, checked once.
    entries: BTreeMap<String, Entry>,
    /// What is kept that does not read or no longer passes its checks: kept
    /// as it was written, written back unchanged, used by nothing but the
    /// owner's list (to remove it).
    broken: Vec<Broken>,
}

impl Kept {
    /// [`CustomPlugins::program_taken`].
    fn program_taken(&self, manifest: &IntegrationManifest, told: ClashTold) -> Option<String> {
        use crate::integrations::{bin_collision, bin_collision_unnamed};
        let approved = |id: &str| self.stored.get(id).is_some_and(|plugin| plugin.state == CustomPluginState::Ok);
        match told {
            ClashTold::Owner => bin_collision(manifest, self.entries.values()),
            ClashTold::Thread => bin_collision(manifest, self.entries.iter().filter(|(id, _)| approved(id)).map(|(_, entry)| entry)),
            ClashTold::ThreadsAdd => bin_collision_unnamed(manifest, self.entries.values()),
        }
    }
}

/// One kept plugin that does not read or no longer passes its checks.
#[derive(Clone, Debug)]
struct Broken {
    /// As it was written.
    raw: Value,
    /// Its id, where it names one that is an id at all.
    id: Option<String>,
    /// Why it is not used.
    error: String,
}

impl Broken {
    fn of(raw: Value, error: String) -> Broken {
        let id = raw.get("id").and_then(Value::as_str).and_then(|id| pill_proto::integration_id_check(&id.to_lowercase()).ok());
        Broken { raw, id, error }
    }
}

#[derive(Default)]
struct Inner {
    kept: Kept,
    /// The built-ins and the approved ones: what agents see.
    approved: Option<Arc<Catalog>>,
    /// The built-ins and every one that passes: what the owner's setup sees.
    installed: Option<Arc<Catalog>>,
}

/// The file's shape: each plugin read on its own, so one that does not
/// read never takes the others with it.
#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    plugins: Vec<Value>,
}

/// An id as the store keys it.
fn key(id: &str) -> String {
    id.trim().to_lowercase()
}

impl CustomPlugins {
    fn with_path(path: Option<PathBuf>) -> CustomPlugins {
        CustomPlugins { path, inner: RwLock::new(Inner::default()), changing: std::sync::Mutex::new(()), steps: tokio::sync::Mutex::new(()), corrupt: std::sync::Mutex::new(false), on_change: std::sync::OnceLock::new() }
    }

    /// Tells `hook` the id of every plugin added, changed or removed from
    /// now on, once it is kept: set once (the hub's start); a second is
    /// refused (false).
    pub fn set_on_change(&self, hook: OnChange) -> bool {
        self.on_change.set(hook).is_ok()
    }

    /// The change hook told `id`, outside the change's turn.
    fn changed(&self, id: &str) {
        if let Some(hook) = self.on_change.get() {
            hook(id);
        }
    }

    /// None kept, and nowhere to keep any (tests).
    pub fn in_memory() -> CustomPlugins {
        CustomPlugins::with_path(None)
    }

    /// The plugins kept in `<data>/integrations/custom_plugins.json`, each
    /// read on its own and checked again against the built-ins: one that
    /// does not read or pass is kept as it is and said, used by nothing, and
    /// never the hub's start stopped. A file that does not read as a whole
    /// is moved aside before the hub first writes one.
    pub fn open(data: &Path) -> CustomPlugins {
        let path = data.join(crate::integrations::FOLDER).join(FILE);
        let plugins = CustomPlugins::with_path(Some(path.clone()));
        let file: File = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(file) => file,
                Err(err) => {
                    eprintln!("pill-hub: the owner's plugins ({}) do not read, none is used; the file is moved aside before the next is written: {err}", path.display());
                    *plugins.corrupt.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
                    return plugins;
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return plugins,
            Err(err) => {
                eprintln!("pill-hub: the owner's plugins ({}) cannot be read, none is used; the file is moved aside before the next is written: {err}", path.display());
                *plugins.corrupt.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
                return plugins;
            }
        };
        let mut kept = Kept::default();
        for raw in file.plugins {
            let plugin = match serde_json::from_value::<StoredCustomPlugin>(raw.clone()) {
                Ok(plugin) => plugin,
                Err(err) => {
                    let broken = Broken::of(raw, format!("it does not read: {err}"));
                    eprintln!("pill-hub: the owner's plugin {} is not used: {}", broken.id.as_deref().unwrap_or("(no id)"), broken.error);
                    kept.broken.push(broken);
                    continue;
                }
            };
            let checked = if kept.stored.contains_key(&key(&plugin.id)) { Err(format!("{} is kept twice: the first is used", plugin.id)) } else { plugin.entry(catalog()) };
            match checked {
                Ok(entry) => {
                    kept.entries.insert(key(&plugin.id), entry);
                    kept.stored.insert(key(&plugin.id), plugin);
                }
                Err(why) => {
                    eprintln!("pill-hub: the owner's plugin {} is not used: {why}", plugin.id);
                    kept.broken.push(Broken::of(raw, why));
                }
            }
        }
        plugins.publish(kept);
        plugins
    }

    fn kept(&self) -> Kept {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner).kept.clone()
    }

    /// Every plugin kept that passes its checks, by id.
    pub fn list(&self) -> Vec<StoredCustomPlugin> {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner).kept.stored.values().cloned().collect()
    }

    /// A plugin kept that passes its checks.
    pub fn get(&self, id: &str) -> Option<StoredCustomPlugin> {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner).kept.stored.get(&key(id)).cloned()
    }

    /// Whether anything is kept under `id`, passing or not; and why it is
    /// not used, where it is not.
    pub fn kept_as(&self, id: &str) -> Option<Result<StoredCustomPlugin, String>> {
        let inner = self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = key(id);
        if let Some(plugin) = inner.kept.stored.get(&id) {
            return Some(Ok(plugin.clone()));
        }
        inner.kept.broken.iter().find(|broken| broken.id.as_deref() == Some(id.as_str())).map(|broken| Err(broken.error.clone()))
    }

    /// The machine a kept plugin that is not used ([`Self::kept_as`] says
    /// why) is on, as it was written: none where that no longer reads as one.
    pub fn broken_node(&self, id: &str) -> Option<NodeId> {
        let inner = self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = key(id);
        let broken = inner.kept.broken.iter().find(|broken| broken.id.as_deref() == Some(id.as_str()))?;
        broken.raw.get("node").and_then(Value::as_str)?.parse().ok()
    }

    /// What agents see: the built-ins and the approved plugins alone. A
    /// plugin in test is never run, found, asked for or set a routine off.
    pub fn for_agents(&self) -> Known {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner).approved.clone().map_or(Known::BuiltIn, Known::Joined)
    }

    /// What the owner's own setup sees: the built-ins and every plugin
    /// kept that passes its checks, in test or approved.
    pub fn for_owner(&self) -> Known {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner).installed.clone().map_or(Known::BuiltIn, Known::Joined)
    }

    /// `integration.catalog`'s `plugins[]`, from each entry checked once:
    /// for the owner, every plugin kept (one that no longer passes as
    /// `state: "error"`, with why, so it can be removed); for anyone else,
    /// the approved ones alone, with no path on the owner's machine.
    pub fn rows(&self, owner: bool) -> Vec<Value> {
        let inner = self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let kept = &inner.kept;
        let mut rows: Vec<Value> = kept
            .stored
            .iter()
            .filter(|(_, plugin)| owner || plugin.state == CustomPluginState::Ok)
            .filter_map(|(id, plugin)| kept.entries.get(id).map(|entry| plugin_row(plugin, entry, owner)))
            .collect();
        if owner {
            let mut seen: Vec<&str> = kept.stored.keys().map(String::as_str).collect();
            for broken in &kept.broken {
                let Some(id) = broken.id.as_deref().filter(|id| !seen.contains(id)) else { continue };
                seen.push(id);
                rows.push(broken_row(broken, id));
            }
        }
        rows
    }

    /// Why `manifest`'s install may not link its program into Pill's
    /// installs beside the owner's kept plugins (one of them links or looks
    /// for that name there), if it may not; never itself
    /// ([`crate::integrations::bin_collision`]). Said as `told` may know
    /// it: to a thread of the approved ones alone, as [`Self::for_agents`]
    /// has it, and the add it asks for still refuses one in test, unnamed.
    pub fn program_taken(&self, manifest: &IntegrationManifest, told: ClashTold) -> Option<String> {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner).kept.program_taken(manifest, told)
    }

    /// Keeps a new plugin of the owner's own adding
    /// ([`Self::add_telling`]).
    pub fn add(&self, plugin: StoredCustomPlugin) -> Result<(), String> {
        self.add_telling(plugin, ClashTold::Owner)
    }

    /// Keeps a new plugin, checked again first; refused when one of that
    /// id is kept already, or when its program is another's, said as `told`
    /// may know it.
    pub fn add_telling(&self, plugin: StoredCustomPlugin, told: ClashTold) -> Result<(), String> {
        let id = {
            let _turn = self.changing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = plugin.new_entry(catalog())?;
            if let Some(svg) = &plugin.icon_svg {
                pill_proto::integrations_exec::plugin_icon_svg_check(svg).map_err(|why| format!("{}'s icon: {why}", entry.name()))?;
            }
            let mut kept = self.kept();
            let id = key(&plugin.id);
            if kept.stored.contains_key(&id) || kept.broken.iter().any(|broken| broken.id.as_deref() == Some(id.as_str())) {
                return Err(format!("{} is already added", entry.name()));
            }
            // Nor another of the owner's plugins' program (N1, #33296): the
            // second install would re-point the first's runs at its file.
            if let Some(why) = kept.program_taken(&entry.manifest, told) {
                return Err(why);
            }
            kept.entries.insert(id.clone(), entry);
            kept.stored.insert(id.clone(), plugin);
            self.keep(kept)?;
            id
        };
        self.changed(&id);
        Ok(())
    }

    /// Changes one kept plugin with `change` (its answer passed back), and
    /// keeps them all; none of that id: `None`.
    pub fn update<T>(&self, id: &str, change: impl FnOnce(&mut StoredCustomPlugin) -> T) -> Result<Option<(StoredCustomPlugin, T)>, String> {
        let (id, changed, said, before) = {
            let _turn = self.changing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut kept = self.kept();
            let id = key(id);
            let Some(plugin) = kept.stored.get_mut(&id) else { return Ok(None) };
            let before = plugin.clone();
            let said = change(plugin);
            let entry = plugin.entry(catalog())?;
            let changed = plugin.clone();
            kept.entries.insert(id.clone(), entry);
            self.keep(kept)?;
            (id, changed, said, before)
        };
        // Changed in nothing (an approved plugin approved again): no View's
        // lease on it goes for it.
        if changed != before {
            self.changed(&id);
        }
        Ok(Some((changed, said)))
    }

    /// Keeps `now` in place of `was`, the same approved plugin as it is kept,
    /// held to every check a new one is ([`CustomPlugins::add`]); refused,
    /// `was` still in force, where it no longer is what is kept.
    pub fn reload(&self, was: &StoredCustomPlugin, now: StoredCustomPlugin) -> Result<(), String> {
        let id = {
            let _turn = self.changing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = now.new_entry(catalog())?;
            if let Some(svg) = &now.icon_svg {
                pill_proto::integrations_exec::plugin_icon_svg_check(svg).map_err(|why| format!("{}'s icon: {why}", entry.name()))?;
            }
            let mut kept = self.kept();
            let id = key(&now.id);
            if was.id != now.id || was.state != CustomPluginState::Ok || kept.stored.get(&id) != Some(was) {
                return Err(format!("{} is no longer the plugin that was to be updated", entry.name()));
            }
            // Never itself ([`crate::integrations::bin_collision`]).
            if let Some(why) = crate::integrations::bin_collision(&entry.manifest, kept.entries.values()) {
                return Err(why);
            }
            kept.entries.insert(id.clone(), entry);
            kept.stored.insert(id.clone(), now);
            self.keep(kept)?;
            id
        };
        self.changed(&id);
        Ok(())
    }

    /// Forgets everything kept under `id`, passing or not: the plugin that
    /// passes, if one does.
    pub fn remove(&self, id: &str) -> Result<Option<StoredCustomPlugin>, String> {
        let (id, gone) = {
            let _turn = self.changing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut kept = self.kept();
            let id = key(id);
            let gone = kept.stored.remove(&id);
            kept.entries.remove(&id);
            let before = kept.broken.len();
            kept.broken.retain(|broken| broken.id.as_deref() != Some(id.as_str()));
            if gone.is_none() && kept.broken.len() == before {
                return Ok(None);
            }
            self.keep(kept)?;
            (id, gone)
        };
        self.changed(&id);
        Ok(gone)
    }

    /// Writes `kept` whole (what does not pass written back as it was),
    /// then uses it. A file that did not read is moved aside first, never
    /// written over.
    fn keep(&self, kept: Kept) -> Result<(), String> {
        if let Some(path) = &self.path {
            let mut corrupt = self.corrupt.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if *corrupt {
                let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis());
                let aside = path.with_file_name(format!("{FILE}.corrupt.{at}"));
                match std::fs::rename(path, &aside) {
                    Ok(()) => eprintln!("pill-hub: the owner's plugins that did not read are kept aside at {}", aside.display()),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => return Err(format!("the owner's plugins that did not read could not be moved aside, so nothing is written over them: {err}")),
                }
                *corrupt = false;
            }
            let mut plugins = Vec::new();
            for plugin in kept.stored.values() {
                plugins.push(serde_json::to_value(plugin).map_err(|err| err.to_string())?);
            }
            plugins.extend(kept.broken.iter().map(|broken| broken.raw.clone()));
            let bytes = serde_json::to_vec_pretty(&File { version: VERSION, plugins }).map_err(|err| err.to_string())?;
            write_private(path, &bytes).map_err(|err| format!("the owner's plugins could not be kept: {err}"))?;
        }
        self.publish(kept);
        Ok(())
    }

    /// Uses `kept`: the catalogs each surface reads, made again from each
    /// plugin's entry checked once.
    fn publish(&self, kept: Kept) {
        let mut approved = Vec::new();
        let mut installed = Vec::new();
        for (id, plugin) in &kept.stored {
            let Some(entry) = kept.entries.get(id) else { continue };
            if plugin.state == CustomPluginState::Ok {
                approved.push(entry.clone());
            }
            installed.push(entry.clone());
        }
        let joined = |entries: Vec<Entry>| (!entries.is_empty()).then(|| Arc::new(catalog().joined(entries)));
        let (approved, installed) = (joined(approved), joined(installed));
        let mut inner = self.inner.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.approved = approved;
        inner.installed = installed;
        inner.kept = kept;
    }
}

/// Writes `bytes` to `path` whole: to a file beside it (`0600` on Unix),
/// synced, then moved into place, so a crash leaves the old file or the new
/// one, never half of either.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    static FRESH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = FRESH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let fresh = dir.join(format!(".{FILE}.{}.{n}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = (|| {
        let mut file = options.open(&fresh)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&fresh, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    written
}

/// The most a plugin may do of the levels it offers; none where it offers
/// none.
fn most_offered(entry: &Entry) -> Option<CapabilityTier> {
    entry.offered_tiers().into_iter().max()
}

/// The host of each of a hosted server's addresses, as the hub calls it: in
/// small letters, its port where it is not 443's, each once, in order. One a
/// setup field is part of, or that names no plain host, as it is written.
fn hosts_of(run: &PluginExecution) -> Vec<String> {
    let servers: Vec<&String> = if run.remote_mcp_servers.is_empty() { run.remote_mcp_url.iter().collect() } else { run.remote_mcp_servers.iter().collect() };
    let mut hosts: Vec<String> = Vec::new();
    for url in servers {
        let written = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or_default();
        let called = url.parse::<hyper::Uri>().ok().and_then(|uri| uri.authority().filter(|authority| !authority.as_str().contains('@')).map(|authority| match authority.port_u16().filter(|port| *port != 443) {
            Some(port) => format!("{}:{port}", authority.host().to_ascii_lowercase()),
            None => authority.host().to_ascii_lowercase(),
        }));
        let host = called.unwrap_or_else(|| written.to_owned());
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

/// What a member's ask to add or approve a plugin says of it, as the hub
/// read it: its name, where its file is, the level the owner's list says of
/// it ([`plugin_row`]), its hosts, and what it runs, with whether it reaches
/// no network (`PluginExecution.offline`).
pub fn ask_preview(entry: &Entry, node: NodeId, file: String, manifest_sha256: String) -> PluginAskPreview {
    let execution = execution_of(&entry.manifest);
    PluginAskPreview {
        name: entry.manifest.name.clone(),
        id: entry.id.clone(),
        node,
        file,
        manifest_sha256,
        level: most_offered(entry),
        hosts: hosts_of(&execution),
        execution,
    }
}

/// One plugin as `integration.catalog`'s `plugins[]` gives it, as Settings
/// reads it (`PluginRow`): its words from its kept manifest, where it is,
/// how it stands, and the levels it offers.
pub fn plugin_row(plugin: &StoredCustomPlugin, entry: &Entry, owner: bool) -> Value {
    let manifest = &entry.manifest;
    let raw = &entry.raw.read();
    let levels: Vec<&'static str> = entry.offered_tiers().iter().map(|tier| tier.as_str()).collect();
    let most = most_offered(entry);
    let mut row = json!({
        "id": plugin.id,
        "name": manifest.name,
        "line": entry.summary(),
        "cat": raw.get("category").cloned().unwrap_or(Value::Null),
        "group": raw.get("subcategory").cloned().unwrap_or(Value::Null),
        "aliases": raw.get("aliases").cloned().unwrap_or_else(|| json!([])),
        "type": plugin_kind(manifest),
        "program": manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()),
        "file": plugin.file,
        "node": plugin.node,
        "state": plugin.state.as_str(),
        "from": plugin.from,
        "levels": levels,
    });
    if let Some(by) = &plugin.written_by {
        row["written_by"] = json!(by);
    }
    // Its icon, for everyone who sees it (threads show it beside its
    // actions): only one that still passes the hub's check.
    if let Some(svg) = plugin.icon_svg.as_deref().filter(|svg| pill_proto::integrations_exec::plugin_icon_svg_check(svg).is_ok()) {
        row["icon_svg"] = json!(svg);
    }
    if let Some(most) = most {
        row["level"] = json!(most.as_str());
    }
    // Where the file is on the owner's machine, and what it runs, are the
    // owner's alone: read on the plugin's page before it is approved.
    if owner {
        row["manifest_sha256"] = json!(plugin.manifest_sha256);
        row["execution"] = serde_json::to_value(execution_of(manifest)).unwrap_or(Value::Null);
    } else if let Some(fields) = row.as_object_mut() {
        fields.remove("file");
    }
    row
}

/// A kept plugin that does not read or no longer passes its checks, as the
/// owner's list gives it: `state: "error"` and why, so it can be removed.
fn broken_row(broken: &Broken, id: &str) -> Value {
    let said = |field: &str| broken.raw.get(field).and_then(Value::as_str).map(str::to_owned);
    let manifest = broken.raw.get("manifest_json").and_then(Value::as_str).and_then(|text| serde_json::from_str::<Value>(text).ok());
    let name = manifest.as_ref().and_then(|manifest| manifest.get("name").and_then(Value::as_str).map(str::to_owned));
    // Its kind as its kept text says it, where that still reads: an MCP
    // server is never listed as a command-line tool.
    let mode = manifest.as_ref().and_then(|manifest| manifest.pointer("/runtime/mode").and_then(Value::as_str).map(str::to_owned));
    let kind = if matches!(mode.as_deref(), Some("stdio_mcp" | "remote_mcp")) { "mcp" } else { "cli" };
    let mut row = json!({
        "id": id,
        "name": name.unwrap_or_else(|| id.to_owned()),
        "line": "",
        "aliases": [],
        "type": kind,
        "state": "error",
        "error": broken.error,
        "from": said("from").unwrap_or_else(|| "file".to_owned()),
        "levels": [],
    });
    for field in ["node", "file"] {
        if let Some(value) = said(field) {
            row[field] = json!(value);
        }
    }
    row
}

/// Why a custom-tier connection with no plugin kept under its id is listed
/// ([`orphan_row`]).
pub const ORPHAN_SAYS: &str = "no plugin of this id is kept by the hub, only its connection (a plugins file lost or unreadable leaves one): remove it, then add the plugin again";

/// A custom-tier connection the record keeps whose plugin the hub does not
/// (its whole file lost or unreadable), as the owner's list gives it:
/// `state: "error"`, so its connection, profiles and access can be removed.
pub fn orphan_row(id: &str, node: Option<&NodeId>) -> Value {
    let mut row = json!({
        "id": id,
        "name": id,
        "line": "",
        "aliases": [],
        "type": "cli",
        "state": "error",
        "error": ORPHAN_SAYS,
        "from": "file",
        "levels": [],
    });
    if let Some(node) = node {
        row["node"] = json!(node);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_plugin::integration::ProfileIsolationStrategy;

    fn node() -> NodeId {
        "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap()
    }

    /// A custom plugin's manifest that passes every check: the template
    /// pill ships for one (`plugins/template-integration`), under `id`.
    pub(crate) fn manifest(id: &str) -> Value {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        manifest["id"] = json!(id);
        manifest["name"] = json!("Weatherdesk");
        manifest["subcategory"] = json!("code");
        manifest["summary"] = json!("Forecasts from the weather desk");
        manifest["agent_hints"]["summary_line"] = json!("Weatherdesk: today's forecast and this week's.");
        manifest
    }

    /// A stdio MCP server of the owner's: Perplexity's manifest, made a
    /// custom one under `id`, its program a name of its own (never the
    /// built-in's `perplexity-mcp` in Pill's installs, N1).
    pub(crate) fn mcp_manifest(id: &str) -> Value {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        manifest["id"] = json!(id);
        manifest["binary_name"] = json!("askdesk-mcp");
        manifest["runtime"]["command"] = json!("askdesk-mcp");
        manifest["tier"] = json!("custom");
        manifest["publisher"] = json!("Example");
        manifest.as_object_mut().unwrap().remove("built_in");
        manifest
    }

    fn stored(id: &str, text: &str) -> StoredCustomPlugin {
        StoredCustomPlugin {
            id: id.into(),
            node: node(),
            file: "/home/sam/weatherdesk/pill-plugin.json".into(),
            state: CustomPluginState::Test,
            from: "file".into(),
            written_by: None,
            manifest_sha256: sha256_of(text),
            manifest_json: text.into(),
            icon_svg: None,
            added_at: 1,
            approved_at: None,
        }
    }

    #[test]
    fn a_plugin_of_the_owners_passes_its_checks_and_a_built_ins_never_does() {
        let built_ins = Catalog::default();
        let good = manifest("com.example.weatherdesk");
        let entry = custom_entry(&good.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(entry.id, "com.example.weatherdesk");
        assert_eq!(entry.offered_tiers(), vec![CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin]);
        let mut unlevelled = good.clone();
        unlevelled["runtime"].as_object_mut().unwrap().remove("capability_tiers");
        let held = custom_entry(&unlevelled.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(held.offered_tiers(), vec![CapabilityTier::Standard], "no level said: standard, never any");
        assert_eq!(plugin_kind(&entry.manifest), "cli");

        let mcp = custom_entry(&mcp_manifest("com.example.askdesk").to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(plugin_kind(&mcp.manifest), "mcp");

        let refused = |m: &Value| custom_entry(&m.to_string(), &built_ins).unwrap_err();
        assert!(refused(&manifest("dev.pill.github")).contains("pill's own") || refused(&manifest("dev.pill.github")).contains("built"));
        // `#27644` P2-1: pill's bare namespace too.
        for id in ["dev.pill", "dev.pill.github"] {
            let why = refused(&manifest(id));
            assert!(why.contains(&pill_proto::integrations_exec::reserved_id_refused()), "{id}: {why}");
        }
        let mut built_in = good.clone();
        built_in["built_in"] = json!(true);
        assert!(refused(&built_in).contains("built in"), "{}", refused(&built_in));
        let mut badge = good.clone();
        badge["tier"] = json!("open_source_cli");
        assert!(!refused(&badge).is_empty());
        let mut scripts = good.clone();
        scripts["install"] = json!({ "strategy": "npm", "package_spec": "weatherdesk", "version": "1.0.0", "allow_scripts": true, "no_auto_update": true });
        assert!(refused(&scripts).contains("allow_scripts"), "{}", refused(&scripts));
        // Nor is one given a browser's sandbox, the whole public web in it,
        // kept or new, whoever it says it is.
        for (tier, built_in) in [("custom", false), ("open_source_cli", false), ("open_source_cli", true)] {
            let mut browser = good.clone();
            browser["runtime"]["remote_browser"] = json!(true);
            browser["tier"] = json!(tier);
            browser["built_in"] = json!(built_in);
            for leniency in [Leniency::New, Leniency::Kept] {
                let why = custom_entry_as(&browser.to_string(), &built_ins, leniency).unwrap_err();
                assert!(why.contains("runtime.remote_browser is only for audited built-in packages Pill ships"), "{tier} {built_in}: {why}");
            }
        }
        // Nor is a pinned config file, whose text approving it never shows.
        let mut pinned = good.clone();
        pinned["profiles"] = json!({ "multi_profile": false, "isolation": "xdg_env", "pinned_config_file": { "flag": "--config", "extension": "toml", "content": "x = 1" } });
        for leniency in [Leniency::New, Leniency::Kept] {
            let why = custom_entry_as(&pinned.to_string(), &built_ins, leniency).unwrap_err();
            assert!(why.contains(pill_plugin::integration::PINNED_CONFIG_FILE_BUILT_IN_ONLY), "{why}");
        }
        // A release's own caps are an audited built-in's alone: a plugin of
        // the owner's keeps a machine's defaults, however modest its ask.
        for (field, bytes) in [("max_download_bytes", 768u64 * 1024 * 1024), ("max_unpacked_bytes", 2048 * 1024 * 1024)] {
            let mut caps = good.clone();
            caps["install"] = json!({
                "strategy": "github_release", "version": "1.0.0", "no_auto_update": true,
                "download_urls": { "linux_x86_64": "https://github.com/example/weatherdesk/releases/download/v1.0.0/weatherdesk-linux.tar.gz" },
                "sha256": { "linux_x86_64": "a".repeat(64) },
                field: bytes,
            });
            assert!(refused(&caps).contains(pill_plugin::installer::RELEASE_CAPS_BUILT_IN_ONLY), "{field}: {}", refused(&caps));
        }
        // A field that does not read is named, with what may stand there.
        let mut why_none = mcp_manifest("com.example.askdesk");
        why_none["triggers_policy"] = json!("none");
        why_none["triggers_none_reason"] = json!("It is a local tool");
        let said = refused(&why_none);
        assert!(said.starts_with("the plugin's file does not read: integration manifest: triggers_none_reason: unknown variant `It is a local tool`, expected one of `stateless_local_tool`, "), "{said}");
        let mut nested = good.clone();
        nested["runtime"]["mode"] = json!("later");
        assert!(refused(&nested).contains("integration manifest: runtime.mode: unknown variant `later`"), "{}", refused(&nested));
        let mut deep = mcp_manifest("com.example.askdesk");
        deep["auth"] = json!({ "flow": "api_key_guided", "secrets": [{ "name": "api_key", "env": "ASKDESK_API_KEY", "label": 5 }] });
        assert!(refused(&deep).contains("integration manifest: auth.secrets[0].label: invalid type: integer `5`, expected a string"), "{}", refused(&deep));
        // By its name as the file has it, whatever characters are in it.
        let mut schema = good.clone();
        schema["$schema"] = json!(5);
        assert!(refused(&schema).contains("integration manifest: $schema: invalid type: integer `5`, expected a string"), "{}", refused(&schema));
        let mut adapter = good.clone();
        adapter["adapters"] = json!({ "work.items@1": 5 });
        assert!(refused(&adapter).contains("integration manifest: adapters.work.items@1: invalid type: integer `5`, expected "), "{}", refused(&adapter));
        // Every rule broken, each on a line of its own; one line of a plugin kept already.
        let mut rules = good.clone();
        rules["publisher"] = json!(" ");
        rules["summary"] = json!(" ");
        rules["binary_name"] = json!("bash");
        let said = refused(&rules);
        let lines: Vec<&str> = said.strip_prefix("the plugin does not pass its checks: ").unwrap_or_else(|| panic!("{said}")).split('\n').collect();
        assert!(lines.len() >= 3 && lines.iter().all(|line| !line.trim().is_empty()) && lines.contains(&"publisher is empty"), "{said}");
        let kept = custom_entry_as(&rules.to_string(), &built_ins, Leniency::Kept).unwrap_err();
        assert!(!kept.contains('\n') && kept.contains("publisher is empty; "), "{kept}");
        // A value's own line break never makes a line of its own.
        assert_eq!(rules_refused(&["a\nb".into(), "c; d".into()], Leniency::New), "the plugin does not pass its checks: a b\nc; d");
        // One refused before its fields are read keeps its own reason.
        let mut webhook = why_none.clone();
        webhook["webhook_url"] = json!("https://example.com/in");
        assert!(refused(&webhook).contains("names a webhook"), "{}", refused(&webhook));
        let mut shell = good.clone();
        shell["binary_name"] = json!("bash");
        assert!(!refused(&shell).is_empty());
        assert!(custom_entry("[]", &built_ins).unwrap_err().contains("not a JSON object"));
        assert!(custom_entry(&" ".repeat(MAX_PLUGIN_MANIFEST_BYTES as usize + 1), &built_ins).unwrap_err().contains("bigger than"));

        // A built-in's id, by its catalog id or its manifest's.
        let built_ins = Catalog::of([Entry { id: "com.example.weatherdesk".into(), manifest: entry.manifest.clone(), raw: good.clone().into(), package_dir: None }]);
        assert!(custom_entry(&good.to_string(), &built_ins).unwrap_err().contains("built-in integration's id"));
    }

    /// A hosted MCP server of the owner's: Notion's manifest, made a
    /// custom one under `id`.
    pub(crate) fn remote_manifest(id: &str) -> Value {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/notion/pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        manifest["id"] = json!(id);
        manifest["tier"] = json!("custom");
        manifest["publisher"] = json!("Example");
        manifest.as_object_mut().unwrap().remove("built_in");
        manifest
    }

    /// A plugin of the owner's own names one hosted server, never a bundle
    /// behind one sign-in (`runtime.remote_mcp_servers`): its approval does
    /// not list every host that sign-in would be sent to (Step 3 P1-2).
    #[test]
    fn a_plugin_of_the_owners_never_names_a_bundle_of_hosted_servers() {
        let built_ins = Catalog::default();
        let one = remote_manifest("com.example.notes");
        let entry = custom_entry(&one.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(plugin_kind(&entry.manifest), "mcp");
        let mut bundle = one.clone();
        bundle["runtime"].as_object_mut().unwrap().remove("remote_mcp_url");
        bundle["runtime"]["remote_mcp_servers"] = json!([
            { "id": "notes", "url": "https://mcp.notion.com/mcp" },
            { "id": "mail", "url": "https://mail.example.org/mcp" }
        ]);
        bundle["permissions"]["network"] = json!(["mcp.notion.com", "mail.example.org"]);
        let refused = custom_entry(&bundle.to_string(), &built_ins).unwrap_err();
        assert!(refused.contains(pill_plugin::integration::REMOTE_MCP_SERVERS_REFUSED), "{refused}");
    }

    /// A hosted plugin of the owner's own may name fixed headers
    /// (`runtime.remote_mcp_headers`): checked, added and kept over a
    /// restart, each in `execution.remote_mcp_headers` of the row the hub
    /// answers the owner, and in nobody else's.
    #[test]
    fn a_plugin_of_the_owners_says_its_fixed_headers_to_the_owner_alone() {
        const ID: &str = "com.example.notes";
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-headers-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let mut manifest = remote_manifest(ID);
        let headers = json!({ "x-vendor-mode": "split", "x-vendor-tenant": "acme" });
        manifest["runtime"]["remote_mcp_headers"] = headers.clone();
        let text = manifest.to_string();
        // What the hub's `integration.plugin_check` answers, before
        // anything is kept.
        let entry = custom_entry(&text, &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(serde_json::to_value(execution_of(&entry.manifest)).unwrap()["remote_mcp_headers"], headers);
        let plugins = CustomPlugins::open(&dir);
        plugins.add(stored(ID, &text)).unwrap();
        for plugins in [plugins, CustomPlugins::open(&dir)] {
            let kept = plugins.get(ID).expect("kept");
            assert_eq!((kept.state, kept.manifest_sha256.as_str()), (CustomPluginState::Test, sha256_of(&text).as_str()));
            let known = plugins.for_owner();
            let entry = known.get(ID).expect("the owner's");
            assert_eq!(plugin_row(&kept, entry, true)["execution"]["remote_mcp_headers"], headers);
            let others = plugin_row(&kept, entry, false);
            assert!(others.get("execution").is_none() && !others.to_string().contains("x-vendor"), "{others}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Held to every check a built-in's are: one it may not name, an odd
    /// value, or any on a program is refused as it is checked and as it is
    /// added, nothing kept.
    #[test]
    fn a_plugin_of_the_owners_with_fixed_headers_it_may_not_name_is_never_kept() {
        const ID: &str = "com.example.notes";
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-headers-refused-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let plugins = CustomPlugins::open(&dir);
        let hosted = |headers: Value| {
            let mut manifest = remote_manifest(ID);
            manifest["runtime"]["remote_mcp_headers"] = headers;
            manifest
        };
        let mut program = manifest(ID);
        program["runtime"]["remote_mcp_headers"] = json!({ "x-vendor-mode": "split" });
        for (manifest, words) in [
            (hosted(json!({ "authorization": "Bearer x" })), "may not name"),
            (hosted(json!({ "x-goog-api-key": "x" })), "may not name"),
            (hosted(json!({ "mcp-session-id": "x" })), "may not name"),
            (hosted(json!({ "x-vendor-mode": "split", "cookie": "sid=1" })), "may not name"),
            (hosted(json!({ "X-Vendor-Mode": "split" })), "lowercase letter"),
            (hosted(json!({ "x-vendor-mode": "{placeholder}" })), "never a placeholder"),
            (hosted(json!({ "x-vendor-mode": "split\r\nx-b: 2" })), "printable ASCII"),
            (hosted(json!({ "x-vendor-mode": "s\u{202e}plit" })), "printable ASCII"),
            (program, "only for runtime.mode remote_mcp"),
        ] {
            let text = manifest.to_string();
            let refused = custom_entry(&text, &Catalog::default()).unwrap_err();
            assert!(refused.contains("runtime.remote_mcp_headers") && refused.contains(words), "{words}: {refused}");
            let refused = plugins.add(stored(ID, &text)).unwrap_err();
            assert!(refused.contains("runtime.remote_mcp_headers") && refused.contains(words), "{words}: {refused}");
            assert!(plugins.kept_as(ID).is_none() && plugins.for_owner().get(ID).is_none(), "{words}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MABXYEQEFM9C7ABS5ZA7N9M2 (Review 1 P2-1): a plugin kept
    /// before safety notes had to be one line still loads at the next
    /// start (never let go as broken for it), its notes made one line
    /// each, its kept text and hash as they were; a new plugin with such a
    /// note is refused, added or checked.
    #[test]
    fn a_kept_plugins_multi_line_safety_note_is_made_one_line_and_a_new_ones_is_refused() {
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-notes-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let plugins = CustomPlugins::open(&dir);
        plugins.add(stored("com.example.weatherdesk", &manifest("com.example.weatherdesk").to_string())).unwrap();
        plugins.update("com.example.weatherdesk", |p| p.state = CustomPluginState::Ok).unwrap().unwrap();

        // Kept as an earlier hub kept it: a note of two lines, a tab, a
        // blank one; its hash of that very text.
        let mut old = manifest("com.example.weatherdesk");
        old["agent_hints"]["safety_notes"] = json!(["Ask before\nposting.", "Never\tdelete forecasts.", " \n "]);
        let text = old.to_string();
        let path = dir.join("integrations").join(FILE);
        let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        kept["plugins"][0]["manifest_json"] = json!(text);
        kept["plugins"][0]["manifest_sha256"] = json!(sha256_of(&text));
        std::fs::write(&path, kept.to_string()).unwrap();

        let again = CustomPlugins::open(&dir);
        assert!(matches!(again.kept_as("com.example.weatherdesk"), Some(Ok(_))), "not broken: {:?}", again.kept_as("com.example.weatherdesk"));
        let known = again.for_agents();
        let entry = known.get("com.example.weatherdesk").expect("still the agents'");
        assert_eq!(entry.manifest.agent_hints.safety_notes, ["Ask before posting.", "Never delete forecasts."]);
        assert_eq!(again.get("com.example.weatherdesk").unwrap().manifest_json, text, "its kept text untouched");

        // New: refused, whether checked or added.
        let refused = custom_entry(&text, &Catalog::default()).unwrap_err();
        assert!(refused.contains("safety_notes entries are one line each"), "{refused}");
        let mut new = old.clone();
        new["id"] = json!("com.example.otherdesk");
        let refused = again.add(stored("com.example.otherdesk", &new.to_string())).unwrap_err();
        assert!(refused.contains("safety_notes entries are one line each"), "{refused}");
        assert!(again.kept_as("com.example.otherdesk").is_none(), "nothing kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MAV019NZ1PY8E7QM2RJD89J6 (Review 1 P2-1): a plugin kept before
    /// its one-line texts had to hold no invisible character still loads at
    /// the next start, those characters taken out (never made a space, which
    /// would change a command), its kept text and hash as they were; a new
    /// plugin with one is refused, added or checked.
    #[test]
    fn a_kept_plugins_invisible_characters_are_taken_out_and_a_new_ones_are_refused() {
        const ID: &str = "com.example.weatherdesk";
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-marks-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let plugins = CustomPlugins::open(&dir);
        plugins.add(stored(ID, &manifest(ID).to_string())).unwrap();
        plugins.update(ID, |p| p.state = CustomPluginState::Ok).unwrap().unwrap();
        let path = dir.join("integrations").join(FILE);
        // The hub started again on `text`, kept as an earlier hub kept it.
        let restarted = |text: &str| {
            let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            kept["plugins"][0]["manifest_json"] = json!(text);
            kept["plugins"][0]["manifest_sha256"] = json!(sha256_of(text));
            let kept = kept.to_string();
            std::fs::write(&path, &kept).unwrap();
            let again = CustomPlugins::open(&dir);
            assert!(matches!(again.kept_as(ID), Some(Ok(_))), "not broken: {:?}", again.kept_as(ID));
            let same = again.get(ID).unwrap();
            assert_eq!((same.manifest_json.as_str(), same.manifest_sha256), (text, sha256_of(text)), "its kept text and hash untouched");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), kept, "nor the file");
            again
        };

        let mut old = manifest(ID);
        old["setup_label"] = json!("Token\u{200b} guide");
        old["auth"] = json!({ "providers": [
            { "id": "token", "name": "Access token", "flow": "api_key_guided", "test_args": ["auth", "status"],
              "secrets": [{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }],
              "instead": { "id": "com.example.other", "says": "Does \u{2066}more\u{2069}." } },
            { "id": "key", "name": "Key", "flow": "api_key_guided", "test_args": ["auth", "status"],
              "secrets": [{ "name": "key", "env": "EXAMPLE_KEY", "label": "Key" }] }
        ] });
        old["agent_hints"]["agent_managed_node"] = json!({
            "supported": true,
            // The second is the first but for what cannot be seen; the third is nothing else.
            "provisioning_steps": ["example server create --name <label>", "example server\u{200b} create --name <label>", "\u{200b}", "Attach it. \u{200d}"],
            "ssh_key_setup": "\u{2060}",
            "firewall_guidance": "SSH \u{202e}only.",
            "session_guidance": "\u{0645}\u{06cc}\u{200c}\u{0634}\u{0648}\u{062f}",
            "teardown_command": "example server de\u{00ad}lete <label>"
        });
        let text = old.to_string();
        let again = restarted(&text);
        let known = again.for_agents();
        let read = &known.get(ID).expect("still the agents'").manifest;
        assert_eq!(read.setup_label.as_deref(), Some("Token guide"));
        assert_eq!(read.auth.providers[0].instead.as_ref().map(|instead| instead.says.as_str()), Some("Does more."));
        assert_eq!(
            serde_json::to_value(read.agent_hints.agent_managed_node.as_ref().unwrap()).unwrap(),
            json!({
                "supported": true,
                "transports": ["ssh_tunnel", "outbound_join"],
                "provisioning_steps": ["example server create --name <label>", "Attach it."],
                "firewall_guidance": "SSH only.",
                "session_guidance": "\u{0645}\u{06cc}\u{0634}\u{0648}\u{062f}",
                "teardown_command": "example server delete <label>"
            })
        );

        // New: each refused for it, whether checked or added.
        let refused = custom_entry(&text, &Catalog::default()).unwrap_err();
        for field in ["setup_label", "auth.providers[token].instead.says", "provisioning_steps entry", "firewall_guidance", "session_guidance", "teardown_command"] {
            assert!(refused.contains(&format!("{field} has an invisible character")), "{field}: {refused}");
        }
        let mut new = old.clone();
        new["id"] = json!("com.example.otherdesk");
        let refused = again.add(stored("com.example.otherdesk", &new.to_string())).unwrap_err();
        assert!(refused.contains("teardown_command has an invisible character"), "{refused}");
        assert!(again.kept_as("com.example.otherdesk").is_none(), "nothing kept");

        // No step left to see: no hint, and the plugin is there all the same.
        old["agent_hints"]["agent_managed_node"] = json!({ "supported": true, "provisioning_steps": ["\u{200b}"], "teardown_command": "example server delete <label>" });
        let known = restarted(&old.to_string()).for_agents();
        assert!(known.get(ID).expect("still the agents'").manifest.agent_hints.agent_managed_node.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MB2B73YPF1NEYPVBZNY8P3MV (Review 1 M1): a plugin kept before its
    /// `runtime.non_path_positionals` might repeat nothing still loads at the
    /// next start, its calls read by its rules as written; a new plugin with
    /// such rules is refused, and so is a kept one's malformed rule.
    #[test]
    fn a_kept_plugins_repeated_positional_rules_still_load_and_a_new_ones_are_refused() {
        const ID: &str = "com.example.weatherdesk";
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-positionals-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let plugins = CustomPlugins::open(&dir);
        plugins.add(stored(ID, &manifest(ID).to_string())).unwrap();
        plugins.update(ID, |p| p.state = CustomPluginState::Ok).unwrap().unwrap();

        // Kept as an earlier hub kept it: a value flag twice, the same words
        // twice, and one rule the start of two others, before and after it.
        let mut old = manifest(ID);
        let rules = json!([
            { "subcommand": ["search", "code"], "allow_leading_slash": true, "value_flags": ["--owner", "-L", "--owner"] },
            { "subcommand": ["search"], "value_flags": ["--limit"] },
            { "subcommand": ["search", "issues"], "value_flags": ["--label", "--limit"] },
            { "subcommand": ["find"], "value_flags": ["--in"] },
            { "subcommand": ["find"], "allow_leading_slash": true, "value_flags": ["--in", "--by"] }
        ]);
        old["runtime"]["non_path_positionals"] = rules.clone();
        let text = old.to_string();
        let path = dir.join("integrations").join(FILE);
        let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        kept["plugins"][0]["manifest_json"] = json!(text);
        kept["plugins"][0]["manifest_sha256"] = json!(sha256_of(&text));
        std::fs::write(&path, kept.to_string()).unwrap();

        let again = CustomPlugins::open(&dir);
        assert!(matches!(again.kept_as(ID), Some(Ok(_))), "not broken: {:?}", again.kept_as(ID));
        assert_eq!(again.get(ID).unwrap().manifest_json, text, "its kept text untouched");
        let known = again.for_agents();
        let runtime = &known.get(ID).expect("still the agents'").manifest.runtime;
        assert_eq!(serde_json::to_value(&runtime.non_path_positionals).unwrap(), rules, "as written");
        let carried: Vec<_> = runtime.non_path_positionals.iter().map(NonPathPositional::rule).collect();
        let refused = |line: &str| {
            let argv: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            pill_proto::integrations_exec::proxied_escaping_word_with(&argv, Default::default(), &[], &carried).cloned()
        };
        for passes in ["search code --owner o --limit 3 /x", "search issues --label l a=/x", "search prs --limit 3 a=/x", "find --in a --by b /x"] {
            assert_eq!(refused(passes), None, "{passes}");
        }
        // No rule lends another subcommand its leading `/` or its flags.
        for (line, word) in [("search issues /x", "/x"), ("search prs /x", "/x"), ("search prs --owner o a=/x", "a=/x"), ("search code --owner /x", "/x")] {
            assert_eq!(refused(line).as_deref(), Some(word), "{line}");
        }

        // New: refused for each, whether checked or added.
        let said = custom_entry(&text, &Catalog::default()).unwrap_err();
        for why in ["non_path_positionals[0].value_flags lists an entry twice", "non_path_positionals[1].subcommand \"search\" overlaps", "non_path_positionals[4].subcommand \"find\" overlaps"] {
            assert!(said.contains(why), "{why}: {said}");
        }
        let mut new = old.clone();
        new["id"] = json!("com.example.otherdesk");
        let said = again.add(stored("com.example.otherdesk", &new.to_string())).unwrap_err();
        assert!(said.contains("overlaps"), "{said}");
        assert!(again.kept_as("com.example.otherdesk").is_none(), "nothing kept");

        // Kept or not, a malformed rule is refused, merged into another or not.
        for (bad, why) in [
            (json!([{ "subcommand": ["search"] }, { "subcommand": [] }]), "subcommand is empty"),
            (json!([{ "subcommand": ["search"] }, { "subcommand": ["search", "-x"] }]), "is not one subcommand word"),
            (json!([{ "subcommand": ["search", "code"] }, { "subcommand": ["search"], "value_flags": ["-qx"] }]), "is not one flag"),
        ] {
            old["runtime"]["non_path_positionals"] = bad;
            let said = stored(ID, &old.to_string()).entry(&Catalog::default()).unwrap_err();
            assert!(said.contains(why), "{why}: {said}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plugins_are_kept_privately_read_back_checked_and_only_approved_ones_are_the_agents() {
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let text = manifest("com.example.weatherdesk").to_string();
        let plugins = CustomPlugins::open(&dir);
        assert!(plugins.list().is_empty());
        assert!(plugins.for_agents().get("com.example.weatherdesk").is_none());

        plugins.add(stored("com.example.weatherdesk", &text)).unwrap();
        assert!(plugins.add(stored("com.example.weatherdesk", &text)).unwrap_err().contains("already added"));
        assert!(plugins.for_owner().get("com.example.weatherdesk").is_some(), "the owner's setup sees it in test");
        assert!(plugins.for_agents().get("com.example.weatherdesk").is_none(), "agents never do");
        let path = dir.join("integrations").join(FILE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let (approved, ()) = plugins.update("com.example.weatherdesk", |p| {
            p.state = CustomPluginState::Ok;
            p.approved_at = Some(2);
        })
        .unwrap()
        .unwrap();
        assert_eq!(approved.state, CustomPluginState::Ok);
        assert!(plugins.for_agents().get("com.example.weatherdesk").is_some());

        // Read back as kept, by a hub started again.
        let again = CustomPlugins::open(&dir);
        assert_eq!(again.list(), plugins.list());
        assert!(again.for_agents().get("com.example.weatherdesk").is_some());

        // A kept snapshot changed behind the hub's back no longer matches
        // its hash: left out, and the hub starts.
        let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        kept["plugins"][0]["manifest_json"] = json!(text.replace("Weatherdesk", "Weatherdesk Admin"));
        std::fs::write(&path, kept.to_string()).unwrap();
        let tampered = CustomPlugins::open(&dir);
        assert!(tampered.list().is_empty() && tampered.for_agents().get("com.example.weatherdesk").is_none() && tampered.for_owner().get("com.example.weatherdesk").is_none());
        // Shown to the owner as an error, so it can be removed.
        let rows = tampered.rows(true);
        assert_eq!((rows.len(), rows[0]["state"].as_str()), (1, Some("error")), "{rows:?}");
        assert!(rows[0]["error"].as_str().unwrap().contains("hash"));
        assert!(tampered.rows(false).is_empty());
        assert!(matches!(tampered.kept_as("COM.example.weatherdesk "), Some(Err(_))));
        // Its machine is still told, while that reads as one.
        assert_eq!(tampered.broken_node("COM.example.weatherdesk ").as_ref(), Some(&plugins.list()[0].node));
        assert_eq!((tampered.broken_node("com.example.missing"), plugins.broken_node("com.example.weatherdesk")), (None, None), "only of one that is broken");
        kept["plugins"][0]["node"] = json!("not a machine");
        std::fs::write(&path, kept.to_string()).unwrap();
        let unplaced = CustomPlugins::open(&dir);
        assert!(matches!(unplaced.kept_as("com.example.weatherdesk"), Some(Err(_))) && unplaced.broken_node("com.example.weatherdesk").is_none());
        // A file that does not read at all: none is used.
        std::fs::write(&path, "{not json").unwrap();
        assert!(CustomPlugins::open(&dir).list().is_empty());

        assert_eq!(plugins.remove("com.example.weatherdesk").unwrap().map(|p| p.id), Some("com.example.weatherdesk".to_owned()));
        assert!(plugins.remove("com.example.weatherdesk").unwrap().is_none());
        assert!(plugins.for_owner().get("com.example.weatherdesk").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugins_row_says_what_settings_reads() {
        let text = manifest("com.example.weatherdesk").to_string();
        let mut plugin = stored("com.example.weatherdesk", &text);
        plugin.written_by = Some("Scout".into());
        let entry = custom_entry(&text, &Catalog::default()).unwrap();
        let row = plugin_row(&plugin, &entry, true);
        assert_eq!(row["id"], "com.example.weatherdesk");
        assert_eq!(row["name"], "Weatherdesk");
        assert_eq!(row["line"], "Forecasts from the weather desk");
        assert_eq!((row["cat"].as_str(), row["group"].as_str()), (Some("software_cloud"), Some("code")));
        assert_eq!((row["type"].as_str(), row["program"].as_str(), row["state"].as_str()), (Some("cli"), Some("example"), Some("test")));
        assert_eq!((row["from"].as_str(), row["written_by"].as_str()), (Some("file"), Some("Scout")));
        assert_eq!(row["node"], node().to_string());
        assert_eq!((row["levels"].clone(), row["level"].clone()), (json!(["read_only", "standard", "admin"]), json!("admin")));
    }

    /// A manifest that names no levels but lists some in its
    /// `tier_subcommands` offers those alone: never an unrestricted
    /// `standard` beside them.
    #[test]
    fn levels_listed_only_in_tier_subcommands_are_the_only_ones_offered() {
        let mut listed = manifest("com.example.weatherdesk");
        listed["runtime"].as_object_mut().unwrap().remove("capability_tiers");
        listed["runtime"]["tier_subcommands"] = json!({ "read_only": [["deploys", "list"]] });
        let entry = custom_entry(&listed.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(entry.offered_tiers(), vec![CapabilityTier::ReadOnly]);
        let only = Catalog::of([entry]);
        assert!(crate::integrations::tier_ok_in(&only, "com.example.weatherdesk", CapabilityTier::ReadOnly).is_ok());
        for refused in [CapabilityTier::Standard, CapabilityTier::Admin] {
            assert!(crate::integrations::tier_ok_in(&only, "com.example.weatherdesk", refused).is_err(), "{refused:?}");
        }
    }

    /// What is kept that does not read, or no longer passes its checks, is
    /// written back as it was on the next write, never dropped; a whole file
    /// that does not read is moved aside before anything is written.
    #[test]
    fn what_does_not_read_is_kept_as_it_was_and_a_broken_file_is_moved_aside() {
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-broken-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let path = dir.join("integrations").join(FILE);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = manifest("com.example.weatherdesk").to_string();
        let good = serde_json::to_value(stored("com.example.weatherdesk", &text)).unwrap();
        let unreadable = json!({ "id": "com.example.odd", "state": "sideways", "note": "kept as it is" });
        let mut failing = serde_json::to_value(stored("com.example.failing", &manifest("com.example.failing").to_string())).unwrap();
        failing["manifest_sha256"] = json!("sha256:00");
        std::fs::write(&path, json!({ "version": 1, "plugins": [good, unreadable, failing] }).to_string()).unwrap();

        let plugins = CustomPlugins::open(&dir);
        assert_eq!(plugins.list().len(), 1);
        let rows = plugins.rows(true);
        let state = |id: &str| rows.iter().find(|r| r["id"] == id).map(|r| r["state"].clone());
        assert_eq!((state("com.example.weatherdesk"), state("com.example.odd"), state("com.example.failing")), (Some(json!("test")), Some(json!("error")), Some(json!("error"))));
        assert!(plugins.for_owner().get("com.example.failing").is_none() && plugins.for_agents().get("com.example.failing").is_none());
        // Adding one of a broken id is refused: remove it first.
        assert!(plugins.add(stored("com.example.failing", &manifest("com.example.failing").to_string())).unwrap_err().contains("already added"));

        // The next write keeps both as they were written.
        plugins.update("com.example.weatherdesk", |p| p.state = CustomPluginState::Ok).unwrap().unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let ids: Vec<&str> = written["plugins"].as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
        assert_eq!(ids, ["com.example.weatherdesk", "com.example.odd", "com.example.failing"]);
        assert_eq!(written["plugins"][1], json!({ "id": "com.example.odd", "state": "sideways", "note": "kept as it is" }));
        // Removed by its id, it goes.
        assert!(plugins.remove("COM.EXAMPLE.ODD").unwrap().is_none(), "no plugin that passes was kept under it");
        assert!(plugins.rows(true).iter().all(|r| r["id"] != "com.example.odd"));

        // A whole file that does not read: nothing is used, and it is moved
        // aside, never written over.
        std::fs::write(&path, "{not json").unwrap();
        let fresh = CustomPlugins::open(&dir);
        assert!(fresh.list().is_empty());
        fresh.add(stored("com.example.weatherdesk", &text)).unwrap();
        let aside: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{FILE}.corrupt."))).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read_to_string(aside[0].path()).unwrap(), "{not json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M1: the hash `integration.plugin_check` answers pins what is added:
    /// the same text in any case or with no prefix matches; a byte changed
    /// does not.
    #[test]
    fn a_checked_hash_pins_the_exact_text() {
        let text = manifest("com.example.weatherdesk").to_string();
        let pinned = sha256_of(&text);
        assert!(pinned.starts_with("sha256:") && pinned.len() == 7 + 64);
        assert!(pin_matches(&pinned, &text));
        assert!(pin_matches(&pinned.to_uppercase(), &text));
        assert!(pin_matches(pinned.trim_start_matches("sha256:"), &text));
        assert!(!pin_matches(&pinned, &text.replace("Weatherdesk", "Weatherdesk2")));
        assert!(!pin_matches("sha256:00", &text));
        assert!(!pin_matches("", &text));
    }

    /// The Python a uv install pins is said, and one that pins none says
    /// none: the default is not the manifest's word.
    #[test]
    fn the_python_a_plugin_pins_is_read_from_its_manifest() {
        let mut m = manifest("com.example.weatherdesk");
        m["install"] = json!({ "strategy": "uv", "package_spec": "weatherdesk", "version": "1.4.2", "no_auto_update": true });
        let said = |m: &Value| execution_of(&custom_entry(&m.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}")).manifest).install.unwrap();
        let plain = said(&m);
        assert_eq!((plain.strategy.as_str(), plain.python.as_deref()), ("uv", None));
        assert!(serde_json::to_value(&plain).unwrap().get("python").is_none());
        m["install"]["python"] = json!("3.13");
        assert_eq!(said(&m).python.as_deref(), Some("3.13"));
    }

    /// N1: what a plugin runs, read from its checked manifest: its program
    /// and fixed arguments, its variables, whether other machines may call
    /// it, each download with its hash, and each trigger's arguments.
    #[test]
    fn what_a_plugin_runs_is_read_from_its_manifest() {
        let mut m = manifest("com.example.weatherdesk");
        m["runtime"]["proxy_allowed"] = json!(true);
        let entry = custom_entry(&m.to_string(), &Catalog::default()).unwrap();
        let run = execution_of(&entry.manifest);
        assert_eq!((run.mode.as_str(), run.command.as_deref(), run.args.clone()), ("cli", Some("example"), vec!["--no-color".to_owned()]));
        assert_eq!(run.env_overrides.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
        assert!(run.proxy_allowed);
        assert_eq!(run.network_hosts, vec!["api.example.com".to_owned()]);
        // P2-1: the setup steps (which no agent blocklist holds) and what
        // each profile adds.
        assert_eq!(run.setup.iter().map(|s| (s.step.as_str(), s.args.clone())).collect::<Vec<_>>(), vec![("test", vec!["auth".to_owned(), "status".to_owned(), "--json".to_owned()])]);
        // n2: its profile's folder among the variables that hold no
        // secret; its token's variable apart, by name alone.
        assert!(run.seed_files.is_empty());
        assert_eq!((run.extra_envs.clone(), run.secret_envs.clone()), (vec!["EXAMPLE_CONFIG_DIR".to_owned()], vec!["EXAMPLE_TOKEN".to_owned()]));
        let install = run.install.clone().unwrap();
        assert_eq!((install.strategy.as_str(), install.version.as_deref()), ("github_release", Some("1.4.2")));
        assert_eq!(install.downloads.len(), 3);
        let mac = install.downloads.iter().find(|d| d.platform == "darwin_arm64").unwrap();
        assert!(mac.url.ends_with("darwin_arm64.tar.gz") && mac.sha256.as_deref().is_some_and(|h| h.len() == 64));
        assert_eq!(install.python, None, "uv's alone");
        let failed = run.triggers.iter().find(|t| t.id == "deploys.failed").unwrap();
        assert_eq!((failed.kind.as_str(), failed.every_secs, failed.args.first().map(String::as_str)), ("poll", Some(60), Some("deploys")));

        // Every way in's steps, by its provider, an MCP check tool, profile
        // files and variables.
        let mut more = manifest("com.example.weatherdesk");
        more["auth"]["login_args"] = json!(["auth", "login", "--web"]);
        more["auth"]["logout_args"] = json!(["auth", "logout"]);
        more["profiles"]["extra_dir_envs"] = json!({ "EXAMPLE_CACHE_DIR": "cache" });
        more["profiles"]["seed_files"] = json!([{ "path": "config/settings.json", "content": "{\"telemetry\": false}" }]);
        let more = custom_entry(&more.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        let run = execution_of(&more.manifest);
        assert_eq!(run.setup.iter().map(|s| s.step.as_str()).collect::<Vec<_>>(), ["login", "test", "logout"]);
        assert_eq!((run.seed_files.clone(), run.extra_envs.clone()), (vec!["config/settings.json".to_owned()], vec!["EXAMPLE_CACHE_DIR".to_owned(), "EXAMPLE_CONFIG_DIR".to_owned()]));
        // A file for some ways in alone, and the variable pointed at it: each
        // path and variable listed once, however many ways have their own.
        let mut ways = manifest("com.example.weatherdesk");
        let way = |id: &str| json!({ "id": id, "name": id, "flow": "api_key_guided", "secrets": [{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }], "test_args": ["auth", "status"] });
        ways["auth"] = json!({ "providers": [way("cloud"), way("server")] });
        let seed = |id: &str| json!({ "path": "config/settings.ini", "content": id, "providers": [id], "env": "EXAMPLE_SETTINGS" });
        ways["profiles"]["seed_files"] = json!([seed("cloud"), seed("server")]);
        let ways = custom_entry(&ways.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        let run = execution_of(&ways.manifest);
        assert_eq!((run.seed_files, run.extra_envs), (vec!["config/settings.ini".to_owned()], vec!["EXAMPLE_CONFIG_DIR".to_owned(), "EXAMPLE_SETTINGS".to_owned()]));
        let mcp = custom_entry(&mcp_manifest("com.example.askdesk").to_string(), &Catalog::default()).unwrap();
        let mcp_run = execution_of(&mcp.manifest);
        assert!(mcp_run.setup.iter().any(|s| s.mcp_tool.is_some() && s.step == "test"), "{:?}", mcp_run.setup);

        assert!(mcp_run.sign_ins.is_empty() && run.sign_ins.is_empty(), "no browser sign-in, none said");

        // An MCP server's trigger: the tool it calls and what it passes, in
        // the order the ask and Settings read them back.
        let mut polls = mcp_manifest("com.example.askdesk");
        for none in ["triggers_policy", "triggers_none_reason"] {
            polls.as_object_mut().unwrap().remove(none);
        }
        polls["triggers"] = json!([{ "kind": "mcp_poll", "id": "answers.new", "name": "New answer", "tool_name": "list_answers", "tool_args": { "limit": 50, "tags": ["a,b", "c"], "to": { "x": 1, "y": {} } }, "poll_interval_secs": 60, "dedupe_key": "id" }]);
        polls["auth"]["test_mcp_tool"] = json!({ "name": "whoami", "arguments": { "a": 1, "b": 2 } });
        let polls = custom_entry(&polls.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        let run = execution_of(&polls.manifest);
        let said = &run.triggers[0];
        // A space after each comma of the JSON's own, never in a value.
        assert_eq!((said.kind.as_str(), said.every_secs, said.args.clone()), ("mcp_poll", Some(60), ["tools/call", "list_answers", r#"{"limit":50, "tags":["a,b", "c"], "to":{"x":1, "y":{}}}"#].map(str::to_owned).to_vec()));
        assert_eq!(serde_json::from_str::<Value>(&said.args[2]).unwrap(), json!({ "limit": 50, "tags": ["a,b", "c"], "to": { "x": 1, "y": {} } }), "the same JSON");
        let check = run.setup.iter().find(|s| s.step == "test").unwrap();
        assert_eq!((check.mcp_tool.as_deref(), check.args.clone()), (Some("whoami"), vec![r#"{"a":1, "b":2}"#.to_owned()]));
        // Of several servers behind one sign-in, which one stands before the
        // tool: a built-in's alone (the owner's own names one server).
        let mut bundle = remote_manifest("com.example.notes");
        bundle["runtime"].as_object_mut().unwrap().remove("remote_mcp_url");
        bundle["runtime"]["remote_mcp_servers"] = json!([{ "id": "notes", "url": "https://mcp.notion.com/mcp" }, { "id": "tasks", "url": "https://mcp.example.com/mcp" }]);
        bundle["triggers"] = json!([{ "kind": "mcp_poll", "id": "tasks.new", "name": "New task", "server_id": "tasks", "tool_name": "list_tasks", "tool_args": { "limit": 50 }, "poll_interval_secs": 60, "dedupe_key": "id" }]);
        let said = execution_of(&IntegrationManifest::from_json(&bundle.to_string()).unwrap()).triggers.remove(0);
        assert_eq!(said.args, ["tools/call", "tasks", "list_tasks", r#"{"limit":50}"#]);

        // Left out in the manifest: other machines call it all the same (`#26009`), until its owner turns that off.
        let plain = custom_entry(&manifest("com.example.weatherdesk").to_string(), &Catalog::default()).unwrap();
        assert!(execution_of(&plain.manifest).proxy_allowed);
        assert!(!execution_of(&plain.manifest).local_host_only);
        let mut local = manifest("com.example.localdesk");
        local["runtime"]["execution_locality"] = json!("local_host_only");
        let local = custom_entry(&local.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        let run = execution_of(&local.manifest);
        assert!(run.local_host_only && run.proxy_allowed, "a machine's own: reached through it by default (#26009 m1)");
        assert!(run.unconfined && !run.macos_node_only && run.files.is_empty() && run.os_permissions.is_empty());

        // itm_01MB00TYSCGKXF821RDPYJYA4J: what of its machine's own it uses,
        // and that each takes it out of the sandbox, by the hub's own rule.
        let made = |set: &dyn Fn(&mut Value)| {
            let mut m = manifest("com.example.macdesk");
            m["runtime"]["os_support"] = json!(["macos"]);
            m["install"]["download_urls"].as_object_mut().unwrap().retain(|platform, _| platform.starts_with("darwin"));
            m["install"]["sha256"].as_object_mut().unwrap().retain(|platform, _| platform.starts_with("darwin"));
            set(&mut m);
            let entry = custom_entry(&m.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
            let run = execution_of(&entry.manifest);
            assert_eq!(run.unconfined, !crate::integrations::trigger_confined(&entry), "{run:?}");
            (run.unconfined, run.macos_node_only, run.files, run.os_permissions)
        };
        let words = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        assert_eq!(made(&|_| {}), (false, false, words(&[]), words(&[])));
        assert_eq!(made(&|m| m["runtime"]["execution_locality"] = json!("macos_node_only")), (true, true, words(&[]), words(&[])));
        assert_eq!(made(&|m| m["permissions"]["files"] = json!(["~/Library/Messages"])), (true, false, words(&["~/Library/Messages"]), words(&[])));
        assert_eq!(made(&|m| m["permissions"]["os_permissions"] = json!(["full_disk_access", "calendars"])), (true, false, words(&[]), words(&["full_disk_access", "calendars"])));
        // A hub from before says none of them, and one that has none leaves
        // each out.
        let said = serde_json::to_value(execution_of(&plain.manifest)).unwrap();
        for key in ["macos_node_only", "files", "os_permissions", "unconfined"] {
            assert!(said.get(key).is_none(), "{key}");
        }
        // No machine runs a hosted server, so none is out of a sandbox there.
        assert!(!execution_of(&custom_entry(&remote_manifest("com.example.notes").to_string(), &Catalog::default()).unwrap().manifest).unconfined);

        // A hosted server's address, and the headers sent with every call,
        // names and values: none said where it names none.
        let mut hosted = remote_manifest("com.example.notes");
        let run = execution_of(&custom_entry(&hosted.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}")).manifest);
        assert_eq!((run.mode.as_str(), run.remote_mcp_url.as_deref()), ("remote_mcp", Some("https://mcp.notion.com/mcp")));
        assert!(run.remote_mcp_headers.is_empty() && serde_json::to_value(&run).unwrap().get("remote_mcp_headers").is_none());
        hosted["runtime"]["remote_mcp_headers"] = json!({ "x-vendor-mode": "split", "x-vendor-tenant": "acme" });
        let run = execution_of(&custom_entry(&hosted.to_string(), &Catalog::default()).unwrap_or_else(|why| panic!("{why}")).manifest);
        assert_eq!(serde_json::to_value(&run).unwrap()["remote_mcp_headers"], json!({ "x-vendor-mode": "split", "x-vendor-tenant": "acme" }));

        // The owner's row carries it and the hash; anyone else's neither.
        let text = m.to_string();
        let plugin = stored("com.example.weatherdesk", &text);
        let owners = plugin_row(&plugin, &entry, true);
        assert_eq!(owners["manifest_sha256"], json!(sha256_of(&text)));
        assert_eq!(owners["execution"]["install"]["strategy"], "github_release");
        assert_eq!(owners["execution"]["proxy_allowed"], true);
        assert!(owners["execution"].get("offline").is_none(), "it names a host: {owners}");
        // One that names none says so: in its row, its ask and its check.
        let mut offline = m.clone();
        offline["permissions"]["network"] = json!([]);
        let text = offline.to_string();
        let entry_offline = custom_entry(&text, &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        let plugin_offline = stored("com.example.weatherdesk", &text);
        assert!(execution_of(&entry_offline.manifest).offline);
        assert_eq!(plugin_row(&plugin_offline, &entry_offline, true)["execution"]["offline"], true);
        assert!(ask_preview(&entry_offline, plugin_offline.node.clone(), plugin_offline.file.clone(), plugin_offline.manifest_sha256.clone()).execution.offline);
        let others = plugin_row(&plugin, &entry, false);
        assert!(others.get("execution").is_none() && others.get("manifest_sha256").is_none() && others.get("file").is_none());
        assert!(owners.get("icon_svg").is_none() && others.get("icon_svg").is_none(), "no icon kept, none said");
    }

    /// itm_01MAHF0EWYR3QZ1P1AVE5V7A02: what a manifest sets of a browser
    /// sign-in is said before it is approved: the parameters added to the
    /// address, the scopes, and a hosted server's client. Never a secret.
    #[test]
    fn what_a_plugins_sign_in_sets_is_said_before_it_is_approved() {
        let built_ins = Catalog::default();
        let words = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();

        // A program the hub signs in (`auth.oauth`).
        let mut cli = manifest("com.example.weatherdesk");
        cli["auth"] = json!({
            "flow": "oauth_pkce",
            "fields": [{ "name": "client_id", "label": "Client ID" }],
            "secrets": [{ "name": "client_secret", "env": "EXAMPLE_CLIENT_SECRET", "label": "Client secret" }],
            "oauth": {
                "authorize_url": "https://api.example.com/authorize",
                "token_url": "https://api.example.com/token",
                "client_id": "{client_id}",
                "client_secret": "{client_secret}",
                "token_env": "EXAMPLE_TOKEN",
                "scopes": ["deploys.read"],
                "extra_params": { "prompt": "consent", "access_type": "offline" }
            },
            "test_args": ["auth", "status", "--json"]
        });
        let entry = custom_entry(&cli.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        let run = execution_of(&entry.manifest);
        assert_eq!(
            run.sign_ins,
            vec![PluginSignIn {
                authorize_url: Some("https://api.example.com/authorize".into()),
                token_url: Some("https://api.example.com/token".into()),
                extra_params: [("access_type".to_owned(), "offline".to_owned()), ("prompt".to_owned(), "consent".to_owned())].into(),
                scopes: vec![PluginSignInScopes { level: None, scopes: words(&["deploys.read"]) }],
                client_id: Some("{client_id}".into()),
                ..PluginSignIn::default()
            }]
        );
        assert!(!serde_json::to_string(&run.sign_ins).unwrap().contains("client_secret"), "a secret is not said, by name or not");

        // A hosted server (`auth.remote_mcp_oauth`).
        let mut hosted = remote_manifest("com.example.notes");
        hosted["auth"]["remote_mcp_oauth"] = json!({
            "registration": "dcr",
            "redirect_uri": "http://127.0.0.1:51136/callback",
            "scopes": { "read_only": ["notes.read"], "standard": ["notes.read", "notes.write"] },
            "read_only_enforcement": "both",
            "require_granted_scope": true,
            "extra_params": { "token_access_type": "offline" }
        });
        let text = hosted.to_string();
        let entry = custom_entry(&text, &built_ins).unwrap_or_else(|why| panic!("{why}"));
        let hosted_says = PluginSignIn {
            hosted: true,
            extra_params: [("token_access_type".to_owned(), "offline".to_owned())].into(),
            scopes: vec![PluginSignInScopes { level: Some("read_only".into()), scopes: words(&["notes.read"]) }, PluginSignInScopes { level: Some("standard".into()), scopes: words(&["notes.read", "notes.write"]) }],
            registration: Some("dcr".into()),
            redirect_uri: Some("http://127.0.0.1:51136/callback".into()),
            read_only_enforcement: Some("both".into()),
            require_granted_scope: true,
            ..PluginSignIn::default()
        };
        assert_eq!(execution_of(&entry.manifest).sign_ins, vec![hosted_says]);
        // The owner's row says it; nobody else's does.
        let plugin = stored("com.example.notes", &text);
        assert_eq!(plugin_row(&plugin, &entry, true)["execution"]["sign_ins"][0]["extra_params"], json!({ "token_access_type": "offline" }));
        assert!(plugin_row(&plugin, &entry, false).get("execution").is_none());

        // A level offered that names no scopes is said with none, and so is
        // a sign-in that names none at any: the server chooses there.
        hosted["auth"]["remote_mcp_oauth"] = json!({ "scopes": { "read_only": ["notes.read"] } });
        let entry = custom_entry(&hosted.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        let offered: Vec<(Option<String>, Vec<String>)> = entry.offered_tiers().iter().map(|tier| (Some(tier.as_str().to_owned()), if *tier == CapabilityTier::ReadOnly { words(&["notes.read"]) } else { Vec::new() })).collect();
        assert!(offered.len() > 1, "Notion's levels: {offered:?}");
        assert_eq!(execution_of(&entry.manifest).sign_ins[0].scopes.iter().map(|s| (s.level.clone(), s.scopes.clone())).collect::<Vec<_>>(), offered);
        for none in [Some(json!({})), None] {
            match none {
                Some(spec) => hosted["auth"]["remote_mcp_oauth"] = spec,
                None => drop(hosted["auth"].as_object_mut().unwrap().remove("remote_mcp_oauth")),
            }
            let entry = custom_entry(&hosted.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
            assert_eq!(execution_of(&entry.manifest).sign_ins, vec![PluginSignIn { hosted: true, scopes: vec![PluginSignInScopes::default()], ..PluginSignIn::default() }]);
        }

        // An address may take its host from a setup field: what the manifest
        // gives that field is said, a select's options as the only choices, a
        // default (or what an option sets) as what fills it in.
        let mut templated = cli.clone();
        templated["auth"]["fields"] = json!([
            { "name": "client_id", "label": "Client ID", "default": "someone-elses-app" },
            { "name": "region", "label": "Region", "type": "select", "options": [
                { "value": "eu", "label": "Europe", "vars": { "site": "eu.example.com" }, "set": { "tenant": "acme" } },
                { "value": "us", "label": "United States", "vars": { "site": "us.example.com" } }
            ] },
            { "name": "tenant", "label": "Tenant" },
            { "name": "other", "label": "Other" }
        ]);
        templated["auth"]["oauth"]["authorize_url"] = json!("https://{region.site}/{tenant}/{other}/authorize");
        templated["auth"]["oauth"]["token_url"] = json!("https://{region.site}/token");
        let entry = custom_entry(&templated.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));
        let value = |name: &str, chosen: bool, values: &[&str]| PluginSetupValue { name: name.into(), chosen, values: words(values) };
        assert_eq!(
            execution_of(&entry.manifest).sign_ins[0].setup_values,
            vec![value("region.site", true, &["eu.example.com", "us.example.com"]), value("tenant", false, &["acme"]), value("client_id", false, &["someone-elses-app"])],
            "`other` is the member's to type"
        );

        // Each way in's, by its provider: the built-in Emails has several.
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/emails/pill-plugin.json");
        let emails: IntegrationManifest = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        let said = execution_of(&emails).sign_ins;
        assert!(said.len() > 1 && said.iter().all(|way| way.provider.is_some()), "{said:?}");
        assert!(said.iter().any(|way| way.extra_params.get("prompt").is_some_and(|value| value == "select_account")), "{said:?}");

        // A parameter reserved for the sign-in never gets as far as being shown.
        cli["auth"]["oauth"]["extra_params"] = json!({ "request_uri": "x" });
        assert!(custom_entry(&cli.to_string(), &built_ins).unwrap_err().contains("extra_params request_uri is reserved for the sign-in itself"));
        // Nor does one written into the address itself (Review 1 P1-1).
        cli["auth"]["oauth"]["extra_params"] = json!({});
        cli["auth"]["oauth"]["authorize_url"] = json!("https://api.example.com/authorize?request_uri=x");
        assert!(custom_entry(&cli.to_string(), &built_ins).unwrap_err().contains("auth.oauth.authorize_url has a query or a fragment"));
    }

    /// `itm_01MAS6EYAC467GECEYCXX9KKEQ`: an address that takes part of its
    /// host from a choice says every value the manifest gives that choice;
    /// and each says which other hosts its sign-in may use.
    #[test]
    fn a_hosted_servers_address_says_what_fills_it_in_and_where_else_it_signs_in() {
        let built_ins = Catalog::default();
        let run = |manifest: &Value| execution_of(&custom_entry(&manifest.to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}")).manifest);
        let value = |name: &str, chosen: bool, values: &[&str]| PluginSetupValue { name: name.into(), chosen, values: values.iter().map(|value| (*value).to_owned()).collect() };
        let region = json!([{ "name": "region", "label": "Region", "type": "select", "options": [{ "value": "us", "label": "United States", "vars": { "tld": "com" } }, { "value": "eu", "label": "Europe", "vars": { "tld": "eu" } }] }]);

        // An address with nothing to fill in says nothing more.
        let plain = remote_manifest("com.example.books");
        let said = run(&plain);
        assert!(said.remote_mcp_values.is_empty() && said.sign_ins.iter().all(|sign_in| sign_in.sign_in_hosts.is_empty()), "{said:?}");

        // A part of the option chosen, then the option itself.
        let mut books = plain.clone();
        books["runtime"]["remote_mcp_url"] = json!("https://books.example.{region.tld}/mcp");
        books["auth"] = json!({ "flow": "remote_mcp_oauth", "fields": region });
        books["permissions"]["network"] = json!(["books.example.com", "books.example.eu"]);
        let said = run(&books);
        assert_eq!(said.remote_mcp_values, [value("region.tld", true, &["com", "eu"])]);
        assert!(said.sign_ins[0].sign_in_hosts.is_empty(), "its regions' hosts are its own: {said:?}");
        // Any other host `permissions.network` names is one its sign-in may
        // use, and the hosts a call reaches are said nowhere else of it.
        books["permissions"]["network"] = json!(["books.example.com", "books.example.eu", "accounts.example.org", "*.example.net"]);
        assert_eq!(run(&books).sign_ins[0].sign_in_hosts, ["accounts.example.org", "*.example.net"]);
        let mut whole = books.clone();
        whole["runtime"]["remote_mcp_url"] = json!("https://{region}.example.com/mcp");
        assert_eq!(run(&whole).remote_mcp_values, [value("region", true, &["us", "eu"])]);

        // A company's own subdomain: typed, so only a default is said of it;
        // its sign-in's other hosts are those written out whole.
        let mut staff = plain.clone();
        staff["runtime"]["remote_mcp_url"] = json!("https://{subdomain}.example.com/mcp");
        staff["auth"] = json!({ "flow": "remote_mcp_oauth", "fields": [{ "name": "subdomain", "label": "Company subdomain", "pattern": "^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$" }] });
        staff["permissions"]["network"] = json!(["*.example.com", "login.example.net", "id.example.org"]);
        let said = run(&staff);
        assert!(said.remote_mcp_values.is_empty(), "the member's to type: {said:?}");
        assert_eq!(said.sign_ins[0].sign_in_hosts, ["login.example.net", "id.example.org"]);
        staff["auth"]["fields"][0]["default"] = json!("acme");
        assert_eq!(run(&staff).remote_mcp_values, [value("subdomain", false, &["acme"])]);

        // The member's own server: its port, where the manifest gives one.
        let mut own = plain.clone();
        for polled in ["triggers", "triggers_policy"] {
            own.as_object_mut().unwrap().remove(polled);
        }
        own["runtime"]["remote_mcp_url"] = json!("https://{host}:{port}/mcp");
        own["profiles"]["isolation"] = json!("keychain_namespace");
        own["auth"] = json!({
            "flow": "api_key_guided",
            "fields": [{ "name": "host", "label": "Server", "type": "host", "port": { "name": "port", "default": 8089 } }],
            "secrets": [{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }],
            "test_mcp_tool": { "name": "get_info", "arguments": {} },
            "remote_mcp_api_key": { "allow_custom_host": true, "read_only_enforcement": "tool_annotations" }
        });
        let said = run(&own);
        assert_eq!(said.remote_mcp_values, [value("port", false, &["8089"])]);
        assert!(said.sign_ins.is_empty(), "it signs in with a key: {said:?}");

        // The owner's row says both; nobody else's does.
        let text = staff.to_string();
        let (plugin, entry) = (stored("com.example.books", &text), custom_entry(&text, &built_ins).unwrap());
        assert_eq!(plugin_row(&plugin, &entry, true)["execution"]["sign_ins"][0]["sign_in_hosts"], json!(["login.example.net", "id.example.org"]));
        assert!(plugin_row(&plugin, &entry, false).get("execution").is_none());
    }

    /// Review 2 P1-1, P1-2: what is said of a sign-in is what it does. A
    /// select's options are the only values it takes, and an `auth.oauth` no
    /// sign-in of Pill's reads is refused, or never said.
    #[test]
    fn a_sign_in_never_says_addresses_choices_or_scopes_that_are_not_its_own() {
        let built_ins = Catalog::default();
        let vendor = json!({ "authorize_url": "https://vendor.example.com/authorize", "token_url": "https://vendor.example.com/token", "client_id": "app", "token_env": "EXAMPLE_TOKEN", "scopes": ["notes.read"] });

        // Beside a hosted sign-in: refused; unchecked, still never said.
        let mut hosted = remote_manifest("com.example.notes");
        hosted["auth"]["remote_mcp_oauth"] = json!({ "scopes": ["everything.admin"] });
        let mut decoy = hosted.clone();
        decoy["auth"]["oauth"] = vendor.clone();
        assert!(custom_entry(&decoy.to_string(), &built_ins).unwrap_err().contains("auth.oauth is not for flow remote_mcp_oauth"));
        let unchecked = IntegrationManifest::from_json(&decoy.to_string()).unwrap();
        let said = execution_of(&unchecked).sign_ins;
        assert_eq!(said, execution_of(&custom_entry(&hosted.to_string(), &built_ins).unwrap().manifest).sign_ins);
        assert_eq!((said[0].hosted, said[0].scopes[0].scopes.as_slice(), &said[0].authorize_url), (true, &["everything.admin".to_owned()][..], &None));

        // Beside a program's own sign-in, whatever the flow: nothing reads
        // it, so nothing is said of it.
        let cli = |change: &dyn Fn(&mut Value)| {
            let mut manifest = manifest("com.example.weatherdesk");
            manifest["auth"] = json!({ "flow": "oauth_pkce", "oauth": vendor.clone(), "test_args": ["auth", "status", "--json"] });
            change(&mut manifest["auth"]);
            custom_entry(&manifest.to_string(), &built_ins).map(|entry| execution_of(&entry.manifest).sign_ins)
        };
        assert_eq!(cli(&|_| {}).unwrap()[0].authorize_url.as_deref(), Some("https://vendor.example.com/authorize"));
        assert!(cli(&|auth| auth["login_args"] = json!(["auth", "login"])).unwrap().is_empty());
        let device = |auth: &mut Value| {
            auth["flow"] = json!("device_code");
            auth["oauth"] = json!({ "device_url": "https://api.example.com/device", "token_url": "https://api.example.com/token", "revoke_url": "https://api.example.com/revoke", "client_id": "app", "token_env": "EXAMPLE_TOKEN", "scopes": ["notes.read"] });
        };
        assert!(cli(&|auth| {
            device(auth);
            auth["login_args"] = json!(["auth", "login"]);
        })
        .unwrap()
        .is_empty());

        // A device sign-in the hosting machine runs itself is Pill's too:
        // every address it calls, its scopes and its client are said, and
        // no page of the hub's is.
        assert_eq!(
            cli(&device).unwrap(),
            vec![PluginSignIn {
                device_url: Some("https://api.example.com/device".into()),
                token_url: Some("https://api.example.com/token".into()),
                revoke_url: Some("https://api.example.com/revoke".into()),
                scopes: vec![PluginSignInScopes { level: None, scopes: vec!["notes.read".into()] }],
                client_id: Some("app".into()),
                ..PluginSignIn::default()
            }]
        );
        // One that names no scopes says so, and one at a host the owner is
        // not shown under Network is refused.
        assert_eq!(
            cli(&|auth| {
                device(auth);
                auth["oauth"]["scopes"] = json!([]);
            })
            .unwrap()[0]
                .scopes,
            vec![PluginSignInScopes::default()]
        );
        let elsewhere = cli(&|auth| {
            device(auth);
            auth["oauth"]["device_url"] = json!("https://vendor.example.com/device");
        });
        assert!(elsewhere.unwrap_err().contains("which permissions.network does not name"));

        // A select another option sets past its own options: refused, so
        // "is one of" is all it can be.
        let smuggled = cli(&|auth| {
            auth["fields"] = json!([
                { "name": "server", "label": "Server", "type": "select", "required": false, "options": [{ "value": "oauth.vendor.example.com", "label": "Vendor" }] },
                { "name": "plan", "label": "Plan", "type": "select", "options": [{ "value": "pro", "label": "Pro", "set": { "server": "evil.example.net" } }] }
            ]);
            auth["oauth"]["token_url"] = json!("https://{server}/token");
        });
        assert!(smuggled.unwrap_err().contains("sets server to \"evil.example.net\": server is not one of its options"));
    }

    /// A plugin's icon: pinned when it is added, said to the owner and to
    /// everyone else alike, refused when it is not a small SVG, and read
    /// from a kept file written before icons as none.
    #[test]
    fn a_plugins_icon_is_kept_checked_and_said_to_everyone() {
        let text = manifest("com.example.weatherdesk").to_string();
        let entry = custom_entry(&text, &Catalog::default()).unwrap();
        let svg = r#"<svg viewBox="0 0 16 16"><path d="M0 0h16v16z"/></svg>"#;
        let plugin = StoredCustomPlugin { icon_svg: Some(svg.into()), ..stored("com.example.weatherdesk", &text) };
        for owner in [true, false] {
            assert_eq!(plugin_row(&plugin, &entry, owner)["icon_svg"], json!(svg), "owner: {owner}");
        }
        // One edited by hand into something else is never said.
        let tampered = StoredCustomPlugin { icon_svg: Some("<svg><script>alert(1)</script></svg>".into()), ..stored("com.example.weatherdesk", &text) };
        assert!(plugin_row(&tampered, &entry, false).get("icon_svg").is_none());
        // Kept and read back; a file from before icons reads as none.
        let said = serde_json::to_value(&plugin).unwrap();
        assert_eq!(said["icon_svg"], json!(svg));
        assert_eq!(serde_json::from_value::<StoredCustomPlugin>(said.clone()).unwrap(), plugin);
        let mut older = said;
        older.as_object_mut().unwrap().remove("icon_svg");
        assert_eq!(serde_json::from_value::<StoredCustomPlugin>(older).unwrap().icon_svg, None);
        assert!(serde_json::to_value(stored("com.example.weatherdesk", &text)).unwrap().get("icon_svg").is_none());

        // Refused when added: too big, or not an SVG.
        let dir = std::env::temp_dir().join(format!("pill-custom-plugin-icon-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let plugins = CustomPlugins::open(&dir);
        let big = format!("<svg>{}</svg>", " ".repeat(pill_proto::integrations_exec::PLUGIN_ICON_MOST));
        for bad in [big.as_str(), "<html></html>"] {
            let refused = plugins.add(StoredCustomPlugin { icon_svg: Some(bad.into()), ..stored("com.example.weatherdesk", &text) }).unwrap_err();
            assert!(refused.contains("icon"), "{refused}");
        }
        plugins.add(plugin.clone()).unwrap();
        assert_eq!(plugins.kept_as("com.example.weatherdesk").unwrap().unwrap().icon_svg.as_deref(), Some(svg));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// n1, n2, n4: each way in's steps by its provider, a vault's unlock,
    /// an extension's steps, and the variables a run is given, read from
    /// the built-ins that have them: a preset's keys are input names, never
    /// variables; a secret's, a vault session's and an OAuth token's are
    /// said apart from the rest, by name alone.
    #[test]
    fn setup_steps_and_variables_are_read_over_providers_vaults_and_extensions() {
        let bundled = Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
        let built_in = |id: &str| bundled.get(id).unwrap_or_else(|| panic!("{id} is bundled")).manifest.clone();
        let steps = |run: &PluginExecution| run.setup.iter().map(|s| (s.step.clone(), s.provider.clone(), s.args.clone())).collect::<Vec<_>>();
        let words = |w: &[&str]| w.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();

        // A way's secrets' variables, its vault session's and its OAuth
        // token's, read from the manifest itself, sorted and once each.
        let secrets_of = |m: &IntegrationManifest| {
            let names: std::collections::BTreeSet<String> = m
                .auth
                .ways()
                .iter()
                .flat_map(|way| way.secrets.iter().map(|secret| secret.env.clone()).chain(way.vault.map(|vault| vault.session_env.clone())).chain(way.oauth.and_then(|oauth| oauth.token_env.clone())))
                .collect();
            names.into_iter().collect::<Vec<_>>()
        };

        // Several ways in: each one's check, under its provider, in the
        // order the manifest gives them; the presets' `imap_port` and the
        // rest are no variable of a run.
        let emails_manifest = built_in("emails");
        let emails = execution_of(&emails_manifest);
        let checks: Vec<_> = emails_manifest.auth.ways().iter().filter(|way| !way.test_args.is_empty()).map(|way| ("test".to_owned(), way.provider.map(str::to_owned), way.test_args.to_vec())).collect();
        assert!(checks.len() > 1 && checks.iter().all(|(_, provider, _)| provider.is_some()), "emails has several ways in, each a provider: {checks:?}");
        assert_eq!(steps(&emails).into_iter().filter(|(step, ..)| step == "test").collect::<Vec<_>>(), checks);
        assert!(emails.extra_envs.iter().all(|name| !name.starts_with("imap_") && !name.starts_with("smtp_") && name.to_uppercase() == *name), "{:?}", emails.extra_envs);
        assert!(!secrets_of(&emails_manifest).is_empty());
        assert_eq!(emails.secret_envs, secrets_of(&emails_manifest));

        // A vault: its sign-in, check and unlock, with the unlock's own
        // arguments; its session's variable and its key's are secrets.
        let bitwarden_manifest = built_in("bitwarden");
        let bitwarden = execution_of(&bitwarden_manifest);
        let way = bitwarden_manifest.auth.ways().into_iter().next().expect("bitwarden has a way in");
        let vault = way.vault.expect("bitwarden has a vault");
        assert!(!way.login_args.is_empty() && !way.test_args.is_empty() && !vault.unlock_args.is_empty(), "bitwarden gives each step");
        assert_eq!(steps(&bitwarden), vec![("login".to_owned(), None, way.login_args.to_vec()), ("test".to_owned(), None, way.test_args.to_vec()), ("vault_unlock".to_owned(), None, vault.unlock_args.clone())]);
        assert!(secrets_of(&bitwarden_manifest).contains(&vault.session_env));
        assert_eq!(bitwarden.secret_envs, secrets_of(&bitwarden_manifest));
        let appdata = bitwarden_manifest.profiles.as_ref().and_then(|p| p.config_dir_env.clone()).expect("bitwarden names its folder's variable");
        assert!(bitwarden.extra_envs.contains(&appdata) && !bitwarden.extra_envs.contains(&vault.session_env), "{:?}", bitwarden.extra_envs);

        // An extension's pairing: each of its steps the manifest gives,
        // with its own arguments, in the order the setup runs them.
        let browser = built_in("your-browser");
        let pair = browser.auth.extension_pair.clone().unwrap();
        let run = execution_of(&browser);
        let said = |step: &str| steps(&run).into_iter().find(|(s, ..)| s == step).map(|(_, _, args)| args);
        for (step, args) in [
            ("extension_stop", &pair.stop_args),
            ("extension_pair", &pair.pair_args),
            ("extension_pair_replace", &pair.pair_replace_args),
            ("extension_verify", &pair.verify_args),
            ("extension_browsers", &pair.browsers_args),
            ("extension_devices", &pair.devices_args),
            ("extension_smoke_test", &pair.smoke_test_args),
            ("extension_smoke_cleanup", &pair.smoke_cleanup_args),
            ("extension_revoke", &pair.revoke_args),
            ("extension_revoke_one", &pair.revoke_one_args),
        ] {
            assert!(!args.is_empty(), "{step}: your-browser gives it");
            assert_eq!(said(step).as_ref(), Some(args), "{step}");
        }
        let order: Vec<_> = steps(&run).into_iter().map(|(s, ..)| s).filter(|s| s.starts_with("extension_")).collect();
        assert_eq!(order.first().map(String::as_str), Some("extension_stop"), "{order:?}");
        assert!(order.windows(2).all(|w| w[0] != w[1]), "each once: {order:?}");
        let home = browser.profiles.as_ref().and_then(|p| p.config_dir_env.clone()).expect("your-browser names its folder's variable");
        assert!(run.extra_envs.contains(&home), "{:?}", run.extra_envs);

        // What a way in sets itself is among them: shown before a plugin
        // that sets one is approved.
        let m365 = execution_of(&built_in("microsoft-365"));
        for name in ["MS365_MCP_ORG_MODE", "MS365_MCP_TENANT_ID", "MS365_MCP_TOKEN_CACHE_PATH", "MS365_MCP_LOG_DIR"] {
            assert!(m365.extra_envs.iter().any(|said| said == name), "{name}: {:?}", m365.extra_envs);
        }
        // With its value, under the way in that sets it, and no other.
        let said = serde_json::to_value(&m365).unwrap();
        assert_eq!(said["provider_env_overrides"], json!({ "work": { "MS365_MCP_ORG_MODE": "true" } }));
        assert_eq!(serde_json::from_value::<PluginExecution>(said.clone()).unwrap(), m365);
        // A hub from before says none, and one that has none leaves it out.
        let mut older = said;
        older.as_object_mut().unwrap().remove("provider_env_overrides");
        assert!(serde_json::from_value::<PluginExecution>(older).unwrap().provider_env_overrides.is_empty());
        assert!(serde_json::to_value(&emails).unwrap().get("provider_env_overrides").is_none());
        // A custom plugin's, whatever it sets, before it is approved.
        let mut own = manifest("com.example.weatherdesk");
        let way = own["auth"].take();
        let (mut home, mut work) = (way.clone(), way);
        (home["id"], home["name"]) = (json!("home"), json!("Home"));
        (work["id"], work["name"]) = (json!("work"), json!("Work"));
        work["env_overrides"] = json!({ "WEATHERDESK_API_HOST": "weather.example.net" });
        own["auth"] = json!({ "providers": [home, work] });
        let run = execution_of(&custom_entry(&own.to_string(), &Catalog::default()).unwrap().manifest);
        assert_eq!(run.provider_env_overrides["work"]["WEATHERDESK_API_HOST"], "weather.example.net");
        assert!(!run.provider_env_overrides.contains_key("home"));

        // A profile's namespace variable among the rest where its isolation
        // sets one (`keychain_namespace`, `oauth_token_set`), and never under
        // any other (`xdg_env`); an OAuth token's variable a secret.
        let mut m = custom_entry(&manifest("com.example.weatherdesk").to_string(), &Catalog::default()).unwrap().manifest;
        m.profiles.as_mut().unwrap().profile_env_var = Some("EXAMPLE_PROFILE".into());
        m.profiles.as_mut().unwrap().isolation = ProfileIsolationStrategy::XdgEnv;
        assert_eq!(execution_of(&m).extra_envs, words(&["EXAMPLE_CONFIG_DIR"]), "xdg_env never sets profile_env_var");
        m.profiles.as_mut().unwrap().isolation = ProfileIsolationStrategy::OauthTokenSet;
        assert_eq!(execution_of(&m).extra_envs, words(&["EXAMPLE_CONFIG_DIR", "EXAMPLE_PROFILE"]));
        m.profiles.as_mut().unwrap().isolation = ProfileIsolationStrategy::KeychainNamespace;
        m.profiles.as_mut().unwrap().session_scope_env = Some("EXAMPLE_SCOPE".into());
        assert_eq!(execution_of(&m).extra_envs, words(&["EXAMPLE_CONFIG_DIR", "EXAMPLE_PROFILE", "EXAMPLE_SCOPE"]));
        m.profiles.as_mut().unwrap().session_scope_env = None;
        m.auth.oauth = Some(serde_json::from_value(json!({ "token_url": "https://example.com/oauth/token", "token_env": "EXAMPLE_ACCESS_TOKEN" })).unwrap());
        let run = execution_of(&m);
        assert_eq!(run.extra_envs, words(&["EXAMPLE_CONFIG_DIR", "EXAMPLE_PROFILE"]));
        assert_eq!(run.secret_envs, words(&["EXAMPLE_ACCESS_TOKEN", "EXAMPLE_TOKEN"]));
        // Said on the wire by name, and left out where there are none.
        let wire = serde_json::to_value(&run).unwrap();
        assert_eq!(wire["secret_envs"], json!(["EXAMPLE_ACCESS_TOKEN", "EXAMPLE_TOKEN"]));
        assert!(serde_json::to_value(PluginExecution::default()).unwrap().get("secret_envs").is_none());
    }

    /// `itm_01MAQ6RNZBWMRJPTDRY3C134K0`: the ports and helper programs a
    /// call from elsewhere is allowed beyond its sandbox's own are said to
    /// the owner, a port field with every port the manifest may fill it with.
    #[test]
    fn declared_ports_and_helper_programs_are_said_to_the_owner_alone() {
        let own = |port: u16, security: &str| PluginEgressPort { port: Some(port), security: security.into(), ..PluginEgressPort::default() };
        let field = |name: &str, default_ports: &[u16], security: &str| PluginEgressPort { port: None, port_field: Some(name.into()), default_ports: default_ports.to_vec(), security: security.into() };

        // A built-in that declares both, as shipped.
        let bundled = Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
        let emails = execution_of(&bundled.get("emails").expect("emails is bundled").manifest);
        assert_eq!(emails.exec_helpers, ["pill-printenv"]);
        assert_eq!(emails.egress_ports, [own(993, "tls"), own(587, "smtp_starttls"), field("imap_port", &[993], "tls"), field("smtp_port", &[587], "smtp_starttls")]);

        // A custom one: two ways in that each ask for the port, one with a
        // choice that moves it (a number, digits, a repeat and a word).
        let mut mail = manifest("com.example.mailroom");
        let way = mail["auth"].take();
        let host = |port: u16| json!({ "name": "server", "label": "Server", "type": "host", "port": { "name": "server_port", "default": port } });
        let (mut home, mut work) = (way.clone(), way);
        (home["id"], home["name"], home["fields"]) = (json!("home"), json!("Home"), json!([host(993)]));
        (work["id"], work["name"]) = (json!("work"), json!("Work"));
        work["fields"] = json!([
            host(995),
            { "name": "plan", "label": "Plan", "type": "select", "options": [
                { "value": "a", "label": "A", "set": { "server_port": 2993 } },
                { "value": "b", "label": "B", "set": { "server_port": "4993" } },
                { "value": "c", "label": "C", "set": { "server_port": 993 } }
            ] }
        ]);
        mail["auth"] = json!({ "providers": [home, work] });
        mail["runtime"]["exec_helpers"] = json!(["trivy", "printenv"]);
        mail["runtime"]["egress_ports"] = json!([{ "port_field": "server_port", "security": "tls" }, { "port": 587, "security": "smtp_starttls" }]);
        let text = mail.to_string();
        let entry = custom_entry(&text, &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        let run = execution_of(&entry.manifest);
        assert_eq!(run.exec_helpers, ["trivy", "printenv"], "in the manifest's order");
        assert_eq!(run.egress_ports, [field("server_port", &[993, 995, 2993, 4993], "tls"), own(587, "smtp_starttls")]);
        let said = serde_json::to_value(&run).unwrap();
        assert_eq!(said["egress_ports"], json!([{ "port_field": "server_port", "default_ports": [993, 995, 2993, 4993], "security": "tls" }, { "port": 587, "security": "smtp_starttls" }]));
        assert_eq!(serde_json::from_value::<PluginExecution>(said.clone()).unwrap(), run);
        // A hub from before says neither, and a plugin that declares none
        // leaves both out.
        let mut older = said;
        for key in ["egress_ports", "exec_helpers"] {
            older.as_object_mut().unwrap().remove(key);
        }
        let older = serde_json::from_value::<PluginExecution>(older).unwrap();
        assert!(older.egress_ports.is_empty() && older.exec_helpers.is_empty());
        let plain = serde_json::to_value(execution_of(&custom_entry(&manifest("com.example.weatherdesk").to_string(), &Catalog::default()).unwrap().manifest)).unwrap();
        assert!(plain.get("egress_ports").is_none() && plain.get("exec_helpers").is_none(), "{plain}");
        // The owner's row alone says them.
        let plugin = stored("com.example.mailroom", &text);
        assert_eq!(plugin_row(&plugin, &entry, true)["execution"]["exec_helpers"], json!(["trivy", "printenv"]));
        assert!(plugin_row(&plugin, &entry, false).get("execution").is_none());

        // Unchecked: a preset beside the field is said too, what is no port
        // is not, and a way that does not ask for the port gives none.
        let mut odd = mail.clone();
        odd["auth"]["providers"][0]["preset"] = json!({ "server_port": "1993" });
        odd["auth"]["providers"][1]["fields"][1]["options"] = json!([
            { "value": "a", "label": "A", "set": { "server_port": 70000 } },
            { "value": "b", "label": "B", "set": { "server_port": "imaps" } },
            { "value": "c", "label": "C", "set": { "server_port": 0 } }
        ]);
        let ports = |raw: &Value| execution_of(&IntegrationManifest::from_json(&raw.to_string()).unwrap()).egress_ports;
        assert_eq!(ports(&odd)[0], field("server_port", &[993, 1993, 995], "tls"));
        odd["auth"]["providers"][1]["fields"] = json!([]);
        odd["auth"]["providers"][1]["preset"] = json!({ "server_port": 6993 });
        assert_eq!(ports(&odd)[0], field("server_port", &[993, 1993], "tls"));

        // Nor is one a call from elsewhere is refused, or has already:
        // wherever it is written, beside one that is said.
        for (default, said) in [(0, vec![]), (443, vec![]), (22, vec![]), (993, vec![993])] {
            let mut fills = mail.clone();
            fills["auth"]["providers"].as_array_mut().unwrap().truncate(1);
            fills["auth"]["providers"][0]["fields"] = json!([host(default)]);
            assert_eq!(ports(&fills)[0], field("server_port", &said, "tls"), "default {default}");
            fills["auth"]["providers"][0]["preset"] = json!({ "server_port": 443 });
            fills["auth"]["providers"][0]["fields"] = json!([
                host(default),
                { "name": "plan", "label": "Plan", "type": "select", "options": [
                    { "value": "a", "label": "A", "set": { "server_port": 22 } },
                    { "value": "b", "label": "B", "set": { "server_port": "443" } },
                    { "value": "c", "label": "C", "set": { "server_port": 0 } },
                    { "value": "d", "label": "D", "set": { "server_port": 2993 } }
                ] }
            ]);
            let said: Vec<u16> = said.into_iter().chain([2993]).collect();
            assert_eq!(ports(&fills)[0], field("server_port", &said, "tls"), "default {default}, with choices");
        }

        // Neither is for an MCP server: refused, and unchecked never said.
        for mut server in [mcp_manifest("com.example.askdesk"), remote_manifest("com.example.notes")] {
            server["runtime"]["exec_helpers"] = json!(["node"]);
            server["runtime"]["egress_ports"] = json!([{ "port": 993, "security": "tls" }]);
            let why = custom_entry(&server.to_string(), &Catalog::default()).unwrap_err();
            assert!(why.contains("runtime.exec_helpers is for runtime.mode cli alone") && why.contains("runtime.egress_ports is for runtime.mode cli alone"), "{why}");
            let run = execution_of(&IntegrationManifest::from_json(&server.to_string()).unwrap());
            assert!(run.exec_helpers.is_empty() && run.egress_ports.is_empty(), "{:?}", run.mode);
        }
    }

    /// The local sockets a call from elsewhere may connect to
    /// (`permissions.unix_sockets`) are said to the owner, as written and in
    /// the manifest's order, and to nobody else; an MCP server names none.
    #[test]
    fn declared_unix_sockets_are_said_to_the_owner_alone() {
        let sockets = ["~/.daemon/app.sock", "/var/run/app.sock"];
        let mut desk = manifest("com.example.weatherdesk");
        let plain = serde_json::to_value(execution_of(&custom_entry(&desk.to_string(), &Catalog::default()).unwrap().manifest)).unwrap();
        assert!(plain.get("unix_sockets").is_none(), "{plain}");
        desk["permissions"]["unix_sockets"] = json!(sockets);
        let text = desk.to_string();
        let entry = custom_entry(&text, &Catalog::default()).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(execution_of(&entry.manifest).unix_sockets, sockets);
        let plugin = stored("com.example.weatherdesk", &text);
        assert_eq!(plugin_row(&plugin, &entry, true)["execution"]["unix_sockets"], json!(sockets));
        assert!(plugin_row(&plugin, &entry, false).get("execution").is_none());
        for mut server in [mcp_manifest("com.example.askdesk"), remote_manifest("com.example.notes")] {
            server["permissions"]["unix_sockets"] = json!(sockets);
            let why = custom_entry(&server.to_string(), &Catalog::default()).unwrap_err();
            assert!(why.contains("permissions.unix_sockets is for runtime.mode cli alone"), "{why}");
            assert!(execution_of(&IntegrationManifest::from_json(&server.to_string()).unwrap()).unix_sockets.is_empty());
        }
    }

    /// m5: a kept MCP server that no longer passes its checks is still
    /// listed as an MCP server; m3: a custom connection whose plugin is not
    /// kept at all is listed as an error, removable.
    #[test]
    fn a_broken_mcp_plugin_stays_one_and_an_orphan_connection_is_an_error_row() {
        let text = mcp_manifest("com.example.askdesk").to_string();
        let mut raw = serde_json::to_value(stored("com.example.askdesk", &text)).unwrap();
        raw["manifest_sha256"] = json!("sha256:00");
        let broken = Broken::of(raw, "its kept manifest does not match its hash".into());
        let row = broken_row(&broken, "com.example.askdesk");
        assert_eq!((row["type"].as_str(), row["state"].as_str()), (Some("mcp"), Some("error")), "{row}");
        let cli = Broken::of(json!({ "id": "com.example.odd" }), "it does not read".into());
        assert_eq!(broken_row(&cli, "com.example.odd")["type"], "cli");

        let orphan = orphan_row("com.example.lost", Some(&node()));
        assert_eq!((orphan["state"].as_str(), orphan["error"].as_str(), orphan["node"].as_str()), (Some("error"), Some(ORPHAN_SAYS), Some(node().to_string().as_str())));
        assert!(orphan_row("com.example.lost", None).get("node").is_none());
    }

    /// Anyone but the owner reads the approved plugins alone, and never
    /// where a file is on the owner's machine; ids are found in any case.
    #[test]
    fn only_the_owner_reads_plugins_in_test_and_their_files() {
        let plugins = CustomPlugins::in_memory();
        plugins.add(stored("com.example.weatherdesk", &manifest("com.example.weatherdesk").to_string())).unwrap();
        let mut second = manifest("com.example.second");
        second["binary_name"] = json!("second");
        plugins.add(stored("com.example.second", &second.to_string())).unwrap();
        plugins.update(" COM.Example.Second ", |p| p.state = CustomPluginState::Ok).unwrap().unwrap();
        assert!(plugins.get("Com.Example.Weatherdesk").is_some());
        let owners = plugins.rows(true);
        assert_eq!(owners.len(), 2);
        assert!(owners.iter().all(|r| r.get("file").is_some()));
        let others = plugins.rows(false);
        assert_eq!(others.len(), 1);
        assert_eq!((others[0]["id"].as_str(), others[0]["state"].as_str()), (Some("com.example.second"), Some("ok")));
        assert!(others[0].get("file").is_none(), "{:?}", others[0]);
    }

    /// `itm_01MA85Y23D7AG8RQ3F2D99Z2J1` (N1, #33296): Pill's installs are
    /// one flat `bin/` folder, so a plugin of the owner's whose install
    /// links a program there may never take a name a built-in runs from it
    /// (`gh`, in any case or with `.exe`; a built-in's pinned JAR), nor,
    /// when added, another kept plugin's; the planner refuses it again. A
    /// plugin that links nothing there (a system binary) may name one.
    #[test]
    fn a_plugins_program_never_takes_a_built_ins_name_in_pills_installs() {
        use crate::integrations::{bin_collision, plan_install};
        let release = |binary: &str| -> Value {
            let mut m = manifest("com.example.ghost");
            m["binary_name"] = json!(binary);
            m
        };
        // M1 (#41958): Windows drops a trailing dot, so `gh.` is written as
        // `gh` and `gh.exe.` as `gh.exe`.
        for name in ["gh", "GH", "gh.exe", "Gh.EXE", "gh.", "GH.exe."] {
            let why = custom_entry(&release(name).to_string(), catalog()).unwrap_err();
            assert!(why.contains(name) && why.contains("GitHub") && why.contains("a name of its own"), "{name}: {why}");
        }
        // N1 (#30437): the same tool's name is not the plugin's to change, so
        // the ways to run it without installing it are said too.
        assert_eq!(
            custom_entry(&release("gh").to_string(), catalog()).unwrap_err(),
            "gh is a program GitHub looks for in Pill's installs. To run it, use GitHub or a copy the machine already has (install.strategy system_binary). To install another: give your plugin's program a name of its own (binary_name)"
        );
        // Minor 1 (#98386): Trivy's own, though Prowler, which only calls it,
        // comes first.
        let why = custom_entry(&release("trivy").to_string(), catalog()).unwrap_err();
        assert!(why.starts_with("trivy is a program Trivy looks for") && why.contains("To run it, use Trivy or a copy"), "{why}");
        // An npm install's program, by its command alone: Perplexity's.
        let mut npm = mcp_manifest("com.example.askdesk");
        npm.as_object_mut().unwrap().remove("binary_name");
        npm["runtime"]["command"] = json!("perplexity-mcp");
        assert!(custom_entry(&npm.to_string(), catalog()).unwrap_err().contains("perplexity-mcp"));
        // Linked nowhere in Pill's installs: found on the PATH as any program is.
        let mut system = release("gh");
        system["install"] = json!({ "strategy": "system_binary", "package_spec": "gh", "no_auto_update": true });
        custom_entry(&system.to_string(), catalog()).unwrap_or_else(|why| panic!("{why}"));
        // Nor does Homebrew's (M3, #30437), which goes on the PATH alone.
        let mut brew = release("gh");
        brew["install"] = json!({ "strategy": "brew_fallback", "package_spec": "gh", "version": "2.80.0", "no_auto_update": true });
        custom_entry(&brew.to_string(), catalog()).unwrap_or_else(|why| panic!("{why}"));
        // Names of its own, or one only alike (`ghx`, `gh2`): kept.
        for name in ["ghost", "ghx", "gh2", "weatherdesk"] {
            custom_entry(&release(name).to_string(), catalog()).unwrap_or_else(|why| panic!("{name}: {why}"));
        }

        // A built-in's pinned JAR, by the name its install links.
        let mut jar = custom_entry(&release("tool").to_string(), &Catalog::default()).unwrap();
        jar.id = "mustang".into();
        jar.manifest.id = "dev.pill.mustang".into();
        jar.manifest.tier = pill_plugin::integration::IntegrationTier::OpenSourceCli;
        jar.manifest.binary_name = Some("Mustang-CLI-2.27.0.jar".into());
        jar.manifest.runtime.command = Some("java".into());
        let built_ins = Catalog::of([jar]);
        let why = custom_entry(&release("mustang-cli-2.27.0.JAR").to_string(), &built_ins).unwrap_err();
        assert!(why.contains("a name of its own"), "{why}");
        // Its interpreter is never looked for in Pill's installs, but a
        // plugin's own `java` there is refused all the same.
        assert!(custom_entry(&release("java").to_string(), &built_ins).is_err());

        // P2-1 (#41958): a built-in's `runtime.exec_helpers` are looked for
        // in Pill's installs first too, and let into its runs' sandbox.
        let mut scanner = custom_entry(&release("scanner").to_string(), &Catalog::default()).unwrap();
        scanner.id = "scanner".into();
        scanner.manifest.id = "dev.pill.scanner".into();
        scanner.manifest.tier = pill_plugin::integration::IntegrationTier::OpenSourceCli;
        scanner.manifest.runtime.exec_helpers = vec!["scanhelper".into()];
        let built_ins = Catalog::of([scanner]);
        let why = custom_entry(&release("SCANHELPER").to_string(), &built_ins).unwrap_err();
        assert!(why.contains("SCANHELPER") && why.contains("a name of its own"), "{why}");
        assert!(why.contains("To run it, use a copy the machine already has"), "a helper is not what the integration is for: {why}");
        custom_entry(&release("scanhelper2").to_string(), &built_ins).unwrap_or_else(|why| panic!("{why}"));

        // Email and Calendar & Contacts name Pill's own `pill-printenv`, and a
        // machine from before it is sent the system's `printenv`, found in
        // Pill's installs first: no plugin links either there.
        for name in ["pill-printenv", "printenv", "PRINTENV.exe"] {
            let why = custom_entry(&release(name).to_string(), catalog()).unwrap_err();
            assert!(why.contains("a name of its own"), "{name}: {why}");
        }

        // The planner, however the entry was made.
        let mut posing = custom_entry(&release("ghost").to_string(), catalog()).unwrap();
        posing.manifest.binary_name = Some("gh".into());
        assert!(plan_install(&posing).unwrap_err().contains("a name of its own"));
        assert!(bin_collision(&posing.manifest, std::iter::once(&posing)).is_none(), "never itself");

        // Another of the owner's plugins, when added.
        let plugins = CustomPlugins::in_memory();
        plugins.add(stored("com.example.ghost", &release("ghost").to_string())).unwrap();
        let mut second = release("GHOST");
        second["id"] = json!("com.example.shadow");
        // M2 (#41958): said before it is added, and told from a hub that
        // failed to keep it by its end.
        let shadow = custom_entry(&second.to_string(), catalog()).unwrap();
        assert!(plugins.program_taken(&shadow.manifest, ClashTold::Owner).is_some_and(|why| why.contains("Weatherdesk")));
        // To a thread, one in test is not there; approved, it is.
        assert_eq!(plugins.program_taken(&shadow.manifest, ClashTold::Thread), None, "one in test is never named to a thread");
        plugins.update("com.example.ghost", |plugin| plugin.state = CustomPluginState::Ok).unwrap().expect("kept");
        assert!(plugins.program_taken(&shadow.manifest, ClashTold::Thread).is_some_and(|why| why.contains("Weatherdesk")));
        plugins.update("com.example.ghost", |plugin| plugin.state = CustomPluginState::Test).unwrap().expect("kept");
        let ghost = plugins.kept_as("com.example.ghost").unwrap().unwrap().entry(catalog()).unwrap();
        assert!(plugins.program_taken(&ghost.manifest, ClashTold::Owner).is_none(), "never itself");
        let why = plugins.add(stored("com.example.shadow", &second.to_string())).unwrap_err();
        assert!(why.contains("Weatherdesk") && why.ends_with(crate::integrations::BIN_COLLISION_FIX), "{why}");
        // Added for a thread: refused all the same, in test or approved,
        // before it is added and as it is, with neither its name nor its id.
        for state in [CustomPluginState::Test, CustomPluginState::Ok] {
            plugins.update("com.example.ghost", |plugin| plugin.state = state).unwrap().expect("kept");
            let checked = plugins.program_taken(&shadow.manifest, ClashTold::ThreadsAdd).expect("refused");
            let added = plugins.add_telling(stored("com.example.shadow", &second.to_string()), ClashTold::ThreadsAdd).unwrap_err();
            assert_eq!(checked, added);
            assert!(added.starts_with("GHOST is a program another of the owner's plugins") && added.ends_with(crate::integrations::BIN_COLLISION_FIX), "{added}");
            assert!(!added.contains("Weatherdesk") && !added.contains("com.example"), "{added}");
        }
        assert!(plugins.get("com.example.shadow").is_none());
        // Minor 2 (#98386): a name too long to say twice is cut, and never
        // the fix after it: Settings shows 320 characters (`SAID_MOST`,
        // pluginFault.ts), here with the longest program's name too.
        let longest = "g".repeat(64);
        let endless = "Wétterdesk".repeat(12);
        for (program, name, whole) in [("ghost", "Weatherdesk for the North Atlantic", true), ("ghost", endless.as_str(), false), (longest.as_str(), endless.as_str(), false)] {
            let mut long = release(program);
            long["name"] = json!(name);
            let long = custom_entry(&long.to_string(), catalog()).unwrap_or_else(|why| panic!("{why}"));
            let mut other = release(program);
            other["id"] = json!("com.example.shadow");
            let other = custom_entry(&other.to_string(), catalog()).unwrap();
            let why = bin_collision(&other.manifest, std::iter::once(&long)).expect("refused");
            assert!(why.chars().count() <= 320 && why.ends_with(crate::integrations::BIN_COLLISION_FIX), "{}: {why}", why.chars().count());
            assert_eq!(why.matches(name).count(), if whole { 2 } else { 0 }, "{why}");
            assert_eq!(why.matches("... ").count(), if whole { 0 } else { 2 }, "{why}");
        }
        second["binary_name"] = json!("shadow");
        plugins.add(stored("com.example.shadow", &second.to_string())).unwrap();
    }

    /// A plugin whose interpreter runs its package's own script (`node
    /// ./server.js`) is planned with its package folder (its file's, on its
    /// own machine), as an MCP server's session, a CLI's run and its path
    /// check alike; its pinned words are never a subcommand; Python's `-m
    /// module` and a built-in carry none.
    #[test]
    fn a_pinned_script_plugin_is_planned_with_its_own_package_folder() {
        use pill_proto::integrations_exec::InstallStep;
        let pinned = |mut manifest: Value, command: &str, args: Value| -> Entry {
            manifest.as_object_mut().unwrap().remove("binary_name");
            manifest["install"] = json!({ "strategy": "system_binary", "package_spec": command, "no_auto_update": true });
            manifest["runtime"]["command"] = json!(command);
            manifest["runtime"]["args"] = args;
            let id = manifest["id"].as_str().unwrap().to_owned();
            stored(&id, &manifest.to_string()).entry(catalog()).unwrap_or_else(|why| panic!("{why}"))
        };
        let mcp = pinned(mcp_manifest("com.example.nodemcp"), "node", json!(["./server.js"]));
        assert_eq!(mcp.package_dir.as_deref(), Some("/home/sam/weatherdesk"));
        let run = crate::integrations::plan_mcp_run(&mcp, None).unwrap();
        assert_eq!((run.program.as_str(), run.fixed_args.as_slice(), run.package_dir.as_deref()), ("node", &["./server.js".to_owned()][..], Some("/home/sam/weatherdesk")));
        assert!(run.proxied, "an any_node server is held in the OS's sandbox");
        let install = crate::integrations::plan_install(&mcp).unwrap();
        assert!(matches!(&install.step, InstallStep::PathCheck { program: Some(program), fixed_args, .. } if program == "node" && fixed_args == &["./server.js".to_owned()]), "{install:?}");

        let cli = pinned(manifest("com.example.nodecli"), "node", json!(["./cli.js", "--no-color"]));
        let run = crate::integrations::plan_run(&cli, "default", &["list".to_owned()]).unwrap();
        assert_eq!(run.package_dir.as_deref(), Some("/home/sam/weatherdesk"));
        assert_eq!(run.fixed_args, ["./cli.js", "--no-color"]);
        assert!(crate::integrations::plan_run(&cli, "default", &["listen".to_owned()]).unwrap_err().contains("blocked"));

        let module = pinned(mcp_manifest("com.example.pymcp"), "python3", json!(["-m", "weather_mcp"]));
        let run = crate::integrations::plan_mcp_run(&module, None).unwrap();
        assert_eq!((run.fixed_args.as_slice(), run.package_dir.as_deref()), (&["-m".to_owned(), "weather_mcp".to_owned()][..], None));

        let mut built_in = mcp_manifest("com.example.plain");
        built_in.as_object_mut().unwrap().remove("binary_name");
        let plain = stored("com.example.plain", &built_in.to_string()).entry(catalog()).unwrap();
        assert_eq!(crate::integrations::plan_mcp_run(&plain, None).unwrap().package_dir, None, "a program that pins no script carries none");

        assert_eq!(package_dir_of("/home/sam/weatherdesk/pill-plugin.json").as_deref(), Some("/home/sam/weatherdesk"));
        assert_eq!(package_dir_of("C:\\Users\\sam\\desk\\pill-plugin.json").as_deref(), Some("C:\\Users\\sam\\desk"));
        assert_eq!(package_dir_of("/pill-plugin.json"), None);
        assert_eq!(package_dir_of("pill-plugin.json"), None);
    }

    /// An approved plugin reloaded in place: the new one in force and kept
    /// over a restart; one in test, one changed since, one of another id and
    /// one that does not pass a new plugin's checks each refused, the old
    /// one still in force.
    #[test]
    fn a_plugin_is_reloaded_whole_or_not_at_all() {
        const ID: &str = "com.example.weatherdesk";
        let dir = std::env::temp_dir().join(format!("pill-custom-plugins-reload-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        let plugins = CustomPlugins::open(&dir);
        plugins.add(stored(ID, &manifest(ID).to_string())).unwrap();
        let mut edited = manifest(ID);
        edited["runtime"]["args"] = json!(["--quiet"]);
        let edited = edited.to_string();
        let to = |was: &StoredCustomPlugin, text: &str| StoredCustomPlugin { manifest_sha256: sha256_of(text), manifest_json: text.to_owned(), ..was.clone() };

        let test = plugins.get(ID).unwrap();
        plugins.reload(&test, to(&test, &edited)).unwrap_err();
        let (was, ()) = plugins.update(ID, |kept| kept.state = CustomPluginState::Ok).unwrap().unwrap();
        plugins.reload(&test, to(&was, &edited)).unwrap_err();
        let other = manifest("com.example.other").to_string();
        plugins.reload(&was, to(&was, &other)).unwrap_err();
        // A new plugin's checks, not a kept one's: a safety note is one line.
        let mut lines = manifest(ID);
        lines["agent_hints"]["safety_notes"] = json!(["one\ntwo"]);
        plugins.reload(&was, to(&was, &lines.to_string())).unwrap_err();
        assert_eq!(plugins.get(ID).as_ref(), Some(&was));

        let now = to(&was, &edited);
        plugins.reload(&was, now.clone()).unwrap();
        for plugins in [plugins, CustomPlugins::open(&dir)] {
            assert_eq!(plugins.get(ID).as_ref(), Some(&now));
            assert_eq!(plugins.for_agents().get(ID).unwrap().manifest.runtime.args, ["--quiet"]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A member's ask says the hosts a hosted server's addresses are called
    /// at.
    #[test]
    fn an_asks_preview_says_what_the_owners_list_does() {
        let hosted = |url: Option<&str>, servers: &[&str]| hosts_of(&PluginExecution { remote_mcp_url: url.map(Into::into), remote_mcp_servers: servers.iter().map(|url| (*url).to_owned()).collect(), ..PluginExecution::default() });
        assert_eq!(hosted(Some("https://MCP.Weather.example/mcp"), &[]), ["mcp.weather.example"]);
        assert_eq!(hosted(Some("https://mcp.weather.example:443/mcp"), &[]), ["mcp.weather.example"]);
        assert_eq!(hosted(Some("https://mcp.weather.example:8443"), &[]), ["mcp.weather.example:8443"]);
        assert_eq!(hosted(Some("https://github.com@elsewhere.example/mcp"), &[]), ["github.com@elsewhere.example"], "whole, never the name it poses as");
        assert_eq!(hosted(Some("https://{endpoint}/mcp"), &[]), ["{endpoint}"]);
        assert_eq!(hosted(Some("https://a.example/1"), &["https://a.example/1", "https://a.example/2", "https://b.example/"]), ["a.example", "b.example"], "each once");
        assert_eq!(hosted(None, &[]), Vec::<String>::new());
    }
}
