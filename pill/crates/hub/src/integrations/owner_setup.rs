//! The owner's setup (Wave B): the catalog as Settings draws it
//! ([`client_catalog`]), a profile's secrets and an integration's install
//! planned, and the commands a screen sends that are never recorded
//! ([`unrecorded`]); and the same setup run for the owner by a thread
//! (Wave 1 parity, [`run_setup_step`]).

use super::custom_plugins::{open_privacy_pane_by, setup_command_by, SetupPin};
use super::extension_pair::{client_extension_pair_by, pair_command_by, weigh_for_thread};
use super::*;

/// Whether `args` name `what` among what their screen `draws`.
fn draws(args: &Value, what: &str) -> bool {
    args.get("draws").and_then(Value::as_array).is_some_and(|named| named.iter().any(|one| one == what))
}

/// Keeps one of the owner's plugins, in test.
pub const PLUGIN_ADD_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[1];
/// Lets agents use one of the owner's plugins, where the owner gives it.
pub const PLUGIN_APPROVE_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[2];
/// Forgets one of the owner's plugins, and its connection; its files stay.
pub const PLUGIN_REMOVE_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[3];
/// Puts one of the owner's approved plugins in force as its file says now,
/// all that is kept under it left as it is.
pub const PLUGIN_UPDATE_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[4];
/// How long an install may take on its machine: the node's own 15 minutes
/// (a download or a package manager), and room for the unpack or `uv tool
/// list` after it.
pub const INSTALL_WAIT: Duration = Duration::from_secs(17 * 60);

/// One integration as the catalog read gives it: the manifest's own words
/// for Settings (its way in in full, never a secret's value: a manifest
/// holds none), each secret's `key` its keystore name.
pub fn catalog_entry(entry: &Entry) -> Value {
    let raw = &entry.raw.read();
    let at = |key: &str| raw.get(key).cloned().unwrap_or(Value::Null);
    let runtime = raw.get("runtime").cloned().unwrap_or(Value::Null);
    let hints = raw.get("agent_hints").cloned().unwrap_or(Value::Null);
    let mut auth = at("auth");
    // Each secret's `key` (its `name`), under `auth` and each provider.
    fn keyed(secrets: Option<&mut Value>) {
        if let Some(Value::Array(secrets)) = secrets {
            for secret in secrets.iter_mut() {
                if let Some(name) = secret.get("name").cloned() {
                    secret["key"] = name;
                }
            }
        }
    }
    keyed(auth.get_mut("secrets"));
    if let Some(Value::Array(providers)) = auth.get_mut("providers") {
        for provider in providers.iter_mut() {
            keyed(provider.get_mut("secrets"));
        }
    }
    let manifest = &entry.manifest;
    // Which values name a profile's account, worked out here: the sheet
    // makes a new profile for another account rather than changing one the
    // hub would refuse ([`seeded_profile_update_ok`]).
    let mut profiles = at("profiles");
    let account = account_fields_by_way(manifest);
    if let Some(profiles) = profiles.as_object_mut() {
        // How its runs are held is Pill's own, and nothing a screen shows.
        profiles.remove("isolate_home");
        if !account.is_empty() {
            profiles.insert("account_fields".into(), json!(account));
        }
    }
    json!({
        "id": entry.id,
        "manifest_id": manifest.id,
        "name": manifest.name,
        "display_name": at("display_name"),
        "summary_line": entry.summary(),
        "category": at("category"),
        "subcategory": at("subcategory"),
        "aliases": raw.get("aliases").cloned().unwrap_or_else(|| json!([])),
        "tags": raw.get("tags").cloned().unwrap_or_else(|| json!([])),
        "about": at("about"),
        "instead": at("instead"),
        "auth": auth,
        "install": at("install"),
        "runtime": {
            "mode": runtime.get("mode").cloned().unwrap_or(Value::Null),
            "command": runtime.get("command").cloned().unwrap_or(Value::Null),
            "proxy_allowed": entry.proxy_allowed(),
            "tiers": runtime.get("capability_tiers").cloned().unwrap_or(Value::Null),
            "os_support": runtime.get("os_support").cloned().unwrap_or_else(|| json!([])),
            "local_host_only": entry.machine_local(),
            "unconfined": unconfined(manifest),
            "per_machine": entry.manifest.runtime.per_machine(),
            "proxy_opt_in": entry.manifest.runtime.proxy_allowed(),
            // Read beside `sandboxes_offline_integrations` of the machine
            // that keeps it (`node_capabilities`).
            "offline": runs_offline(manifest),
        },
        "profiles": profiles,
        "triggers": at("triggers"),
        "quick_examples": hints.get("quick_examples").cloned().unwrap_or_else(|| json!([])),
        // The one address it is at. A service of several servers
        // (`remote_mcp_servers`) is at none of them alone, so none is said:
        // `tier` and `runtime.mode` say that it is hosted.
        "official_remote_mcp": runtime.get("remote_mcp_url").cloned().unwrap_or(Value::Null),
        "retention": at("retention"),
        "agent_managed_node": hints.get("agent_managed_node").cloned().unwrap_or(Value::Null),
        "is_builtin": raw.get("built_in").and_then(Value::as_bool).unwrap_or(false),
        "program": manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()),
        "tier": at("tier"),
        "license": at("license"),
        "upstream_repo": at("upstream_repo"),
        "icon": at("icon"),
        "setup_url": at("setup_url"),
        "setup_label": at("setup_label"),
        "setup_note": at("setup_note"),
        "setup_steps": at("setup_steps"),
    })
}

/// Telegram's sign-in in the app, as the product features name it
/// ([`WayIn::offers_feature`]).
pub const IN_APP_LOGIN: &str = "telegram_in_app_login";
/// The product feature a hub offers sign-in with a pasted code by
/// (`pill_proto::features`): where it is not said, the app lists nothing that
/// signs in no other way, and an agent is not told of it (`told_of`).
pub const CODE_SIGN_IN: &str = "integration_code_sign_in";
/// Why it is refused on a hub that does not offer it ([`IN_APP_LOGIN`]).
pub const TELEGRAM_LOGIN_NOT_OFFERED: &str = "this Pill does not offer Telegram's sign-in by QR code or phone yet: paste a session string instead";

/// The program that makes a Telegram session string, run by hand: how the step
/// that gives its command is told from the others ([`before_in_app_login`]).
pub(super) const TELEGRAM_SESSION_COMMAND: &str = "telegram-mcp-generate-session";

/// Whether this hub lets a profile of `entry` sign in with `provider`: no
/// for Telegram's sign-in in the app, unless the hub offers it.
pub fn way_offered(telegram_in_app_login: bool, entry: &Entry, provider: Option<&str>) -> Result<(), String> {
    if !telegram_in_app_login && entry.manifest.way(provider).is_ok_and(|way| way.telegram_auth.is_some()) {
        return Err(TELEGRAM_LOGIN_NOT_OFFERED.to_owned());
    }
    Ok(())
}

/// Telegram's catalog entry as it was before its sign-in in the app, for a
/// hub that does not offer that ([`IN_APP_LOGIN`])
/// and so for any screen of it, an older one too: its legacy way in alone,
/// written as an integration with one way in writes it, and the steps that
/// way takes. Any other entry is left as it is. The manifest itself keeps
/// both ways, so a profile of either still runs.
pub fn before_in_app_login(entry: &Entry) -> std::borrow::Cow<'_, Entry> {
    use std::borrow::Cow;
    let auth = &entry.manifest.auth;
    let Some(legacy) = auth.legacy_provider.as_deref().filter(|_| auth.providers.iter().any(|way| way.telegram_auth.is_some())) else { return Cow::Borrowed(entry) };
    let raw = entry.raw.read();
    let way = raw.pointer("/auth/providers").and_then(Value::as_array).and_then(|ways| ways.iter().find(|way| way["id"] == legacy));
    let mut way = way.and_then(Value::as_object).cloned().unwrap_or_default();
    for of_a_choice in ["id", "name", "note"] {
        way.remove(of_a_choice);
    }
    let mut now = raw.clone();
    now["auth"] = Value::Object(way);
    now["setup_note"] = json!("Create a Telegram app for its API ID and hash, then make a session string by signing in once. Installing needs git on this machine. Connect checks the session by reading your own profile.");
    // The one step that gives the pinned command, as the manifest has it: in
    // its `copy`, or in its words. Left out, never sent empty, where no step
    // does.
    let gives = |step: &&Value| ["copy", "text"].iter().any(|part| step[*part].as_str().is_some_and(|said| said.contains(TELEGRAM_SESSION_COMMAND)));
    let makes = raw["setup_steps"].as_array().into_iter().flatten().find(gives).cloned().map(|mut step| {
        if let Some(rest) = step["text"].as_str().and_then(|text| text.strip_prefix("Then, on ")) {
            step["text"] = json!(format!("On {rest}"));
        }
        step
    });
    let first = json!({ "text": "Sign in at my.telegram.org, open API development tools and create an app. Copy its api_id and api_hash." });
    let last = json!({ "text": "Paste the API ID, the API hash and the session string it prints. Connect reads your own profile once to check them." });
    now["setup_steps"] = std::iter::once(first).chain(makes).chain([last]).collect();
    Cow::Owned(Entry { raw: now.into(), ..entry.clone() })
}

/// An entry whose member's own client comes back by how the screen is connected
/// (`auth.remote_mcp_oauth.fallback_redirect_uri`), as it was before that, for
/// an app that cannot show it ([`CATALOG_DRAWS_CONNECTED_REDIRECT`]): its
/// fallback is the address it pins, written into its steps and into a page
/// that makes the app with it (Slack's link). The sign-in such an app starts
/// is sent that very address
/// ([`crate::remote_mcp_oauth::shows_connected_redirect`]). Any other entry is
/// left as it is.
pub fn before_connected_redirect(entry: std::borrow::Cow<'_, Entry>) -> std::borrow::Cow<'_, Entry> {
    use std::borrow::Cow;
    const PUT: &str = "{redirect_uri}";
    const PUT_IN_A_LINK: &str = "%7Bredirect_uri%7D";
    fn filled(value: &mut Value, uri: &str, in_a_link: &str) {
        match value {
            Value::String(text) if text.contains(PUT) || text.contains(PUT_IN_A_LINK) => *text = text.replace(PUT_IN_A_LINK, in_a_link).replace(PUT, uri),
            Value::Array(all) => all.iter_mut().for_each(|one| filled(one, uri, in_a_link)),
            Value::Object(all) => all.values_mut().for_each(|one| filled(one, uri, in_a_link)),
            _ => {}
        }
    }
    let Some(uri) = entry.manifest.auth.remote_mcp_oauth.as_ref().and_then(|spec| spec.fallback_redirect_uri.clone()) else { return entry };
    let in_a_link = crate::file_downloads::percent_encode(&uri);
    let mut now = entry.raw.read();
    for part in ["auth", "setup_steps", "setup_note", "setup_url"] {
        if let Some(value) = now.get_mut(part) {
            filled(value, &uri, &in_a_link);
        }
    }
    if let Some(spec) = now.pointer_mut("/auth/remote_mcp_oauth").and_then(Value::as_object_mut) {
        spec.remove("fallback_redirect_uri");
        spec.insert("redirect_uri".into(), json!(uri));
    }
    Cow::Owned(Entry { raw: now.into(), ..entry.into_owned() })
}

/// The member read `integration.catalog` ([`CATALOG_READ`]): `entries`,
/// sorted by id ([`catalog_entry`]), the built-ins alone; `plugins`, always
/// said (`[]` for none): for the owner every plugin the hub keeps, in test,
/// approved or no longer passing its checks (`error`), for anyone else the
/// approved ones with no file path ([`crate::custom_plugins::CustomPlugins::rows`]);
/// and `node_capabilities`, for every
/// machine paired and not revoked (of a thread's, those its work reaches,
/// [`crate::targets::machines_reached`]): whether it holds a call from elsewhere
/// in its sandbox, whether it runs what Wave A3b-2 and B add, its system,
/// and whether it is connected now.
///
/// With `only: "node_capabilities"` it answers `node_capabilities` alone
/// (for a member, with `pinned_installs`, which a machine coming up moves too),
/// and says so (`only` given back): what a screen that already holds the
/// catalog asks again when a machine comes up or the line opens again, never
/// every manifest and plugin anew. With `only: "plugins"`, `plugins` alone the
/// same way: what a screen that draws no built-in asks as it opens. Any other
/// `only` is read as nothing and answered in full, as a hub from before answers
/// it.
///
/// `draws` names what the screen can draw that an older one cannot
/// ([`CATALOG_DRAWS_TELEGRAM_AUTH`], [`CATALOG_DRAWS_CONNECTED_REDIRECT`]); a
/// hub from before reads nothing of it.
/// A thread is given what the hub offers whether or not it says so.
pub async fn client_catalog(way: &WayIn, actor: &Actor, args: &Value) -> Result<Value, String> {
    let only = args.get("only").and_then(Value::as_str);
    if only == Some(CATALOG_ONLY_CAPABILITIES) {
        let capabilities = node_capabilities(way, actor).await?;
        let mut answer = json!({ "only": CATALOG_ONLY_CAPABILITIES, "node_capabilities": capabilities });
        with_pinned_installs(way, actor, &mut answer);
        return Ok(answer);
    }
    let plugins = plugin_rows(way, actor).await?;
    if only == Some(CATALOG_ONLY_PLUGINS) {
        return Ok(json!({ "only": CATALOG_ONLY_PLUGINS, "plugins": plugins }));
    }
    let capabilities = node_capabilities(way, actor).await?;
    // A thread draws nothing: it starts the sign-in with its own tools
    // (`integration_owner_step_start`), and learns its way's id here.
    let in_app_login = way.offers_feature(IN_APP_LOGIN) && (matches!(actor, Actor::Thread { .. }) || draws(args, CATALOG_DRAWS_TELEGRAM_AUTH));
    let connected = matches!(actor, Actor::Thread { .. }) || draws(args, CATALOG_DRAWS_CONNECTED_REDIRECT);
    let offered: Vec<&'static str> = STAGED_BUILT_IN_INTEGRATIONS.iter().map(|(_, feature)| *feature).filter(|feature| way.offers_feature(feature)).collect();
    // Off the runtime's own threads: it reads every manifest.
    let entries = tokio::task::spawn_blocking(move || {
        built_ins_passing(
            |id| !is_withheld_built_in(id, |feature| offered.contains(&feature)),
            |entry| {
                let entry = if in_app_login { std::borrow::Cow::Borrowed(entry) } else { before_in_app_login(entry) };
                let entry = if connected { entry } else { before_connected_redirect(entry) };
                catalog_entry(&entry)
            },
        )
    })
    .await
    .map_err(|err| err.to_string())?;
    let mut answer = json!({ "entries": entries, "plugins": plugins, "node_capabilities": capabilities });
    with_pinned_installs(way, actor, &mut answer);
    Ok(answer)
}

/// `integration.catalog`'s `plugins`, as `actor` is told of them.
async fn plugin_rows(way: &WayIn, actor: &Actor) -> Result<Vec<Value>, String> {
    // The owner reads every plugin kept, and where each file is; anyone else
    // the approved ones alone.
    let who = actor.clone();
    let owner = matches!(actor, Actor::Member { .. }) && way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())?;
    let mut plugins = way.custom_plugins.rows(owner);
    if owner {
        // A custom-tier connection whose plugin the hub keeps nothing of is
        // listed too, so it (and its access) can be removed.
        let connections = way.record.read(|store| store.all::<IntegrationConnectionRow>()).await.map_err(|err| err.to_string())?;
        for connection in connections.iter().filter(|connection| orphaned(way, connection)) {
            let id = connection.integration_id.to_lowercase();
            if plugins.iter().all(|row| row["id"] != id.as_str()) {
                plugins.push(crate::custom_plugins::orphan_row(&id, connection.default_node_id.as_ref()));
            }
        }
    }
    Ok(plugins)
}

/// `integration.catalog`'s `pinned_installs`, where the hub keeps
/// connected built-ins at their pins: one row per machine and plugin folder
/// ([`reconcile::PinStatus`]), sorted, for Settings to show installed
/// against pinned. Left out where the reconciler is off (or not this hub's),
/// so a screen reads nothing of it, as from a hub from before.
///
/// A member's alone: a row says which built-ins are connected and which
/// machines their profiles name, which [`crate::reads`] keeps from a thread
/// in a sealed compartment, and from any thread past a moved profile's reach.
fn with_pinned_installs(way: &WayIn, actor: &Actor, answer: &mut Value) {
    if !matches!(actor, Actor::Member { .. }) {
        return;
    }
    if let Some(status) = way.pinned_installs() {
        answer["pinned_installs"] = serde_json::to_value(status).unwrap_or_else(|_| json!([]));
    }
}

/// `integration.catalog`'s `only` that asks for `node_capabilities` alone.
pub const CATALOG_ONLY_CAPABILITIES: &str = "node_capabilities";
/// `integration.catalog`'s `only` that asks for `plugins` alone.
pub const CATALOG_ONLY_PLUGINS: &str = "plugins";

/// What each machine paired and not revoked can do with an integration, by
/// its id: `integration.catalog`'s `node_capabilities`, of those `actor` is
/// told of.
async fn node_capabilities(way: &WayIn, actor: &Actor) -> Result<serde_json::Map<String, Value>, String> {
    let told = crate::targets::machines_told(&way.record, actor).await?;
    let nodes = way.record.read(|store| store.all::<pill_proto::Node>()).await.map_err(|err| err.to_string())?;
    let files = way.files();
    let mut capabilities = serde_json::Map::new();
    for node in nodes.into_iter().filter(|node| !node.revoked && told.as_ref().is_none_or(|told| told.contains(&node.id))) {
        let (sandboxes, egress, profiles_v2, online) = files.map_or((false, false, false, false), |files| (files.sandboxes_integrations(&node.id), files.confines_integration_egress(&node.id), files.runs_integration_profiles_v2(&node.id), files.node_online(&node.id)));
        // Whether it lets in, from elsewhere, a tool that reaches no network
        // (`runtime.offline`): all Windows holds without its administrator
        // setup.
        let sandboxes_offline = files.is_some_and(|files| files.lets_tool_in(&node.id, true));
        let custom_plugins = files.is_some_and(|files| files.reads_custom_plugins(&node.id));
        // Read alone (`#17876` N5): which tier holds a call from elsewhere's
        // network there, and whether it runs a manifest's helper programs and
        // reaches its declared ports and local sockets.
        let exec_helpers = files.is_some_and(|files| files.runs_integration_exec_helpers(&node.id));
        let egress_ports = files.is_some_and(|files| files.reaches_integration_egress_ports(&node.id));
        let unix_sockets = files.is_some_and(|files| files.reaches_integration_unix_sockets(&node.id));
        let tier = files.and_then(|files| files.integration_confinement_tier(&node.id));
        // Whether a Telegram sign-in can run there: its Pill signs in itself
        // (one from before is to be updated), and holds Pill's own app (a
        // build from source holds none).
        let telegram_auth = files.is_some_and(|files| files.signs_in_telegram(&node.id));
        let telegram_app = files.is_some_and(|files| files.holds_telegram_app(&node.id));
        // Whether it looks for a sign-in already there: a sheet asks no other.
        let local_signin = files.is_some_and(|files| files.adopts_local_signins(&node.id));
        capabilities.insert(node.id.to_string(), json!({ "sandboxes_integrations": sandboxes, "sandboxes_offline_integrations": sandboxes_offline, "egress_confinement": egress, "exec_helpers": exec_helpers, "egress_ports": egress_ports, "unix_sockets": unix_sockets, "confinement_tier": tier, "profiles_v2": profiles_v2, "custom_plugins": custom_plugins, "telegram_auth": telegram_auth, "telegram_default_app": telegram_app, "local_signin_adopt": local_signin, "os": node.os, "online": online }));
    }
    Ok(capabilities)
}

/// The secrets a profile of `entry` keeps, by the manifest's name, with the
/// variable each goes in: its way in's (`provider`'s, or every way's where
/// none is chosen yet), and those `auth.secrets` names beside its
/// providers.
pub fn secret_names(entry: &Entry, provider: Option<&str>) -> BTreeMap<String, String> {
    let manifest = &entry.manifest;
    let ways = match manifest.way(provider) {
        Ok(way) => vec![way],
        Err(_) => manifest.auth.ways(),
    };
    ways.iter().flat_map(|way| way.secrets.iter()).chain(manifest.auth.secrets.iter()).map(|secret| (secret.name.clone(), secret.env.clone())).collect()
}

/// What an owner's setup step is about: the integration, the profile it
/// names (by id or slug), and the machine it runs on (the one named, else
/// the profile's or the connection's).
pub(super) struct Target {
    pub(super) entry: Entry,
    pub(super) row: Option<IntegrationProfileRow>,
    pub(super) node: NodeId,
    /// Where `row` stood as it was read, for a check of it.
    pub(super) at: Option<pill_proto::IntegrationCheckedAt>,
    /// What an order of this step is planned for.
    pub(super) planned: Planned,
}

/// A text argument, trimmed, or none.
pub(crate) fn opt_text(args: &Value, key: &str) -> Result<Option<String>, pill_proto::Rejected> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.trim().to_owned())),
        Some(_) => Err(pill_proto::Rejected::invalid(format!("`{key}` is text"))),
    }
}

/// The owner's alone ([`is_owner`]), checked before anything is read.
pub(crate) async fn owner_only(way: &WayIn, actor: &Actor, command: &str) -> Result<(), pill_proto::Rejected> {
    if !matches!(actor, Actor::Member { .. }) {
        return Err(pill_proto::Rejected::MembersOnly { command: command.to_owned() });
    }
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })? {
        return Err(pill_proto::Rejected::not_allowed("an integration's setup is the owner's alone"));
    }
    Ok(())
}

/// [`Target`] from a command's or a read's arguments: `integration_id`,
/// `profile_id` (an id or a slug; `required`: it must be named), `node_id`.
/// The owner's: every profile, whatever its reach.
pub(super) async fn target_of(way: &WayIn, args: &Value, required: bool) -> Result<Target, pill_proto::Rejected> {
    target_in(way, args, required, None).await
}

/// [`target_of`] for a thread's setup tool or ask: a profile the thread
/// does not see ([`crate::reads::thread_sees_integration_profile`]: a
/// Git-moved one past its account's reach as it was) is told as one that
/// is not there, before its machine is weighed; so is one of the owner's
/// plugins still in test, as an integration that is not there.
pub(super) async fn target_for(way: &WayIn, thread: &ThreadId, args: &Value, required: bool) -> Result<Target, pill_proto::Rejected> {
    target_in(way, args, required, Some(thread)).await
}

/// [`target_for`] where a thread asks (`by`), else [`target_of`].
pub(super) async fn target_in(way: &WayIn, args: &Value, required: bool, by: Option<&ThreadId>) -> Result<Target, pill_proto::Rejected> {
    use pill_proto::Rejected;
    let integration = opt_text(args, "integration_id")?.ok_or_else(|| Rejected::invalid("name the `integration_id`"))?.to_lowercase();
    // The owner's own setup: the built-ins and every plugin of the owner's,
    // in test or approved; for a thread, those approved alone.
    let entry = crate::remote_mcp_oauth::known_to(way, by).get(&integration).ok_or_else(|| Rejected::invalid(format!("no integration `{integration}` in the catalog")))?.clone();
    let named = opt_text(args, "profile_id")?;
    if required && named.is_none() {
        return Err(Rejected::invalid("name the `profile_id`"));
    }
    let asked = match opt_text(args, "node_id")? {
        Some(node) => Some(node.parse::<NodeId>().map_err(|_| Rejected::invalid(format!("{INVALID_ARG}: `node_id` is not a machine's id")))?),
        None => None,
    };
    let key = entry.id.clone();
    let (asked_by, by) = (by, by.cloned());
    let (row, connection) = way
        .record
        .read(move |store| {
            // Its own alone: another integration's that does not read never
            // refuses this one's step.
            let connection = store.integration_connection_of(&key)?;
            let profiles = store.integration_profiles_of(&key)?;
            let mut row = named.as_deref().map(|named| profiles.into_iter().find(|p| p.id.as_str() == named || p.slug == named));
            if let (Some(thread), Some(Some(found))) = (by.as_ref(), row.as_ref()) {
                if !crate::reads::thread_sees_integration_profile(store, thread, found)? {
                    row = Some(None);
                }
            }
            Ok((row, connection))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let row = match row {
        Some(Some(row)) => Some(row),
        Some(None) => return Err(crate::remote_mcp_key::no_profile(entry.name(), &opt_text(args, "profile_id")?.unwrap_or_default(), asked_by)),
        None => None,
    };
    let kept = pair_node(connection.as_ref(), row.as_ref());
    let at = row.as_ref().map(|row| health::checked_from(&entry, connection.as_ref(), row));
    let node = match (asked, kept) {
        // A profile's secrets and sign-in are on its own machine (its own,
        // or the connection's it inherits): never another's.
        (Some(asked), Some(kept)) if row.is_some() && asked != kept => {
            return Err(Rejected::invalid("that profile is kept on another machine: name its own, or none"));
        }
        (Some(asked), _) => asked,
        (None, Some(kept)) => kept,
        (None, None) => return Err(Rejected::invalid(format!("pick the machine {} is set up on first", entry.name()))),
    };
    let planned = Planned::setup(row.as_ref(), connection.as_ref(), &node);
    Ok(Target { entry, row, node, at, planned })
}

/// The machine of the profile kept under [`DEFAULT_PROFILE`], for a step that
/// named none and so runs in its folder: `Some(None)` where it names no
/// machine, none where there is no such profile, or one was named.
pub(super) async fn default_kept(way: &WayIn, target: &Target) -> Result<Option<Option<NodeId>>, pill_proto::Rejected> {
    if target.row.is_some() {
        return Ok(None);
    }
    let key = target.entry.id.clone();
    way.record
        .read(move |store| {
            let Some(row) = store.integration_profiles_of(&key)?.into_iter().find(|p| p.slug == DEFAULT_PROFILE) else { return Ok(None) };
            let connection = store.integration_connection_of(&row.integration_id)?;
            Ok(Some(pair_node(connection.as_ref(), Some(&row))))
        })
        .await
        .map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })
}

/// `args`, naming the profile [`DEFAULT_PROFILE`].
pub(super) fn naming_default(args: &Value) -> Value {
    let mut named = args.clone();
    named["profile_id"] = json!(DEFAULT_PROFILE);
    named
}

/// The target of an owner's step (`integration.owner_step`,
/// `integration.owner_step_start`), for a thread's setup tool (`by`) or the
/// owner's own screen (none). A step that names no profile runs in the
/// `default` folder: where a profile is kept under that slug it is that very
/// profile's, on the machine that keeps it, held to its own way in, its check
/// kept on its row, and refused once it is removed, never put back for the
/// next of that name to find. Where another machine is named it is a setup of
/// its own there, as it was. Whether one is kept is read over every profile,
/// seen by the thread or not: one it does not see ([`target_for`]) is no
/// profile to it, refused as such before its machine is weighed and
/// whichever machine is named, never run around as a bare `default` folder
/// there or on another.
pub(super) async fn owner_target_in(way: &WayIn, args: &Value, by: Option<&ThreadId>) -> Result<Target, pill_proto::Rejected> {
    let target = target_in(way, args, false, by).await?;
    let Some(kept) = default_kept(way, &target).await? else { return Ok(target) };
    let mut named = naming_default(args);
    let elsewhere = opt_text(args, "node_id")?.is_some() && kept.is_some_and(|kept| kept != target.node);
    if !elsewhere {
        return target_in(way, &named, true, by).await;
    }
    // Weighed on its own machine first: one the thread does not see is
    // refused alike whichever machine is named, so none is told apart as
    // the one that keeps it.
    if by.is_some() {
        named["node_id"] = Value::Null;
        target_in(way, &named, true, by).await?;
    }
    Ok(target)
}

/// The profile's slug on its machine.
pub(super) fn slug_of(row: Option<&IntegrationProfileRow>) -> String {
    row.map_or_else(|| DEFAULT_PROFILE.to_owned(), |row| row.slug.clone())
}

/// The owner's read `integration.profile_secrets_status`
/// ([`SECRETS_STATUS_READ`]): `{ "keys": { <name>: <kept> } }` for every
/// secret the profile's way in asks for, read from its machine; never a
/// value.
pub async fn client_secrets_status(way: &WayIn, actor: &Actor, args: &Value) -> Result<Value, String> {
    client_secrets_status_by(way, actor, None, args).await
}

/// [`client_secrets_status`] for a thread (`by`), the profile looked up as
/// the thread sees it and its machine weighed for it, or the owner's own
/// screen's (none).
pub(super) async fn client_secrets_status_by(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, args: &Value) -> Result<Value, String> {
    owner_only(way, actor, SECRETS_STATUS_READ).await.map_err(|why| why.to_string())?;
    if let Some(status) = crate::remote_mcp_key::secrets_status_by(way, by, args).await? {
        return Ok(status);
    }
    let target = target_in(way, args, true, by).await.map_err(|why| why.to_string())?;
    // One whose key the hub was to keep names no machine weighed: should it
    // be a machine's by now, that one is weighed here.
    if let Some(thread) = by {
        node_for_thread(way, thread, &target.node).await.map_err(|why| why.to_string())?;
    }
    let names = secret_names(&target.entry, target.entry.provider_of(target.row.as_ref()));
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::ProfileSecretsStatus { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()) };
    let present = match files.integration_planned(&target.node, &target.planned, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await? {
        IntegrationResult::SecretsStatus { present } => present,
        IntegrationResult::Refused { reason } => return Err(reason),
        other => return Err(format!("the machine answered something else: {}", kind(&other))),
    };
    let keys: serde_json::Map<String, Value> = names.into_iter().map(|(name, env)| (name, Value::Bool(present.contains(&env)))).collect();
    Ok(json!({ "keys": keys }))
}

/// What a machine is ordered to install for `entry`, planned from its
/// manifest's pinned `install` with the plugin's own planner
/// (`pill_plugin::installer`): a package manager's words with the
/// version's folder left for the machine to fill ([`INSTALL_DIR`]), or a
/// release's artifact for each platform it ships, its program's path in
/// the archive filled in for that platform. A custom manifest never runs
/// install scripts.
///
/// The folder it goes in ([`install_folder`]): `<plugin>/<version>`, the
/// version keyed after a `+` by what else decides what is installed
/// ([`pill_plugin::installer::install_key`]: a commit-pinned git source's
/// `<rev12>`, a uv install's `c-<digest12>` constraints, `e-<digest12>`
/// extras and `w-<digest12>` packages installed beside it (`with`), `s`
/// for npm or uv install scripts with no commit pinned, and every uv
/// install's Python last, `py<minor>`), and a
/// built-in sharing its program and `install` with other built-ins in the
/// folder of the first of them by manifest id.
pub fn plan_install(entry: &Entry) -> Result<InstallOrder, String> {
    plan_install_in(entry, catalog())
}

/// The program an entry runs, as an install links it: its `binary_name`,
/// else its `runtime.command`, a bare name ([`program_check`]).
pub(super) fn install_program(manifest: &IntegrationManifest) -> Option<String> {
    manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()).filter(|program| program_check(program).is_ok())
}

/// A program's name as Pill's own installs (`<data>/integrations/bin`) hold
/// it, for telling two apart: lower case (a Mac's disk is blind to case, so
/// a link `GH` replaces `gh`), without `.exe`, and without trailing dots
/// (Windows drops them, so `gh.` is written as `gh`, and `gh.exe.` as
/// `gh.exe`, which a spawn of `gh` tries first).
fn bin_key(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    let lower = lower.trim_end_matches('.');
    lower.strip_suffix(".exe").unwrap_or(lower).trim_end_matches('.').to_owned()
}

/// The end of every refusal [`bin_collision`] gives, for telling it (a
/// plugin's own fault) from a hub that failed to keep it.
pub const BIN_COLLISION_FIX: &str = "give your plugin's program a name of its own (binary_name)";

/// Whether `manifest`'s install links its program into Pill's own installs
/// (`bin/<program>`): a release always, an npm, uv or cargo install from
/// its own folder's `bin`. A system binary, Homebrew or a hosted server
/// links nothing there.
fn links_into_bin(manifest: &IntegrationManifest) -> bool {
    use pill_plugin::installer::InstallStrategy;
    manifest.install.as_ref().is_some_and(|install| matches!(install.strategy, InstallStrategy::GithubRelease | InstallStrategy::Npm | InstallStrategy::Uv | InstallStrategy::Cargo))
}

/// The names `manifest`'s programs are looked for by in Pill's own
/// installs, which a node searches before the `PATH` (and where a
/// built-in's pinned `-jar` JAR is found): its install's program
/// ([`install_program`]), its `runtime.command`, a system binary's
/// `package_spec`, and its `runtime.exec_helpers` (a call from elsewhere's
/// helpers, found in `bin/` first and let into the run's sandbox), each a
/// bare name, as [`bin_key`]s. One that names Pill's own `pill-printenv` holds
/// the system's `printenv` too: a machine from before Pill's own is sent that
/// name in its place
/// ([`pill_proto::integrations_exec::IntegrationRunSpec::lower_secret_env_helper`]),
/// and finds it in `bin/` first.
fn bin_names(manifest: &IntegrationManifest) -> BTreeSet<String> {
    use pill_plugin::installer::InstallStrategy;
    use pill_proto::integrations_exec::{is_secret_env_helper_name, SYSTEM_SECRET_ENV_HELPER};
    let system = manifest.install.as_ref().filter(|install| install.strategy == InstallStrategy::SystemBinary).and_then(|install| install.package_spec.clone());
    install_program(manifest)
        .into_iter()
        .chain(manifest.runtime.command.clone())
        .chain(system)
        .chain(manifest.runtime.exec_helpers.iter().cloned())
        .chain(manifest.runtime.exec_helpers.iter().any(|helper| is_secret_env_helper_name(helper)).then(|| SYSTEM_SECRET_ENV_HELPER.to_owned()))
        .filter(|name| program_check(name).is_ok())
        .map(|name| bin_key(&name))
        .collect()
}

/// `itm_01MA85Y23D7AG8RQ3F2D99Z2J1` (N1, #33296): why `manifest`, a plugin
/// of the owner's, may not install its program, if it may not. Pill's own
/// installs are one flat `bin/` folder for every integration, and a run
/// finds its program there by name alone, so a plugin whose install links
/// `bin/<name>` for a name one of `others` runs (`gh`, a built-in's pinned
/// JAR) would re-point that integration at the plugin's file, run with
/// the other's profile and secrets. `others` are the built-ins, or the
/// owner's other plugins; one of the same id is the plugin itself. None:
/// it links nothing, or nothing another runs.
///
/// A plugin for the very tool another installs cannot rename it, so what is
/// said names the other ways to run it first: that integration (where the
/// name is its own program's, not a helper's), or a `system_binary`.
pub fn bin_collision<'a>(manifest: &IntegrationManifest, others: impl IntoIterator<Item = &'a Entry>) -> Option<String> {
    let (program, other, its_own) = bin_taken_by(manifest, others)?;
    Some(bin_refused(&program, other.name(), its_own))
}

/// [`bin_collision`] among the owner's own plugins, where what is said may
/// reach a thread: that another of them has the name, never which.
pub fn bin_collision_unnamed<'a>(manifest: &IntegrationManifest, others: impl IntoIterator<Item = &'a Entry>) -> Option<String> {
    let (program, ..) = bin_taken_by(manifest, others)?;
    Some(bin_refused(&program, "another of the owner's plugins", false))
}

/// The most characters [`bin_refused`] says: what Settings shows of a
/// sentence before it cuts the end (`SAID_MOST`, `pluginFault.ts`), which
/// here is the fix.
const BIN_REFUSED_MOST: usize = 320;

/// What [`bin_collision`] says: `program` is one `whose` looks for, how to
/// run it without installing it (with `its_own`, by `whose` itself), and,
/// last, [`BIN_COLLISION_FIX`]. An owner's plugin may have a name of any
/// length: one too long for [`BIN_REFUSED_MOST`] is cut, never the fix.
fn bin_refused(program: &str, whose: &str, its_own: bool) -> String {
    let said = |whose: &str| {
        let instead = if its_own { format!("{whose} or ") } else { String::new() };
        format!("{program} is a program {whose} looks for in Pill's installs. To run it, use {instead}a copy the machine already has (install.strategy system_binary). To install another: {BIN_COLLISION_FIX}")
    };
    let room = BIN_REFUSED_MOST.saturating_sub(said("").chars().count()) / if its_own { 2 } else { 1 };
    said(&crate::projection::truncate_utf8_chars(whose, room.saturating_sub("...".len())).0)
}

/// The program `manifest`'s install links that one of `others` runs, that
/// one, and whether it is that one's own ([`install_program`]) rather than
/// a helper's or an interpreter's ([`bin_collision`]). One whose own it is
/// comes before any that only calls it: `trivy` is Trivy's, though Prowler,
/// whose helper it is, is listed first.
fn bin_taken_by<'a>(manifest: &IntegrationManifest, others: impl IntoIterator<Item = &'a Entry>) -> Option<(String, &'a Entry, bool)> {
    if !links_into_bin(manifest) {
        return None;
    }
    let program = install_program(manifest)?;
    let mine = bin_key(&program);
    let own = manifest.id.trim().to_ascii_lowercase();
    let mut calls_it = None;
    for other in others {
        if other.manifest.id.trim().to_ascii_lowercase() == own || other.id.trim().to_ascii_lowercase() == own {
            continue;
        }
        if install_program(&other.manifest).is_some_and(|theirs| bin_key(&theirs) == mine) {
            return Some((program, other, true));
        }
        if calls_it.is_none() && bin_names(&other.manifest).contains(&mine) {
            calls_it = Some(other);
        }
    }
    calls_it.map(|other| (program, other, false))
}

/// Where `entry`'s pinned install goes on a machine, as
/// `<data>/integrations/installs/<plugin>/<version>`'s two names:
///
/// - `<version>`: [`pill_plugin::installer::install_key`], the version, then
///   after a `+`, joined by `.` in this order: a commit-pinned git source's
///   `<rev12>`; a `uv` install's `constraints` as `c-<digest12>`; its
///   `package_spec`'s extras as `e-<digest12>` (the normalized set); its
///   `with` pins as `w-<digest12>`; `s` for an npm or uv install with
///   `allow_scripts` and no commit pinned; and last, for a uv install, the
///   Python it is made with as `py<minor>` (`py312`)
///   (`<version>+<rev12>.c-<digest12>.e-<digest12>.w-<digest12>.py312` with
///   all but `s`). So a new commit, a tightened dependency bound, another
///   set of extras, another pin beside it, scripts turned on or another
///   Python at the same version is installed anew, never found "there
///   already". At most 128 bytes in all, as is the plugin id
///   (`pill_proto::integrations_exec::INSTALL_COMPONENT_MAX_LEN`), as a
///   node takes; [`plan_install_in`] refuses a longer one;
/// - `<plugin>`: its manifest's id, but for a built-in (one of `built_ins`,
///   as written there, never `custom`) whose program other built-ins run
///   from an identical `install` (`nextcloud-files`, `nextcloud-talk`):
///   the least of their manifest ids, so each installs and links one
///   folder, and a second Connect finds the first's in place instead of
///   installing again and turning the program's link to its own. A custom
///   plugin, or a built-in pinned differently, keeps its own folder.
fn install_folder(entry: &Entry, built_ins: &Catalog) -> (String, Option<String>) {
    let manifest = &entry.manifest;
    let version = manifest.install.as_ref().and_then(pill_plugin::installer::install_key);
    let own = manifest.id.clone();
    let (Some(install), Some(program)) = (&manifest.install, install_program(manifest)) else { return (own, version) };
    let built_in = |other: &Entry| other.manifest.tier != IntegrationTier::Custom;
    if manifest.tier == IntegrationTier::Custom || !built_ins.get(&entry.id).is_some_and(|known| built_in(known) && known.manifest == *manifest) {
        return (own, version);
    }
    let shared = built_ins
        .iter()
        .filter(|other| built_in(other) && other.manifest.install.as_ref() == Some(install) && install_program(&other.manifest).as_deref() == Some(program.as_str()))
        .map(|other| other.manifest.id.as_str())
        .min()
        .map_or(own, str::to_owned);
    (shared, version)
}

/// [`plan_install`] with the built-ins `built_ins` ([`install_folder`]).
pub(super) fn plan_install_in(entry: &Entry, built_ins: &Catalog) -> Result<InstallOrder, String> {
    use pill_plugin::installer::{build_package_install_argv, InstallPlan, InstallStrategy, PlatformTarget, VersionCheck};
    let manifest = &entry.manifest;
    let program = install_program(manifest);
    let Some(spec) = &manifest.install else {
        return if manifest.runtime.mode == RuntimeMode::RemoteMcp {
            Ok(InstallOrder { integration_id: entry.id.clone(), plugin_id: manifest.id.clone(), program: None, version: None, step: InstallStep::Remote, os_support: os_support_of(manifest) })
        } else {
            Err(format!("{} names no install", entry.name()))
        };
    };
    if spec.allow_scripts && manifest.tier == pill_plugin::integration::IntegrationTier::Custom {
        return Err("allow_scripts is only for audited packages pill ships: a custom manifest installs with scripts off".into());
    }
    // A release's own caps (Lean's toolchain is past a machine's 512 MiB /
    // 1 GiB): an audited built-in's alone, never a custom manifest's.
    if spec.overrides_release_caps() && (!manifest.built_in || manifest.tier == pill_plugin::integration::IntegrationTier::Custom) {
        return Err(pill_plugin::installer::RELEASE_CAPS_BUILT_IN_ONLY.into());
    }
    // Packages installed beside it (`install.with`): an audited built-in's
    // alone, never a custom manifest's.
    if spec.installs_with() && (!manifest.built_in || manifest.tier == pill_plugin::integration::IntegrationTier::Custom) {
        return Err(pill_plugin::installer::UV_WITH_BUILT_IN_ONLY.into());
    }
    // Pill's own namespace (`dev.pill`, `dev.pill.*`): a built-in's alone,
    // so a custom manifest never plans into a built-in's folder.
    if pill_proto::integrations_exec::is_reserved_built_in_id(&manifest.id) && (!manifest.built_in || manifest.tier == pill_plugin::integration::IntegrationTier::Custom) {
        return Err(pill_proto::integrations_exec::reserved_id_refused());
    }
    // N1 (#33296): never a built-in's program in Pill's installs, again
    // here however the plugin's entry was made ([`bin_collision`]).
    if manifest.tier == pill_plugin::integration::IntegrationTier::Custom {
        if let Some(why) = bin_collision(manifest, built_ins.iter().filter(|other| other.manifest.tier != pill_plugin::integration::IntegrationTier::Custom)) {
            return Err(why);
        }
    }
    let dir = Path::new(PLANNED_DIR);
    let relative = |path: Option<PathBuf>| path.and_then(|path| path.strip_prefix(dir).ok().map(|rest| rest.to_string_lossy().replace('\\', "/"))).filter(|rest| !rest.is_empty());
    let step = if spec.strategy == InstallStrategy::GithubRelease {
        let mut assets = BTreeMap::new();
        for target in PlatformTarget::ALL {
            if !spec.download_urls.contains_key(&target) {
                continue;
            }
            if let InstallPlan::Download { url, sha256, asset_pattern, .. } = build_package_install_argv(spec, target, dir).map_err(|why| why.to_string())? {
                assets.insert(target.as_str().to_owned(), ReleaseAsset { url, sha256, asset_path: asset_pattern });
            }
        }
        if assets.is_empty() {
            return Err(format!("{} pins no release for any platform", entry.name()));
        }
        InstallStep::Download { assets, max_download_bytes: spec.max_download_bytes, max_unpacked_bytes: spec.max_unpacked_bytes }
    } else {
        let target = PlatformTarget::current().unwrap_or(PlatformTarget::LinuxX86_64);
        match build_package_install_argv(spec, target, dir).map_err(|why| why.to_string())? {
            InstallPlan::Command { argv, env, expected_version, version_check, bin_dir, files, .. } => {
                let argv = argv.into_iter().map(|word| on_the_wire(word, PLANNED_DIR)).collect::<Result<Vec<_>, _>>()?;
                let env = env.into_iter().map(|(name, value)| Ok((name, on_the_wire(value, PLANNED_DIR)?))).collect::<Result<BTreeMap<_, _>, String>>()?;
                let (uv_package, npm_package) = match version_check {
                    VersionCheck::UvToolList { package, .. } => (Some(package), None),
                    VersionCheck::NpmPackageJson { package } => (None, Some(package)),
                    VersionCheck::Program => (None, None),
                };
                // A uv install's `constraints.txt`, by its path in the
                // version's folder, for the machine to write there first.
                let mut kept = BTreeMap::new();
                for (path, content) in files {
                    let at = relative(Some(path.clone())).ok_or_else(|| format!("{}'s install writes {} outside its own folder", entry.name(), path.display()))?;
                    kept.insert(at, content);
                }
                InstallStep::Command { argv, env, expected_version, uv_package, npm_package, bin_dir: relative(bin_dir), files: kept }
            }
            InstallPlan::PathCheck { program: named, expected_version } => {
                let looked = named.or_else(|| program.clone());
                // An interpreter its manifest runs with a pinned script or
                // module (`node ./server.js`) is looked for with those
                // words, which the node checks again; never installed.
                let command = manifest.runtime.command();
                let fixed_args = if looked.as_deref() == Some(command) && is_interpreter(command) { manifest.runtime.args.clone() } else { Vec::new() };
                InstallStep::PathCheck { program: looked, expected_version, fixed_args }
            }
            InstallPlan::Remote => InstallStep::Remote,
            InstallPlan::Download { .. } => return Err(format!("{}'s install is not a release", entry.name())),
        }
    };
    let (plugin_id, version) = install_folder(entry, built_ins);
    // Never an order a node refuses for its folder's names (a manifest
    // checked before the cap, or made some other way): #33009 M2.
    let most = pill_proto::integrations_exec::INSTALL_COMPONENT_MAX_LEN;
    if plugin_id.len() > most {
        return Err(format!("{}'s plugin id is {} bytes: at most {most}", entry.name(), plugin_id.len()));
    }
    if let Some(version) = version.as_ref().filter(|version| version.len() > most) {
        return Err(format!("{}'s install folder name (its version and what else pins it) is {} bytes: at most {most}", entry.name(), version.len()));
    }
    Ok(InstallOrder { integration_id: entry.id.clone(), plugin_id, program, version, step, os_support: os_support_of(manifest) })
}

/// The folder an install is planned in, standing for the machine's own: an
/// absolute path where this hub runs, as the planner asks of any folder.
/// [`INSTALL_DIR`] is one on Unix; on Windows a path is absolute only with
/// its drive. Never on the wire: [`on_the_wire`] puts [`INSTALL_DIR`] back.
#[cfg(windows)]
pub(super) const PLANNED_DIR: &str = r"C:\{install_dir}";
#[cfg(not(windows))]
pub(super) const PLANNED_DIR: &str = INSTALL_DIR;

/// A word of an install planned in `planned`, as every machine reads it:
/// [`INSTALL_DIR`] in its place and `/` between the parts after it, the same
/// from a hub on any system. One that names `planned` anywhere but at its
/// start, as a folder, is refused: no machine would fill it in.
pub(super) fn on_the_wire(word: String, planned: &str) -> Result<String, String> {
    if planned == INSTALL_DIR {
        return Ok(word);
    }
    match word.strip_prefix(planned) {
        Some(rest) if (rest.is_empty() || rest.starts_with(['/', '\\'])) && !rest.contains(planned) => Ok(format!("{INSTALL_DIR}{}", rest.replace('\\', "/"))),
        None if !word.contains(planned) => Ok(word),
        _ => Err(format!("the install names its folder inside a word: {word:?}")),
    }
}

/// A manifest's `runtime.os_support` as the wire names it (`macos`,
/// `linux`, `windows`).
pub(super) fn os_support_of(manifest: &IntegrationManifest) -> Vec<String> {
    use pill_plugin::integration::OsKind;
    manifest
        .runtime
        .os_support
        .iter()
        .map(|os| match os {
            OsKind::Macos => "macos",
            OsKind::Linux => "linux",
            OsKind::Windows => "windows",
        })
        .map(str::to_owned)
        .collect()
}

/// Why `entry` does not run on a machine that names its own system `os`
/// (`macOS 27`, `Ubuntu 24.04`): "Runs on Macs only" for a Mac-only
/// integration on a Linux machine. None where it runs there, or where the
/// machine's system is not known for sure
/// ([`pill_proto::integrations_exec::os_kind_of`]): a machine is never
/// refused on a guess.
pub fn os_refusal(entry: &Entry, os: &str) -> Option<String> {
    let kind = pill_proto::integrations_exec::os_kind_of(os)?;
    pill_proto::integrations_exec::os_support_refusal(&os_support_of(&entry.manifest), kind)
}

/// [`os_refusal`] for a paired machine, by its id, in the words a member
/// reads: "Apple Notes runs on Macs only: Box is a Linux machine". None for
/// a machine the record does not hold, or one of unknown system.
pub(super) async fn node_os_refusal(way: &WayIn, entry: &Entry, node: &NodeId) -> Result<Option<String>, pill_proto::Rejected> {
    let id = node.clone();
    let row = way.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })?;
    let Some(row) = row else { return Ok(None) };
    let Some(why) = os_refusal(entry, &row.os) else { return Ok(None) };
    let system = match pill_proto::integrations_exec::os_kind_of(&row.os) {
        Some("macos") => "a Mac",
        Some("windows") => "a Windows machine",
        _ => "a Linux machine",
    };
    let runs = why.strip_prefix("Runs").map_or_else(|| why.clone(), |rest| format!("runs{rest}"));
    Ok(Some(format!("{} {runs}: {} is {system}", entry.name(), row.name)))
}

/// The secrets a command names, each a secret the profile's way in asks
/// for ([`secret_names`]), as (name, variable).
pub(super) fn named_secrets(entry: &Entry, provider: Option<&str>, keys: impl IntoIterator<Item = String>) -> Result<Vec<(String, String)>, pill_proto::Rejected> {
    let names = secret_names(entry, provider);
    keys.into_iter()
        .map(|key| match names.get(&key) {
            Some(env) => Ok((key, env.clone())),
            None => Err(pill_proto::Rejected::invalid(format!("{key:?} is not a secret {} keeps", entry.name()))),
        })
        .collect()
}

/// One of the owner's unrecorded integration commands
/// ([`UNRECORDED_COMMANDS`]), held on the way in before any record command
/// is read; none for any other name. Never written, never logged with its
/// arguments: a secret given goes to the profile's machine once, over its
/// line, and nowhere else.
pub async fn unrecorded(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Option<Result<pill_proto::Applied, pill_proto::Rejected>> {
    unrecorded_pinned(way, actor, &SetupPin::None, name, args).await
}

/// [`unrecorded`], held to where a profile's secrets were as a thread asked
/// for the step (`pin`), if one did ([`run_setup_step`]).
async fn unrecorded_pinned(way: &WayIn, actor: &Actor, pin: &SetupPin, name: &str, args: &Value) -> Option<Result<pill_proto::Applied, pill_proto::Rejected>> {
    // A profile's secrets cleared, a plugin removed or a profile signed out,
    // by whichever way it came (his own screen's call by name, his yes to a
    // thread's ask, his direct word): what it bounds of its data goes once
    // it is done, its scope read before (a removed plugin's entry is gone
    // after). Not read, it is refused with nothing changed: done, that data
    // would stay with nobody told of it. On the heap: held across the step's
    // await.
    let letting_go = match crate::retention::setup_letting_go(name, args) {
        Some(command) => match built_on_heap(|| crate::retention::bound_scope(way, command)).await {
            Ok(bound) => bound,
            Err(err) => {
                // Told to the owner alone, as the step itself would.
                if let Err(refused) = owner_only(way, actor, name).await {
                    return Some(Err(refused));
                }
                eprintln!("pill-hub: `{name}` was refused, as what it lets go of could not be read: {err}");
                return Some(Err(pill_proto::Rejected::Failed { error: err.to_string() }));
            }
        },
        None => None,
    };
    let done = built_on_heap(|| unrecorded_step(way, actor, pin, name, args)).await?;
    if let (Ok(applied), Some(bound)) = (&done, letting_go) {
        if crate::retention::setup_let_go(&applied.output) {
            let (scope, entry) = *bound;
            crate::retention::on_disconnect(way, scope, entry);
        }
    }
    Some(done)
}

pub(super) async fn unrecorded_step(way: &WayIn, actor: &Actor, pin: &SetupPin, name: &str, args: &Value) -> Option<Result<pill_proto::Applied, pill_proto::Rejected>> {
    let done = match name {
        PAIR_COMMAND => built_on_heap(|| pair_command(way, actor, args)).await,
        INSTALL_COMMAND | SECRET_SET_COMMAND | SECRET_CLEAR_COMMAND | SECRET_IMPORT_COMMAND | TEST_COMMAND | OWNER_STEP_COMMAND => built_on_heap(|| setup_command(way, actor, pin, name, args)).await,
        LOCAL_SIGNIN_DETECT_COMMAND | LOCAL_SIGNIN_ADOPT_COMMAND | LOCAL_SIGNIN_CANCEL_COMMAND => built_on_heap(|| local_signin::command(way, actor, name, args)).await,
        OPEN_PRIVACY_PANE_COMMAND => built_on_heap(|| open_privacy_pane(way, actor, args)).await,
        // A profile's secrets set up from another built-in's profile.
        profile_import::PROFILE_IMPORT_COMMAND => built_on_heap(|| profile_import::command(way, actor, args)).await,
        OWNER_STEP_START_COMMAND | OWNER_STEP_POLL_COMMAND | OWNER_STEP_CANCEL_COMMAND | OWNER_STEP_INPUT_COMMAND => built_on_heap(|| owner_step::command(way, actor, name, args)).await,
        pill_proto::integrations_exec::WALLET_UPDATE_COMMAND | pill_proto::integrations_exec::SPEND_CHECK_COMMAND => return built_on_heap(|| stripe_link::command(way, actor, name, args)).await,
        // A pull request's card refreshed or acted on by the member (NI-W2).
        pill_proto::integrations_exec::PR_REFRESH_COMMAND | pill_proto::integrations_exec::PR_ACTION_COMMAND => return built_on_heap(|| git_forge::command(way, actor, name, args)).await,
        pill_proto::integrations_exec::WEB_DEPLOY_PROMOTE_ASK_COMMAND | pill_proto::integrations_exec::WEB_DEPLOY_ROLLBACK_COMMAND => return built_on_heap(|| web_deploy::command(way, actor, name, args)).await,
        // A lease's vault unlocked or locked, or a lease revoked (NI-P3).
        pill_proto::integrations_exec::SECRET_LEASE_UNLOCK_COMMAND | pill_proto::integrations_exec::SECRET_LEASE_LOCK_COMMAND | pill_proto::integrations_exec::SECRET_LEASE_REVOKE_COMMAND => {
            return built_on_heap(|| crate::secret_leases::command(way, actor, name, args)).await
        }
        PLUGIN_CHECK_COMMAND | PLUGIN_ADD_COMMAND | PLUGIN_APPROVE_COMMAND | PLUGIN_REMOVE_COMMAND | PLUGIN_UPDATE_COMMAND => plugin_command(way, actor, name, args).await,
        // A hosted MCP server's sign-in, run by the hub itself (Bridge 2).
        pill_proto::integrations_exec::REMOTE_MCP_OAUTH_START_COMMAND | pill_proto::integrations_exec::REMOTE_MCP_OAUTH_POLL_COMMAND | pill_proto::integrations_exec::REMOTE_MCP_OAUTH_FINISH_COMMAND | pill_proto::integrations_exec::REMOTE_MCP_OAUTH_CANCEL_COMMAND => {
            crate::remote_mcp_oauth::command(way, actor, name, args).await
        }
        // A metered render's Approve, Cancel and the member's own upsert
        // (NI-W7): the hub's renders, never the record's.
        render if pill_proto::media_render::MEDIA_RENDER_COMMANDS.contains(&render) => return built_on_heap(|| media_render::command(way, actor, name, args)).await,
        // A cloud sandbox's screen taken over or handed back.
        pill_proto::SESSION_TAKEOVER_COMMAND => Box::pin(crate::sandbox_screens::command(way, actor, name, args)).await,
        // The desktop a thread drives taken over or handed back.
        pill_proto::CUA_TAKEOVER_COMMAND => Box::pin(crate::nodes::cua_takeover::command(way, actor, args)).await,
        _ => return None,
    };
    Some(done)
}

/// Why a thread is refused the owner's integration setup: the same words
/// whatever the reason.
pub const SETUP_REFUSED: &str = "an integration's setup is done only by a thread that writes, outside any sealed compartment and never a contact's conversation: ask the owner";

/// Why a thread in an Isolated VM is refused the owner's integration setup:
/// each step acts on a machine outside its VM, or on what the hub keeps for
/// one. The same words whatever it names.
pub const SETUP_VM_REFUSED: &str = "an integration's setup is refused to a thread in an isolated VM: it acts on a machine outside it. Tell the owner, who does it from Settings";

/// Why a thread kept as strictly as one in an Isolated VM, though not in one
/// by its own row (`pill_record::Kept::Vm`: on an Agent-Managed server, or
/// helping a thread that is kept so or is not there), is refused the owner's
/// integration setup as one in an Isolated VM is.
pub const SETUP_CONTAINED_REFUSED: &str = "an integration's setup is refused to a thread kept as one in an isolated VM is (it, or a thread it helps, runs on an Agent-Managed server or in an isolated VM, or the thread it helps is not there): it acts on a machine outside it. Tell the owner, who does it from Settings";

/// The owner a thread runs the owner's integration setup for, as an actor
/// ([`setup_command`] and the rest hold each step to him): only for a
/// thread that writes, outside any sealed compartment and never a
/// contact's conversation (`tools::kept_from_skills`, fails closed), and
/// never in an Isolated VM (`file_write::runs_in_vm`, [`SETUP_VM_REFUSED`])
/// or kept as strictly, itself or through the thread it helps
/// (`SqliteStore::thread_kept_with_helped`, [`SETUP_CONTAINED_REFUSED`]: an
/// Agent-Managed server; fails closed). One in a cloud sandbox may: it is
/// held off a View's action (`sidebar_page_actions::contained`), not off
/// setup, where an install, a secret or a plugin is still asked of the owner
/// (`pill_proto::INTEGRATION_SETUP_ASKED`). Nor on a turn that goes back to
/// the hub's local key ([`Thread::local_key`], [`pill_record::LOCAL_KEY_REFUSED`]: that key sets
/// none up itself, `socket::HELD_BY_NAME`), in a workspace with an owner (the
/// one with the lowest id).
pub async fn setup_thread_owner(way: &WayIn, thread: &ThreadId) -> Result<Actor, String> {
    let id = thread.clone();
    way.record.read(move |store| setup_owner_in(store, &id)).await.map_err(|err| err.to_string())?
}

/// [`setup_thread_owner`], from a read under way.
fn setup_owner_in(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<Result<Actor, String>, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Err(SETUP_REFUSED.to_owned())) };
    if row.local_key {
        return Ok(Err(pill_record::LOCAL_KEY_REFUSED.to_owned()));
    }
    if crate::file_write::runs_in_vm(store, &row)? {
        return Ok(Err(SETUP_VM_REFUSED.to_owned()));
    }
    if store.thread_kept_with_helped(&row)? == Some(pill_record::Kept::Vm) {
        return Ok(Err(SETUP_CONTAINED_REFUSED.to_owned()));
    }
    if crate::tools::kept_from_skills(store, &row)? {
        return Ok(Err(SETUP_REFUSED.to_owned()));
    }
    let owner = store.all::<Member>()?.into_iter().filter(|m| m.role == MemberRole::Owner && !m.revoked).map(|m| m.id).min_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(owner.map(|member| Actor::Member { member }).ok_or_else(|| "this workspace has no owner to set an integration up for".to_owned()))
}

/// What the owner is told of his yes to a setup step whose thread may set
/// none up any more ([`setup_asker_holds`]).
pub(crate) const ASKER_SETS_NONE_UP: &str = "the thread that asked may no longer set integrations up: do it from Settings instead";
/// What he is told where that thread does not see the step's profile any more.
pub(crate) const ASKER_SEES_NO_PROFILE: &str = "the thread that asked may no longer use that profile: do it from Settings instead";
/// What he is told where it does not see the machine the step is for any more.
pub(crate) const ASKER_SEES_NO_MACHINE: &str = "the thread that asked may no longer use the machine that is on: do it from Settings instead";
/// What he is told where the plugin under the step's id is one in test now,
/// which no thread is told of.
pub(crate) const ASKER_SEES_NO_TEST_PLUGIN: &str = "the thread that asked may not use that plugin while it is in test: do it from Settings instead";

/// The machine of the plugin a step approves or removes, where a thread's ask
/// for it is held to seeing it ([`check_thread_setup_step`]): any it
/// approves, and one it removes that is in test or no longer passes its
/// checks. `Some(None)`: one whose machine no longer reads, which no thread
/// sees. None: any other step, or a plugin that is there no more, left to the
/// step.
fn plugin_weighed_on(way: &WayIn, command: &Command) -> Option<Option<NodeId>> {
    let (plugin, approves) = match command {
        Command::IntegrationPluginApprove(a) => (&a.plugin, true),
        Command::IntegrationPluginRemove(a) => (&a.plugin, false),
        _ => return None,
    };
    let id = plugin.trim().to_lowercase();
    match way.custom_plugins.kept_as(&id)? {
        Ok(plugin) => (approves || plugin.state == crate::custom_plugins::CustomPluginState::Test).then_some(Some(plugin.node)),
        Err(_) => Some(way.custom_plugins.broken_node(&id)),
    }
}

/// Whether `thread`, which asked for the setup step `command`, could still
/// ask for it as the owner's yes is about to run it: one
/// [`setup_thread_owner`] lets through, and one that sees the profile the
/// step names ([`crate::reads::thread_sees_integration_profile`]), by the id
/// its ask is pinned to or the slug of one asked before it was. So is the
/// machine of a plugin it approves or removes ([`plugin_weighed_on`]), and
/// that of a profile's secrets asked for before they were pinned to one: a
/// machine the step itself names, the record weighs (`setting::machines_named`).
/// An install, or a change of a profile's secrets, is refused for a plugin
/// that is in test now, which no thread finds
/// ([`crate::remote_mcp_oauth::known_to`]). Any may have changed while the
/// ask waited (the thread moved into sealed work, a Git account's reach
/// narrowed, a machine sealed off, a plugin removed and added again), and the
/// step itself runs as the owner, who sees them all. A profile or plugin that
/// is there no more is left to the step, which says so. The kept plugins and
/// the catalog are read just before the record, whose rows are all read at
/// once; the record unread, it is refused.
pub(crate) async fn setup_asker_holds(way: &WayIn, thread: &ThreadId, command: &Command) -> Result<(), Rejected> {
    let args = setup_args(command).map(|(_, args)| args).unwrap_or_default();
    let integration = opt_text(&args, "integration_id")?.map(|id| id.to_lowercase());
    let in_test = integration.as_ref().and_then(|id| way.custom_plugins.kept_as(id)).is_some_and(|kept| kept.is_ok_and(|plugin| plugin.state == crate::custom_plugins::CustomPluginState::Test));
    let named = integration.zip(opt_text(&args, "profile_id")?);
    let plugin_on = plugin_weighed_on(way, command);
    let unpinned = matches!(command, Command::IntegrationProfileSecretSet(_) | Command::IntegrationProfileSecretClear(_)) && matches!(setup_pin(command)?, SetupPin::None);
    let entry = named.as_ref().filter(|_| unpinned).and_then(|(integration, _)| crate::remote_mcp_oauth::known_to(way, None).get(integration).cloned());
    let thread = thread.clone();
    way.record
        .read(move |store| {
            if setup_owner_in(store, &thread)?.is_err() {
                return Ok(Err(Rejected::not_allowed(ASKER_SETS_NONE_UP)));
            }
            if in_test {
                return Ok(Err(Rejected::not_allowed(ASKER_SEES_NO_TEST_PLUGIN)));
            }
            let sees = |node: &NodeId| node_visible_to_thread_in(store, &thread, node);
            if let Some(on) = plugin_on {
                let seen = on.as_ref().map(sees).transpose()?.unwrap_or(false);
                return Ok(if seen { Ok(()) } else { Err(Rejected::not_allowed(ASKER_SEES_NO_MACHINE)) });
            }
            let Some((integration, named)) = named else { return Ok(Ok(())) };
            // As `target_in` finds it, and its machine.
            let Some(row) = store.integration_profiles_of(&integration)?.into_iter().find(|p| p.id.as_str() == named || p.slug == named) else { return Ok(Ok(())) };
            if !crate::reads::thread_sees_integration_profile(store, &thread, &row)? {
                return Ok(Err(Rejected::not_allowed(ASKER_SEES_NO_PROFILE)));
            }
            // A hosted server's key is the hub's, whatever machine its
            // connection names.
            let at_the_hub = || entry.as_ref().is_some_and(|entry| crate::remote_mcp_key::hub_keeps_key_of(entry, &row).unwrap_or(false));
            if unpinned && !at_the_hub() {
                let node = pair_node(store.integration_connection_of(&integration)?.as_ref(), Some(&row));
                if !node.as_ref().map(sees).transpose()?.unwrap_or(true) {
                    return Ok(Err(Rejected::not_allowed(ASKER_SEES_NO_MACHINE)));
                }
            }
            Ok(Ok(()))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?
}

/// Settings' catalog for a thread (`integration_catalog` with `setup`, or
/// the `integration.catalog` read): what it holds for anyone but the owner
/// ([`client_catalog`]: the built-ins, the approved plugins with no file
/// path, each machine's capabilities), never a secret. Never a contact's
/// conversation.
///
/// A member's screen reads all of it at once; a thread is given what it asks
/// for, held to [`AGENT_READ_BYTE_CAP`] ([`fit_rows`]). With no `query`, the
/// index alone (`setup_omitted`), what is connected first. With one, the
/// integrations it matches: in full while they fit (one always whole, the one
/// it names first), the rest a line each marked `setup_omitted`. `total` is
/// all that matched and could be read, `truncated` said where some of those
/// are not listed at all, and `note` how to read on, and how many could not be
/// read (`listed_rows_of`). With `usable_only`, those the thread may use now
/// alone, `total` too. None matching is an empty answer, never an error.
pub async fn catalog_for_thread(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let id = thread.clone();
    let contact = way.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.is_none_or(|row| row.contact_conversation()))).await.map_err(|err| err.to_string())?;
    if contact {
        return Err("the integrations catalog is not read from a contact's conversation".into());
    }
    let actor = Actor::Thread { thread: thread.clone() };
    // What each machine can do, alone: small, and asked for by name.
    if args.get("only").and_then(Value::as_str) == Some(CATALOG_ONLY_CAPABILITIES) {
        return client_catalog(way, &actor, args).await;
    }
    let query = text_arg(args, "query").map(str::to_lowercase);
    let known = way.custom_plugins.for_agents();
    let asked = |entry: &Entry, own: bool| query.as_deref().is_none_or(|q| asked_for(&known, entry, q) || (own && plugin_says(entry, q)));
    let mut plugins: BTreeMap<String, Value> = way.custom_plugins.rows(false).into_iter().filter_map(|row| Some((row["id"].as_str()?.to_owned(), row))).filter(|(id, _)| catalog().get(id).is_none()).collect();
    let own: BTreeSet<String> = plugins.keys().cloned().collect();
    let mut found: Vec<Entry> = catalog().iter().filter(|e| !is_withheld_built_in(&e.id, |feature| way.offers_feature(feature))).filter(|e| asked(e, false)).cloned().collect();
    found.extend(plugins.keys().filter_map(|id| known.get(id)).filter(|e| asked(e, true)).cloned());
    let matched = found.len();
    let machines = machines_for(node_capabilities(way, &actor).await?, query.is_some().then_some(found.as_slice()));

    let mut listed = described_for(way, thread, found, false).await?;
    // One whose own rows do not read is left out of what is listed: said as
    // that, never as one there was no room for.
    let omitted = matched.saturating_sub(listed.len());
    if args.get("usable_only").and_then(Value::as_bool) == Some(true) {
        listed.retain(usable_now);
    }
    let total = listed.len();
    let none_usable = total == 0 && matched > omitted;
    listed.sort_by_key(|one| (!query.as_deref().is_some_and(|q| is_named(one, q)), catalog_rank(one), one["connected"] != true));
    let named = query.as_deref().is_some_and(|q| listed.first().is_some_and(|one| is_named(one, q)));
    // A thread draws nothing: it starts Telegram's sign-in with its own
    // tools (`integration_owner_step_start`), and learns its way's id here.
    let in_app_login = way.offers_feature(IN_APP_LOGIN);
    let rows: Vec<FitRow> = listed
        .iter()
        .filter_map(|one| {
            let id = one["id"].as_str()?;
            let mut brief = index_row(one, &["id", "name", "connected", ACCESS_UNREADABLE, "state"]);
            if query.is_none() {
                return Some(FitRow { brief, full: None });
            }
            brief["setup_omitted"] = json!(true);
            let mut full = match plugins.remove(id) {
                Some(row) => row,
                None => known.get(id).map(|entry| if in_app_login { catalog_entry(entry) } else { catalog_entry(&before_in_app_login(entry)) })?,
            };
            // Its setup manifest says nothing of the thread's use of it.
            if let Some(unread) = one.get(ACCESS_UNREADABLE) {
                full[ACCESS_UNREADABLE] = unread.clone();
            }
            Some(FitRow { brief, full: Some(full) })
        })
        .collect();
    Ok(fit_rows(rows, named, |shown| {
        let (plugins, entries): (Vec<&Value>, Vec<&Value>) = shown.iter().partition(|one| one["id"].as_str().is_some_and(|id| own.contains(id)));
        let mut said = json!({ "entries": entries, "plugins": plugins, "node_capabilities": machines.said, "total": total });
        let mut notes: Vec<String> = Vec::new();
        if shown.len() < total {
            said["truncated"] = json!(true);
            notes.push(format!("{} more not listed.", total - shown.len()));
        }
        if query.is_none() {
            said["setup_omitted"] = json!(true);
            notes.push("The index alone: pass `query` (an id or a few words) for an integration's full setup manifest.".into());
        } else if matched == 0 {
            notes.push("No integration matches: try fewer or other words, or leave `query` out for the index.".into());
        } else if shown.len() < total || shown.iter().any(|one| one["setup_omitted"] == true) {
            notes.push("One marked `setup_omitted` is its index line: pass its id as `query` for its setup, or narrower words.".into());
        }
        if none_usable {
            notes.push("None is usable now: leave `usable_only` out for the rest.".into());
        }
        match omitted {
            0 => {}
            1 => notes.push("1 matching integration could not be read from the record and is left out: the hub's log says which, and why.".into()),
            _ => notes.push(format!("{omitted} matching integrations could not be read from the record and are left out: the hub's log says which, and why.")),
        }
        notes.extend(machines.note.clone());
        if !notes.is_empty() {
            said["note"] = json!(notes.join(" "));
        }
        said
    }))
}

/// Whether one of the owner's plugins says `query` (lowercase) anywhere in
/// its id, name, summary, description, tags or aliases: found by a part of a
/// word too, as its owner may call it.
fn plugin_says(entry: &Entry, query: &str) -> bool {
    let manifest = &entry.manifest;
    let raw = entry.raw.read();
    let lists = ["tags", "aliases"].iter().filter_map(|key| raw.get(*key).and_then(Value::as_array)).flatten().filter_map(Value::as_str);
    let texts = ["description", "about"].iter().filter_map(|key| raw.get(*key).and_then(Value::as_str));
    let mut said = [entry.id.as_str(), manifest.name.as_str(), entry.name(), entry.summary()].into_iter().chain(lists).chain(texts);
    said.any(|text| text.to_lowercase().contains(query))
}

/// What a thread's catalog answer says of the machines it is told of
/// ([`machines_for`]).
pub(super) struct Machines {
    pub(super) said: serde_json::Map<String, Value>,
    pub(super) note: Option<String>,
}

/// The most of a thread's catalog answer its `node_capabilities` take, so
/// the integrations asked for are what fills it.
pub(super) const MACHINES_BYTES_MOST: usize = 1_024;

/// `capabilities` ([`node_capabilities`]) as a thread's catalog answer says
/// them: only of machines whose system runs one of `found` (None: no query,
/// so every machine, each its system and whether it is connected alone),
/// within [`MACHINES_BYTES_MOST`]: in full, else shortened the same way, else
/// those connected first with how many were left out. `only:
/// "node_capabilities"` gives every one in full.
pub(super) fn machines_for(capabilities: serde_json::Map<String, Value>, found: Option<&[Entry]>) -> Machines {
    let runs_one = |machine: &Value| {
        found.is_none_or(|found| found.iter().any(|entry| entry.manifest.runtime.mode != RuntimeMode::RemoteMcp && machine["os"].as_str().is_none_or(|os| os_refusal(entry, os).is_none())))
    };
    let kept: serde_json::Map<String, Value> = capabilities.into_iter().filter(|(_, machine)| runs_one(machine)).collect();
    let fits = |said: &serde_json::Map<String, Value>| json_bytes(&json!(said)) <= MACHINES_BYTES_MOST;
    if kept.is_empty() || (found.is_some() && fits(&kept)) {
        return Machines { said: kept, note: None };
    }
    let mut brief: Vec<(String, Value)> = kept.into_iter().map(|(id, machine)| (id, index_row(&machine, &["os", "online"]))).collect();
    brief.sort_by_key(|(_, machine)| machine["online"] != true);
    let total = brief.len();
    let mut said = serde_json::Map::new();
    for (id, machine) in brief {
        said.insert(id.clone(), machine);
        if !fits(&said) {
            said.remove(&id);
            break;
        }
    }
    let left = match total - said.len() {
        0 => String::new(),
        1 => "1 machine left out: ".to_owned(),
        left => format!("{left} machines left out: "),
    };
    Machines { said, note: Some(format!("{left}`only: \"node_capabilities\"` gives what each machine can do in full.")) }
}

/// The owner's read `integration.profile_secrets_status` for a thread:
/// which of a profile's secrets its machine keeps, never a value, run as
/// the owner for a thread [`setup_thread_owner`] lets through.
pub async fn secrets_status_for_thread(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let owner = setup_thread_owner(way, thread).await?;
    let args = secrets_status_weighed(way, thread, args).await.map_err(|why| why.to_string())?;
    client_secrets_status_by(way, &owner, Some(thread), &args).await
}

/// `args` of a thread's [`secrets_status_for_thread`] as they are sent on:
/// the very profile it named, by its id, and the machine weighed for it, as
/// [`on_weighed_machine`] names them. A hosted server's API-key profile has
/// none ([`hub_keyed_for`]).
pub(super) async fn secrets_status_weighed(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, Rejected> {
    if let Some(args) = on_hub_key(way, thread, args).await? {
        return Ok(args);
    }
    let target = target_for(way, thread, args, true).await?;
    node_for_thread(way, thread, &target.node).await?;
    let mut args = args.clone();
    args["node_id"] = json!(target.node);
    if let Some(row) = &target.row {
        args["profile_id"] = json!(row.id.as_str());
    }
    Ok(args)
}

/// `args` with a hosted server's API-key profile ([`hub_keyed_for`]) named by
/// its id: another given its slug since is never the one tested or told of.
/// `None`: any other.
pub(super) async fn on_hub_key(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Option<Value>, Rejected> {
    let Some(target) = hub_keyed_for(way, thread, args).await? else { return Ok(None) };
    let mut args = args.clone();
    args["profile_id"] = json!(target.row.id.as_str());
    Ok(Some(args))
}

/// A hosted server's API-key profile a thread's setup names
/// ([`crate::remote_mcp_key::key_target`]): its key is the hub's to keep and
/// test, so no machine is needed. One the thread does not see
/// ([`crate::reads::thread_sees_integration_profile`]) is told as one that is
/// not there, as [`target_for`] tells it. `None`: any other.
async fn hub_keyed_for(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Option<crate::remote_mcp_key::KeyTarget>, Rejected> {
    crate::remote_mcp_key::key_target(way, args, Some(thread)).await
}

/// Why a thread is refused signing a profile out or ending an extension's
/// pairing: the owner's own, from Settings.
pub const DESTRUCTIVE_SETUP_REFUSED: &str = "signing a profile out, or revoking or cancelling an extension's pairing, is the owner's own to do from Settings: tell the owner (`ask_raise`) instead";

/// Whether `thread` may set an integration up on `node`: a machine paired
/// and not revoked, not a cloud sandbox, every place on it one the thread
/// is told of (`files::place_seen_in`: nothing kept for a sealed
/// compartment it is outside), and connected now. None for a thread in an
/// Isolated VM or kept as strictly ([`setup_thread_owner`]), or one the
/// record does not hold, whoever calls this. Any other reads alike.
pub(super) async fn node_for_thread(way: &WayIn, thread: &ThreadId, node: &NodeId) -> Result<(), Rejected> {
    if !node_visible_to_thread(way, thread, node).await? {
        return Err(Rejected::invalid(format!("{node} is no machine this thread may set an integration up on")));
    }
    if !way.files().is_some_and(|files| files.node_online(node)) {
        return Err(Rejected::invalid(format!("{node} is away: retry once it is back")));
    }
    Ok(())
}

/// Whether `thread` may be told of a kept plugin that no longer passes its
/// checks: on a machine it may see ([`node_visible_to_thread`]), never one
/// whose machine no longer reads.
pub(super) async fn broken_seen(way: &WayIn, thread: &ThreadId, id: &str) -> Result<bool, Rejected> {
    match way.custom_plugins.broken_node(id) {
        Some(node) => node_visible_to_thread(way, thread, &node).await,
        None => Ok(false),
    }
}

/// Whether `node` is a machine `thread` may set an integration up on, as
/// [`node_for_thread`] says, connected now or not. None is, on a turn that
/// goes back to the hub's local key: it may have come to since
/// [`setup_thread_owner`] was asked.
pub(super) async fn node_visible_to_thread(way: &WayIn, thread: &ThreadId, node: &NodeId) -> Result<bool, Rejected> {
    let (id, of) = (node.clone(), thread.clone());
    way.record.read(move |store| node_visible_to_thread_in(store, &of, &id)).await.map_err(|err| Rejected::Failed { error: err.to_string() })
}

/// [`node_visible_to_thread`], in a read already open.
pub(super) fn node_visible_to_thread_in(store: &SqliteStore, thread: &ThreadId, node: &NodeId) -> Result<bool, pill_record::StoreError> {
    let Some(caller) = store.find::<Thread>(thread.as_str())? else { return Ok(false) };
    if caller.local_key || crate::file_write::runs_in_vm(store, &caller)? || store.thread_kept_with_helped(&caller)? == Some(pill_record::Kept::Vm) {
        return Ok(false);
    }
    let Some(row) = store.find::<pill_proto::Node>(node.as_str())? else { return Ok(false) };
    if row.revoked || row.sandbox.is_some() {
        return Ok(false);
    }
    let actor = Actor::Thread { thread: thread.clone() };
    for place in store.all::<pill_proto::Place>()?.into_iter().filter(|place| place.node.as_ref() == Some(node)) {
        if !crate::files::place_seen_in(store, &actor, &place)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A profile's secret staged for an ask ([`crate::way_in::staged_setup_secret`])
/// whose ask has ended, whichever way: answered no, its yes done or
/// refused, withdrawn, its thread archived or gone. Dropped from the key
/// store; one whose ask still waits on the member is kept. Read failing,
/// nothing is dropped.
pub async fn drop_ended_staged_secrets(way: &WayIn) {
    drop_ended_staged_secrets_in(&way.record, &way.keys).await;
}

/// [`drop_ended_staged_secrets`], from the record and the key store alone:
/// run as the hub starts too, so a profile's secret staged for an ask that
/// ended while the hub was down, or as a side effect of another command,
/// is dropped.
pub async fn drop_ended_staged_secrets_in(record: &crate::record::Record, keys: &crate::keys::Keys) {
    let staged: Vec<String> = keys.secret_names().into_iter().map(|(name, _)| name).filter(|name| crate::way_in::staged_setup_secret(name)).collect();
    if staged.is_empty() {
        return;
    }
    let names = staged.clone();
    let waiting = record
        .read(move |store| {
            let mut waiting = std::collections::HashSet::new();
            for ask in store.all::<pill_proto::Ask>()? {
                if !matches!(ask.state, pill_proto::AskState::Open | pill_proto::AskState::Answered) {
                    continue;
                }
                let yes_waits = ask.parts.iter().any(|part| {
                    matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } if matches!(command.as_ref(), Command::IntegrationProfileSecretSet(_)))
                        && part.answer.as_ref().is_none_or(|given| given.value == pill_proto::AnswerValue::Yes && given.used.is_none())
                });
                if !yes_waits {
                    continue;
                }
                for part in &ask.parts {
                    if let pill_proto::PartSpec::Secret { name, .. } = &part.spec {
                        if names.contains(name) {
                            waiting.insert(name.clone());
                        }
                    }
                }
            }
            Ok(waiting)
        })
        .await;
    let Ok(waiting) = waiting else { return };
    for name in staged.into_iter().filter(|name| !waiting.contains(name)) {
        if let Err(error) = keys.write(|keys| keys.drop_secret(&name)).await {
            eprintln!("pill-hub: a profile's staged secret was not dropped: {error}");
        }
    }
}

/// `args` of a test or an owner's step (`tool`, its `step`) as they are sent
/// on once the machine it acts on is one `thread` may set an integration up
/// on ([`node_for_thread`]): that very machine named (`node_id`), whether the
/// thread named one or not. The command looks its target up again, as the
/// thread sees it, and a profile moved since, or a `default` one kept since
/// on another machine, would else take the step to one never weighed: named,
/// the first is refused ([`target_in`]) and the second is a setup of its own
/// on the machine weighed ([`owner_target_in`]). A profile is named by its
/// id, so another given its slug since is never taken for it.
pub(super) async fn on_weighed_machine(way: &WayIn, thread: &ThreadId, tool: &str, step: &str, mut args: Value) -> Result<Value, String> {
    // An owner's step naming no profile is a kept `default` profile's
    // ([`owner_target_in`]): its machine is the one weighed, and the step is
    // sent on with that very profile named, never looked up again by its
    // slug. A pane is opened for a machine, not a profile.
    let of_a_step = tool != PROFILE_TEST_TOOL && step != "open_privacy_pane";
    let target = if of_a_step { owner_target_in(way, &args, Some(thread)).await } else { target_for(way, thread, &args, tool == PROFILE_TEST_TOOL).await }.map_err(|why| why.to_string())?;
    node_for_thread(way, thread, &target.node).await.map_err(|why| why.to_string())?;
    let signs_in = tool == OWNER_STEP_START_TOOL || (tool == OWNER_STEP_TOOL && step == "login");
    if signs_in && signing_way(&target.entry, target.row.as_ref(), text_arg(&args, "provider")).is_some_and(|auth_way| auth_way.pastes_code()) {
        return Err(PASTED_CODE_IS_THE_OWNERS.to_owned());
    }
    if let Some(map) = args.as_object_mut() {
        map.insert("node_id".into(), json!(target.node));
        if let Some(row) = &target.row {
            map.insert("profile_id".into(), json!(row.id.as_str()));
        }
    }
    Ok(args)
}

/// One of [`SETUP_TOOLS`] called by `thread`: run as the owner, its answer
/// as a command's. An extension's pairing link is never made from a
/// thread's call: that needs the owner's screen on its machine (a
/// `host_proof` is never taken from a thread).
pub(super) async fn setup_tool(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> Result<Value, String> {
    let owner = setup_thread_owner(way, thread).await?;
    let name = tool.replacen('_', ".", 1);
    let mut args = match args {
        Value::Null => json!({}),
        other => other.clone(),
    };
    if let Some(map) = args.as_object_mut() {
        map.remove("host_proof");
        // A thread's check never raises macOS's question on the owner's
        // screen: that is his own press, from the setup sheet.
        if tool == OWNER_STEP_TOOL {
            map.insert("ask_permission".into(), json!(false));
        }
    }
    if tool == OWNER_STEP_TOOL && text_arg(&args, "step") == Some("open_privacy_pane") {
        args = node_id_or_node(&args);
    }
    // What signs a profile out or ends a pairing is the owner's own, from
    // Settings: never done unasked for a thread.
    let step = text_arg(&args, "step").unwrap_or("poll").to_owned();
    if tool == OWNER_STEP_TOOL && step == "login_complete" {
        return Err(PASTED_CODE_IS_THE_OWNERS.to_owned());
    }
    if (tool == OWNER_STEP_TOOL && step == "logout") || (tool == EXTENSION_PAIR_TOOL && matches!(step.as_str(), "revoke" | "cancel")) {
        return Err(DESTRUCTIVE_SETUP_REFUSED.to_owned());
    }
    // A hosted server's API-key profile is tested by the hub itself: no
    // machine is asked for, or needed online.
    let keyed = match tool {
        PROFILE_TEST_TOOL => built_on_heap(|| on_hub_key(way, thread, &args)).await.map_err(|why| why.to_string())?,
        _ => None,
    };
    let hub_keyed = keyed.is_some();
    args = keyed.unwrap_or(args);
    let mut pinned = None;
    // The machine each acts on is one this thread may set an integration
    // up on ([`node_for_thread`]); a live session's is bound when started.
    match tool {
        PLUGIN_CHECK_TOOL => {
            let node = opt_text(&args, "node").ok().flatten().or_else(|| opt_text(&args, "node_id").ok().flatten()).ok_or("name the `node` the file is on")?;
            let node = node.parse::<NodeId>().map_err(|_| format!("{INVALID_ARG}: `node` is not a machine's id"))?;
            node_for_thread(way, thread, &node).await.map_err(|why| why.to_string())?;
        }
        PROFILE_TEST_TOOL if hub_keyed => {}
        PROFILE_TEST_TOOL | OWNER_STEP_TOOL | OWNER_STEP_START_TOOL => {
            // A hosted server's profile is checked by the hub itself, as
            // the member's test checks it: no machine keeps it, so none is
            // asked for; a profile the thread does not see is none.
            if tool == PROFILE_TEST_TOOL {
                if let Some(output) = built_on_heap(|| health::manual_remote_test(way, &args, Some(thread))).await.map_err(|why| why.to_string())? {
                    let applied = pill_proto::Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false };
                    return Ok(crate::tools::command_answer(&applied));
                }
            }
            args = built_on_heap(|| on_weighed_machine(way, thread, tool, &step, args)).await?;
        }
        EXTENSION_PAIR_TOOL => {
            // Held to the profile and the machine weighed, as it is run.
            let integration = text_arg(&args, "integration").ok_or("name the `integration`")?;
            pinned = Some(built_on_heap(|| weigh_for_thread(way, thread, integration, text_arg(&args, "profile"))).await.map_err(|why| why.to_string())?);
        }
        _ => {}
    }
    // Each step's future is built in a frame of its own (`built_on_heap`):
    // this one's stays small on an unoptimised 2 MiB worker stack.
    let applied = match tool {
        // A sign-in the hub runs itself, bound to this thread and weighed
        // there, a program's machine too (`remote_mcp_oauth::for_thread`).
        REMOTE_MCP_OAUTH_START_TOOL | REMOTE_MCP_OAUTH_POLL_TOOL | REMOTE_MCP_OAUTH_CANCEL_TOOL => built_on_heap(|| crate::remote_mcp_oauth::for_thread(way, &owner, thread, &name, &args)).await,
        EXTENSION_PAIR_TOOL => {
            // Weighed above, always: with nothing to hold it to, it would run
            // as the owner's own step, so it is not run at all.
            let pinned = pinned.as_ref().ok_or("that extension's setup step was not checked for this thread")?;
            // A thread reads the checklist of the machine its setup is bound
            // to, never one it names.
            if step == "poll" {
                let mut args = args.clone();
                if let Some(map) = args.as_object_mut() {
                    map.remove("node");
                    map.remove("node_id");
                }
                return built_on_heap(|| client_extension_pair_by(way, &owner, Some(pinned), &args)).await;
            }
            built_on_heap(|| pair_command_by(way, &owner, Some(pinned), &args)).await
        }
        // Bound to this thread: it polls or calls off only what it started.
        OWNER_STEP_START_TOOL | OWNER_STEP_POLL_TOOL | OWNER_STEP_CANCEL_TOOL | OWNER_STEP_INPUT_TOOL => built_on_heap(|| owner_step::command_by(way, &owner, Some(thread), &name, &args)).await,
        PLUGIN_CHECK_TOOL => built_on_heap(|| plugin_checked(way, &args, Some(thread))).await.map(|output| pill_proto::Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false }),
        OWNER_STEP_TOOL if step == "open_privacy_pane" => built_on_heap(|| open_privacy_pane_by(way, &owner, Some(thread), &args)).await,
        PROFILE_TEST_TOOL | OWNER_STEP_TOOL => built_on_heap(|| setup_command_by(way, &owner, Some(thread), &name, &args)).await,
        other => return Err(format!("`{other}` is not an integration setup tool")),
    };
    applied.map(|applied| crate::tools::command_answer(&applied)).map_err(|why| why.to_string())
}

/// What an owner's setup step a thread asked for is run as on the member's
/// yes: the unrecorded command his own screen sends, by name, with its
/// arguments; a profile's secret named, never its value
/// ([`run_setup_step`] reads the value).
fn setup_args(command: &Command) -> Option<(&'static str, Value)> {
    Some(match command {
        Command::IntegrationInstall(a) => (INSTALL_COMMAND, json!({ "integration_id": a.integration_id, "node_id": a.node_id, "profile_id": a.profile_id })),
        Command::IntegrationProfileSecretSet(a) => (SECRET_SET_COMMAND, json!({ "integration_id": a.integration_id, "profile_id": a.profile_id, "node_id": a.node_id })),
        Command::IntegrationProfileSecretClear(a) => (SECRET_CLEAR_COMMAND, json!({ "integration_id": a.integration_id, "profile_id": a.profile_id, "node_id": a.node_id, "keys": a.keys })),
        // Held to what the member's ask showed, where a thread asked (the
        // hash the caller checked was held to it then).
        Command::IntegrationPluginAdd(a) => {
            let pinned = a.pinned_sha256.as_ref().or(a.manifest_sha256.as_ref());
            (PLUGIN_ADD_COMMAND, json!({ "file": a.file, "node": a.node, "manifest_sha256": pinned, "canonical_file": a.canonical_file, "from": a.from, "written_by": a.written_by }))
        }
        Command::IntegrationPluginApprove(a) => (PLUGIN_APPROVE_COMMAND, json!({ "plugin": a.plugin, "manifest_sha256": a.manifest_sha256, "node": a.node, "file": a.file })),
        Command::IntegrationPluginRemove(a) => (PLUGIN_REMOVE_COMMAND, json!({ "plugin": a.plugin })),
        _ => return None,
    })
}

/// Where a profile's secrets step was pinned as a thread asked for it
/// ([`check_thread_setup_step`]); [`SetupPin::None`] for the owner's own typed
/// call, one asked before a pin was kept, or any other step. Pinned both
/// ways, which the hub never does, it is refused.
fn setup_pin(command: &Command) -> Result<SetupPin, Rejected> {
    let (hub_keyed, node) = match command {
        Command::IntegrationProfileSecretSet(a) => (a.hub_keyed, &a.node_id),
        Command::IntegrationProfileSecretClear(a) => (a.hub_keyed, &a.node_id),
        _ => return Ok(SetupPin::None),
    };
    match (hub_keyed, node) {
        (true, Some(_)) => Err(Rejected::invalid("a profile's secrets are kept by the hub or on one machine, never both: ask again")),
        (true, None) => Ok(SetupPin::HubKeyed),
        (false, Some(node)) => Ok(SetupPin::Machine(node.clone())),
        (false, None) => Ok(SetupPin::None),
    }
}

/// An owner's setup step a thread asked for, run as `actor` (the member
/// whose yes sends it again, or his own typed call): the same step his own
/// screen's call by name runs ([`unrecorded`]), held to him being the
/// owner there. A profile's secret is read from the key store by the name
/// the thread gave or the member's answer kept it under, never one the hub
/// keeps for itself or a sign-in, and sent to the profile's machine alone:
/// the one weighed as the thread asked ([`setup_pin`]), or kept by the hub
/// where the hub kept it then, else refused. That the thread could still ask
/// for it is the caller's to check ([`setup_asker_holds`]).
pub async fn run_setup_step(way: &WayIn, actor: &Actor, command: &Command) -> Result<pill_proto::Applied, Rejected> {
    let Some((name, mut args)) = setup_args(command) else {
        return Err(Rejected::invalid(format!("`{}` is not an integration setup step", command.name())));
    };
    let pin = setup_pin(command)?;
    if let Command::IntegrationProfileSecretSet(set) = command {
        let kept = set.secret_ref.trim();
        if kept.is_empty() {
            return Err(Rejected::invalid("name the secret the hub keeps (`secret_ref`)"));
        }
        if pill_proto::ask::secret_name_reserved(kept) || (way.hub_keeps_by_name(kept)? && !crate::way_in::staged_setup_secret(kept)) {
            return Err(Rejected::invalid(format!("`{kept}` is a secret the hub keeps for itself: it is never sent to a profile")));
        }
        if let Some(why) = way.keys.typed_refusal(kept).map_err(|error| Rejected::Failed { error })? {
            return Err(Rejected::invalid(why));
        }
        let value = match way.keys.try_secret(kept) {
            Ok(Some((value, _))) => value,
            Ok(None) => return Err(Rejected::invalid(format!("no secret is kept under `{kept}`"))),
            Err(why) if crate::keys::vault_lock::is_vault_locked_err(&why) => return Err(Rejected::invalid(format!("`{kept}` is locked by the Vault password: leave `secret_ref` out, and the owner is asked for the value"))),
            Err(_) => return Err(Rejected::invalid(format!("the secret kept under `{kept}` could not be read"))),
        };
        if crate::signed_in::Held::is_held(&value) {
            return Err(Rejected::invalid(format!("`{kept}` holds a sign-in: it is never sent to a profile")));
        }
        let mut secrets = serde_json::Map::new();
        secrets.insert(set.field.trim().to_owned(), Value::String(value));
        args["secrets"] = Value::Object(secrets);
    }
    match unrecorded_pinned(way, actor, &pin, name, &args).await {
        Some(done) => done,
        None => Err(Rejected::invalid(format!("`{name}` is not an integration setup step"))),
    }
}

/// A thread's call of an owner's setup step, checked before the record
/// asks the member about it, so no ask is raised that is sure to fail: only
/// from a thread [`setup_thread_owner`] lets through; an integration,
/// profile, way in and field that are there; a machine this thread may set
/// it up on ([`node_for_thread`]); an install its manifest plans; a plugin
/// file's name and what is said of it, or a plugin that is added; and a
/// `secret_ref` this thread may name ([`secret_ref_reachable`]). What a
/// thread says of a plugin (`from`, `written_by`) is stamped as its claim,
/// and a plugin added or approved carries what the hub read of it
/// ([`PluginAskPreview`](pill_proto::PluginAskPreview)), its manifest's hash
/// and where it is, so the ask says what it runs and a yes holds for that
/// alone. One already added or connected, or on a machine this thread may
/// not see, is refused. An install or a profile's secrets carry the very
/// profile weighed, by its id, and its secrets the machine that keeps it or
/// that the hub does ([`setup_pin`]): a slug given to another since, a
/// profile moved or signed in another way, is never taken for it on a yes.
pub async fn check_thread_setup_step(way: &WayIn, thread: &ThreadId, command: &mut Command) -> Result<(), Rejected> {
    use crate::custom_plugins::{ask_preview, custom_entry_as, pin_matches, sha256_of, CustomPluginState, Leniency};
    use pill_proto::{PLUGIN_CLAIM, PLUGIN_CLAIM_NONE};
    setup_thread_owner(way, thread).await.map_err(Rejected::not_allowed)?;
    // What only the hub fills in is never read from the thread's call.
    match command {
        Command::IntegrationPluginAdd(add) => (add.canonical_file, add.pinned_sha256, add.preview) = (None, None, None),
        Command::IntegrationProfileSecretSet(set) => (set.node_id, set.hub_keyed) = (None, false),
        Command::IntegrationProfileSecretClear(clear) => (clear.node_id, clear.hub_keyed) = (None, false),
        _ => {}
    }
    let Some((_, args)) = setup_args(command) else { return Ok(()) };
    match command {
        Command::IntegrationInstall(install) => {
            let target = target_for(way, thread, &args, false).await?;
            node_for_thread(way, thread, &target.node).await?;
            plan_install(&target.entry).map_err(Rejected::invalid)?;
            if let Some(row) = &target.row {
                install.profile_id = Some(row.id.as_str().to_owned());
            }
        }
        Command::IntegrationProfileSecretClear(clear) => {
            // A hosted server's API key is kept by the hub alone: no machine
            // is asked for, only the profile the thread may see and its one
            // key.
            if let Some(target) = hub_keyed_for(way, thread, &args).await? {
                if let Some(other) = clear.keys.iter().find(|key| **key != target.key.secret) {
                    return Err(Rejected::invalid(format!("{other:?} is not a secret {} signs in with", target.entry.name())));
                }
                (clear.profile_id, clear.node_id, clear.hub_keyed) = (target.row.id.as_str().to_owned(), None, true);
            } else {
                let (profile, node) = secrets_weighed(way, thread, &args, clear.keys.iter().cloned()).await?;
                (clear.profile_id, clear.node_id, clear.hub_keyed) = (profile, Some(node), false);
            }
        }
        Command::IntegrationProfileSecretSet(set) => {
            let field = set.field.trim().to_owned();
            let (profile, node) = if let Some(target) = hub_keyed_for(way, thread, &args).await? {
                if field != target.key.secret {
                    return Err(Rejected::invalid(format!("{field:?} is not a secret {} signs in with", target.entry.name())));
                }
                (target.row.id.as_str().to_owned(), None)
            } else {
                let (profile, node) = secrets_weighed(way, thread, &args, [field]).await?;
                (profile, Some(node))
            };
            let kept = set.secret_ref.trim().to_owned();
            if !kept.is_empty() {
                secret_ref_reachable(way, thread, &kept).await?;
            }
            (set.profile_id, set.hub_keyed, set.node_id) = (profile, node.is_none(), node);
        }
        Command::IntegrationPluginAdd(add) => {
            pill_proto::integrations_exec::plugin_path_check(&add.file).map_err(Rejected::invalid)?;
            let pinned = plugin_pin(&args)?;
            plugin_said(&args, "from")?;
            plugin_said(&args, "written_by")?;
            node_for_thread(way, thread, &add.node).await?;
            // Read now, so the member's ask says what it runs, and pinned to
            // what was read: his yes adds that file or none
            // (`plugin_step`).
            let read = plugin_read(way, &args, None, Some(thread), None).await?;
            if pinned.is_some_and(|pinned| !pin_matches(&pinned, &read.manifest_json)) {
                return Err(Rejected::conflict(format!("{} changed since it was checked: check it again, then add it", read.canonical_file)));
            }
            // One sure to be refused on his yes is refused now, unasked.
            not_added_yet(way, &read.entry).await?;
            let manifest_sha256 = sha256_of(&read.manifest_json);
            add.pinned_sha256 = Some(manifest_sha256.clone());
            add.canonical_file = Some(read.canonical_file.clone());
            add.preview = Some(Box::new(ask_preview(&read.entry, read.node, read.canonical_file, manifest_sha256)));
            // What the thread says of it is its claim, said as such in the
            // member's ask and kept so.
            let claim = |said: &str| -> String { format!("{PLUGIN_CLAIM}{said}").chars().take(PLUGIN_FROM_MOST).collect() };
            add.from = Some(claim(add.from.as_deref().unwrap_or(PLUGIN_CLAIM_NONE)));
            add.written_by = add.written_by.as_deref().map(claim);
        }
        Command::IntegrationPluginApprove(named) => match plugin_named(way, &json!({ "plugin": named.plugin }))? {
            // On a machine this thread may not see (connected now or not):
            // as one that is not added, so its ask tells it nothing.
            Ok(plugin) if !node_visible_to_thread(way, thread, &plugin.node).await? => return Err(Rejected::invalid(format!("no plugin `{}` is added", plugin.id))),
            // What the hub keeps of it, said in the member's ask and pinned:
            // whatever the thread gave is never what is asked about.
            Ok(plugin) => {
                let entry = custom_entry_as(&plugin.manifest_json, catalog(), Leniency::Kept).map_err(Rejected::invalid)?;
                named.manifest_sha256 = Some(plugin.manifest_sha256.clone());
                named.node = Some(plugin.node.clone());
                named.file = Some(plugin.file.clone());
                named.preview = Some(Box::new(ask_preview(&entry, plugin.node, plugin.file, plugin.manifest_sha256)));
            }
            Err((id, _)) if !broken_seen(way, thread, &id).await? => return Err(Rejected::invalid(format!("no plugin `{id}` is added"))),
            Err((id, why)) => return Err(Rejected::invalid(format!("{id} no longer passes its checks ({why}): remove it, then add it again"))),
        },
        Command::IntegrationPluginRemove(named) => {
            let id = named.plugin.trim().to_lowercase();
            let kept = match way.custom_plugins.kept_as(&id) {
                // In test, or no longer passing its checks, on a machine this
                // thread may not see: as one that is not added, as its
                // approval is asked for.
                Some(Ok(plugin)) if plugin.state == CustomPluginState::Test => node_visible_to_thread(way, thread, &plugin.node).await?,
                Some(Err(_)) => broken_seen(way, thread, &id).await?,
                kept => kept.is_some(),
            };
            if !kept && !connection_for(way, &id).await?.is_some_and(|connection| orphaned(way, &connection)) {
                return Err(Rejected::invalid(format!("no plugin `{id}` is added")));
            }
        }
        _ => {}
    }
    Ok(())
}

/// The profile whose secrets `keys` a thread asks to keep or forget on its
/// machine, by its id, and that machine, each weighed for the thread: what
/// its ask is pinned to.
async fn secrets_weighed(way: &WayIn, thread: &ThreadId, args: &Value, keys: impl IntoIterator<Item = String>) -> Result<(String, NodeId), Rejected> {
    let target = target_for(way, thread, args, true).await?;
    // Named, so there: refused if it ever were not, never pinned to none.
    let row = target.row.as_ref().ok_or_else(|| Rejected::invalid("name the `profile_id`"))?;
    let provider = target.entry.provider_of(Some(row));
    chosen_way(&target.entry, provider)?;
    named_secrets(&target.entry, provider, keys)?;
    node_for_thread(way, thread, &target.node).await?;
    Ok((row.id.as_str().to_owned(), target.node.clone()))
}

/// Whether `thread` may name the secret kept under `name` for a profile,
/// as a job of its would ([`crate::routines::secret_env`] over
/// [`crate::reads::secret_uses_of_thread`]): kept, within its reach, and
/// not one the hub keeps for itself (a staged one among them). Checked when
/// the thread asks and again on the member's yes. Any other reads alike,
/// missing, out of reach or the hub's own.
pub async fn secret_ref_reachable(way: &WayIn, thread: &ThreadId, name: &str) -> Result<(), Rejected> {
    let refused = || Rejected::invalid(format!("no secret this thread may name is kept under `{name}`: leave `secret_ref` out, and the owner is asked for it"));
    if !pill_proto::ask::secret_name_ok(name) || way.hub_keeps(name)? {
        return Err(refused());
    }
    let reached = crate::reads::secret_uses_of_thread(&way.record, &way.keys, thread).await.map_err(|error| Rejected::Failed { error })?;
    let aliased = BTreeMap::from([("PROFILE_SECRET".to_owned(), name.to_owned())]);
    crate::routines::secret_env(&way.keys, &reached, &[], &aliased, None).map_err(|_| refused())?;
    Ok(())
}
