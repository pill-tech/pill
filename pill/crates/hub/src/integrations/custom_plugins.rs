//! The owner's own plugins, read, added, updated and removed; the setup
//! commands' own steps (an install, a profile's secrets, its check); and a
//! removed profile wiped from its machine ([`spawn_wipe_profiles`]).

use super::owner_setup::target_in;
use super::*;

/// The longest `from` or `written_by` a screen may say of a plugin.
pub(super) const PLUGIN_FROM_MOST: usize = 80;

/// One of the owner's plugin files, as its machine read it and the hub
/// checked it again ([`crate::custom_plugins::custom_entry`]).
pub(super) struct PluginRead {
    pub(super) entry: Entry,
    pub(super) manifest_json: String,
    pub(super) canonical_file: String,
    /// The SVG its `icon` names, as its machine read it and the hub
    /// checked it again; None when it names none.
    pub(super) icon_svg: Option<String>,
    pub(super) node: NodeId,
}

/// A short line a screen says of a plugin (`from`, `written_by`): one line
/// of plain text, at most [`PLUGIN_FROM_MOST`] characters.
pub(super) fn plugin_said(args: &Value, key: &str) -> Result<Option<String>, pill_proto::Rejected> {
    let Some(said) = opt_text(args, key)? else { return Ok(None) };
    if said.chars().count() > PLUGIN_FROM_MOST || said.chars().any(char::is_control) {
        return Err(pill_proto::Rejected::invalid(format!("`{key}` is one short line")));
    }
    Ok(Some(said))
}

/// The `manifest_sha256` `integration.plugin_check` answered, where a screen
/// passes it back to `integration.plugin_add` or `.plugin_update`:
/// `sha256:` and 64 hex characters (or the 64 alone).
pub(super) fn plugin_pin(args: &Value) -> Result<Option<String>, pill_proto::Rejected> {
    let Some(pinned) = opt_text(args, "manifest_sha256")? else { return Ok(None) };
    let hex = pinned.trim().to_ascii_lowercase();
    let hex = hex.strip_prefix("sha256:").unwrap_or(&hex);
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(pill_proto::Rejected::invalid("`manifest_sha256` is the hash `integration.plugin_check` answered"));
    }
    Ok(Some(pinned))
}

/// A connection of the custom tier whose plugin the hub keeps nothing of
/// (not a built-in's, not one of the owner's kept, passing or not): left by
/// a plugins file lost or unreadable as a whole. Listed to the owner and
/// removable ([`crate::custom_plugins::orphan_row`]). Never a forge's: another
/// forge's Git account is on a custom-tier `git` connection with no plugin
/// behind it ([`pill_proto::git_integration_tier`]), listed as its account,
/// and no plugin can have that id (a plugin's is reverse-DNS).
pub(super) fn orphaned(way: &WayIn, connection: &IntegrationConnectionRow) -> bool {
    // Its tier first: asked of every connection as the app opens, most of
    // them a built-in's.
    if connection.tier != pill_proto::IntegrationTier::Custom {
        return false;
    }
    let id = connection.integration_id.trim().to_lowercase();
    pill_proto::git_forge_of(&id).is_none() && way.custom_plugins.kept_as(&id).is_none() && !names_built_in(&id)
}

/// Reads the plugin file a command names (`file`, on `node`) on its
/// machine, and checks it again here in full: refused for a machine that
/// is not paired, is away or runs a pill.dev from before plugins of one's
/// own, and for a file that machine or the hub refuses. `of`: the plugin it
/// must be the file of (an update's). `by`: the thread it is read for, held
/// to the folders it may use there and to the walls of sealed compartments,
/// as `files_read_from_node` is ([`crate::files::Files::file_held`]); none
/// for the owner's own. `shown`: where the file led as a thread asked for it
/// to be added, read again on the owner's yes or his direct word, whose
/// answer that thread may be given: led elsewhere now, nothing is said of it,
/// nor which other plugin has its program's name.
pub(super) async fn plugin_read(way: &WayIn, args: &Value, of: Option<&str>, by: Option<&ThreadId>, shown: Option<&str>) -> Result<PluginRead, pill_proto::Rejected> {
    use crate::custom_plugins::ClashTold;
    use pill_proto::integrations_exec::plugin_path_check;
    use pill_proto::Rejected;
    let file = opt_text(args, "file")?.ok_or_else(|| Rejected::invalid("name the plugin's `file`"))?;
    plugin_path_check(&file).map_err(Rejected::invalid)?;
    let named = match opt_text(args, "node")? {
        Some(node) => node,
        None => opt_text(args, "node_id")?.ok_or_else(|| Rejected::invalid("name the `node` the file is on"))?,
    };
    let node = named.parse::<NodeId>().map_err(|_| Rejected::invalid(format!("{INVALID_ARG}: `node` is not a machine's id")))?;
    let id = node.clone();
    let row = way.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    match row {
        None => return Err(Rejected::invalid(format!("no machine is paired as {node}"))),
        Some(row) if row.revoked => return Err(Rejected::invalid(format!("{} is no longer paired", row.name))),
        // A cloud sandbox holds none of the owner's files, and a plugin is
        // kept on a machine of the owner's own.
        Some(row) if row.sandbox.is_some() => return Err(Rejected::invalid(format!("{} is a cloud sandbox: add a plugin from one of your own machines", row.name))),
        Some(_) => {}
    }
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    // Before the machine is asked what the file is, so nothing it says of one
    // outside the thread's folders is told, by a link in them either.
    let held = match by {
        Some(thread) => built_on_heap(|| files.file_held(&way.record, thread, &node, &file, None)).await.map_err(Rejected::invalid)?,
        None => false,
    };
    let op = IntegrationOp::PluginCheck { file: file.clone() };
    let (manifest_json, canonical_file, icon_svg) = match files.integration(&node, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await.map_err(Rejected::invalid)? {
        IntegrationResult::PluginChecked { manifest_json, canonical_file, icon_svg } => (manifest_json, canonical_file, icon_svg),
        // Its words may quote the file (its icon's name), and say nothing of
        // where it led: a link pointed elsewhere since it was looked at would
        // tell of one outside the thread's folders. So what a file must be is
        // said instead, whatever was wrong with this one.
        IntegrationResult::Refused { .. } if held || shown.is_some() => return Err(Rejected::invalid(plugin_file_rules(&file))),
        IntegrationResult::Refused { reason } => return Err(Rejected::invalid(reason)),
        other => return Err(Rejected::invalid(format!("the machine answered something else: {}", kind(&other)))),
    };
    // What the machine answered is held to the same rules again.
    plugin_path_check(&canonical_file).map_err(|_| Rejected::invalid("the machine read a file not named pill-plugin.json"))?;
    // Nor another folder's than the ask showed, the same text or not: the
    // scripts it runs are the ones beside its file.
    if shown.is_some_and(|shown| shown != canonical_file) {
        return Err(Rejected::conflict(format!("{file} leads to another file now, not the one asked about: check it again, then add it")));
    }
    // And the very file it read is one the thread may read: of one a link
    // was pointed at since it was looked at, neither what it holds nor where
    // it is gets told.
    if let Some(thread) = by {
        built_on_heap(|| files.file_held(&way.record, thread, &node, &file, Some(&canonical_file))).await.map_err(Rejected::invalid)?;
    }
    let entry = crate::custom_plugins::custom_entry(&manifest_json, catalog()).map_err(Rejected::invalid)?;
    if let Some(id) = of.filter(|id| *id != entry.id) {
        return Err(Rejected::invalid(format!("{canonical_file} is the file of {} now, not {id}: add it as a plugin of its own", entry.id)));
    }
    // Nor another kept plugin's program in Pill's installs (N1): said at
    // the check already, never first when it is added (M2 #41958); to a
    // thread, of an approved one alone, and as its add runs, of none by name.
    let told = match by {
        Some(_) => ClashTold::Thread,
        None => ClashTold::of_add(shown.is_some()),
    };
    if let Some(why) = way.custom_plugins.program_taken(&entry.manifest, told) {
        return Err(Rejected::invalid(why));
    }
    // Its icon, only when its manifest names one, held to the hub's own
    // check: a stale or compromised machine never stores anything else.
    let icon_svg = icon_svg.filter(|_| entry.manifest.icon.as_deref().is_some_and(|icon| !icon.trim().is_empty()));
    if let Some(svg) = &icon_svg {
        pill_proto::integrations_exec::plugin_icon_svg_check(svg).map_err(|why| Rejected::invalid(format!("the plugin's icon: {why}")))?;
    }
    Ok(PluginRead { entry, manifest_json, canonical_file, icon_svg, node })
}

/// What a plugin's file must be, in place of what its machine said was wrong
/// with `file`, where that may tell of a file the thread may not read.
fn plugin_file_rules(file: &str) -> String {
    use pill_proto::integrations_exec::{MAX_PLUGIN_MANIFEST_BYTES, PLUGIN_FILE};
    format!(
        "{file} did not pass its machine's checks: it must be a regular file named {PLUGIN_FILE} of at most {} KiB, a JSON object whose `kind` is \"integration\", with an `id` of your own, no `built_in`, and an `icon` only where it names an SVG file in its folder",
        MAX_PLUGIN_MANIFEST_BYTES / 1024
    )
}

/// The plugin a command names (`plugin`, by its id).
/// Kept passing its checks (`Ok`), or kept but no longer passing them
/// (`Err`, its id and why): removable, never approved.
pub(super) fn plugin_named(way: &WayIn, args: &Value) -> Result<Result<crate::custom_plugins::StoredCustomPlugin, (String, String)>, pill_proto::Rejected> {
    let id = opt_text(args, "plugin")?.ok_or_else(|| pill_proto::Rejected::invalid("name the `plugin`, by its id"))?.to_lowercase();
    match way.custom_plugins.kept_as(&id) {
        Some(Ok(plugin)) => Ok(Ok(plugin)),
        Some(Err(why)) => Ok(Err((id, why))),
        None => Err(pill_proto::Rejected::invalid(format!("no plugin `{id}` is added"))),
    }
}

/// Refuses a plugin that cannot be added: one of its id kept already, or a
/// connection of that id left from before (a plugin removed half-way, or
/// one connected by hand), which is never taken over: its profiles and
/// access were given to something else.
pub(super) async fn not_added_yet(way: &WayIn, entry: &Entry) -> Result<(), pill_proto::Rejected> {
    if way.custom_plugins.kept_as(&entry.id).is_some() {
        return Err(pill_proto::Rejected::conflict(format!("{} is already added", entry.name())));
    }
    if connection_for(way, &entry.id).await?.is_some() {
        return Err(pill_proto::Rejected::conflict(format!("{} is connected already: disconnect the existing connection first", entry.id)));
    }
    Ok(())
}

/// The connection the record keeps for `integration`, if any.
pub(super) async fn connection_for(way: &WayIn, integration: &str) -> Result<Option<IntegrationConnectionRow>, pill_proto::Rejected> {
    let key = integration.to_owned();
    way.record
        .read(move |store| store.integration_connection_of(&key))
        .await
        .map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })
}

/// The owner's own plugins (§5.3, §7.3): `integration.plugin_check`,
/// `.plugin_add`, `.plugin_approve`, `.plugin_update` ([`plugin_update`])
/// and `.plugin_remove`, the owner's alone and never written to the record.
/// A plugin is added in test (no agent may use it); approved, it is
/// connected on its machine (custom tier, the levels its manifest offers) so
/// access can be given at once; removed, its connection goes with every
/// profile, access and grant of it, and its files stay on its machine.
///
/// A boxed future of a named type, never an opaque one: approving and
/// removing send `integration.connect` and `.disconnect` on the way in
/// ([`WayIn::send_now`]), which holds these very commands, and an opaque
/// future there would need its own `Send` to know its own.
type PluginStep<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<pill_proto::Applied, pill_proto::Rejected>> + Send + 'a>>;

pub(super) fn plugin_command<'a>(way: &'a WayIn, actor: &'a Actor, name: &'a str, args: &'a Value) -> PluginStep<'a> {
    Box::pin(plugin_step(way, actor, name, args))
}

/// `integration.plugin_check`'s answer: what the plugin's file at `args` is.
/// To a thread (`by`) nothing of the owner's other plugins: none in test is
/// named to it, nor what an update of one kept would change; nor of a file
/// outside the folders it may use there, or behind a sealed wall
/// ([`plugin_read`]).
pub(super) async fn plugin_checked(way: &WayIn, args: &Value, by: Option<&ThreadId>) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use crate::custom_plugins::{execution_of, plugin_kind, sha256_of};
    let read = plugin_read(way, args, None, by, None).await?;
    // What an update of a plugin a thread may not use would change, and
    // whether profiles it may not see stand in its way, is the owner's to
    // know: he alone may update it.
    let update = if by.is_some() { None } else { update_preview(way, &read).await?.map(Box::new) };
    let manifest = &read.entry.manifest;
    Ok(pill_proto::Output::IntegrationPluginChecked {
        id: read.entry.id.clone(),
        name: manifest.name.clone(),
        plugin_kind: plugin_kind(manifest).to_owned(),
        category: read.entry.raw.get("category").as_ref().and_then(Value::as_str).map(str::to_owned),
        subcategory: manifest.subcategory.clone(),
        program: manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()),
        summary: Some(read.entry.summary().to_owned()).filter(|line| !line.is_empty()),
        file: read.canonical_file,
        manifest_sha256: sha256_of(&read.manifest_json),
        execution: Some(Box::new(execution_of(manifest))),
        icon_svg: read.icon_svg,
        update,
    })
}

async fn plugin_step(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use crate::custom_plugins::{pin_matches, sha256_of, ClashTold, CustomPluginState, StoredCustomPlugin};
    use pill_proto::{Applied, Output, Rejected};
    owner_only(way, actor, name).await?;
    let output = match name {
        PLUGIN_CHECK_COMMAND => plugin_checked(way, args, None).await?,
        PLUGIN_ADD_COMMAND => {
            let from = plugin_said(args, "from")?.unwrap_or_else(|| "file".to_owned());
            let written_by = plugin_said(args, "written_by")?;
            let pinned = plugin_pin(args)?;
            // A thread's says where its file led as it asked: a link pointed
            // elsewhere since is refused.
            let shown = opt_text(args, "canonical_file")?;
            let read = plugin_read(way, args, None, None, shown.as_deref()).await?;
            // What was checked is what is added: a file changed on its
            // machine since `integration.plugin_check` read it is refused,
            // never added unseen.
            if let Some(pinned) = &pinned {
                if !pin_matches(pinned, &read.manifest_json) {
                    return Err(Rejected::conflict(format!("{} changed since it was checked: check it again, then add it", read.canonical_file)));
                }
            }
            // One owner's step at a time, from here to its write.
            let _step = way.custom_plugins.steps.lock().await;
            not_added_yet(way, &read.entry).await?;
            let plugin = StoredCustomPlugin {
                id: read.entry.id.clone(),
                node: read.node,
                file: read.canonical_file,
                state: CustomPluginState::Test,
                from,
                written_by,
                manifest_sha256: sha256_of(&read.manifest_json),
                manifest_json: read.manifest_json,
                icon_svg: read.icon_svg,
                added_at: way.clock.now(),
                approved_at: None,
            };
            // A refusal of the plugin's own (its program another kept plugin's,
            // M2 #41958) is the owner's to fix, never the hub failing.
            way.custom_plugins
                .add_telling(plugin, ClashTold::of_add(shown.is_some()))
                .map_err(|why| if why.contains("already added") { Rejected::conflict(why) } else if why.ends_with(BIN_COLLISION_FIX) { Rejected::invalid(why) } else { Rejected::Failed { error: why } })?;
            Output::IntegrationPluginAdded { id: read.entry.id, state: CustomPluginState::Test.as_str().to_owned() }
        }
        PLUGIN_APPROVE_COMMAND => {
            let _step = way.custom_plugins.steps.lock().await;
            let plugin = match plugin_named(way, args)? {
                Ok(plugin) => plugin,
                Err((id, why)) => return Err(Rejected::invalid(format!("{id} no longer passes its checks ({why}): remove it, then add it again"))),
            };
            // What the member's ask showed is what is approved: a plugin
            // removed and added again since with another manifest, or with
            // the same one from another folder or machine (whose scripts
            // would run), is refused. His own screen names none of them.
            let text = plugin_pin(args)?.is_none_or(|pinned| pin_matches(&pinned, &plugin.manifest_json));
            let node = opt_text(args, "node")?.is_none_or(|node| node == plugin.node.as_str());
            let file = opt_text(args, "file")?.is_none_or(|file| file == plugin.file);
            if !(text && node && file) {
                return Err(Rejected::conflict(format!("{} changed since its approval was asked for: ask again", plugin.id)));
            }
            let now = way.clock.now();
            // Approved first: only an approved plugin is connected.
            let (plugin, was_test) = way
                .custom_plugins
                .update(&plugin.id, |kept| {
                    let was_test = kept.state != CustomPluginState::Ok;
                    if was_test {
                        kept.state = CustomPluginState::Ok;
                        kept.approved_at = Some(now);
                    }
                    was_test
                })
                .map_err(|error| Rejected::Failed { error })?
                .ok_or_else(|| Rejected::invalid(format!("no plugin `{}` is added", plugin.id)))?;
            // Its connection, made where there is none (approving again
            // makes sure of it): on its machine, the custom tier, the
            // levels its manifest offers (`check_member_command`), and the
            // manifest's say on other machines until the owner gives one.
            let connected: Result<(), Rejected> = async {
                if connection_for(way, &plugin.id).await?.is_some() {
                    return Ok(());
                }
                let connect = json!({ "integration_id": plugin.id, "tier": "custom", "default_node": plugin.node });
                let made: std::pin::Pin<Box<dyn std::future::Future<Output = Result<Applied, Rejected>> + Send + '_>> = Box::pin(way.send_now(actor.clone(), None, "integration.connect", connect, Vec::new()));
                match made.await {
                    Ok(_) => Ok(()),
                    // Made meanwhile by another screen: as good.
                    Err(refused) if matches!(refused, Rejected::Conflict { .. }) && connection_for(way, &plugin.id).await?.is_some() => Ok(()),
                    Err(refused) => Err(refused),
                }
            }
            .await;
            // Not connected, for any reason: back in test, as it was, so no
            // agent sees a plugin no one can be given.
            if let Err(refused) = connected {
                if was_test {
                    // A rollback that cannot be written is said, never in
                    // place of why it was not connected.
                    let back = way.custom_plugins.update(&plugin.id, |kept| {
                        kept.state = CustomPluginState::Test;
                        kept.approved_at = None;
                    });
                    if let Err(error) = back {
                        eprintln!("pill-hub: {} was not connected and could not be put back in test: {error}", plugin.id);
                    }
                }
                return Err(refused);
            }
            Output::IntegrationPluginApproved { id: plugin.id, state: CustomPluginState::Ok.as_str().to_owned() }
        }
        PLUGIN_REMOVE_COMMAND => {
            let _step = way.custom_plugins.steps.lock().await;
            // One that no longer passes its checks is removed all the same,
            // and so is a custom-tier connection whose plugin the hub no
            // longer keeps at all (its whole file lost or unreadable).
            let id = match plugin_named(way, args) {
                Ok(Ok(plugin)) => plugin.id,
                Ok(Err((id, _))) => id,
                Err(none) => {
                    let id = opt_text(args, "plugin")?.unwrap_or_default().to_lowercase();
                    if !connection_for(way, &id).await?.is_some_and(|connection| orphaned(way, &connection)) {
                        return Err(none);
                    }
                    id
                }
            };
            // Its connection first, with every profile, access and grant of
            // it (and each profile's secrets and folder wiped on its
            // machine): a plugin is never forgotten with its access left.
            if let Some(connection) = connection_for(way, &id).await? {
                let disconnect = json!({ "connection": connection.id });
                let gone: std::pin::Pin<Box<dyn std::future::Future<Output = Result<Applied, Rejected>> + Send + '_>> = Box::pin(way.send_now(actor.clone(), None, "integration.disconnect", disconnect, Vec::new()));
                gone.await?;
            }
            way.custom_plugins.remove(&id).map_err(|error| Rejected::Failed { error })?;
            Output::IntegrationPluginRemoved { id }
        }
        PLUGIN_UPDATE_COMMAND => plugin_update(way, args).await?,
        other => return Err(Rejected::invalid(format!("`{other}` is not a plugin command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// What is kept under a plugin's id: its connection and its profiles.
pub(super) async fn kept_under(way: &WayIn, id: &str) -> Result<(Option<IntegrationConnectionRow>, Vec<IntegrationProfileRow>), pill_proto::Rejected> {
    let key = id.to_owned();
    way.record
        .read(move |store| rows_of(store, &key))
        .await
        .map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })
}

/// Why `new` may not take over what is kept under `old`
/// ([`crate::custom_plugins::update::kept_refusal`]), or no longer runs on a
/// machine one of its profiles, or its connection, is on.
async fn update_refusal(way: &WayIn, old: &Entry, new: &Entry, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow]) -> Result<Option<String>, pill_proto::Rejected> {
    if let Some(why) = crate::custom_plugins::update::kept_refusal(old, new, connection, profiles) {
        return Ok(Some(why));
    }
    let on: BTreeSet<&NodeId> = connection.and_then(|c| c.default_node_id.as_ref()).into_iter().chain(profiles.iter().filter_map(|p| p.node_id.as_ref())).collect();
    for node in on {
        if let Some(why) = node_os_refusal(way, new, node).await? {
            return Ok(Some(why));
        }
    }
    Ok(None)
}

/// What `integration.plugin_update` would do with a file just checked: none
/// unless it is the very file of a plugin approved already.
async fn update_preview(way: &WayIn, read: &PluginRead) -> Result<Option<pill_proto::PluginUpdatePreview>, pill_proto::Rejected> {
    use crate::custom_plugins::{update::changes, CustomPluginState};
    let Some(Ok(plugin)) = way.custom_plugins.kept_as(&read.entry.id) else { return Ok(None) };
    if plugin.state != CustomPluginState::Ok || plugin.node != read.node || plugin.file != read.canonical_file {
        return Ok(None);
    }
    let old = plugin.entry(catalog()).map_err(|error| pill_proto::Rejected::Failed { error })?;
    let (connection, profiles) = kept_under(way, &plugin.id).await?;
    let refused = update_refusal(way, &old, &read.entry, connection.as_ref(), &profiles).await?;
    Ok(Some(pill_proto::PluginUpdatePreview { installed_sha256: plugin.manifest_sha256, changes: changes(&old, &read.entry), refused }))
}

/// `integration.plugin_update`: an approved plugin (`plugin`) put in force
/// as its own file says now, held to the hash the owner saw
/// (`manifest_sha256`, from a check). Its file is read once more where it is
/// kept, and the bytes hashed are the bytes kept: one that changed since, or
/// that is found in another folder now (whose scripts would run), is
/// refused. So is one whose profiles, secrets or sign-ins would not mean
/// what they did ([`update_refusal`]). Its connection, profiles, access and
/// secrets stay; a level no longer offered is held down in the record, as a
/// built-in's is ([`sync_catalog`]), never raised.
///
/// On any failure the old one stays in force: the record's word is last, and
/// one it does not take puts the old one back. A hub stopped before that word
/// says it as it starts again ([`catalog_drift`]), for the new one is in
/// force. That word
/// (`IntegrationUpdated`, of its connection) is also what has routines,
/// subscriptions and Views worked out against the new manifest.
async fn plugin_update(way: &WayIn, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use crate::custom_plugins::{pin_matches, sha256_of, update::changes, CustomPluginState, StoredCustomPlugin};
    use pill_proto::Rejected;
    let pinned = plugin_pin(args)?.ok_or_else(|| Rejected::invalid("name the `manifest_sha256` `integration.plugin_check` answered"))?;
    let was = match plugin_named(way, args)? {
        Ok(plugin) => plugin,
        Err((id, why)) => return Err(Rejected::invalid(format!("{id} no longer passes its checks ({why}): remove it, then add it again"))),
    };
    if was.state != CustomPluginState::Ok {
        return Err(Rejected::invalid(format!("{} is in test, not approved: approve it, or remove it and add its new file", was.id)));
    }
    // From the file it was added from alone: a caller names no other.
    let node = opt_text(args, "node")?.is_none_or(|node| node == was.node.as_str());
    let file = opt_text(args, "file")?.is_none_or(|file| file == was.file);
    if !(node && file) {
        return Err(Rejected::invalid(format!("{} is updated from its own file, {}: to use another, remove it, then add that one", was.id, was.file)));
    }
    let read = plugin_read(way, &json!({ "file": was.file, "node": was.node }), Some(&was.id), None, None).await?;
    if !pin_matches(&pinned, &read.manifest_json) {
        return Err(Rejected::conflict(format!("{} changed since it was checked: check it again, then update", read.canonical_file)));
    }
    if read.canonical_file != was.file {
        return Err(Rejected::conflict(format!("the plugin's file is {} now, not {}: remove it, then add it again", read.canonical_file, was.file)));
    }
    // One owner's step at a time, from here to the record's word; one done
    // while the file was read is not written over.
    let _step = way.custom_plugins.steps.lock().await;
    if way.custom_plugins.get(&was.id).as_ref() != Some(&was) {
        return Err(Rejected::conflict(format!("{} was changed meanwhile: check it again, then update", was.id)));
    }
    let old = was.entry(catalog()).map_err(|error| Rejected::Failed { error })?;
    let (connection, profiles) = kept_under(way, &was.id).await?;
    if let Some(why) = update_refusal(way, &old, &read.entry, connection.as_ref(), &profiles).await? {
        return Err(Rejected::invalid(why));
    }
    let changed = changes(&old, &read.entry);
    let manifest_sha256 = sha256_of(&read.manifest_json);
    let now = StoredCustomPlugin { manifest_sha256: manifest_sha256.clone(), manifest_json: read.manifest_json, icon_svg: read.icon_svg, approved_at: Some(way.clock.now()), ..was.clone() };
    way.custom_plugins.reload(&was, now).map_err(|why| if why.ends_with(BIN_COLLISION_FIX) { Rejected::invalid(why) } else { Rejected::Failed { error: why } })?;
    if let Some(connection) = &connection {
        let entry = pill_proto::IntegrationCatalogSyncEntry {
            connection: connection.id.clone(),
            tier: pill_proto::IntegrationTier::Custom,
            capability_tiers: read.entry.offered_tiers(),
            clear_default_node: false,
            valid_providers: None,
            clear_profile_nodes: false,
            plugin_sha256: Some(manifest_sha256.clone()),
        };
        // Each its own: the record moves on with every one.
        let id = format!("integration-plugin-update:{}:{}:{}", connection.id, way.clock.now(), way.record.revision());
        let refused = match way.record.hub(id, Command::HubIntegrationSyncCatalog(pill_proto::IntegrationSyncCatalog { entries: vec![entry] })).await {
            Ok(applied) if applied.replayed || matches!(applied.output, pill_proto::Output::Skipped { .. }) => Some(Rejected::conflict(format!("{}'s connection changed meanwhile: check it again, then update", was.id))),
            Ok(_) => None,
            Err(refused) => Some(refused),
        };
        if let Some(refused) = refused {
            let id = was.id.clone();
            // A rollback that cannot be written is said, never in place of
            // why the update did not go through.
            if let Err(error) = way.custom_plugins.update(&id, |kept| *kept = was) {
                eprintln!("pill-hub: {id} was not updated and what it was could not be put back: {error}");
            }
            return Err(refused);
        }
    }
    // No server started from the old one is called again: its sessions end
    // here and on their hosts, each harness opening a new one on its next
    // call. A hosted server's is planned anew with every message
    // (`McpHub::forward_remote`).
    if let Some(mcp) = way.mcp() {
        for key in profiles.iter().map(|p| p.id.as_str()).chain(connection.iter().map(|c| c.id.as_str())) {
            mcp.end_stdio_sessions(&read.entry.id, key);
        }
    }
    Ok(pill_proto::Output::IntegrationPluginUpdated { id: read.entry.id, state: CustomPluginState::Ok.as_str().to_owned(), manifest_sha256, changes: changed })
}

/// Whether `pane` is one an integration's setup sends its owner to: a
/// built-in whose way in is a machine's permission (`local_permission`),
/// and a pane that way names (`os_permissions`). No other integration opens
/// any.
fn opens_pane(entry: &Entry, pane: pill_proto::integrations_exec::LocalPermissionPane) -> bool {
    use pill_plugin::integration::{AuthFlow, OsPermission};
    use pill_proto::integrations_exec::LocalPermissionPane;
    let permission = match pane {
        LocalPermissionPane::Calendars => OsPermission::Calendars,
        LocalPermissionPane::Reminders => OsPermission::Reminders,
        LocalPermissionPane::FullDiskAccess => OsPermission::FullDiskAccess,
        LocalPermissionPane::Automation => OsPermission::Automation,
        LocalPermissionPane::Unknown => return false,
    };
    entry.manifest.built_in && entry.package_dir.is_none() && entry.manifest.auth.ways().iter().any(|way| way.flow == AuthFlow::LocalPermission && way.os_permissions.contains(&permission))
}

/// `node_id` as a pane's opening takes it: `node` stands in for it where it
/// is left out, as the machine is named elsewhere.
pub(super) fn node_id_or_node(args: &Value) -> Value {
    let mut args = args.clone();
    if let Some(map) = args.as_object_mut() {
        if map.get("node_id").is_none_or(Value::is_null) {
            if let Some(node) = map.get("node").cloned() {
                map.insert("node_id".into(), node);
            }
        }
    }
    args
}

/// `integration.open_privacy_pane`: one pane of System Settings › Privacy &
/// Security ([`LocalPermissionPane`], a closed list: never an address)
/// opened on the owner's Mac `node_id` (or `node`), for the integration
/// `integration_id`, which must ask for that permission ([`opens_pane`]).
/// The owner's alone; a machine that is no Mac is told so before it is
/// asked, and one from before is told to update
/// ([`crate::files::Files::integration`]'s gates). Never written.
///
/// [`LocalPermissionPane`]: pill_proto::integrations_exec::LocalPermissionPane
pub(super) async fn open_privacy_pane(way: &WayIn, actor: &Actor, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    open_privacy_pane_by(way, actor, None, args).await
}

/// [`open_privacy_pane`] for a thread (`by`), the integration and any profile
/// named looked up as the thread sees them, or the owner's own screen's
/// (none).
pub(super) async fn open_privacy_pane_by(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use pill_proto::integrations_exec::LocalPermissionPane;
    use pill_proto::{Applied, Output, Rejected};
    owner_only(way, actor, OPEN_PRIVACY_PANE_COMMAND).await?;
    let args = node_id_or_node(args);
    let pane = match args.get("pane").cloned().map(serde_json::from_value::<LocalPermissionPane>) {
        Some(Ok(pane)) if pane != LocalPermissionPane::Unknown => pane,
        _ => return Err(Rejected::invalid("`pane` is `calendars`, `reminders`, `full_disk_access` or `automation`")),
    };
    let Target { entry, node, .. } = target_in(way, &args, false, by).await?;
    if !opens_pane(&entry, pane) {
        return Err(Rejected::invalid(format!("{}'s setup asks for no such permission of a Mac's", entry.name())));
    }
    let id = node.clone();
    let row = way.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let row = row.ok_or_else(|| Rejected::invalid("no machine of the workspace has that id"))?;
    let said = |ok: bool, error: Option<String>| Ok(Applied { revision: way.record.revision(), events: Vec::new(), output: Output::IntegrationOwnerStep { ok, stdout: None, stderr: None, exit_code: None, error }, replayed: false });
    if matches!(pill_proto::integrations_exec::os_kind_of(&row.os), Some(kind) if kind != "macos") {
        return said(false, Some(format!("Only a Mac has System Settings to open: {} is not one", row.name)));
    }
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    match files.integration(&node, IntegrationOp::OpenPrivacyPane { pane }, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await {
        Ok(IntegrationResult::PrivacyPaneOpened { ok, reason }) => said(ok, reason),
        Ok(IntegrationResult::Refused { reason }) | Err(reason) => said(false, Some(reason)),
        Ok(other) => Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    }
}

/// The owner's own check of an integration's machine permissions
/// (`local_permission`), once `probed` failed with its tool there: macOS is
/// asked, on that Mac's screen, for what it has not been asked yet
/// ([`IntegrationOp::LocalPermissionAsk`]), and the check run again once it
/// answered. A check that passed is never asked over, nor its answer
/// changed. A check alone never asks, so nothing the hub runs by itself
/// (the health check) raises a question. A machine from before asks nothing
/// apart: its check stands as it was, as it does where nothing was asked.
///
/// `press`: what the screen said (`ask_permission`). True, the owner's press
/// for it; false, a look of the sheet's own, which asks nothing; not said, a
/// screen from before or a Connect: asked only where the check itself found
/// macOS has not asked, which that screen's check had macOS do before.
async fn asked_first(way: &WayIn, actor: &Actor, target: &Target, provider: Option<&str>, op: IntegrationOp, probed: IntegrationResult, press: Option<bool>) -> Result<IntegrationResult, String> {
    let IntegrationResult::Probed { found: true, ok: false, reason } = &probed else { return Ok(probed) };
    let unasked = reason.as_deref().is_some_and(|reason| reason.contains(pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED));
    if !press.unwrap_or(unasked) {
        return Ok(probed);
    }
    let entry = &target.entry;
    let asks = entry.manifest.built_in && entry.package_dir.is_none() && entry.manifest.way(provider).is_ok_and(|way| way.flow == pill_plugin::integration::AuthFlow::LocalPermission);
    let Some(files) = way.files().filter(|files| asks && files.asks_local_permissions(&target.node)) else { return Ok(probed) };
    let ask = IntegrationOp::LocalPermissionAsk { integration_id: entry.id.clone() };
    let wait = Duration::from_millis(pill_proto::integrations_exec::LOCAL_PERMISSION_ASK_DEADLINE_MS) + ANSWER_GRACE;
    match files.integration(&target.node, ask, wait).await {
        Ok(IntegrationResult::LocalPermissionAsked { asked: true, reason: Some(reason) }) => Ok(IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) }),
        Ok(IntegrationResult::LocalPermissionAsked { asked: true, reason: None }) => probe(way, actor, &target.node, &target.planned, op).await,
        // Nothing was asked (Dia, a permission refused already, another
        // question up), or it could not be put: the check stands, and is
        // not run a second time.
        _ => Ok(probed),
    }
}

/// Where a profile was kept as a thread's ask to keep or forget its secrets
/// was weighed ([`check_thread_setup_step`]), which the step is held to as
/// the owner's yes runs it, whatever the profile has become since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SetupPin {
    /// Not held: the owner's own screen's step, or one asked for before a
    /// pin was kept. Wherever the profile is now.
    None,
    /// At the hub, a hosted server's API key ([`crate::remote_mcp_key`]):
    /// never sent to a machine, as none was weighed.
    HubKeyed,
    /// On this machine, the one weighed.
    Machine(NodeId),
}

/// A pinned step's refusal where the profile's key is not the hub's to keep
/// any more.
pub(super) const NOT_HUB_KEYED_NOW: &str = "that profile is no longer a hosted API-key profile: ask again";
/// A pinned step's refusal where the profile is not on the machine weighed.
pub(super) const OFF_ITS_MACHINE_NOW: &str = "that profile moved off its machine: ask again";

/// One of the owner's setup commands on a profile's machine: installed, its
/// secrets kept or let go, tested, signed in or out. Each step is a function
/// of its own, built on the heap ([`built_on_heap`]): written out here, every
/// one of them took room in this poll frame in an unoptimised build,
/// whichever ran (0.9 MiB of a worker's 2 MiB; wiki
/// `engineering/hub-debug-stack-headroom`). `pin`: where a profile's secrets
/// were as a thread asked for the step, if one did.
pub(super) async fn setup_command(way: &WayIn, actor: &Actor, pin: &SetupPin, name: &str, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    setup_command_in(way, actor, None, pin, name, args).await
}

/// [`setup_command`] for a test or an owner's step a thread runs for the
/// owner (`by`), or his own screen's (none): the profile is looked up as the
/// thread sees it, so one it does not see, kept since its call was weighed,
/// is no profile to it here either.
pub(super) async fn setup_command_by(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, name: &str, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    setup_command_in(way, actor, by, &SetupPin::None, name, args).await
}

async fn setup_command_in(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, pin: &SetupPin, name: &str, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use pill_proto::{Applied, Rejected};
    owner_only(way, actor, name).await?;
    // A hosted server's API key is the hub's to keep and test, never a
    // machine's ([`crate::remote_mcp_key`]): nor the hub's where a machine
    // was weighed for it, nor a machine's where none was.
    if matches!(pin, SetupPin::Machine(_)) {
        if built_on_heap(|| crate::remote_mcp_key::key_target(way, args, by)).await?.is_some() {
            return Err(Rejected::invalid(OFF_ITS_MACHINE_NOW));
        }
    } else if let Some(output) = built_on_heap(|| crate::remote_mcp_key::setup_by(way, actor, by, name, args)).await? {
        return Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false });
    }
    if *pin == SetupPin::HubKeyed {
        return Err(Rejected::invalid(NOT_HUB_KEYED_NOW));
    }
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    let output = match name {
        INSTALL_COMMAND => built_on_heap(|| install_step(way, files, args)).await?,
        SECRET_SET_COMMAND => built_on_heap(|| secret_set_step(way, files, pin, args)).await?,
        SECRET_IMPORT_COMMAND => built_on_heap(|| secret_import_step(way, files, args)).await?,
        SECRET_CLEAR_COMMAND => built_on_heap(|| secret_clear_step(way, files, pin, args)).await?,
        TEST_COMMAND => built_on_heap(|| test_step(way, actor, by, args)).await?,
        OWNER_STEP_COMMAND => built_on_heap(|| one_owner_step(way, actor, by, args)).await?,
        other => return Err(Rejected::invalid(format!("`{other}` is not an integration's setup command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// `integration.install`: the program installed on the machine named.
async fn install_step(way: &WayIn, files: &std::sync::Arc<crate::files::Files>, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let failed = |error: String| Rejected::Failed { error };
    if opt_text(args, "node_id")?.is_none() {
        return Err(Rejected::invalid("name the `node_id` to install on"));
    }
    let target = target_of(way, args, false).await?;
    // A machine of a system it does not run on is told so before it
    // is asked; the machine itself refuses it too
    // (`InstallOrder::os_support`).
    if let Some(why) = node_os_refusal(way, &target.entry, &target.node).await? {
        return Ok(Output::IntegrationInstalled { ok: false, installed: false, version: None, error: Some(why) });
    }
    let order = plan_install(&target.entry).map_err(Rejected::invalid)?;
    Ok(match files.integration(&target.node, IntegrationOp::Install { install: order }, INSTALL_WAIT + ANSWER_GRACE).await.map_err(failed)? {
        IntegrationResult::Installed { installed, version, reason } => Output::IntegrationInstalled { ok: installed, installed, version, error: reason },
        IntegrationResult::Refused { reason } => Output::IntegrationInstalled { ok: false, installed: false, version: None, error: Some(reason) },
        other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    })
}

/// The profile whose secrets a step keeps or forgets, on its machine: where
/// `pin` holds it to one, the machine that keeps it now, by its own row or
/// its connection's. One kept on none any more is refused too: the machine
/// named is no proof it is still there ([`target_in`] takes it as asked).
async fn secrets_target(way: &WayIn, pin: &SetupPin, args: &Value) -> Result<Target, pill_proto::Rejected> {
    let target = target_of(way, args, true).await?;
    match pin {
        SetupPin::Machine(weighed) if target.at.as_ref().and_then(|at| at.node.as_ref()) != Some(weighed) => Err(pill_proto::Rejected::invalid(OFF_ITS_MACHINE_NOW)),
        _ => Ok(target),
    }
}

/// `integration.profile_secret_set`: the secrets given, kept on the profile's
/// machine.
async fn secret_set_step(way: &WayIn, files: &std::sync::Arc<crate::files::Files>, pin: &SetupPin, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let failed = |error: String| Rejected::Failed { error };
    let target = secrets_target(way, pin, args).await?;
    let Some(Value::Object(given)) = args.get("secrets") else { return Err(Rejected::invalid("`secrets` is an object of each secret's name to its value")) };
    if given.is_empty() {
        return Err(Rejected::invalid("give at least one secret to keep"));
    }
    let mut values = BTreeMap::new();
    for (key, value) in given {
        let Value::String(value) = value else { return Err(Rejected::invalid(format!("{key:?}'s value is text"))) };
        if value.is_empty() || value.contains('\0') {
            return Err(Rejected::invalid(format!("{key:?}'s value is empty or holds a NUL byte")));
        }
        values.insert(key.clone(), value.clone());
    }
    let provider = target.entry.provider_of(target.row.as_ref());
    chosen_way(&target.entry, provider)?;
    let named = named_secrets(&target.entry, provider, values.keys().cloned())?;
    let secrets = SecretMap(named.iter().map(|(key, env)| (env.clone(), values.get(key).cloned().unwrap_or_default())).collect());
    let op = IntegrationOp::ProfileSecretSet { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()), secrets, forge_hosts: forge_token_hosts(&target.entry, target.row.as_ref()) };
    Ok(match files.integration_planned(&target.node, &target.planned, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await.map_err(failed)? {
        IntegrationResult::SecretsSaved { saved } => {
            signed_in_again(way, &target.entry, target.row.as_ref());
            Output::IntegrationSecretsSaved { ok: true, saved_keys: named.into_iter().filter(|(_, env)| saved.contains(env)).map(|(key, _)| key).collect() }
        }
        IntegrationResult::Refused { reason } => return Err(failed(reason)),
        other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    })
}

/// `integration.profile_secret_import`: a secret another program on the
/// machine keeps, taken into the profile.
async fn secret_import_step(way: &WayIn, files: &std::sync::Arc<crate::files::Files>, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let failed = |error: String| Rejected::Failed { error };
    let target = target_of(way, args, true).await?;
    let order = plan_secret_import(&target.entry, target.row.as_ref(), opt_text(args, "provider")?.as_deref()).map_err(Rejected::invalid)?;
    let (name, env) = (order.name.clone(), order.env.clone());
    let op = IntegrationOp::ProfileSecretImport { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()), source: order.source, env: order.env, pattern: order.pattern };
    Ok(match files.integration_planned(&target.node, &target.planned, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await.map_err(failed)? {
        IntegrationResult::SecretImported { saved, account_label } => {
            signed_in_again(way, &target.entry, target.row.as_ref());
            Output::IntegrationSecretImported { ok: true, saved_keys: if saved.contains(&env) { vec![name] } else { Vec::new() }, account_label: account_label.as_deref().and_then(shown_account_label) }
        }
        IntegrationResult::Refused { reason } => return Err(failed(reason)),
        other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    })
}

/// `integration.profile_secret_clear`: the secrets named, or every one, gone
/// from the profile's machine.
async fn secret_clear_step(way: &WayIn, files: &std::sync::Arc<crate::files::Files>, pin: &SetupPin, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let failed = |error: String| Rejected::Failed { error };
    let target = secrets_target(way, pin, args).await?;
    let provider = target.entry.provider_of(target.row.as_ref());
    chosen_way(&target.entry, provider)?;
    let keys: Vec<String> = match args.get("keys") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(keys)) => keys.iter().map(|key| key.as_str().map(str::to_owned).ok_or_else(|| Rejected::invalid("`keys` are the secrets' names, as text"))).collect::<Result<_, _>>()?,
        Some(_) => return Err(Rejected::invalid("`keys` is a list of the secrets' names")),
    };
    // A sign-in the hub keeps and hands over (`oauth_pkce`), cleared
    // whole or by any variable it is handed in: signed out for real,
    // never handed over again behind the owner's back.
    let envs = target.row.as_ref().map(|row| oauth_pkce::handed_envs(&target.entry, row.provider.as_deref())).unwrap_or_default();
    let (handed, keys): (Vec<String>, Vec<String>) = keys.into_iter().partition(|key| envs.contains(key));
    // None named: every one the profile's way in asks for.
    // Worked out first: a name it does not know signs nothing out.
    let named = if keys.is_empty() { secret_names(&target.entry, provider).into_iter().collect() } else { named_secrets(&target.entry, provider, keys.clone())? };
    // Why some of it may still be on a machine: said once everything
    // else asked for is cleared too.
    let mut held = None;
    if let Some(row) = target.row.as_ref().filter(|_| !envs.is_empty() && (!handed.is_empty() || keys.is_empty())) {
        held = oauth_pkce::clear(way, &target.entry, row, &target.node).await.map_err(failed)?;
        if keys.is_empty() && !handed.is_empty() {
            return match held {
                Some(why) => Err(failed(why)),
                None => Ok(Output::IntegrationSecretsCleared { ok: true, cleared_keys: handed }),
            };
        }
    }
    let envs: Vec<String> = if keys.is_empty() { Vec::new() } else { named.iter().map(|(_, env)| env.clone()).collect() };
    let op = IntegrationOp::ProfileSecretClear { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()), keys: envs };
    let answered = files.integration_planned(&target.node, &target.planned, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await;
    if let Some(why) = held {
        return Err(failed(why));
    }
    Ok(match answered.map_err(failed)? {
        IntegrationResult::SecretsCleared { cleared } => {
            Output::IntegrationSecretsCleared { ok: true, cleared_keys: handed.into_iter().chain(named.into_iter().filter(|(_, env)| cleared.contains(env)).map(|(key, _)| key)).collect() }
        }
        IntegrationResult::Refused { reason } => return Err(failed(reason)),
        other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    })
}

/// `integration.profile_test`: the profile's sign-in renewed where it is due,
/// then its check run. `by`: as [`setup_command_by`]'s.
async fn test_step(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let failed = |error: String| Rejected::Failed { error };
    // A hosted server's profile is checked by the hub itself, as
    // the health check checks it: no machine keeps it.
    if let Some(output) = built_on_heap(|| health::manual_remote_test(way, args, by)).await? {
        return Ok(output);
    }
    let target = target_in(way, args, true, by).await?;
    // One the hub was to test itself names no machine weighed: should it be
    // a machine's by now, that one is weighed here.
    if let Some(thread) = by {
        node_for_thread(way, thread, &target.node).await?;
    }
    // A profile of an integration with more than one way in is
    // checked under its own, never passed for want of a test.
    chosen_way(&target.entry, target.entry.provider_of(target.row.as_ref()))?;
    // A sign-in the hub keeps for the program (`oauth_pkce`), renewed
    // and handed to the machine before it is tested.
    let fresh = match &target.row {
        Some(row) => built_on_heap(|| oauth_pkce::ensure_fresh(way, &target.entry, row, &target.node)).await,
        None => Ok(()),
    };
    let op = plan_probe(&target.entry, target.row.as_ref(), EXEC_TIMEOUT_DEFAULT_MS).map_err(Rejected::invalid)?;
    let probed = match fresh {
        Ok(()) => app_named(&target.entry, pair_checked(target.row.as_ref(), built_on_heap(|| probe(way, actor, &target.node, &target.planned, op)).await.map_err(failed)?, false)),
        Err(reason) => IntegrationResult::Refused { reason },
    };
    oauth_pkce::missed(way, &target.node, &probed);
    built_on_heap(|| checked(way, &target, &probed)).await;
    Ok(match probed {
        IntegrationResult::Probed { found: false, reason, .. } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason.unwrap_or_else(|| format!("{} is not installed on that machine", target.entry.name()))) },
        IntegrationResult::Probed { ok: true, .. } => {
            checked_ok(way, &target.entry, target.row.as_ref());
            Output::IntegrationTested { ok: true, summary: Some(format!("{} answered as {}", target.entry.name(), slug_of(target.row.as_ref()))), error: None }
        }
        IntegrationResult::Probed { reason, .. } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason.unwrap_or_else(|| "its check did not pass".into())) },
        IntegrationResult::Refused { reason } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason) },
        other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    })
}

/// `integration.owner_step`: a sign-in, its second half, a check or a sign-out
/// run on the profile's machine. `by`: as [`setup_command_by`]'s.
async fn one_owner_step(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, args: &Value) -> Result<pill_proto::Output, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let failed = |error: String| Rejected::Failed { error };
    let step = match opt_text(args, "step")?.as_deref() {
        Some("login") => OwnerStep::Login,
        Some("probe") => OwnerStep::Probe,
        Some("logout") => OwnerStep::Logout,
        Some("login_complete") => OwnerStep::LoginComplete,
        _ => return Err(Rejected::invalid("`step` is `login`, `login_complete`, `probe` or `logout`")),
    };
    // The code its page showed, for a sign-in's second step alone:
    // never said back, whatever is wrong with it.
    let code = match (step, opt_text(args, "code")?) {
        (OwnerStep::LoginComplete, Some(code)) => Some(SecretString::new(code)),
        (OwnerStep::LoginComplete, None) => return Err(Rejected::invalid("paste the code the sign-in page showed")),
        (_, Some(_)) => return Err(Rejected::invalid("only `step: login_complete` takes a `code`")),
        (_, None) => None,
    };
    let mut target = owner_target_in(way, args, by).await?;
    // A sign-in finished with a pasted code runs live
    // (`integration.owner_step_start`), never as one step: only a
    // screen from before those asks for it here, and it has nowhere
    // to take the code. Said before anything is sent to the machine.
    if step == OwnerStep::Login && signing_way(&target.entry, target.row.as_ref(), opt_text(args, "provider")?.as_deref()).is_some_and(|auth_way| auth_way.pastes_code()) {
        return Err(Rejected::invalid(if by.is_some() { PASTED_CODE_IS_THE_OWNERS } else { PASTED_CODE_NEEDS_A_NEWER_SCREEN }));
    }
    // A sign-out with no profile named runs in the `default` folder:
    // where a profile is kept under that slug, it is that profile's,
    // held to its own way in and kept as signed out, never a session
    // gone from its machine while its row still says signed in.
    if step == OwnerStep::Logout && default_kept(way, &target).await?.is_some() {
        target = target_in(way, &naming_default(args), true, by).await?;
    }
    // The host's check runs as `integration.profile_test` does: its
    // test, then its cleanup whatever the test did (Blender's
    // `session.shutdown`), or the site's own check (Resend).
    if step == OwnerStep::Probe {
        // The profile's way in, else the one the owner names (as
        // `login` takes it), checked as `profile_test` checks it.
        // A profile's check runs under the profile's own way in: a
        // way in named beside it must be that one, never another
        // nor one the profile has not chosen.
        let named = opt_text(args, "provider")?;
        let own = target.entry.provider_of(target.row.as_ref());
        let provider = match (&target.row, named.as_deref()) {
            (Some(_), Some(given)) if own != Some(given) => {
                return Err(Rejected::invalid(format!("that profile signs in {}: a check runs under the profile's own way in", own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`, not `{given}`")))));
            }
            (Some(_), _) => own,
            (None, given) => given,
        };
        chosen_way(&target.entry, provider)?;
        let op = plan_probe_with_provider(&target.entry, target.row.as_ref(), provider, EXEC_TIMEOUT_DEFAULT_MS).map_err(Rejected::invalid)?;
        // OpenBao's one-time token (NI-W4): checked once the address
        // answers, dropped on the machine at once, never kept.
        let verify = vault_lease::credential_arg(&json!({ "credential": args.get("verify_token").cloned().unwrap_or(Value::Null) })).map_err(|why| Rejected::invalid(why.replace("credential", "verify_token")))?;
        let probed = built_on_heap(|| probe(way, actor, &target.node, &target.planned, op.clone())).await.map_err(failed)?;
        // The owner's press (`ask_permission: true`) has macOS ask
        // where it has not yet; a look of the sheet's own never does.
        let press = args.get("ask_permission").and_then(Value::as_bool);
        let probed = built_on_heap(|| asked_first(way, actor, &target, provider, op, probed, press)).await.map_err(failed)?;
        let probed = app_named(&target.entry, pair_checked(target.row.as_ref(), probed, false));
        built_on_heap(|| checked(way, &target, &probed)).await;
        let output = match probed {
            IntegrationResult::Probed { found, ok, reason } => {
                let mut passed = found && ok;
                let mut error = (!passed).then(|| reason.unwrap_or_else(|| if found { "its check did not pass".into() } else { format!("{} is not installed on that machine", target.entry.name()) }));
                if let (true, Some(token)) = (passed, verify) {
                    if let Err(why) = built_on_heap(|| vault_lease::verify_token(way, &target.entry, target.row.as_ref(), &target.planned, &target.node, token)).await {
                        passed = false;
                        error = Some(why);
                    }
                }
                Output::IntegrationOwnerStep { ok: passed, stdout: None, stderr: None, exit_code: Some(if passed { 0 } else { 1 }), error }
            }
            IntegrationResult::Refused { reason } => Output::IntegrationOwnerStep { ok: false, stdout: None, stderr: None, exit_code: None, error: Some(reason) },
            other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
        };
        return Ok(output);
    }
    // A profile is signed in and out, and its sign-in finished, under
    // its own way in, as it is checked: a way in named beside it must
    // be that one.
    if let (Some(_), Some(given)) = (&target.row, opt_text(args, "provider")?) {
        let own = target.entry.provider_of(target.row.as_ref());
        if own != Some(given.as_str()) {
            return Err(Rejected::invalid(format!(
                "that profile signs in {}: it is {} under the profile's own way in",
                own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`, not `{given}`")),
                if step == OwnerStep::Logout { "signed out" } else { "signed in" }
            )));
        }
    }
    // A Bitwarden profile on its own server: that server set first
    // (NI-W4), so the sign-in and every unlock reach it.
    if step == OwnerStep::Login {
        built_on_heap(|| vault_lease::bitwarden_server_first(way, actor, &target.entry, target.row.as_ref(), &target.node)).await.map_err(Rejected::invalid)?;
    }
    let run = match &target.row {
        Some(row) => plan_owner_step_for(&target.entry, Some(row), step),
        None => plan_owner_step(&target.entry, DEFAULT_PROFILE, opt_text(args, "provider")?.as_deref(), step),
    }
    .map_err(Rejected::invalid)?;
    // Telegram's server reads its session as it starts: one running
    // goes on signed in until it is ended.
    let ends_server = step == OwnerStep::Logout && run.telegram_auth.is_some();
    // Checked before it leaves, on the vector it goes in: the
    // placeholder itself is filled in on the machine alone.
    if let Some(code) = &code {
        let (_, after_dashes) = owner_step_code_slot(&run.argv).map_err(Rejected::invalid)?;
        owner_step_code_check(code.expose(), !after_dashes).map_err(Rejected::invalid)?;
    }
    Ok(match built_on_heap(|| owner_step(way, actor, &target.node, &target.planned, run, step, code)).await.map_err(failed)? {
        IntegrationResult::Ran(out) => {
            if ends_server && out.exit_code == Some(0) {
                signed_in_again(way, &target.entry, target.row.as_ref());
            }
            // Signed out: the profile is kept as one, never shown
            // signed in until a check passes again.
            if step == OwnerStep::Logout && out.exit_code == Some(0) {
                signed_out(way, target.row.as_ref()).await;
            }
            // In or out, what its server's sessions hold is of
            // before: ended here too, for a machine that does not
            // end them itself.
            if out.exit_code == Some(0) {
                signed_in_again(way, &target.entry, target.row.as_ref());
            }
            Output::IntegrationOwnerStep { ok: out.exit_code == Some(0), stdout: Some(out.stdout), stderr: Some(out.stderr), exit_code: out.exit_code, error: None }
        }
        IntegrationResult::Refused { reason } => Output::IntegrationOwnerStep { ok: false, stdout: None, stderr: None, exit_code: None, error: Some(reason) },
        other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
    })
}

/// A profile signed in anew on its machine (its secret read from an app or
/// kept by the owner, or its own sign-in run again), or signed out there:
/// the MCP engine forgets its last refused token and ends the sessions its
/// server opened with the old one, at every level
/// ([`crate::mcp_proxy::McpHub::profile_signed_in_again`]).
pub(super) fn signed_in_again(way: &WayIn, entry: &Entry, row: Option<&IntegrationProfileRow>) {
    if let Some(row) = row {
        profile_signed_in_again(way, &entry.id, &row.id);
    }
}

/// [`signed_in_again`], by the integration's and the profile's ids.
pub(super) fn profile_signed_in_again(way: &WayIn, integration: &str, profile: &pill_proto::IntegrationProfileId) {
    if let Some(files) = way.files() {
        files.signed_in_anew(profile);
    }
    if let Some(mcp) = way.mcp.get() {
        mcp.profile_signed_in_again(integration, profile);
    }
}

/// A profile whose test passed with no secret changed: the MCP engine
/// forgets its last refused token, its live sessions kept
/// ([`crate::mcp_proxy::McpHub::profile_checked_ok`]).
pub(super) fn checked_ok(way: &WayIn, entry: &Entry, row: Option<&IntegrationProfileRow>) {
    if let (Some(row), Some(mcp)) = (row, way.mcp.get()) {
        mcp.profile_checked_ok(&entry.id, &row.id);
    }
}

/// What `integration.profile_secret_import` asks of a profile's machine:
/// the source, and the one secret's manifest name, variable and pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretImportOrder {
    pub source: pill_proto::integrations_exec::LocalSecretSource,
    pub name: String,
    pub env: String,
    pub pattern: Option<String>,
}

/// `integration.profile_secret_import` checked against the manifest: a
/// built-in's way in (the profile's own, or `provider` where the owner
/// names one) that reads its one secret from an app on the machine
/// (`local_secret_import`), kept as that importer's own variable. A way
/// named beside a profile keeps the same secret the profile's own way
/// reads, by name and variable: an older pasted-token profile is
/// refreshed from the app, never left with a secret it does not read.
pub fn plan_secret_import(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>) -> Result<SecretImportOrder, String> {
    if !entry.manifest.built_in || entry.package_dir.is_some() {
        return Err(format!("{} reads no app's sign-in: only a built-in integration does", entry.name()));
    }
    let own = entry.provider_of(row);
    let way = entry.manifest.way(provider.or(own))?;
    let Some(import) = way.local_secret_import else {
        return Err(format!("{}'s way in reads no app's sign-in: paste its secret instead", entry.name()));
    };
    let [secret] = way.secrets else {
        return Err(format!("{}'s way in reads one secret from the app", entry.name()));
    };
    if secret.env != import.env() || import.integration_id() != entry.manifest.id {
        return Err(format!("{}'s way in names a secret its importer does not read", entry.name()));
    }
    if let (Some(_), Some(given)) = (row, provider) {
        if Some(given) != own {
            let kept = entry.manifest.way(own)?;
            if !kept.secrets.iter().any(|kept| kept.name == secret.name && kept.env == secret.env) {
                return Err(format!("that profile signs in {}, which keeps another secret: add a profile for this way in", own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`"))));
            }
        }
    }
    Ok(SecretImportOrder { source: import.source(), name: secret.name.clone(), env: secret.env.clone(), pattern: secret.pattern.clone() })
}

/// An account's name a machine said, as the screen shows it: no control or
/// direction characters, spaces folded, at most
/// [`pill_proto::integrations_exec::ACCOUNT_LABEL_MOST`] characters, and
/// never one that looks like a token. The machine cleans it first; the
/// hub holds it to the same, whatever an older or odd machine says.
pub fn shown_account_label(said: &str) -> Option<String> {
    let invisible = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let cleaned: String = said.chars().map(|c| if invisible(c) { ' ' } else { c }).collect();
    let folded = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let label: String = folded.chars().take(pill_proto::integrations_exec::ACCOUNT_LABEL_MOST).collect::<String>().trim_end().to_owned();
    let token_like = label.starts_with("eyJ") || (!label.contains(' ') && label.matches('.').count() >= 2);
    (!label.is_empty() && !token_like).then_some(label)
}

/// Refused while a profile of an integration with more than one way in
/// names none: which secrets it keeps depends on the way it signs in with.
pub(super) fn chosen_way(entry: &Entry, provider: Option<&str>) -> Result<(), pill_proto::Rejected> {
    if entry.manifest.auth.providers.len() > 1 && provider.is_none() {
        return Err(pill_proto::Rejected::invalid(format!("{} signs in more than one way: pick the profile's way in (`provider`) first", entry.name())));
    }
    Ok(())
}

/// What a host's check of a profile found, kept on its row
/// (`hub.integration_profile_checked`): signed in or not, why, and when it
/// was last tested, as the health check reads a check
/// ([`health::classify`]): a program not found is `missing_binary`, a
/// machine's permission denied `permission_revoked` (one macOS has not
/// asked for, by how the profile stood: [`health::settled`]), a passing
/// outage (a 5xx, a timeout, a lock held) transient, anything else signed
/// out. A machine that refused the check says nothing of the sign-in, and
/// nothing is kept of a profile moved since `target` was read. Best effort:
/// the check's answer stands whatever this does.
pub(super) async fn checked(way: &WayIn, target: &Target, probed: &IntegrationResult) {
    let Some(row) = &target.row else { return };
    let found = health::settled(&way.record, row, health::classify(&target.entry, row.provider.as_deref(), probed, false)).await;
    checked_as(way, target, found, None).await;
}

/// [`checked`] of what is known already, with whose sign-in it is where the
/// profile's was just replaced ([`local_signin`]): one write for both.
pub(super) async fn checked_as(way: &WayIn, target: &Target, found: health::Found, account_label: Option<String>) {
    let (Some(row), Some(at)) = (&target.row, &target.at) else { return };
    let Some(checked) = found.command_at(&row.id, at.clone()) else { return };
    let command = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked { account_label, ..checked });
    // A fresh ULID, never the clock alone: two checks in one millisecond
    // are two state changes, never one taken for a replay of the other.
    let id = way.command_id("integration-checked", row.id.as_str());
    if let Err(err) = way.record.hub(id, command).await {
        eprintln!("pill-hub: profile {}'s check could not be kept: {err}", row.id);
    }
}

/// A profile its owner signed out (`integration.owner_step` `logout`), kept
/// so on its row (`hub.integration_profile_checked`: expired, "Signed
/// out"). Best effort: the step's answer stands whatever this does.
async fn signed_out(way: &WayIn, row: Option<&IntegrationProfileRow>) {
    let Some(row) = row else { return };
    let command = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::quiet(row.id.clone(), pill_proto::ProfileAuthState::Expired, Some("Signed out".into())));
    let id = way.command_id("integration-signed-out", row.id.as_str());
    if let Err(err) = way.record.hub(id, command).await {
        eprintln!("pill-hub: profile {}'s sign-out could not be kept: {err}", row.id);
    }
}

/// A profile's copy on a machine that is to go ([`spawn_wipe_profiles`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WipeTarget {
    pub integration_id: String,
    /// The profile's slug, by which its machine knows it.
    pub profile: String,
    pub node: NodeId,
    /// The profile's id, or its connection's for what that ran with none.
    pub(super) id: String,
    /// Where the profile stood as this was read, its forge's servers left out:
    /// one back on its machine at another server still left there what it had.
    /// None for a connection's own.
    pub(super) at: Option<pill_proto::IntegrationCheckedAt>,
    /// Whether the owner's assistant may be told of it: read while it is
    /// still there, and never of one kept for sealed work alone.
    pub(super) alert_assistant: bool,
}

/// What of the record a removed profile or connection leaves on its
/// machines (`integration.profile_remove`, `integration.disconnect`), read
/// before the command is applied: each profile's, and, disconnected, what the
/// connection ran with no profile ([`own_wipe_target`]). So does a profile
/// given another slug (`integration.profile_update`), of its old one: no
/// machine knows it by that any more, and another may be added under it. And
/// the profile made for a Git account (`git_account.remove`), or its owner's own
/// tied to one, which stays and may be on another machine by then
/// ([`leaving_with_git_account`]).
///
/// On every machine still paired that each was `used` on, moved since or not
/// ([`used_places`]), and the one it is on now.
///
/// A forge's profile moved to another machine, by itself, as its connection is
/// or as the Git account it is on is (`git_account.update`), leaves all but
/// that one: the Git token it kept goes with it nowhere, and is not left for
/// whatever has that slug there next. So does what a forge's connection kept
/// with no profile, as it is moved: each machine that was `used` on, and while
/// it has no profile the one it is on now. But for the one a profile of
/// [`DEFAULT_PROFILE`] is pinned to, where it is that one's by now. Any other
/// integration's is there still, for it to be moved back to: a browser open on
/// the machine it left too, which ends by itself. Disconnected, it is wiped off each of them. A connection that
/// names no machine any more is used on any, and leaves none.
///
/// Another integration's profile or connection that does not read is no error
/// here: neither leaves anything by it. One of its own is, never nothing left.
/// But for a Git account's, whose profiles are looked for in every
/// integration's: any that does not read may be one.
pub(crate) fn wipe_targets(store: &SqliteStore, command: &Command, used: &[used_places::Used]) -> Result<Vec<WipeTarget>, pill_record::StoreError> {
    // The machine a profile that is only moved goes to.
    let mut stays_on = None;
    // Whether the connection has no profile, and where one that stays as it
    // moves has the slug of its own use.
    let (mut alone, mut default_pinned) = (false, None);
    let (connection, profiles): (Option<IntegrationConnectionRow>, Vec<IntegrationProfileRow>) = match command {
        Command::IntegrationProfileRemove(remove) => (None, store.find::<IntegrationProfileRow>(remove.profile.as_str())?.into_iter().collect()),
        Command::IntegrationProfileUpdate(update) => {
            let Some(row) = store.find::<IntegrationProfileRow>(update.profile.as_str())? else { return Ok(Vec::new()) };
            let slug = update.slug.as_deref().and_then(|slug| pill_proto::profile_slug_check(slug).ok());
            if slug.is_none_or(|slug| slug == row.slug) {
                if !git_token_kept(&row.integration_id) {
                    return Ok(Vec::new());
                }
                let connection = store.integration_connection_of(&row.integration_id)?;
                let own = if update.clear.contains(&pill_proto::IntegrationProfileField::Node) { None } else { update.node.clone().or_else(|| row.node_id.clone()) };
                stays_on = moves_to(connection.as_ref(), &row, own);
                if stays_on.is_none() {
                    return Ok(Vec::new());
                }
            }
            (None, vec![row])
        }
        Command::GitAccountUpdate(update) => {
            let Some(sign_in) = &update.sign_in else { return Ok(Vec::new()) };
            let Some((row, connection)) = on_git_account(store, &update.git_account)?.filter(|(row, _)| git_token_kept(&row.integration_id)) else { return Ok(Vec::new()) };
            let own = pill_record::git_account_node(&row, &update.git_account, sign_in, connection.as_ref());
            stays_on = moves_to(connection.as_ref(), &row, own);
            if stays_on.is_none() {
                return Ok(Vec::new());
            }
            (None, vec![row])
        }
        Command::IntegrationUpdate(update) => {
            let Some(connection) = store.find::<IntegrationConnectionRow>(update.connection.as_str())?.filter(|c| git_token_kept(&c.integration_id)) else { return Ok(Vec::new()) };
            // With no machine named, it and its profiles are used on any.
            let Some(to) = update.default_node.clone().filter(|to| connection.default_node_id.as_ref() != Some(to)) else { return Ok(Vec::new()) };
            stays_on = Some(to);
            let profiles = store.integration_profiles_of(&connection.integration_id)?;
            alone = profiles.is_empty();
            default_pinned = profiles.iter().find(|row| row.slug == DEFAULT_PROFILE).and_then(|row| row.node_id.clone());
            (Some(connection), profiles.into_iter().filter(|row| row.node_id.is_none()).collect())
        }
        Command::GitAccountRemove(remove) => (None, store.all::<IntegrationProfileRow>()?.into_iter().filter(|row| row.git_config.as_ref().and_then(|git| git.legacy_git_account.as_ref()) == Some(&remove.git_account)).collect()),
        Command::IntegrationDisconnect(disconnect) => match store.find::<IntegrationConnectionRow>(disconnect.connection.as_str())? {
            Some(connection) => {
                let profiles = store.integration_profiles_of(&connection.integration_id)?;
                alone = profiles.is_empty();
                (Some(connection), profiles)
            }
            None => return Ok(Vec::new()),
        },
        _ => return Ok(Vec::new()),
    };
    // One no longer paired is never there to be asked. (Where each is now is
    // asked all the same, and told of.)
    let mut still_paired = Vec::new();
    for used in used {
        if store.find::<pill_proto::Node>(used.node.as_str())?.is_some_and(|node| !node.revoked) {
            still_paired.push(used);
        }
    }
    let used = still_paired;
    let mut targets = Vec::new();
    for profile in &profiles {
        targets.extend(wipe_target(store, profile)?);
        for used in used.iter().filter(|used| used.by == profile.id.as_str() && used.slug == profile.slug) {
            targets.push(WipeTarget { integration_id: used.integration.clone(), profile: used.slug.clone(), node: used.node.clone(), id: used.by.clone(), at: None, alert_assistant: told_of_profile(store, profile) });
        }
    }
    if let Some(connection) = &connection {
        let alert_assistant = alone && told_of_connection(store, connection);
        // One only moved that has profiles left just what it was used for.
        if alone || stays_on.is_none() {
            targets.extend(own_wipe_target(connection, alert_assistant));
        }
        for used in used.iter().filter(|used| used.by == connection.id.as_str() && default_pinned.as_ref() != Some(&used.node)) {
            targets.push(WipeTarget { integration_id: used.integration.clone(), profile: used.slug.clone(), node: used.node.clone(), id: used.by.clone(), at: None, alert_assistant });
        }
    }
    // Each place once, as the first of them says it: a profile's own before
    // its connection's, and where it is now before where it was.
    let mut seen = std::collections::HashSet::new();
    targets.retain(|target| stays_on.as_ref() != Some(&target.node) && seen.insert(target.key()));
    Ok(targets)
}

/// The machine `row` is on once its own is `own`, where that is another than it
/// is on now. With none named, it is used on any, and leaves none.
fn moves_to(connection: Option<&IntegrationConnectionRow>, row: &IntegrationProfileRow, own: Option<NodeId>) -> Option<NodeId> {
    own.or_else(|| connection.and_then(|c| c.default_node_id.clone())).filter(|to| pair_node(connection, Some(row)).as_ref() != Some(to))
}

/// The profile a Git account is on, and its integration's connection: none
/// where there is no such account, or it is on none.
pub(crate) fn on_git_account(store: &SqliteStore, account: &pill_proto::GitAccountId) -> Result<Option<(IntegrationProfileRow, Option<IntegrationConnectionRow>)>, pill_record::StoreError> {
    let Some(account) = store.find::<pill_proto::GitAccount>(account.as_str())? else { return Ok(None) };
    let integration = pill_proto::integrations::git_integration_id(account.forge);
    let on = |row: &IntegrationProfileRow| row.git_config.as_ref().and_then(|git| git.legacy_git_account.as_ref()) == Some(&account.id);
    let Some(row) = store.integration_profiles_of(integration)?.into_iter().find(on) else { return Ok(None) };
    Ok(Some((row, store.integration_connection_of(integration)?)))
}

/// Whether a machine may keep a forge's Git token for that integration's
/// profiles ([`pill_proto::integrations_exec::GIT_TOKEN_SECRETS`]).
pub(super) fn git_token_kept(integration: &str) -> bool {
    !pill_proto::integrations_exec::git_token_secrets(integration).is_empty()
}

/// What `connection` may have left on its machine under [`DEFAULT_PROFILE`]:
/// its own use, while it has no profile, a browser still open among it. None:
/// it names no machine.
///
/// One that has profiles is used through them alone: anything there is from
/// before the first was added. That is wiped all the same, but one that fails
/// is only logged (no `alert_assistant`), or each disconnect with its machine
/// away would tell of a sign-in there most likely never was.
fn own_wipe_target(connection: &IntegrationConnectionRow, alert_assistant: bool) -> Option<WipeTarget> {
    let node = pair_node(Some(connection), None)?;
    Some(WipeTarget { integration_id: connection.integration_id.clone(), profile: DEFAULT_PROFILE.into(), node, id: connection.id.to_string(), at: None, alert_assistant })
}

/// Whether the owner's assistant may be told of what `connection` left. Not
/// known is no, and no reason to leave it where it is; nor is it for a profile
/// ([`told_of_profile`]).
fn told_of_connection(store: &SqliteStore, connection: &IntegrationConnectionRow) -> bool {
    assistant_sees_integration(store, &connection.integration_id).unwrap_or_else(|err| {
        eprintln!("pill-hub: whether the owner's assistant may be told of {} could not be read, so it is not: {err}", connection.integration_id);
        false
    })
}

fn told_of_profile(store: &SqliteStore, profile: &IntegrationProfileRow) -> bool {
    store.assistant_sees_integration_profile(&profile.id).unwrap_or_else(|err| {
        eprintln!("pill-hub: whether the owner's assistant may be told of profile {} could not be read, so it is not: {err}", profile.id);
        false
    })
}

/// Whether the owner's assistant may be told of an integration used with no
/// profile, as [`SqliteStore::assistant_sees_integration_profile`] says of a
/// profile: one of the places given it is one the assistant is told of, or
/// none is given it. Never of one given to sealed work alone.
///
/// Given, with no profile, is given whole (`all_profiles`): a place that names
/// profiles alone has no use of it. Nor does a project that is gone, which
/// read as one of no compartment would pass for open work.
pub(super) fn assistant_sees_integration(store: &SqliteStore, integration: &str) -> Result<bool, pill_record::StoreError> {
    let mut given = false;
    for policy in store.integration_policies_of(integration)? {
        if !policy.all_profiles {
            continue;
        }
        let projects = match policy.place.project() {
            None => pill_proto::ProjectReach::None,
            Some(project) if store.find::<pill_proto::Project>(project.as_str())?.is_none() => continue,
            Some(project) => pill_proto::ProjectReach::Only { projects: vec![project.clone()] },
        };
        if store.assistant_sees_reach(&pill_proto::Reach { projects, ..pill_proto::Reach::nowhere() })? {
            return Ok(true);
        }
        given = true;
    }
    if given {
        return Ok(false);
    }
    store.assistant_sees_reach(&pill_proto::Reach::nowhere())
}

/// The one machine `profile` may have left its secrets and folder on: its
/// own, or its connection's. None: it names no machine.
pub fn wipe_target(store: &SqliteStore, profile: &IntegrationProfileRow) -> Result<Option<WipeTarget>, pill_record::StoreError> {
    let connection = store.integration_connection_of(&profile.integration_id)?;
    let Some(node) = pair_node(connection.as_ref(), Some(profile)) else { return Ok(None) };
    let alert_assistant = told_of_profile(store, profile);
    let at = pill_proto::IntegrationCheckedAt::of(connection.as_ref(), profile).on_any_server();
    Ok(Some(WipeTarget { integration_id: profile.integration_id.clone(), profile: profile.slug.clone(), node, id: profile.id.to_string(), at: Some(at), alert_assistant }))
}

/// What an order that reads or writes under a profile's slug on a machine was
/// planned for, held to the record again right before it is sent
/// ([`profile_still_on`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Planned {
    /// That very profile.
    Profile(pill_proto::IntegrationProfileId),
    /// That connection's own use, with no profile, on the machine it names.
    Connection(pill_proto::IntegrationConnectionId),
    /// An owner's setup step with no profile yet, on another machine than that
    /// connection's own.
    Elsewhere(pill_proto::IntegrationConnectionId),
    /// No profile, and held to nothing: a setup before anything is connected,
    /// and the stop of a session begun with no profile, whatever is there since.
    Unconnected,
}

/// What an order is sent to do, as far as that decides where it may go
/// ([`profile_still_on`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Errand {
    /// A step of its setup, a check, or a secret kept or read.
    Setup,
    /// A run of its program.
    Run,
    /// A run that only ends, or asks after, what was begun there
    /// ([`crate::files::Files::integration_finishing`]).
    Finish,
}

impl Planned {
    /// For `profile`, or `connection`'s own use where there is none.
    pub(crate) fn of(profile: Option<&IntegrationProfileRow>, connection: Option<&IntegrationConnectionRow>) -> Planned {
        match (profile, connection) {
            (Some(profile), _) => Planned::Profile(profile.id.clone()),
            (None, Some(connection)) => Planned::Connection(connection.id.clone()),
            (None, None) => Planned::Unconnected,
        }
    }

    /// [`Planned::of`] an owner's setup step on `node`, which may be another
    /// machine than the one the connection names.
    pub(super) fn setup(profile: Option<&IntegrationProfileRow>, connection: Option<&IntegrationConnectionRow>, node: &NodeId) -> Planned {
        match Planned::of(profile, connection) {
            Planned::Connection(id) if pair_node(connection, None).is_some_and(|kept| kept != *node) => Planned::Elsewhere(id),
            planned => planned,
        }
    }

    /// The id of what may leave something on a machine under it
    /// ([`used_places`]): none where that is nobody's yet.
    pub(crate) fn by(&self) -> Option<&str> {
        match self {
            Planned::Profile(id) => Some(id.as_str()),
            Planned::Connection(id) | Planned::Elsewhere(id) => Some(id.as_str()),
            Planned::Unconnected => None,
        }
    }

    /// What an order is refused with once what it was planned for is gone.
    pub(crate) fn gone(&self) -> &'static str {
        match self {
            Planned::Profile(_) | Planned::Unconnected => "that profile was removed, or moved to another machine",
            Planned::Connection(_) | Planned::Elsewhere(_) => "that integration was disconnected, or its setup changed, since this was asked for",
        }
    }
}

/// Whether an order for that slug on that machine may still go there, by the
/// record.
///
/// One `planned` for a profile: only while that very profile is there, under
/// that slug and kept on that machine (one that names no machine is used on
/// any). Another added since under its slug is not it. One that only finishes
/// what it began there ([`Errand::Finish`]) goes after it moved too: its own
/// sign-in is there still.
///
/// One for a connection's own use: only under [`DEFAULT_PROFILE`], and while
/// that very connection is there, kept on that machine as above. Connected
/// again since, it is another. A run goes no more once a profile has that slug:
/// it would act under that one's sign-in, at a level it was not given; an
/// owner's step there is that profile's first sign-in as often as not. One
/// turned off since is there still, as it is for a profile: nothing of it is
/// wiped, and its owner sets it up while it is off.
///
/// One held to nothing ([`Planned::Unconnected`]): a slug some profile has
/// there, or [`DEFAULT_PROFILE`], what is set up on a machine before anything
/// is, and what a session with no profile was begun under.
///
/// Read from its integration's rows alone: another's that does not read is no
/// error. One of its own that does not is, never "gone", nor "there still".
pub(crate) fn profile_still_on(store: &SqliteStore, (node, integration, slug): &crate::files::ProfileOnNode, planned: &Planned, errand: Errand) -> Result<bool, pill_record::StoreError> {
    let holder = || Ok::<_, pill_record::StoreError>(store.integration_profiles_of(integration)?.into_iter().find(|row| row.slug == *slug));
    let row = match planned {
        Planned::Profile(id) => store.find::<IntegrationProfileRow>(id.as_str())?,
        Planned::Connection(id) | Planned::Elsewhere(id) => {
            let Some(connection) = store.find::<IntegrationConnectionRow>(id.as_str())?.filter(|row| row.integration_id == *integration && slug == DEFAULT_PROFILE) else { return Ok(false) };
            if errand != Errand::Setup && holder()?.is_some() {
                return Ok(false);
            }
            return Ok(errand == Errand::Finish || matches!(planned, Planned::Elsewhere(_)) || pair_node(Some(&connection), None).is_none_or(|kept| kept == *node));
        }
        Planned::Unconnected if slug == DEFAULT_PROFILE => return Ok(true),
        Planned::Unconnected => holder()?,
    };
    let Some(row) = row.filter(|row| row.integration_id == *integration && row.slug == *slug) else { return Ok(false) };
    if errand == Errand::Finish {
        return Ok(true);
    }
    let connection = store.integration_connection_of(integration)?;
    Ok(pair_node(connection.as_ref(), Some(&row)).is_none_or(|kept| kept == *node))
}

impl WipeTarget {
    pub(super) fn key(&self) -> crate::files::ProfileOnNode {
        (self.node.clone(), self.integration_id.clone(), self.profile.clone())
    }

    fn used(&self) -> used_places::Used {
        used_places::Used::of(&self.key(), &self.id)
    }

    /// The same, its failure logged alone.
    pub(crate) fn without_assistant_alert(self) -> WipeTarget {
        WipeTarget { alert_assistant: false, ..self }
    }

    /// Whether its slug on its machine is another profile's by now, or this
    /// one's again after a change: a wipe would take what that one keeps.
    /// Another integration's profile or connection that does not read is no
    /// error here: neither can have it. One of its own is.
    pub(super) fn taken(&self, store: &SqliteStore) -> Result<bool, pill_record::StoreError> {
        let Some(row) = store.integration_profiles_of(&self.integration_id)?.into_iter().find(|row| row.slug == self.profile) else { return Ok(false) };
        let connection = store.integration_connection_of(&row.integration_id)?;
        let here = pair_node(connection.as_ref(), Some(&row)).as_ref() == Some(&self.node);
        Ok(here && (row.id.as_str() != self.id || !self.at.as_ref().is_some_and(|at| at.holds(&pill_proto::IntegrationCheckedAt::of(connection.as_ref(), &row)))))
    }
}

/// How long is waited before each time a wipe is tried again that was
/// refused, or that its machine did not answer. Then what is left is told.
const WIPE_BACKOFF: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];
/// The most of a machine's reason told: room for the paths of several folders.
pub(super) const WIPE_REASON_MOST: usize = 2_000;

/// One wipe, with what is said where it fails.
pub(super) struct Wipe {
    pub(super) target: WipeTarget,
    pub(super) said: LeftAlert,
}

/// What the owner's assistant is told of a profile's wipe by.
#[derive(Clone, Debug)]
pub(crate) struct LeftAlert {
    /// The integration's name, and its machine's.
    pub(super) name: String,
    pub(super) machine: String,
    /// The one command it is told that the wipe was not done under. What was
    /// only left beside is another alert, of its own ([`tell_left`]).
    pub(super) alert_id: String,
}

/// A removed profile's wipe, reserved before the record was told of the
/// removal ([`reserve_wipes`]).
pub(crate) struct ReservedWipe {
    target: WipeTarget,
    turn: crate::files::OwnedWipeTurn,
}

/// The first turn of a removed profile's wipe, where one was held on to since
/// the removal, and which removal it is
/// ([`crate::files::Files::mark_unwiped`]).
pub(super) struct Removal {
    pub(super) turn: Option<crate::files::OwnedWipeTurn>,
    pub(super) number: u64,
}

/// Wipes to do, each with its removal where the profile is gone.
type Wipes = Vec<(Wipe, Option<Removal>)>;

/// Why a wipe did not do all it was for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NotWiped {
    /// What the profile kept may be under its name still.
    There(String),
    /// Nothing is under its name, but some of it is still on the machine: what,
    /// and where.
    Left(String),
}

/// Takes the turn of each wipe a removal leaves to do, before the record is
/// told of it: from here on nothing of a profile added under the same slug
/// reaches the machine before the wipe. Dropped, where the removal is not
/// made, as if never taken. In one order, so two removals never wait for one
/// another.
///
/// Each is noted as used too ([`used_places`]): a hub that stops as the removal
/// is made still knows of it.
pub(crate) async fn reserve_wipes(way: &WayIn, mut targets: Vec<WipeTarget>) -> Vec<ReservedWipe> {
    let Some(files) = way.files() else { return Vec::new() };
    targets.sort_by_key(WipeTarget::key);
    targets.dedup_by_key(|target| target.key());
    files.note_places(targets.iter().map(WipeTarget::used).collect(), used_places::Noting::Wipe);
    let mut reserved = Vec::with_capacity(targets.len());
    for target in targets {
        let turn = files.wipe_turn(&target.key()).await;
        reserved.push(ReservedWipe { target, turn });
    }
    reserved
}

/// The removal was made: each profile is known not to be wiped yet, before
/// its turn is let go of, then wiped ([`wipe_profiles`]) in a task of its own.
/// The command that removed them is answered at once, and a machine slow or
/// away never holds up the device's other commands.
pub(crate) fn spawn_reserved_wipes(way: &WayIn, reserved: Vec<ReservedWipe>) {
    let Some(files) = way.files().cloned() else { return };
    let wipes: Wipes = reserved.into_iter().map(|ReservedWipe { target, turn }| removal_wipe(way, &files, target, Some(turn))).collect();
    if !wipes.is_empty() {
        files.clone().spawn_wipes(wipe_profiles(files, way.record.clone(), wipes));
    }
}

/// A wipe of what is gone, marked as still to be done: its turn is held, by
/// `turn` or the caller.
fn removal_wipe(way: &WayIn, files: &crate::files::Files, target: WipeTarget, turn: Option<crate::files::OwnedWipeTurn>) -> (Wipe, Option<Removal>) {
    let wipe = wipe_of(way, files, target);
    let number = files.mark_unwiped_telling(&wipe.target.key(), wipe.target.alert_assistant.then(|| wipe.said.clone()));
    (wipe, Some(Removal { turn, number }))
}

/// What a profile's new slug leaves under its old one, or a forge's profile, or
/// its connection with none, on the machine it is moved off ([`wipe_targets`]), read before the record is
/// told of it, and noted as used there. An order of
/// another's under that slug has it wiped first by itself, from the moment the
/// record says so ([`crate::files::Files::may_go`]). An error where the record
/// does not read: never nothing left, which would rename it with what it leaves
/// known to nobody. Another integration's profile or connection that does not is
/// no error here, as neither is renamed.
pub(crate) async fn renaming(way: &WayIn, command: &Command) -> Result<Renaming, Rejected> {
    let Some(files) = way.files().filter(|_| oauth_pkce::moving(command).is_some()) else { return Ok(Renaming::default()) };
    let (command, used) = (command.clone(), files.used_places());
    let targets = way.record.read(move |store| wipe_targets(store, &command, &used)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let noted = files.note_places(targets.iter().map(WipeTarget::used).collect(), used_places::Noting::Wipe);
    Ok(Renaming { targets, noted, ..Renaming::default() })
}

/// What a profile given another slug leaves under its old one, or a forge's on
/// the machine it left ([`renaming`]), or one that goes with its Git account
/// ([`leaving_with_git_account`]) or is moved as one is tied to it or let go of
/// ([`spawn_git_account_wipes`]).
#[derive(Default)]
pub(crate) struct Renaming {
    pub(super) targets: Vec<WipeTarget>,
    /// Whether each was noted as used: only then does one noted no more say
    /// that it was wiped.
    noted: bool,
    /// Of a Git account's, each place its profile is on that no sign-in of it is
    /// known to be at, never used or only looked at (a health check): what fails
    /// is logged alone. One never used is noted only as its wipe is known to be
    /// still to be done.
    pub(super) unused: Vec<WipeTarget>,
    /// The profiles, by id, that are there still: what one left at a place is
    /// wiped only where the record says that it is on another machine by now
    /// ([`moved_off`]).
    stayed: std::collections::HashSet<String>,
}

impl Renaming {
    pub(crate) fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.unused.is_empty()
    }
}

/// What a new slug, a move or a Git account gone leaves, known not to be wiped yet
/// ([`left_wipes`]).
pub(crate) struct RenamedWipes(Wipes);

/// The profile was given its new slug, or moved: what it left behind is known
/// not to be wiped yet, as a removed one's is, before anything else is asked of
/// a machine under it. No turn is held on to: a sign-in being handed over under
/// the old slug would wait for it, with the lock of that sign-in, which settling
/// the change takes next ([`oauth_pkce::settle_moves`]).
pub(crate) async fn renamed(way: &WayIn, applied: &pill_proto::Applied, renaming: Renaming) -> RenamedWipes {
    if applied.replayed || !matches!(applied.output, pill_proto::Output::Done) {
        return RenamedWipes(Vec::new());
    }
    left_wipes(way, renaming).await
}

/// The wipes of what was left, each known from here on not to be done yet.
async fn left_wipes(way: &WayIn, Renaming { targets, noted, unused, stayed }: Renaming) -> RenamedWipes {
    let Some(files) = way.files() else { return RenamedWipes(Vec::new()) };
    let mut wipes = Vec::with_capacity(targets.len() + unused.len());
    for target in targets {
        let turn = files.wipe_turn(&target.key()).await;
        if stayed.contains(&target.id) && !moved_off(way, files, &target).await {
            continue;
        }
        // Unless another's first use of it had it wiped already: known only
        // where it was noted, and the list still reads.
        let wiped = noted && files.still_used(&target.used()) == Ok(false);
        if !wiped {
            wipes.push(removal_wipe(way, files, target, None));
        }
        drop(turn);
    }
    for target in unused {
        let (turn, used) = (files.wipe_turn(&target.key()).await, target.used());
        if stayed.contains(&target.id) && !moved_off(way, files, &target).await {
            continue;
        }
        // Used after all, between its reading and its account's removal, it is
        // wiped as any used one is.
        if files.may_keep_sign_in(&used) != Ok(false) {
            wipes.push(removal_wipe(way, files, target, None));
        // Unless another has used it since, which had what this one left there
        // wiped first: what is there is that one's.
        } else if files.still_used(&used) != Ok(false) || !files.used_by_another(&used) {
            files.note_places(vec![used], used_places::Noting::Look { tested: false });
            wipes.push(removal_wipe(way, files, target.without_assistant_alert(), None));
        }
        drop(turn);
    }
    RenamedWipes(wipes)
}

/// Whether a profile that is there still left `target`'s place for another
/// machine, by the test a hub that starts goes by ([`used_places::owed`]), and
/// that is not known yet. Its turn is held, so one moved back is not taken for
/// one away: no sign-in of it goes there before this is over. Not where the
/// record does not read, said in the log: it is found as the hub next starts.
async fn moved_off(way: &WayIn, files: &crate::files::Files, target: &WipeTarget) -> bool {
    if files.unwiped_since(&target.key()).is_some() {
        return false;
    }
    let used = target.used();
    way.record.read(move |store| used_places::owed(store, &used)).await.unwrap_or_else(|err| {
        eprintln!("pill-hub: whether profile {} is still on a machine it was used on could not be read: {err}", target.id);
        false
    })
}

/// Does those wipes, in a task of its own.
pub(crate) fn spawn_renamed_wipes(way: &WayIn, RenamedWipes(wipes): RenamedWipes) {
    if let Some(files) = way.files().cloned().filter(|_| !wipes.is_empty()) {
        files.clone().spawn_wipes(wipe_profiles(files, way.record.clone(), wipes));
    }
}

/// A machine is back on its line: what is still to be wiped there is asked of it
/// at once ([`crate::files::Files::ensure_profile_clean`]), in a task of its own.
/// Left to the next use of its slug alone, what a forge's profile kept on the
/// machine it was moved off would stay there until it is moved back.
pub(crate) fn wipes_node_back(way: &WayIn, node: &NodeId) {
    let Some(files) = way.files().cloned() else { return };
    let owed = files.unwiped_on(node);
    if owed.is_empty() {
        return;
    }
    files.clone().spawn_wipes(async move {
        for key in owed {
            if let Err(err) = files.ensure_profile_clean(&key).await {
                eprintln!("pill-hub: {}/{} is still to be wiped from a machine that is back: {}", key.1, key.2, told_why(&err.into_message()));
            }
        }
    });
}

/// What the profile made for a Git account leaves on its machines, read before
/// the record is told of `command`: of the account it removes, or of each that
/// the asks it answers would. Which profile goes with its account, and where one
/// that stays is then, is known only once it has ([`spawn_git_account_wipes`]).
///
/// A place its profile left no sign-in at is kept apart ([`Renaming::unused`]),
/// and is not noted here: the account may stay, its removal only asked for or
/// refused. The profile of one signed in by a token the hub keeps is on its
/// connection's machine, whether or not anything of it ever ran there, and its
/// health checks go there all the same.
///
/// One tested with no place of it listed was used by a hub from before the list,
/// and its machine has been away since: it may hold a sign-in. Any other that was
/// tested is told by the list, as a health check is a test too. Nor does it
/// count that it was found good (`health_last_ok_at`): the Git screen's check
/// says so of an account whose token the hub keeps, and asks no machine.
pub(crate) async fn leaving_with_git_account(way: &WayIn, command: &Command) -> Renaming {
    let Some(files) = way.files() else { return Renaming::default() };
    let (mut accounts, asks) = match command {
        Command::GitAccountRemove(remove) => (vec![remove.git_account.clone()], Vec::new()),
        command => (Vec::new(), crate::way_in::answered_asks(command).unwrap_or_default()),
    };
    if accounts.is_empty() && asks.is_empty() {
        return Renaming::default();
    }
    let used = files.used_places();
    let read = way.record.read(move |store| {
        for ask in asks {
            let Some(ask) = store.find::<pill_proto::Ask>(ask.as_str())? else { continue };
            for account in crate::way_in::git_accounts_removed_by(&ask) {
                if !accounts.contains(account) {
                    accounts.push(account.clone());
                }
            }
        }
        let mut targets = Vec::new();
        for git_account in accounts {
            for target in wipe_targets(store, &Command::GitAccountRemove(pill_proto::command::OnGitAccount { git_account }), &used)? {
                let tested = store.find::<IntegrationProfileRow>(&target.id)?.is_some_and(|row| row.last_tested_at.is_some());
                targets.push((target, tested));
            }
        }
        Ok(targets)
    });
    // Not read, each is found to be wiped as its place is next used.
    let targets = read.await.unwrap_or_else(|err| {
        eprintln!("pill-hub: what a Git account's profile left on machines could not be read: {err}");
        Vec::new()
    });
    // Only a list that reads says that one left no sign-in.
    let (mut left, mut unused) = (Vec::new(), Vec::new());
    for (target, tested) in targets {
        let none_known = files.may_keep_sign_in(&target.used()) == Ok(false);
        let from_before = tested && files.used_nowhere(&target.id) != Ok(false);
        let to = if none_known && !from_before { &mut unused } else { &mut left };
        to.push(target);
    }
    let targets = left;
    let noted = files.note_places(targets.iter().map(WipeTarget::used).collect(), used_places::Noting::Wipe);
    Renaming { targets, noted, unused, ..Renaming::default() }
}

/// What `profiles`, each its owner's own that a Git account was just tied to,
/// may have left on the machines they were used on: one used on any is pinned to
/// the account's as it is tied. Read after, for no account says before which
/// profile it will be on. A place only looked at is kept apart, as
/// [`leaving_with_git_account`] does.
async fn left_as_tied(way: &WayIn, profiles: Vec<String>) -> Renaming {
    let Some(files) = way.files().filter(|_| !profiles.is_empty()) else { return Renaming::default() };
    let (stayed, places) = (profiles.iter().cloned().collect(), files.used_places());
    let read = way.record.read(move |store| {
        let mut left = Vec::new();
        for id in profiles {
            let Some(row) = store.find::<IntegrationProfileRow>(&id)? else { continue };
            for used in places.iter().filter(|used| used.by == id) {
                // One no longer paired is never there to be asked.
                let paired = store.find::<pill_proto::Node>(used.node.as_str())?.is_some_and(|node| !node.revoked);
                if paired && used_places::owed(store, used)? {
                    left.push(WipeTarget { integration_id: used.integration.clone(), profile: used.slug.clone(), node: used.node.clone(), id: id.clone(), at: None, alert_assistant: told_of_profile(store, &row) });
                }
            }
        }
        Ok(left)
    });
    // Not read, each is found to be wiped as the hub next starts.
    let left = read.await.unwrap_or_else(|err| {
        eprintln!("pill-hub: what a profile tied to a Git account left on machines could not be read: {err}");
        Vec::new()
    });
    let (unused, targets) = left.into_iter().partition(|target| files.may_keep_sign_in(&target.used()) == Ok(false));
    // Each is from the list, so noted there.
    Renaming { targets, noted: true, unused, stayed }
}

/// Wipes what a Git account removed or added left on machines, in a task of its
/// own:
///
/// - what the profiles that went with their account kept
///   ([`leaving_with_git_account`]);
/// - what one that stayed, its owner's before the account was tied to it, kept
///   on a machine it is on no more: the account's goes with it, and it is on its
///   connection's again. Nothing where it is still, or is used on any;
/// - what one an account was tied to kept on any machine but the one it was
///   pinned to by that ([`left_as_tied`]).
pub(crate) fn spawn_git_account_wipes(way: &WayIn, applied: &pill_proto::Applied, mut leaving: Renaming) {
    use pill_proto::EventKind;
    if applied.replayed {
        return;
    }
    let of = |kind: EventKind| applied.events.iter().filter(move |event| event.kind == kind);
    let gone = |id: &str| of(EventKind::IntegrationProfileRemoved).any(|event| event.detail["profile"] == id);
    let let_go = |id: &str| of(EventKind::IntegrationProfileUpdated).any(|event| event.detail["profile"] == id && event.detail["git_account"].is_string());
    leaving.targets.retain(|target| gone(&target.id) || let_go(&target.id));
    leaving.unused.retain(|target| gone(&target.id) || let_go(&target.id));
    leaving.stayed = leaving.targets.iter().chain(&leaving.unused).filter(|target| !gone(&target.id)).map(|target| target.id.clone()).collect();
    let tied: Vec<String> = of(EventKind::IntegrationGitMigrated).filter(|event| event.detail["onto_existing"] == true).filter_map(|event| event.detail["profile"].as_str().map(str::to_owned)).collect();
    let Some(way) = way.me.get().and_then(std::sync::Weak::upgrade).filter(|_| !leaving.is_empty() || !tied.is_empty()) else { return };
    let Some(files) = way.files().cloned() else { return };
    files.spawn_wipes(async move {
        let wipes = left_wipes(&way, leaving).await;
        spawn_renamed_wipes(&way, wipes);
        let left = left_as_tied(&way, tied).await;
        let wipes = left_wipes(&way, left).await;
        spawn_renamed_wipes(&way, wipes);
    });
}

/// Wipes off its machine what a profile kept there that now signs in to a
/// hosted MCP server, which leaves nothing on one: what a CLI before it kept
/// goes. The profile is the same one, so nothing is reserved for it.
pub fn spawn_wipe_profiles(way: &WayIn, targets: Vec<WipeTarget>) {
    let Some(files) = way.files().cloned() else { return };
    if targets.is_empty() {
        return;
    }
    let wipes = targets.into_iter().map(|target| (wipe_of(way, &files, target), None)).collect();
    files.clone().spawn_wipes(wipe_profiles(files, way.record.clone(), wipes));
}

pub(super) fn wipe_of(way: &WayIn, files: &crate::files::Files, target: WipeTarget) -> Wipe {
    let said = LeftAlert {
        name: way.custom_plugins.for_owner().get(&target.integration_id).map_or_else(|| target.integration_id.clone(), display_name),
        machine: files.node_name(&target.node),
        alert_id: way.command_id("integration-wipe-failed", &target.id),
    };
    Wipe { target, said }
}

/// Each of `wipes`, all at once: over only once every one is done, or given
/// up on and told ([`tell_not_wiped`]). One given up on is tried again as its
/// machine is next back ([`wipes_node_back`]), and before a profile of the same
/// slug is used there ([`crate::files::Files::ensure_profile_clean`]). Those of one integration on
/// one machine are told of together: a disconnect with its machine away is one
/// thing that went wrong, however many profiles it had there.
pub(super) async fn wipe_profiles(files: std::sync::Arc<crate::files::Files>, record: crate::record::Record, wipes: Wipes) {
    let mut places: BTreeMap<(String, NodeId), Wipes> = BTreeMap::new();
    for wipe in wipes {
        places.entry((wipe.0.target.integration_id.clone(), wipe.0.target.node.clone())).or_default().push(wipe);
    }
    let backoff = WIPE_BACKOFF;
    #[cfg(test)]
    let backoff = files.wipe_backoff.get().copied().unwrap_or(backoff);
    let (files, record, backoff) = (&files, &record, &backoff);
    let places = places.into_values().map(|wipes| async move {
        let wipes = wipes.into_iter().map(|(wipe, removal)| async move {
            let node = &wipe.target.node;
            let ended = wipe_one(files, record, &wipe, removal, backoff, move |op| async move { files.integration(node, op, WIPE_WAIT).await }).await;
            ended.err().map(|why| (wipe, why))
        });
        let failed: Vec<(Wipe, NotWiped)> = futures_util::future::join_all(wipes).await.into_iter().flatten().collect();
        tell_not_wiped(record, &failed).await;
    });
    futures_util::future::join_all(places).await;
}

/// Wipes one profile off its machine ([`IntegrationOp::ProfileWipe`]): its
/// kept secrets and folder, so a profile of the same slug added later starts
/// clean. After the record command is kept, so a machine away, from before
/// or that refuses is never a refusal of what was done: it is asked again
/// after each of `backoff`, then given up on, and why is given.
///
/// Each time in a turn of its own ([`crate::files::Files::wipe_turn`]), let go
/// of while it waits. A `removal`'s first was taken before the record was
/// told, so whatever is there is the removed profile's, even where another has
/// its slug by now: it is wiped, until its machine has said so once, to this
/// or to that other's first use of it. After that what is there is the other's
/// and is left alone. Without a `removal` the profile is there still, and is
/// wiped only while the record says it is as it was.
pub(super) async fn wipe_one<F: std::future::Future<Output = Result<IntegrationResult, String>>>(files: &std::sync::Arc<crate::files::Files>, record: &crate::record::Record, wipe: &Wipe, removal: Option<Removal>, backoff: &[Duration], ask: impl Fn(IntegrationOp) -> F) -> Result<(), NotWiped> {
    let WipeTarget { integration_id, profile, .. } = &wipe.target;
    let key = wipe.target.key();
    let (mut first, number) = removal.map_or((None, None), |removal| (removal.turn, Some(removal.number)));
    let mut backoff = backoff.iter();
    // Why its machine refused, and else why it last failed.
    let (mut refused, mut failed) = (None, None);
    let why = loop {
        let answered = {
            let _turn = match first.take() {
                Some(turn) => turn,
                None => files.wipe_turn(&key).await,
            };
            let ours = match number {
                Some(number) if files.unwiped_since(&key) == Some(number) => Ok(true),
                // Wiped by another's first use of it, which told what was left
                // of it, or a later removal's to do: only what the machine
                // refused is left to say.
                Some(_) => match refused {
                    Some(why) => break why,
                    None => return Ok(()),
                },
                None => {
                    let target = wipe.target.clone();
                    record.read(move |store| target.taken(store).map(|taken| !taken)).await
                }
            };
            match ours {
                Ok(true) => match (ask(IntegrationOp::ProfileWipe { integration_id: integration_id.clone(), profile: profile.clone() }).await, number) {
                    (Ok(IntegrationResult::ProfileWiped { removed_secrets, removed_profile_dir, left }), Some(number)) => match files.clear_unwiped(&key, number) {
                        Ok(_) => Ok(IntegrationResult::ProfileWiped { removed_secrets, removed_profile_dir, left }),
                        // Asked again, the machine no longer says what it left:
                        // told now, on its own.
                        Err(why) => {
                            if let Some(left) = left {
                                files.tell_left(&key, wipe.target.alert_assistant.then(|| wipe.said.clone()), &left);
                            }
                            Err(why)
                        }
                    },
                    (answered, _) => answered,
                },
                Ok(false) => match refused.or(failed) {
                    Some(why) => break why,
                    None => return Ok(()),
                },
                // It may be another's: not wiped, and not passed over either.
                Err(err) => Err(format!("whether the profile was changed could not be read: {err}")),
            }
        };
        match answered {
            Ok(IntegrationResult::ProfileWiped { left: Some(left), .. }) => return Err(NotWiped::Left(told_why(&left))),
            // A machine from before that could not delete all of it says so
            // once, as a refusal, and has nothing left under that name the next
            // time: what it said stands.
            Ok(IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: false, .. }) => match refused {
                Some(why) => break why,
                None => return Ok(()),
            },
            Ok(IntegrationResult::ProfileWiped { .. }) => return Ok(()),
            Ok(IntegrationResult::Refused { reason }) => refused = Some(reason),
            Ok(other) => failed = Some(format!("the machine answered something else: {}", kind(&other))),
            Err(why) => failed = Some(why),
        }
        match backoff.next() {
            Some(wait) => tokio::time::sleep(*wait).await,
            None => break refused.or(failed).unwrap_or_default(),
        }
    };
    Err(NotWiped::There(told_why(&why)))
}

/// A machine's reason, as it is told and logged: on one line, with no secret,
/// at most [`WIPE_REASON_MOST`]. A longer one is cut in its middle: it ends in
/// where the machine put what it could not delete.
pub(super) fn told_why(why: &str) -> String {
    let why = pill_record::redact::secrets(why).split_whitespace().collect::<Vec<_>>().join(" ");
    let long = why.chars().count();
    if long <= WIPE_REASON_MOST {
        return why;
    }
    let half = WIPE_REASON_MOST / 2;
    let (start, end): (String, String) = (why.chars().take(half - 1).collect(), why.chars().skip(long - half).collect());
    format!("{start}\u{2026}{end}")
}

/// What came of wipes that did not do all they were for, all of one
/// integration on one machine: logged, each, and the owner's assistant told of
/// those it may be, in one alert for what may still be there and one for what
/// was only left beside.
pub(super) async fn tell_not_wiped(record: &crate::record::Record, failed: &[(Wipe, NotWiped)]) {
    for (Wipe { target, .. }, why) in failed {
        match why {
            NotWiped::There(why) => eprintln!("pill-hub: profile {}/{} was not wiped from its machine: {why}", target.integration_id, target.profile),
            NotWiped::Left(left) => eprintln!("pill-hub: profile {}/{} was wiped from its machine, but for some of it: {left}", target.integration_id, target.profile),
        }
    }
    let told = || failed.iter().filter(|(wipe, _)| wipe.target.alert_assistant);
    let there: Vec<(&Wipe, &str)> = told().filter_map(|(wipe, why)| if let NotWiped::There(why) = why { Some((wipe, why.as_str())) } else { None }).collect();
    let left: Vec<(&Wipe, &str)> = told().filter_map(|(wipe, why)| if let NotWiped::Left(why) = why { Some((wipe, why.as_str())) } else { None }).collect();
    for (of, gone) in [(there, false), (left, true)] {
        let Some((first, _)) = of.first() else { continue };
        let slugs: Vec<&str> = of.iter().map(|(wipe, _)| wipe.target.profile.as_str()).collect();
        // One reason for all of them, as a machine away gives, is said once.
        let mut whys: Vec<(&str, Vec<&str>)> = Vec::new();
        for (wipe, why) in &of {
            match whys.iter_mut().find(|(said, _)| said == why) {
                Some((_, slugs)) => slugs.push(&wipe.target.profile),
                None => whys.push((why, vec![&wipe.target.profile])),
            }
        }
        let why = match whys.as_slice() {
            [(why, _)] => (*why).to_owned(),
            whys => whys.iter().map(|(why, slugs)| format!("{}: {why}", slugs.join(", "))).collect::<Vec<_>>().join("; "),
        };
        alert_not_wiped(record, &first.said, &slugs, &why, gone).await;
    }
}

/// The one alert of [`tell_not_wiped`]. `gone`: nothing is under those names
/// any more, and some of it is on the machine all the same.
async fn alert_not_wiped(record: &crate::record::Record, said: &LeftAlert, slugs: &[&str], why: &str, gone: bool) {
    let (LeftAlert { name, machine, alert_id }, profiles) = (said, slugs.join(", "));
    let one = slugs.len() == 1;
    let text = if gone {
        let what = if one { "the profile" } else { "the profiles" };
        format!("Pill removed {what} {name} \u{b7} {profiles} from {machine}, but some of what was kept there is still on it.\nWhat: {why}\nPill never uses it again. Tell the owner.")
    } else {
        let (what, whose, again) = if one { ("the sign-in", "Its", "a profile with the same name") } else { ("the sign-ins", "Their", "a profile with one of those names") };
        format!("Pill couldn't remove {what} kept for {name} \u{b7} {profiles} from {machine}.\nWhy: {why}\n{whose} files may still be on that machine. Pill tries again when that machine next connects, and before {again} is used there. Tell the owner.")
    };
    let alert = Command::AssistantA2aSend(pill_proto::assistant::A2aSend { id: None, to: Some(pill_proto::assistant::A2aParty::Owner), on_behalf: None, kind: pill_proto::assistant::A2aKind::Alert, text, urgent: false, spend: None });
    if let Err(err) = record.hub(alert_id.clone(), alert).await {
        eprintln!("pill-hub: that {name} ({profiles}) was not wiped whole from its machine was not told to the owner's assistant: {err}");
    }
}

/// What a removed profile left on its machine, said as another's first use of
/// its slug had it wiped ([`crate::files::Files::ensure_profile_clean`]), or as
/// its own wipe could not be kept as done ([`wipe_one`]): neither waits for
/// this, told in a task of its own, under a command of its own: that the wipe
/// was not done may have been told under `alert`'s. `alert`: none where the
/// owner's assistant may not be told, or a hub started since no longer knows.
pub(crate) fn tell_left(way: Option<&WayIn>, (node, integration, slug): &crate::files::ProfileOnNode, alert: Option<LeftAlert>, left: &str) {
    let left = told_why(left);
    eprintln!("pill-hub: profile {integration}/{slug} was wiped from its machine, but for some of it: {left}");
    let (Some(way), Some(alert)) = (way, alert) else { return };
    let Some(files) = way.files() else { return };
    let alert = LeftAlert { alert_id: way.command_id("integration-wipe-left", &format!("{node}:{integration}:{slug}")), ..alert };
    let (record, slug) = (way.record.clone(), slug.clone());
    files.spawn_wipes(async move { alert_not_wiped(&record, &alert, &[&slug], &left, true).await });
}

/// A profile's provider and non-secret values, as they would be kept by an
/// `integration.profile_add` or `integration.profile_update`, checked
/// against its integration's manifest when the hub knows it (its way in
/// one of the manifest's, every value a field it declares, one line, a
/// select's option, a port, a public `https://` address, its pattern, each
/// required one given); for one the hub does not know (a custom
/// integration), every value one line of plain text alone. A profile that
/// names no way in and gives no value (one kept from before them) is left
/// as it is.
pub fn check_profile_values(catalog: &Catalog, integration: &str, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
    pill_proto::profile_field_check(fields)?;
    let Some(entry) = catalog.get(integration) else { return Ok(()) };
    check_profile_values_of(entry, provider, fields)
}

/// Whether a new profile of `integration`, signing in with `provider`,
/// starts [`pill_proto::ProfileAuthState::Unchecked`]: its way in signs in
/// to anything (any flow but `none`; with no way named where there are
/// several, any of them does). An integration the catalog does not know
/// starts as the record says (`ok`).
///
/// A hosted (`remote_mcp`) server called with nothing to sign in to
/// (CoinGecko, Kiwi) starts unchecked too: never "Connected" before its
/// handshake (`initialize`, then `tools/list`) answers, which the member's
/// own `integration.profile_test` runs on the hub.
pub fn starts_unchecked(catalog: &Catalog, integration: &str, provider: Option<&str>) -> bool {
    catalog.get(integration).is_some_and(|entry| entry_starts_unchecked(entry, provider))
}

/// [`starts_unchecked`], of `entry`'s manifest.
fn entry_starts_unchecked(entry: &Entry, provider: Option<&str>) -> bool {
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        return true;
    }
    match entry.manifest.way(provider) {
        Ok(way) => way.flow != pill_plugin::integration::AuthFlow::None,
        Err(_) => entry.manifest.auth.ways().iter().any(|way| way.flow != pill_plugin::integration::AuthFlow::None),
    }
}

/// Whether a profile of `integration` that moved is made not checked yet
/// (`reset_unchecked`): its way in, as it is once moved, starts unchecked
/// ([`starts_unchecked`]), and what moved is where its sign-in is: its way
/// in (`way_moves`), or its machine, save for a hosted (`remote_mcp`)
/// server's, which the hub calls whichever machine is named. An
/// integration the catalog does not know is as it was.
pub fn moved_unchecked(catalog: &Catalog, integration: &str, provider: Option<&str>, way_moves: bool) -> bool {
    catalog.get(integration).is_some_and(|entry| entry_starts_unchecked(entry, provider) && (way_moves || entry.manifest.runtime.mode != RuntimeMode::RemoteMcp))
}

/// Whether the sign-in of a profile of `entry`, by its own way in
/// (`provider`), is lost to it as it is given another slug: its machine keeps
/// it under the old one, which is wiped. Not a hosted (`remote_mcp`) server's,
/// nor one the hub keeps and hands over again ([`oauth_pkce::signs_in`]), nor
/// where there is nothing to sign in to.
///
/// Said once for both it decides: a profile renamed is made not checked yet
/// (`reset_unchecked`), and a check of it begun under the old slug is not kept
/// ([`health::checked_from`]).
pub(crate) fn signed_in_by_slug(entry: &Entry, provider: Option<&str>) -> bool {
    let provider = provider.map(str::trim).filter(|p| !p.is_empty());
    entry.manifest.runtime.mode != RuntimeMode::RemoteMcp && entry_starts_unchecked(entry, provider) && !oauth_pkce::signs_in(entry, provider)
}

/// [`check_profile_values`] against `entry`'s manifest.
pub fn check_profile_values_of(entry: &Entry, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
    pill_proto::profile_field_check(fields)?;
    // The member's own hosted server: its address is given here, or the
    // profile has nothing to call.
    if provider.is_none() && fields.is_empty() && !entry.manifest.custom_host() {
        return Ok(());
    }
    if entry.manifest.auth.ways().is_empty() {
        return Err(format!("{} takes no way in or values", entry.name()));
    }
    entry.manifest.check_profile_fields(provider, fields).map_err(|why| format!("{}'s profile: {why}", entry.name()))?;
    // A hosted server's address, filled in as the hub will call it, is
    // refused now rather than on a thread's first call: a private,
    // loopback, link-local, metadata or single-label host, or a path that
    // is not plain ([`pill_plugin::integration::check_custom_remote_mcp_url`]).
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        entry.manifest.remote_mcp_endpoints(provider, fields).map_err(|why| format!("{}'s profile: {why}", entry.name()))?;
    }
    Ok(())
}
