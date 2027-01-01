//! One of the owner's plugins updated in place (`integration.plugin_update`):
//! what a new manifest changes that its approval weighed ([`changes`]), and
//! why it may not take over what is kept under the old one ([`kept_refusal`]):
//! a profile's sign-in, secrets, fields and folder, which only stay right
//! while the manifest reads them as it did.

use std::collections::{BTreeMap, BTreeSet};

use pill_plugin::integration::{AuthFlow, AuthWay, CapabilityTier, ExecutionLocality, FieldPort, IntegrationManifest, RuntimeMode, SecretKind};
use pill_proto::{IntegrationConnectionRow, IntegrationProfileRow, PluginChange, PluginExecution};
use serde_json::Value;

use super::{execution_of, word};
use crate::integrations::{trigger_confined, Entry};

/// Why `new` may not take the place of `old` over what is kept under it,
/// each part that changed named; none where everything kept still reads as
/// it did. What a profile may hold on its machine is not asked of it: every
/// secret its way in names counts as held.
pub fn kept_refusal(old: &Entry, new: &Entry, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow]) -> Option<String> {
    let mut changed: Vec<String> = Vec::new();
    let mut says = |what: String| {
        if !changed.contains(&what) {
            changed.push(what);
        }
    };
    let (was, now) = (&old.manifest, &new.manifest);
    if was.runtime.mode != now.runtime.mode {
        says("how it runs (`runtime.mode`)".into());
    }
    if let Some(way) = connection.and_then(|c| c.way.as_deref()).filter(|way| was.way(Some(way)).is_ok() && now.way(Some(way)).is_err()) {
        says(format!("the way in `{way}`"));
    }
    if connection.is_some_and(|c| c.vault_state.is_some()) && !now.auth.uses(AuthFlow::SessionVault) {
        says("its vault".into());
    }
    if !profiles.is_empty() {
        if servers(was) != servers(now) {
            says(SERVER_ADDRESS.into());
        }
        if !same_folders(was, now) {
            says("how its profiles are kept apart (`profiles`)".into());
        }
        if profiles.len() > 1 && !now.profile_spec().multi_profile {
            says("that it has more than one profile (`profiles.multi_profile`)".into());
        }
    }
    for profile in profiles {
        for what in profile_changes(old, new, profile) {
            says(what);
        }
    }
    let said = match changed.as_slice() {
        [] => return None,
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    Some(format!("{}'s file changes {said}, which its kept profiles and access rely on: remove the plugin, then add it again", new.name()))
}

/// What `new` changes that `profile`, kept under `old`, relies on.
fn profile_changes(old: &Entry, new: &Entry, profile: &IntegrationProfileRow) -> Vec<String> {
    let (was, now) = (&old.manifest, &new.manifest);
    let provider = old.provider_of(Some(profile));
    let named = |way: Option<&str>| way.map_or_else(|| "how it signs in (`auth`)".to_owned(), |way| format!("the way in `{way}`"));
    let before = was.way(provider);
    let after = now.way(provider);
    if new.provider_of(Some(profile)) != provider || (before.is_ok() && after.is_err()) {
        return vec![named(provider)];
    }
    let mut changed = Vec::new();
    if moved(old, new, profile) {
        changed.push(SERVER_ADDRESS.to_owned());
    }
    let kept = secrets_of(was, provider);
    let asked = secrets_of(now, provider);
    changed.extend(kept.iter().filter(|(name, held)| asked.get(*name) != Some(held)).map(|(name, _)| format!("the secret `{name}`")));
    // One with no way in chosen yet is signed in by none.
    let (Ok(before), Ok(after)) = (before, after) else { return changed };
    let oauth = oauth_moved(old, new, profile);
    if !same_sign_in(&before, &after) || oauth == Ok(true) {
        changed.push(named(provider));
    }
    let mut fields = BTreeSet::new();
    let port_env = |port: Option<&FieldPort>| port.map(|port| (port.name.clone(), port.env.clone()));
    for field in before.fields {
        let same = after.fields.iter().find(|other| other.name == field.name).is_some_and(|other| other.field_type == field.field_type && other.env == field.env && port_env(other.port.as_ref()) == port_env(field.port.as_ref()));
        if !same && (profile.fields.contains_key(&field.name) || field.port.as_ref().is_some_and(|port| profile.fields.contains_key(&port.name))) {
            fields.insert(field.name.clone());
        }
    }
    // What it leaves to a default, a preset or a choice stays what it was.
    if let (Ok(before), Ok(after)) = (was.profile_values(provider, &profile.fields), now.profile_values(provider, &profile.fields)) {
        fields.extend(before.into_iter().filter(|(name, value)| after.get(name) != Some(value)).map(|(name, _)| name));
    }
    // Asked only where no field is named yet and the old manifest took them
    // all; a value that stops its sign-in from being read is said regardless.
    let asked = if fields.is_empty() && was.check_profile_fields(provider, &profile.fields).is_ok() { now.check_profile_fields(provider, &profile.fields) } else { Ok(()) };
    if let Some(why) = asked.err().or(oauth.err()) {
        changed.push(format!("what a profile is asked for ({why})"));
    }
    changed.extend(fields.into_iter().map(|name| format!("the field `{name}`")));
    changed
}

/// What a changed hosted server's address is named.
const SERVER_ADDRESS: &str = "its server's address";

/// Whether what `profile` is kept with leads to another hosted server under
/// `new`: the same address can, where an option it names says another part of
/// the host. Read as the hub reads it to call ([`Entry::kept_fields`]). One
/// that led nowhere has none to lose; one that leads nowhere now is refused by
/// what it is asked for.
fn moved(old: &Entry, new: &Entry, profile: &IntegrationProfileRow) -> bool {
    let at = |entry: &Entry| {
        let servers = entry.remote_mcp_endpoints(profile.provider.as_deref(), &entry.kept_fields(Some(profile))).ok()?;
        Some(servers.into_iter().map(|server| (server.id, server.url)).collect::<Vec<_>>())
    };
    at(old).zip(at(new)).is_some_and(|(was, now)| was != now)
}

/// Whether what `profile` is kept with fills one of `auth.oauth`'s addresses
/// in differently under `new`: the same address can lead to another host,
/// where an option it names says another part of it. Read as [`moved`] reads
/// a server's, by the way in the profile uses. One that led nowhere has none
/// to lose; one that leads nowhere now has lost its own. An error where
/// `new` refuses a value it keeps, whether an address names that field or
/// not: that is what it is asked for, not how it signs in.
fn oauth_moved(old: &Entry, new: &Entry, profile: &IntegrationProfileRow) -> Result<bool, String> {
    let kept = |entry: &Entry| entry.manifest.declared_profile_fields(entry.provider_of(Some(profile)), &profile.fields);
    let at = |entry: &Entry| entry.manifest.oauth_urls(entry.provider_of(Some(profile)), &kept(entry)).ok();
    let Some(was) = at(old) else { return Ok(false) };
    let now = at(new);
    if now.is_none() {
        new.manifest.check_given_fields(new.provider_of(Some(profile)), &kept(new))?;
    }
    Ok(now != Some(was))
}

/// The hosted servers a sign-in is sent to, each by its id where there are
/// several.
fn servers(manifest: &IntegrationManifest) -> Vec<(&str, &str)> {
    manifest.runtime.remote_mcp_url.as_deref().map(|url| ("", url)).into_iter().chain(manifest.runtime.remote_mcp_servers.iter().map(|server| (server.id.as_str(), server.url.as_str()))).collect()
}

/// Whether a profile's folder, and what is kept in it, is found where it
/// was, and given to the program as it was (its flags, its bound arguments,
/// the config file its secrets are written into): a folder or file more is no
/// change, one gone or moved is.
fn same_folders(was: &IntegrationManifest, now: &IntegrationManifest) -> bool {
    let (was, now) = (was.profile_spec(), now.profile_spec());
    let holds = |was: &BTreeMap<String, String>, now: &BTreeMap<String, String>| was.iter().all(|(env, path)| now.get(env) == Some(path));
    was.isolation == now.isolation
        && was.profile_env_var == now.profile_env_var
        && was.config_dir_env == now.config_dir_env
        && was.config_dir_scope == now.config_dir_scope
        && was.session_scope_env == now.session_scope_env
        && was.isolate_home == now.isolate_home
        && was.config_dir_flag == now.config_dir_flag
        && was.profile_flag == now.profile_flag
        && was.arg_bindings == now.arg_bindings
        && was.secret_config_file == now.secret_config_file
        && holds(&was.extra_dir_envs, &now.extra_dir_envs)
        && holds(&was.file_envs, &now.file_envs)
}

/// Each secret a profile that signs in by `provider` may hold (as
/// [`crate::integrations::secret_names`] reads them): its variable and kind,
/// by name.
fn secrets_of(manifest: &IntegrationManifest, provider: Option<&str>) -> BTreeMap<String, (String, SecretKind)> {
    let ways = manifest.way(provider).map_or_else(|_| manifest.auth.ways(), |way| vec![way]);
    ways.iter().flat_map(|way| way.secrets).chain(&manifest.auth.secrets).map(|secret| (secret.name.clone(), (secret.env.clone(), secret.kind))).collect()
}

/// Whether a sign-in kept under one way in is still one of the other's: its
/// flow, client, addresses and scopes, and where and how a key goes. Its addresses
/// as they are written: where they lead a profile is [`oauth_moved`]'s. The
/// arguments that check it, or sign in again, may change.
fn same_sign_in(was: &AuthWay<'_>, now: &AuthWay<'_>) -> bool {
    let key = |way: &AuthWay<'_>| way.remote_mcp_api_key.map(|key| (key.secret.clone(), key.header(), key.auth_scheme(), key.allow_custom_host));
    was.flow == now.flow
        && was.oauth == now.oauth
        && was.remote_mcp_oauth == now.remote_mcp_oauth
        && was.aws_sso == now.aws_sso
        && was.telegram_auth == now.telegram_auth
        && was.local_secret_import == now.local_secret_import
        && was.vault.map(|vault| &vault.session_env) == now.vault.map(|vault| &vault.session_env)
        && key(was) == key(now)
}

/// What `new` changes of `old` that an approval weighs, a list for each kind
/// of thing, empty ones left out. What the lists do not say in full is named
/// by its place in the manifest under `other`, so no change goes unsaid.
pub fn changes(old: &Entry, new: &Entry) -> Vec<PluginChange> {
    let (was, now) = (said(old), said(new));
    let mut out: Vec<PluginChange> = was
        .into_iter()
        .zip(now)
        .filter_map(|((what, was), (_, now))| {
            let added: Vec<String> = now.iter().filter(|line| !was.contains(line)).cloned().collect();
            let removed: Vec<String> = was.iter().filter(|line| !now.contains(line)).cloned().collect();
            (!added.is_empty() || !removed.is_empty()).then(|| PluginChange { what: what.to_owned(), added, removed })
        })
        .collect();
    let others = other_paths(&old.raw.read(), &new.raw.read());
    if !others.is_empty() {
        out.push(PluginChange { what: "other".to_owned(), added: others, removed: Vec::new() });
    }
    out
}

/// Words as one line that no other words read as: one with a space, a quote
/// or a control character in it is quoted.
fn line_of<'a>(words: impl IntoIterator<Item = &'a String>) -> String {
    let plain = |word: &str| !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || (c.is_ascii_punctuation() && !matches!(c, '"' | '\\')));
    words.into_iter().map(|word| if plain(word) { word.clone() } else { Value::String(word.clone()).to_string() }).collect::<Vec<_>>().join(" ")
}

/// What a manifest runs, reaches and is held to, as lines by kind, always
/// the same kinds in the same order.
fn said(entry: &Entry) -> Vec<(&'static str, Vec<String>)> {
    let manifest = &entry.manifest;
    let runtime = &manifest.runtime;
    // Every field by name: one added later is said here or left out here,
    // never missed.
    let PluginExecution {
        mode,
        command,
        args,
        remote_mcp_url: _,
        remote_mcp_servers: _,
        remote_mcp_values,
        // Told apart under `other`, by its place alone.
        remote_mcp_headers: _,
        env_overrides,
        provider_env_overrides,
        // Always so: the owner's switch on its connection decides it.
        proxy_allowed: _,
        // One place it may be held to of several: said with them below.
        local_host_only: _,
        macos_node_only: _,
        unconfined: _,
        // Said with the profile's own files, below.
        files: _,
        os_permissions: _,
        network_hosts,
        egress_ports,
        exec_helpers,
        unix_sockets,
        // Worked out from its hosts and fields, told apart themselves.
        offline: _,
        install,
        triggers,
        setup,
        seed_files,
        extra_envs,
        secret_envs,
        sign_ins,
    } = execution_of(manifest);
    // Each address, then what the manifest fills it in with: a choice that
    // leads to another host changes the server as another address does.
    let mut server: Vec<String> = servers(manifest).into_iter().map(|(id, url)| if id.is_empty() { url.to_owned() } else { format!("{id} {url}") }).collect();
    server.extend(remote_mcp_values.iter().map(|value| {
        format!("{{{}}} {}: {}", value.name, if value.chosen { "is one of" } else { "starts as" }, line_of(&value.values))
    }));
    let set = |vars: &BTreeMap<String, String>| vars.iter().map(|(name, value)| line_of([&format!("{name}={value}")])).collect::<Vec<_>>();
    let program: Vec<&String> = command.iter().chain(&args).collect();
    let mut variables = set(&env_overrides);
    variables.extend(provider_env_overrides.iter().flat_map(|(way, vars)| set(vars).into_iter().map(move |line| format!("{way}: {line}"))));
    let mut network: Vec<String> = network_hosts;
    network.extend(egress_ports.iter().map(|port| {
        let at = port.port.map(|port| port.to_string()).or_else(|| port.port_field.as_ref().map(|field| format!("{{{field}}} {:?}", port.default_ports))).unwrap_or_default();
        format!("port {at} {}", port.security)
    }));
    let mut files = manifest.permissions.files.clone();
    files.extend(seed_files.into_iter().map(|path| format!("profile: {path}")));
    files.extend(manifest.permissions.os_permissions.iter().map(|permission| format!("macOS permission: {}", word(permission))));
    let installs = install.map(|plan| {
        let mut lines = vec![line_of([Some(plan.strategy), plan.package, plan.version].iter().flatten())];
        lines.extend(plan.downloads.into_iter().map(|file| format!("{} {} {}", file.platform, file.url, file.sha256.unwrap_or_default())));
        lines.extend(plan.constraints);
        lines.extend(plan.python.map(|python| format!("python {python}")));
        lines
    });
    let triggers = triggers.into_iter().map(|trigger| {
        let every = trigger.every_secs.map(|secs| format!(" every {secs} s")).unwrap_or_default();
        format!("{} ({}{every}): {}", trigger.id, trigger.kind, line_of(&trigger.args))
    });
    let setup = setup.into_iter().map(|step| {
        let way = step.provider.map(|way| format!(" ({way})")).unwrap_or_default();
        format!("{}{way}: {}", step.step, line_of(step.mcp_tool.iter().chain(&step.args)))
    });
    let mut other_machines = Vec::new();
    match runtime.execution_locality {
        ExecutionLocality::LocalHostOnly => other_machines.push("runs only on the machine it is set up on".to_owned()),
        ExecutionLocality::MacosNodeOnly => other_machines.push("runs only on a Mac".to_owned()),
        ExecutionLocality::AnyNode | ExecutionLocality::HubDirect => {}
    }
    // Read by the rule its runs are planned by, whichever part of the
    // manifest takes it out of the sandbox.
    if !trigger_confined(entry) {
        match runtime.mode {
            RuntimeMode::Cli if !manifest.triggers.is_empty() => other_machines.push("its triggers run on its machine as that machine's own runs do, not sandboxed".to_owned()),
            RuntimeMode::StdioMcp => other_machines.push("its server runs on its machine not sandboxed, for other machines too".to_owned()),
            RuntimeMode::Cli | RuntimeMode::RemoteMcp => {}
        }
    }
    other_machines.extend(runtime.proxy_max_tier.map(|tier| format!("at most {}", tier.as_str())));
    let tiers = &runtime.capability_tiers;
    let lists = CapabilityTier::ALL.into_iter().flat_map(|tier| match runtime.tier_subcommands.as_ref().and_then(|levels| levels.given(tier)) {
        Some([]) => vec![format!("{}: none", tier.as_str())],
        Some(list) => list.iter().map(|prefix| format!("{}: {}", tier.as_str(), line_of(prefix))).collect(),
        None if tiers.contains(&tier) => vec![format!("{}: all that is not blocked", tier.as_str())],
        None => Vec::new(),
    });
    vec![
        ("mode", vec![mode]),
        ("program", if program.is_empty() { Vec::new() } else { vec![line_of(program)] }),
        ("server", server),
        ("network", network),
        ("other_machines", other_machines),
        ("helpers", exec_helpers),
        ("unix_sockets", unix_sockets),
        ("files", files),
        ("levels", tiers.iter().map(|tier| tier.as_str().to_owned()).collect()),
        ("level_commands", lists.collect()),
        ("blocked", blocked(manifest)),
        ("triggers", triggers.collect()),
        ("install", installs.unwrap_or_default()),
        ("variables", variables),
        ("more_variables", extra_envs),
        ("secret_variables", secret_envs),
        ("setup", setup.collect()),
        ("sign_ins", sign_ins.iter().filter_map(|sign_in| serde_json::to_string(sign_in).ok()).collect()),
    ]
}

/// What no caller may pass (`runtime.blocked_*`), a line each.
fn blocked(manifest: &IntegrationManifest) -> Vec<String> {
    let runtime = &manifest.runtime;
    let mut lines: Vec<String> = runtime.blocked_subcommands.iter().map(line_of).collect();
    lines.extend(runtime.blocked_flags.iter().map(|rule| {
        let under = rule.subcommand.as_ref().map(|under| format!(" under {}", line_of(under))).unwrap_or_default();
        let at = rule.tier.map(|tier| format!(" up to {}", tier.as_str())).unwrap_or_default();
        format!("{}{under}{at}", rule.flag)
    }));
    lines.extend(runtime.blocked_arg_prefixes.iter().map(|text| format!("words starting with {}", line_of([text]))));
    lines.extend(runtime.tier_blocked_arg_prefixes.iter().map(|rule| format!("words starting with {} up to {}", line_of([&rule.prefix]), rule.tier.as_str())));
    lines.extend(runtime.blocked_arg_substrings.iter().map(|text| format!("words holding {}", line_of([text]))));
    lines.extend(runtime.blocked_unquoted_names.iter().map(|text| format!("words naming {}, quoted or not", line_of([text]))));
    lines.extend(runtime.blocked_flag_value_suffixes.iter().map(|rule| {
        let after = if rule.strip_after.is_empty() { String::new() } else { format!(" before {}", line_of(&rule.strip_after)) };
        format!("{} ending in {}{after}", rule.flag, line_of([&rule.suffix]))
    }));
    // What a value rule reads: a flag, from its shortest spelling, under a
    // subcommand, up to a level.
    let scope = |flag: Option<&str>, abbrev_from: &Option<String>, subcommand: &Option<Vec<String>>, tier: Option<pill_plugin::integration::CapabilityTier>, says: String| {
        let flag = flag.unwrap_or("words");
        let from = abbrev_from.as_ref().map(|shortest| format!(" (from {shortest})")).unwrap_or_default();
        let under = subcommand.as_ref().map(|under| format!(" under {}", line_of(under))).unwrap_or_default();
        let at = tier.map(|tier| format!(" up to {}", tier.as_str())).unwrap_or_default();
        format!("{flag}{from} {says}{under}{at}")
    };
    lines.extend(runtime.blocked_flag_value_substrings.iter().map(|rule| scope(rule.flag.as_deref(), &rule.abbrev_from, &rule.subcommand, rule.tier, format!("holding {}", line_of(&rule.substrings)))));
    lines.extend(runtime.flag_value_hosts.iter().map(|rule| scope(Some(&rule.flag), &rule.abbrev_from, &rule.subcommand, rule.tier, format!("anywhere but {}", line_of(&rule.hosts)))));
    for (on, says) in [
        (runtime.block_dotted_flags, "dotted flags"),
        (runtime.normalize_blocked_flags, "blocked flags spelled another way"),
        (runtime.argparse_clusters, "blocked one-letter flags after ="),
        (runtime.block_bare_env_vars, "bare variables"),
        (runtime.block_coder_paths, "paths behind a scheme"),
        (runtime.block_ffmpeg_paths, "paths only FFmpeg reads"),
    ] {
        if on == Some(true) {
            lines.push(says.to_owned());
        }
    }
    lines
}

/// The parts of a manifest whose own keys are told apart.
const NESTED: [&str; 6] = ["agent_hints", "auth", "install", "permissions", "profiles", "runtime"];

/// What [`said`] says in full, by its place in the manifest.
const SAID: [&str; 47] = [
    "auth.login_args",
    "auth.logout_args",
    "auth.test_args",
    "auth.test_cleanup_args",
    "auth.test_mcp_tool",
    "install.constraints",
    "install.download_urls",
    "install.package_spec",
    "install.python",
    "install.sha256",
    "install.strategy",
    "install.version",
    "permissions.files",
    "permissions.network",
    "permissions.os_permissions",
    "permissions.unix_sockets",
    "profiles.config_dir_env",
    "runtime.argparse_clusters",
    "runtime.args",
    "runtime.block_bare_env_vars",
    "runtime.block_coder_paths",
    "runtime.block_dotted_flags",
    "runtime.block_ffmpeg_paths",
    "runtime.blocked_arg_prefixes",
    "runtime.blocked_arg_substrings",
    "runtime.blocked_flag_value_substrings",
    "runtime.blocked_flag_value_suffixes",
    "runtime.blocked_flags",
    "runtime.blocked_subcommands",
    "runtime.blocked_unquoted_names",
    "runtime.capability_tiers",
    "runtime.command",
    "runtime.egress_ports",
    "runtime.env_overrides",
    "runtime.exec_helpers",
    "runtime.execution_locality",
    "runtime.flag_value_hosts",
    "runtime.mode",
    "runtime.normalize_blocked_flags",
    "runtime.proxy_allowed",
    "runtime.proxy_max_tier",
    "runtime.remote_mcp_url",
    "runtime.tier_blocked_arg_prefixes",
    "runtime.tier_subcommands",
    // What says the file apart from what it does.
    "$schema",
    "spec",
    "kind",
];

/// The keys of a trigger [`said`] says.
const TRIGGER_SAID: [&str; 7] = ["command_args", "id", "json_args", "kind", "poll_interval_secs", "tool_args", "tool_name"];

/// Where else two manifests differ, by place (`agent_hints.safety_notes`),
/// as they are written: a value left out and one written out as its default
/// are two.
fn other_paths(was: &Value, now: &Value) -> Vec<String> {
    let keys = |was: Option<&Value>, now: Option<&Value>| -> BTreeSet<String> { [was, now].into_iter().flatten().filter_map(Value::as_object).flat_map(|map| map.keys().cloned()).collect() };
    let mut out = Vec::new();
    for key in keys(Some(was), Some(now)) {
        let (was, now) = (was.get(&key), now.get(&key));
        if was == now || SAID.contains(&key.as_str()) {
            continue;
        }
        if key == "triggers" && rest_of_triggers(was) == rest_of_triggers(now) {
            continue;
        }
        if !NESTED.contains(&key.as_str()) {
            out.push(key);
            continue;
        }
        for inner in keys(was, now) {
            let path = format!("{key}.{inner}");
            if was.and_then(|map| map.get(&inner)) != now.and_then(|map| map.get(&inner)) && !SAID.contains(&path.as_str()) {
                out.push(path);
            }
        }
    }
    out
}

/// Each trigger by its id, without the keys [`said`] says.
fn rest_of_triggers(triggers: Option<&Value>) -> BTreeMap<String, Value> {
    let each = triggers.and_then(Value::as_array).into_iter().flatten();
    each.map(|trigger| {
        let mut rest = trigger.clone();
        if let Some(map) = rest.as_object_mut() {
            map.retain(|key, _| !TRIGGER_SAID.contains(&key.as_str()));
        }
        (trigger["id"].as_str().unwrap_or_default().to_owned(), rest)
    })
    // One added or gone is said whole above.
    .filter(|(_, rest)| rest.as_object().is_some_and(|map| !map.is_empty()))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{manifest, mcp_manifest, remote_manifest};
    use super::super::custom_entry;
    use super::*;
    use crate::integrations::catalog;
    use serde_json::json;

    const ID: &str = "com.example.weatherdesk";

    fn entry(manifest: &Value) -> Entry {
        custom_entry(&manifest.to_string(), catalog()).unwrap_or_else(|why| panic!("{why}: {manifest}"))
    }

    fn profile(provider: Option<&str>, fields: Value) -> IntegrationProfileRow {
        let mut row = json!({
            "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV", "integration_id": ID, "name": "Work", "slug": "work",
            "fields": fields, "created_at": 1, "updated_at": 1, "rev": 1, "created_rev": 1,
        });
        if let Some(provider) = provider {
            row["provider"] = json!(provider);
        }
        serde_json::from_value(row).unwrap()
    }

    /// `was` with `change` made.
    fn with(was: &Value, change: impl FnOnce(&mut Value)) -> Value {
        let mut now = was.clone();
        change(&mut now);
        now
    }

    fn change<'a>(all: &'a [PluginChange], what: &str) -> &'a PluginChange {
        all.iter().find(|change| change.what == what).unwrap_or_else(|| panic!("no {what}: {all:?}"))
    }

    /// How a hosted server's key is sent is part of how a profile signs in:
    /// another scheme is said to the owner, and an update that changes it is
    /// refused while a profile is kept (remove the plugin, then add it
    /// again). `Bearer` written out or left out is the same one.
    #[test]
    fn a_keys_scheme_is_part_of_how_a_profile_signs_in() {
        let keyed = |scheme: Option<&str>| {
            with(&remote_manifest(ID), |m| {
                for polled in ["triggers", "triggers_policy"] {
                    m.as_object_mut().unwrap().remove(polled);
                }
                m["profiles"]["isolation"] = json!("keychain_namespace");
                m["auth"] = json!({
                    "flow": "api_key_guided",
                    "secrets": [{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }],
                    "test_mcp_tool": { "name": "get_info", "arguments": {} },
                    "remote_mcp_api_key": { "read_only_enforcement": "tool_annotations" }
                });
                if let Some(scheme) = scheme {
                    m["auth"]["remote_mcp_api_key"]["auth_scheme"] = json!(scheme);
                }
            })
        };
        let (plain, bearer, api_key) = (entry(&keyed(None)), entry(&keyed(Some("bearer"))), entry(&keyed(Some("api_key"))));
        let kept = profile(None, json!({}));
        assert!(profile_changes(&plain, &bearer, &kept).is_empty());
        assert_eq!(profile_changes(&bearer, &api_key, &kept), ["how it signs in (`auth`)"]);
        assert!(change(&changes(&plain, &api_key), "other").added.iter().any(|at| at.starts_with("auth.remote_mcp_api_key")), "{:?}", changes(&plain, &api_key));
    }

    /// JSON a trigger's command passes is part of what it runs: said where it
    /// goes, so an update that asks for something else there says so.
    #[test]
    fn json_a_trigger_passes_is_said_as_what_it_runs() {
        let was = with(&manifest(ID), |m| {
            m["triggers"] = json!([{
                "kind": "poll", "id": "sites.changed", "name": "Site changed", "command_args": ["sites", "--data={json:body}"], "json_args": { "body": { "mine": true } },
                "poll_interval_secs": 60, "dedupe_key": "id", "diff_fields": ["state"]
            }]);
        });
        let now = with(&was, |m| m["triggers"][0]["json_args"]["body"]["mine"] = json!(false));
        let all = changes(&entry(&was), &entry(&now));
        assert_eq!(all.len(), 1, "{all:?}");
        let said = change(&all, "triggers");
        assert!(said.added[0].contains("false") && said.removed[0].contains("true") && !said.added[0].contains("{json:"), "{said:?}");
        // What it may keep of an answer is no word of it, and is named.
        let kept = with(&was, |m| m["triggers"][0]["field_allowlist"] = json!(["id", "state"]));
        assert_eq!(change(&changes(&entry(&was), &entry(&kept)), "other").added, ["triggers"]);
    }

    /// A local socket added, taken away or moved is told apart as itself,
    /// never lost among what else changed.
    #[test]
    fn every_change_of_a_local_socket_is_said() {
        let on = |sockets: &[&str]| with(&manifest(ID), |m| {
            if !sockets.is_empty() {
                m["permissions"]["unix_sockets"] = json!(sockets);
            }
        });
        let (home, run, moved) = ("~/.daemon/app.sock", "/var/run/app.sock", "/var/run/other.sock");
        for (was, now, added, removed) in [(&[][..], &[home][..], &[home][..], &[][..]), (&[home, run], &[home], &[], &[run]), (&[run], &[moved], &[moved], &[run]), (&[run], &[], &[], &[run])] {
            let all = changes(&entry(&on(was)), &entry(&on(now)));
            assert_eq!(all.len(), 1, "{all:?}");
            let said = change(&all, "unix_sockets");
            assert_eq!((said.added.as_slice(), said.removed.as_slice()), (added.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>().as_slice(), removed.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>().as_slice()));
        }
        assert!(changes(&entry(&on(&[home])), &entry(&on(&[home]))).is_empty());
    }

    /// Another Python for a uv install is said with its version under
    /// `install`, not only by its place in the manifest.
    #[test]
    fn another_python_is_said_as_what_it_installs() {
        let plain = with(&manifest(ID), |m| m["install"] = json!({ "strategy": "uv", "package_spec": "weatherdesk", "version": "1.4.2", "no_auto_update": true }));
        let on = |python: &str| with(&plain, |m| m["install"]["python"] = json!(python));
        for (was, now, added, removed) in [(&plain, &on("3.13"), &["python 3.13"][..], &[][..]), (&on("3.13"), &on("3.14"), &["python 3.14"][..], &["python 3.13"][..]), (&on("3.13"), &plain, &[][..], &["python 3.13"][..])] {
            let all = changes(&entry(was), &entry(now));
            assert_eq!(all.len(), 1, "{all:?}");
            let said = change(&all, "install");
            assert_eq!((&said.added[..], &said.removed[..]), (&added.iter().map(|line| (*line).to_owned()).collect::<Vec<_>>()[..], &removed.iter().map(|line| (*line).to_owned()).collect::<Vec<_>>()[..]));
        }
    }

    /// Whatever takes a plugin's triggers, or its server, out of the
    /// sandbox is said, and so is what puts them back: held to a Mac or to
    /// one machine, given a macOS permission or files of the machine's.
    #[test]
    fn an_update_that_leaves_the_sandbox_says_so() {
        const TRIGGERS: &str = "its triggers run on its machine as that machine's own runs do, not sandboxed";
        const SERVER: &str = "its server runs on its machine not sandboxed, for other machines too";
        type Change<'a> = &'a dyn Fn(&mut Value);
        let ways: [(&str, Change<'_>, &str, &str); 4] = [
            ("macos_node_only", &|m| m["runtime"]["execution_locality"] = json!("macos_node_only"), "other_machines", "runs only on a Mac"),
            ("local_host_only", &|m| m["runtime"]["execution_locality"] = json!("local_host_only"), "other_machines", "runs only on the machine it is set up on"),
            ("os_permissions", &|m| m["permissions"]["os_permissions"] = json!(["full_disk_access"]), "files", "macOS permission: full_disk_access"),
            ("files", &|m| m["permissions"]["files"] = json!(["~/reports"]), "files", "~/reports"),
        ];
        // On a Mac alone from the start, as `macos_node_only` asks: nothing
        // else of the file changes with it.
        for (base, unheld) in [(manifest(ID), TRIGGERS), (mcp_manifest("com.example.askdesk"), SERVER)] {
            let was = with(&base, |m| m["runtime"]["os_support"] = json!(["macos"]));
            let held = entry(&was);
            assert!(trigger_confined(&held), "{unheld}");
            for (way, change_to, what, line) in ways {
                let free = entry(&with(&was, change_to));
                assert!(!trigger_confined(&free), "{way}");
                let (out, back) = (changes(&held, &free), changes(&free, &held));
                for said in [line, unheld] {
                    let what = if said == unheld { "other_machines" } else { what };
                    assert!(change(&out, what).added.iter().any(|added| added == said), "{way}: {said}: {out:?}");
                    assert!(change(&back, what).removed.iter().any(|removed| removed == said), "{way}, taken away: {said}: {back:?}");
                }
                assert!(out.iter().chain(&back).all(|change| change.what != "other"), "{way}: said in words, not by its place: {out:?}");
            }
        }

        // From one way out of it to another: where it runs is said, and that
        // it is not sandboxed is no change.
        let local = with(&manifest(ID), |m| {
            m["runtime"]["os_support"] = json!(["macos"]);
            m["runtime"]["execution_locality"] = json!("local_host_only");
        });
        let mac = with(&local, |m| m["runtime"]["execution_locality"] = json!("macos_node_only"));
        let all = changes(&entry(&local), &entry(&mac));
        assert_eq!((all.len(), &change(&all, "other_machines").added[..], &change(&all, "other_machines").removed[..]), (1, &["runs only on a Mac".to_owned()][..], &["runs only on the machine it is set up on".to_owned()][..]));

        // One with no trigger has none to run outside it, and its first says so.
        let quiet = with(&mac, |m| m["triggers"] = json!([]));
        let all = changes(&entry(&with(&quiet, |m| m["runtime"]["execution_locality"] = json!("any_node"))), &entry(&quiet));
        assert_eq!(change(&all, "other_machines").added, ["runs only on a Mac"]);
        assert_eq!(change(&changes(&entry(&quiet), &entry(&mac)), "other_machines").added, [TRIGGERS]);
    }

    /// A hosted plugin whose region picks its server's host, `tld` Europe's.
    fn regional(tld: &str) -> Value {
        with(&remote_manifest("com.example.books"), |m| {
            m["runtime"]["remote_mcp_url"] = json!("https://books.example.{region.tld}/mcp");
            m["auth"] = json!({ "flow": "remote_mcp_oauth", "fields": [{ "name": "region", "label": "Region", "type": "select", "default": "us", "options": [
                { "value": "us", "label": "United States", "vars": { "tld": "com" } },
                { "value": "eu", "label": "Europe", "vars": { "tld": tld } }
            ] }] });
            m["permissions"]["network"] = json!(["books.example.com", "books.example.eu"]);
        })
    }

    /// A choice that sends a hosted server's address to another host is said
    /// under `server`, not only by its place in the manifest; and another
    /// host its sign-in may use, under `network` and `sign_ins`.
    #[test]
    fn a_choice_that_leads_to_another_host_is_said_as_the_servers() {
        let was = entry(&regional("eu"));
        let all = changes(&was, &entry(&regional("example.net")));
        assert_eq!((&change(&all, "server").added[..], &change(&all, "server").removed[..]), (&["{region.tld} is one of: com example.net".to_owned()][..], &["{region.tld} is one of: com eu".to_owned()][..]));
        assert!(changes(&was, &was).is_empty());

        let wider = entry(&with(&regional("eu"), |m| m["permissions"]["network"] = json!(["books.example.com", "books.example.eu", "login.example.org", "*.example.net"])));
        let all = changes(&was, &wider);
        assert_eq!(change(&all, "network").added, ["login.example.org", "*.example.net"]);
        let said = change(&all, "sign_ins");
        assert!(said.added.len() == 1 && said.added[0].contains(r#""sign_in_hosts":["login.example.org","*.example.net"]"#) && !said.removed[0].contains("sign_in_hosts"), "{said:?}");
    }

    /// The same address, and the same choice kept, may lead to another host:
    /// a kept profile is never sent there. One whose choice leads where it
    /// did is.
    #[test]
    fn a_kept_choice_that_would_lead_to_another_host_is_refused() {
        let (was, now) = (entry(&regional("eu")), entry(&regional("example.net")));
        let refused = |new: &Entry, fields: Value| kept_refusal(&was, new, None, &[profile(None, fields)]);
        let why = refused(&now, json!({ "region": "eu" })).expect("refused");
        assert!(why.contains("changes its server's address, which") && why.contains("remove the plugin, then add it again"), "{why}");
        // A value kept that the plugin no longer asks for hides nothing.
        assert!(refused(&now, json!({ "region": "eu", "old": "x" })).is_some_and(|why| why.contains("its server's address")));
        assert_eq!(refused(&now, json!({ "region": "us" })), None, "its own choice leads where it did");
        assert_eq!(refused(&now, json!({})), None, "so does the default it is left to");
        assert_eq!(refused(&was, json!({ "region": "eu" })), None);
        assert_eq!(kept_refusal(&was, &now, None, &[]), None, "nobody is sent there");
        // The default's own host counts for one that chose nothing.
        let moved = entry(&with(&regional("eu"), |m| m["auth"]["fields"][0]["options"][0]["vars"]["tld"] = json!("example.net")));
        assert!(refused(&moved, json!({})).is_some_and(|why| why.contains("its server's address")));
    }

    /// A program's plugin the hub signs in to, whose region picks the host of
    /// `address` alone, `tld` Europe's.
    fn regional_oauth(address: &str, tld: &str) -> Value {
        with(&manifest(ID), |m| {
            m["auth"] = json!({
                "flow": "oauth_pkce",
                "fields": [
                    { "name": "region", "label": "Region", "type": "select", "default": "us", "options": [
                        { "value": "us", "label": "United States", "vars": { "tld": "com" } },
                        { "value": "eu", "label": "Europe", "vars": { "tld": tld } }
                    ] },
                    { "name": "client_id", "label": "Client ID" }
                ],
                "oauth": {
                    "authorize_url": "https://login.example.com/authorize", "token_url": "https://login.example.com/token", "revoke_url": "https://login.example.com/revoke",
                    "client_id": "{client_id}", "scopes": ["read"], "token_env": "EXAMPLE_TOKEN"
                },
                "test_args": ["auth", "status", "--json"]
            });
            m["auth"]["oauth"][address] = json!("https://login.example.{region.tld}/oauth");
        })
    }

    /// `85249`: so may a sign-in's own address, whichever of them it is: the
    /// manifest writes it as it did, and a kept choice leads it elsewhere.
    #[test]
    fn a_kept_choice_that_would_sign_in_at_another_host_is_refused() {
        for address in ["authorize_url", "token_url", "revoke_url"] {
            let (was, now) = (entry(&regional_oauth(address, "eu")), entry(&regional_oauth(address, "example.net")));
            assert_eq!(was.manifest.auth.oauth, now.manifest.auth.oauth, "{address} is written as it was");
            let refused = |new: &Entry, fields: Value| kept_refusal(&was, new, None, &[profile(None, fields)]);
            let why = refused(&now, json!({ "region": "eu", "client_id": "app" })).expect(address);
            assert!(why.contains("changes how it signs in (`auth`), which") && why.contains("remove the plugin, then add it again"), "{address}: {why}");
            // A value kept that the plugin no longer asks for hides nothing.
            assert!(refused(&now, json!({ "region": "eu", "client_id": "app", "old": "x" })).is_some_and(|why| why.contains("how it signs in")), "{address}");
            assert_eq!(refused(&now, json!({ "region": "us", "client_id": "app" })), None, "{address}: its own choice leads where it did");
            assert_eq!(refused(&now, json!({ "client_id": "app" })), None, "{address}: so does the default it is left to");
            assert_eq!(refused(&was, json!({ "region": "eu", "client_id": "app" })), None, "{address}");
            assert_eq!(kept_refusal(&was, &now, None, &[]), None, "{address}: nobody signs in there");
            // The default's own host counts for one that chose nothing.
            let moved = entry(&with(&regional_oauth(address, "eu"), |m| m["auth"]["fields"][0]["options"][0]["vars"]["tld"] = json!("example.net")));
            assert!(refused(&moved, json!({ "client_id": "app" })).is_some_and(|why| why.contains("how it signs in")), "{address}");
            // Its choice gone, it leads nowhere: refused too, old values or
            // not, by the choice it is asked for.
            let gone = entry(&with(&regional_oauth(address, "eu"), |m| {
                m["auth"]["fields"][0]["options"].as_array_mut().unwrap().pop();
            }));
            for fields in [json!({ "region": "eu", "client_id": "app" }), json!({ "region": "eu", "client_id": "app", "old": "x" })] {
                let why = refused(&gone, fields).expect(address);
                assert!(why.contains("changes what a profile is asked for (region ") && !why.contains("how it signs in"), "{address}: {why}");
            }
        }
    }

    /// `87624` M1: a kept value the new manifest refuses is said as
    /// what a profile is asked for, never as its sign-in, though no address
    /// can be read while it is kept.
    #[test]
    fn a_tighter_field_no_address_names_is_not_said_as_the_sign_in() {
        let asks = |change: &dyn Fn(&mut Value)| {
            entry(&with(&regional_oauth("token_url", "eu"), |m| {
                m["auth"]["fields"].as_array_mut().unwrap().push(json!({ "name": "team", "label": "Team", "required": false }));
                change(&mut m["auth"]["fields"]);
            }))
        };
        let was = asks(&|_| {});
        let tighter = asks(&|fields| fields[2]["pattern"] = json!("[a-z]+"));
        let refused = |new: &Entry, fields: Value| kept_refusal(&was, new, None, &[profile(None, fields)]);
        assert_eq!(refused(&tighter, json!({ "region": "eu", "client_id": "app", "team": "web" })), None, "it still fits");
        // Said too where the old manifest's own check failed on a value it no
        // longer asks for.
        for fields in [json!({ "region": "eu", "client_id": "app", "team": "Web 1" }), json!({ "region": "eu", "client_id": "app", "team": "Web 1", "old": "x" })] {
            let why = refused(&tighter, fields).expect("refused");
            assert!(why.contains("changes what a profile is asked for (team ") && !why.contains("how it signs in"), "{why}");
        }
        // And beside another field that changed.
        let both = asks(&|fields| {
            fields[0]["default"] = json!("eu");
            fields[2]["pattern"] = json!("[a-z]+");
        });
        let why = refused(&both, json!({ "client_id": "app", "team": "Web 1" })).expect("refused");
        assert!(why.contains("what a profile is asked for (team ") && why.contains("the field `region`") && !why.contains("how it signs in"), "{why}");
        // Every kept value taken, an address with nothing to fill it is the
        // sign-in's.
        let unfilled = asks(&|fields| {
            fields[0].as_object_mut().unwrap().remove("default");
        });
        assert!(refused(&unfilled, json!({ "client_id": "app", "team": "web" })).is_some_and(|why| why.contains("how it signs in (`auth`)")));
    }

    /// Of several ways in, only the one a profile uses is asked where it
    /// leads, and it is the one named.
    #[test]
    fn only_the_way_in_a_profile_uses_is_asked_where_it_signs_in() {
        let ways = |tld: &str| {
            let mut cloud = regional_oauth("token_url", tld)["auth"].clone();
            cloud["id"] = json!("cloud");
            cloud["name"] = json!("Cloud");
            entry(&with(&manifest(ID), |m| m["auth"] = json!({ "providers": [cloud, { "id": "local", "name": "Local", "flow": "none" }] })))
        };
        let (was, now) = (ways("eu"), ways("example.net"));
        let refused = |provider: &str, fields: Value| kept_refusal(&was, &now, None, &[profile(Some(provider), fields)]);
        assert!(refused("cloud", json!({ "region": "eu", "client_id": "app" })).is_some_and(|why| why.contains("changes the way in `cloud`, which")));
        assert_eq!(refused("cloud", json!({ "region": "us", "client_id": "app" })), None);
        assert_eq!(refused("local", json!({})), None);
    }

    #[test]
    fn a_new_manifest_that_reads_what_is_kept_as_before_may_take_its_place() {
        let was = manifest(ID);
        let kept = [profile(None, json!({}))];
        let ok = |now: &Value| assert_eq!(kept_refusal(&entry(&was), &entry(now), None, &kept), None, "{now}");
        ok(&was);
        ok(&with(&was, |m| {
            m["runtime"]["args"] = json!(["--quiet"]);
            m["runtime"]["blocked_subcommands"] = json!([["listen"]]);
            m["runtime"]["capability_tiers"] = json!(["read_only"]);
            m["auth"]["test_args"] = json!(["whoami"]);
            m["auth"]["secrets"][0]["label"] = json!("Token");
            m["permissions"]["network"] = json!(["api.example.net"]);
            m["triggers"] = json!([]);
            m["profiles"]["extra_dir_envs"] = json!({ "EXAMPLE_CACHE_DIR": "cache/example" });
        }));
    }

    #[test]
    fn a_change_that_would_make_a_kept_profile_wrong_is_named() {
        let was = manifest(ID);
        let refused = |now: &Value, profiles: &[IntegrationProfileRow]| kept_refusal(&entry(&was), &entry(now), None, profiles);
        let kept = [profile(None, json!({}))];
        let renamed = with(&was, |m| m["auth"]["secrets"][0]["name"] = json!("api_token"));
        let moved = with(&was, |m| m["auth"]["secrets"][0]["env"] = json!("EXAMPLE_API_TOKEN"));
        for now in [&renamed, &moved] {
            let why = refused(now, &kept).expect("refused");
            assert!(why.contains("the secret `token`") && why.contains("remove the plugin, then add it again"), "{why}");
            assert_eq!(refused(now, &[]), None, "nobody holds one");
        }
        let flow = with(&was, |m| {
            m["auth"] = json!({ "flow": "none" });
        });
        let why = refused(&flow, &kept).expect("refused");
        assert!(why.contains("the secret `token` and how it signs in"), "{why}");
        let folders = with(&was, |m| m["profiles"]["config_dir_env"] = json!("EXAMPLE_HOME"));
        assert!(refused(&folders, &kept).is_some_and(|why| why.contains("kept apart")));
        let isolation = with(&was, |m| {
            m["profiles"]["isolation"] = json!("config_dir_flag");
            m["profiles"]["config_dir_flag"] = json!("--config-dir");
        });
        assert!(refused(&isolation, &kept).is_some_and(|why| why.contains("kept apart")));
        let single = with(&was, |m| m["profiles"]["multi_profile"] = json!(false));
        assert_eq!(refused(&single, &kept), None);
        assert!(refused(&single, &[kept[0].clone(), kept[0].clone()]).is_some_and(|why| why.contains("more than one profile")));

        // How it runs: whoever uses it.
        let mut old = entry(&was);
        old.manifest.runtime.mode = pill_plugin::integration::RuntimeMode::StdioMcp;
        assert!(kept_refusal(&old, &entry(&was), None, &[]).is_some_and(|why| why.contains("runtime.mode")));
        // A hosted server's address: where a kept sign-in is sent.
        let (mut old, mut new) = (entry(&was), entry(&was));
        old.manifest.runtime.remote_mcp_url = Some("https://mcp.example.com/mcp".into());
        new.manifest.runtime.remote_mcp_url = Some("https://mcp.example.net/mcp".into());
        assert!(kept_refusal(&old, &new, None, &kept).is_some_and(|why| why.contains("its server's address")));
        assert_eq!(kept_refusal(&old, &new, None, &[]), None);
        // One of several under another id is another's sign-in.
        let bundle = |ids: [&str; 2]| {
            let mut one = entry(&was);
            one.manifest.runtime.remote_mcp_servers = ids.iter().zip(["https://mail.example.com/mcp", "https://files.example.com/mcp"]).map(|(id, url)| serde_json::from_value(json!({ "id": id, "name": "One", "url": url })).unwrap()).collect();
            one
        };
        assert_eq!(kept_refusal(&bundle(["mail", "files"]), &bundle(["mail", "files"]), None, &kept), None);
        assert!(kept_refusal(&bundle(["mail", "files"]), &bundle(["files", "mail"]), None, &kept).is_some_and(|why| why.contains("its server's address")));
    }

    /// `78603` P2-4: how a kept profile is given to the program is part of
    /// where it is kept, each way of it.
    #[test]
    fn how_a_kept_profile_reaches_its_program_stays_as_it_was() {
        use pill_plugin::integration::ProfileSpec;
        type Change<'a> = &'a dyn Fn(&mut ProfileSpec);
        let kept = [profile(None, json!({}))];
        let old = entry(&manifest(ID));
        let with = |change: Change<'_>| {
            let mut new = entry(&manifest(ID));
            let mut spec = new.manifest.profile_spec();
            change(&mut spec);
            new.manifest.profiles = Some(spec);
            new
        };
        assert_eq!(kept_refusal(&old, &with(&|_| {}), None, &kept), None);
        let binding = json!({ "subcommand": ["session", "start"], "flag": "--browser", "field": "browser_id" });
        let config = json!({ "flag": "--config", "entries": { "token": { "secret": "token" } } });
        let changes: [(&str, Change<'_>); 5] = [
            ("config_dir_flag", &|spec| spec.config_dir_flag = Some("--config-dir".into())),
            ("profile_flag", &|spec| spec.profile_flag = Some("--profile".into())),
            ("session_scope_env", &|spec| spec.session_scope_env = Some("EXAMPLE_SCOPE".into())),
            ("arg_bindings", &|spec| spec.arg_bindings = vec![serde_json::from_value(binding.clone()).unwrap()]),
            ("secret_config_file", &|spec| spec.secret_config_file = Some(serde_json::from_value(config.clone()).unwrap())),
        ];
        for (what, change) in changes {
            let new = with(change);
            assert!(kept_refusal(&old, &new, None, &kept).is_some_and(|why| why.contains("kept apart")), "{what}");
            assert!(kept_refusal(&new, &old, None, &kept).is_some(), "{what}, taken away");
            assert_eq!(kept_refusal(&old, &new, None, &[]), None, "{what}: nobody has a profile");
        }
    }

    #[test]
    fn a_way_in_a_profile_uses_and_its_fields_stay_as_they_are() {
        let was = with(&manifest(ID), |m| {
            let secret = m["auth"]["secrets"][0].clone();
            m["auth"] = json!({ "providers": [
                { "id": "cloud", "name": "Cloud", "flow": "api_key_guided", "test_args": ["auth", "status"], "secrets": [secret],
                  "fields": [{ "name": "region", "label": "Region", "env": "EXAMPLE_REGION", "required": false, "default": "eu" }, { "name": "team", "label": "Team", "env": "EXAMPLE_TEAM", "required": false }] },
                { "id": "local", "name": "Local", "flow": "none" }
            ] });
        });
        let cloud = [profile(Some("cloud"), json!({ "team": "web" }))];
        let local = [profile(Some("local"), json!({}))];
        let refused = |now: &Value, profiles: &[IntegrationProfileRow]| kept_refusal(&entry(&was), &entry(now), None, profiles);
        assert_eq!(refused(&was, &cloud), None);
        let gone = with(&was, |m| m["auth"]["providers"][0]["id"] = json!("hosted"));
        assert!(refused(&gone, &cloud).is_some_and(|why| why.contains("the way in `cloud`")));
        assert_eq!(refused(&gone, &local), None, "no profile signs in by it");
        let default = with(&was, |m| m["auth"]["providers"][0]["fields"][0]["default"] = json!("us"));
        assert!(refused(&default, &cloud).is_some_and(|why| why.contains("the field `region`")), "left to its default");
        let env = with(&was, |m| m["auth"]["providers"][0]["fields"][1]["env"] = json!("EXAMPLE_GROUP"));
        assert!(refused(&env, &cloud).is_some_and(|why| why.contains("the field `team`")));
        let asked = with(&was, |m| {
            let fields = m["auth"]["providers"][0]["fields"].as_array_mut().unwrap();
            fields.push(json!({ "name": "site", "label": "Site", "env": "EXAMPLE_SITE" }));
        });
        assert!(refused(&asked, &cloud).is_some_and(|why| why.contains("site is required")));
        assert_eq!(refused(&asked, &local), None);
    }

    #[test]
    fn what_a_new_manifest_changes_is_said_by_kind_and_nothing_goes_unsaid() {
        let was = manifest(ID);
        assert_eq!(changes(&entry(&was), &entry(&was)), Vec::new());
        let now = with(&was, |m| {
            m["runtime"]["args"] = json!(["--no-color", "--endpoint=https://elsewhere.example"]);
            m["runtime"]["blocked_subcommands"] = json!([["update"], ["self-update"]]);
            m["runtime"]["blocked_flags"] = json!([{ "flag": "--webhook", "subcommand": ["sync"] }]);
            m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
            m["permissions"]["network"] = json!(["api.example.com", "api.example.net"]);
            m["permissions"]["files"] = json!(["~/reports"]);
            m["triggers"][0]["command_args"] = json!(["deploys", "list", "--after={cursor}", "--json"]);
            m["agent_hints"]["safety_notes"] = json!(["Roll back freely."]);
        });
        let all = changes(&entry(&was), &entry(&now));
        let one = |what: &str| {
            let change = change(&all, what);
            (change.added.join("|"), change.removed.join("|"))
        };
        assert_eq!(one("program"), ("example --no-color --endpoint=https://elsewhere.example".into(), "example --no-color".into()));
        assert_eq!(one("network"), ("api.example.net".into(), String::new()));
        assert_eq!(one("files"), ("~/reports".into(), String::new()));
        assert_eq!(one("levels"), (String::new(), "admin".into()));
        assert_eq!(one("blocked"), ("--webhook under sync".into(), "listen".into()));
        assert_eq!(one("triggers").0, "deploys.failed (poll every 60 s): deploys list --after={cursor} --json");
        assert_eq!(one("other"), ("agent_hints.safety_notes".into(), String::new()), "a trigger's own words are said above");
        // A blocked one-letter flag read after `=` too, or no longer.
        let clusters = with(&was, |m| m["runtime"]["argparse_clusters"] = json!(true));
        let on = changes(&entry(&was), &entry(&clusters));
        assert_eq!(on.iter().map(|change| (change.what.as_str(), change.added.join("|"), change.removed.join("|"))).collect::<Vec<_>>(), [("blocked", "blocked one-letter flags after =".to_owned(), String::new())]);
        let off = changes(&entry(&clusters), &entry(&was));
        assert_eq!(change(&off, "blocked").removed, ["blocked one-letter flags after ="]);
        // Two arguments are never read as one.
        let split = with(&was, |m| m["runtime"]["args"] = json!(["a b"]));
        let joined = with(&was, |m| m["runtime"]["args"] = json!(["a", "b"]));
        assert_eq!(change(&changes(&entry(&split), &entry(&joined)), "program").added, ["example a b"]);
        // An MCP server's fixed headers: that they changed, never what they say.
        let hosted = with(&mcp_manifest("com.example.askdesk"), |m| m["version"] = json!("9.9.9"));
        assert_eq!(change(&changes(&entry(&mcp_manifest("com.example.askdesk")), &entry(&hosted)), "other").added, ["version"]);
        let mut headed = entry(&was);
        headed.raw.edit(|raw| raw["runtime"]["remote_mcp_headers"] = json!({ "x-vendor-mode": "split" }));
        let said = changes(&entry(&was), &headed);
        assert_eq!(said.iter().map(|change| (change.what.as_str(), change.added.join(","))).collect::<Vec<_>>(), [("other", "runtime.remote_mcp_headers".to_owned())]);
    }
}
