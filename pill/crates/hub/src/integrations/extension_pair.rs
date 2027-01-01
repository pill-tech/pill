//! Extension setup ([`extension_pair_step`]): the owner's alone, each step
//! run on the machine whose browser it is ([`pair_gate`]).

use super::owner_setup::node_visible_to_thread_in;
use super::*;

/// A live step of an extension's setup (`extension_pair`, B0.6b §6.8),
/// asked from the owner's screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairStep {
    /// Make a one-time pairing link; `replace` names a browser whose
    /// pairing it replaces (`pair_replace_args`).
    Start { replace: Option<String> },
    Poll,
    /// The live test, of one browser where the manifest's test names one.
    Test { browser: Option<String> },
    /// Revoke one browser's pairing (`Some`), or, asked for outright
    /// (`"all": true`), every one's (`None`).
    Revoke { browser: Option<String> },
    /// The setup called off (Ruling 40). `stop_service` is the hub's to
    /// say: not while another profile on the machine still uses it.
    Cancel { remove_helper: bool, stop_service: bool },
    /// The extension's store page in `browser` (Ruling 39).
    OpenStore { browser: String },
}

impl PairStep {
    /// Whether it needs the owner's screen on the hosting machine itself
    /// (Ruling 44): a pairing link, and a store page opened there.
    pub fn needs_host(&self) -> bool {
        matches!(self, PairStep::Start { .. } | PairStep::OpenStore { .. })
    }

    /// The step a screen asks for by name (`start`, `poll`, `test`,
    /// `revoke`, `cancel`, `open_store`), with its arguments.
    pub fn of(step: &str, args: &Value) -> Result<PairStep, String> {
        let id = |key: &str| opt_id_arg(args, key);
        Ok(match step {
            "start" => PairStep::Start { replace: id("replace_browser_id")? },
            "poll" => PairStep::Poll,
            "test" => PairStep::Test { browser: id("browser_id")? },
            // One browser, or every one asked for outright: never `--all`
            // because an id was left out.
            "revoke" => match (id("browser_id")?, args.get("all")) {
                (Some(_), Some(Value::Bool(true))) => return Err(format!("{INVALID_ARG}: name one `browser_id` or `\"all\": true`, not both")),
                (Some(browser), None | Some(Value::Null) | Some(Value::Bool(false))) => PairStep::Revoke { browser: Some(browser) },
                (None, Some(Value::Bool(true))) => PairStep::Revoke { browser: None },
                (None, Some(Value::Bool(false)) | None | Some(Value::Null)) => return Err(format!("{INVALID_ARG}: name the `browser_id` to revoke, or `\"all\": true` for every browser")),
                (_, Some(_)) => return Err(format!("{INVALID_ARG}: `all` is `true` or left out")),
            },
            "cancel" => PairStep::Cancel {
                remove_helper: match args.get("remove_helper") {
                    None | Some(Value::Null) => false,
                    Some(Value::Bool(remove)) => *remove,
                    Some(_) => return Err(format!("{INVALID_ARG}: `remove_helper` is `true` or `false`")),
                },
                stop_service: true,
            },
            "open_store" => PairStep::OpenStore { browser: text_arg(args, "browser").ok_or("name the `browser` whose store to open")?.to_lowercase() },
            other => return Err(format!("`{other}` is not a step of an extension's setup: start, poll, test, revoke, cancel or open_store")),
        })
    }
}

/// An optional browser id among a step's arguments: left out or `null` is
/// none; anything else must be a plain id ([`arg_id_check`]), never a
/// number, a list, an empty word or one a helper would read as a flag.
fn opt_id_arg(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) => arg_id_check("browser", id).map(|()| Some(id.clone())).map_err(|why| format!("{INVALID_ARG}: `{key}`: {why}")),
        Some(_) => Err(format!("{INVALID_ARG}: `{key}` is a browser's id, as text")),
    }
}

/// Whether another profile of the integration than `picked` is set up on
/// `node`: its helper's one service (and its program) is theirs too.
pub fn shared_on_node(connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow], picked: Option<&IntegrationProfileRow>, node: &NodeId) -> bool {
    profiles.iter().filter(|p| picked.is_none_or(|picked| picked.id != p.id)).any(|p| pair_node(connection, Some(p)).as_ref() == Some(node))
}

/// Whether `actor` is the workspace's owner: an extension's setup reaches
/// into a machine's own browser, so it is the owner's alone.
pub fn is_owner(store: &SqliteStore, actor: &Actor) -> Result<bool, pill_record::StoreError> {
    let Actor::Member { member } = actor else { return Ok(false) };
    Ok(store.find::<Member>(member.as_str())?.is_some_and(|m| m.role == MemberRole::Owner && !m.revoked))
}

/// The machine an extension's profile is set up on: the one it names, or
/// the connection's.
pub fn pair_node(connection: Option<&IntegrationConnectionRow>, profile: Option<&IntegrationProfileRow>) -> Option<NodeId> {
    profile.and_then(|p| p.node_id.clone()).or_else(|| connection.and_then(|c| c.default_node_id.clone()))
}

/// Where a manifest's `auth` says its `extension_pair` sign-in's steps: under
/// `auth.extension_pair`, or `auth` itself whose `flow` is
/// `extension_pair` (Wave B0.7).
pub(super) fn pair_section(auth: &Value) -> Option<&Value> {
    match auth.get("extension_pair") {
        Some(object @ Value::Object(_)) => Some(object),
        _ if auth.get("flow").and_then(Value::as_str) == Some("extension_pair") || auth.get("kind").and_then(Value::as_str) == Some("extension_pair") => Some(auth),
        _ => None,
    }
}

/// An `extension_pair` sign-in's steps, as its manifest declares them
/// (`auth.extension_pair`, or `auth` itself whose `flow` is
/// `extension_pair`; Wave B0.7), for `run`'s helper and profile. None: the
/// integration has no such sign-in.
pub fn pair_spec_of(entry: &Entry, run: IntegrationRunSpec) -> Option<ExtensionPairSpec> {
    let auth = entry.raw.get("auth")?;
    let said = pair_section(&auth)?;
    let words = |key: &str| -> Vec<String> { said.get(key).and_then(Value::as_array).map(|items| items.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
    Some(ExtensionPairSpec {
        run,
        extension_name: said.get("extension_name").and_then(Value::as_str).unwrap_or_default().to_owned(),
        daemon_args: words("daemon_args"),
        pair_args: words("pair_args"),
        pair_link_regex: said.get("pair_link_regex").and_then(Value::as_str).map(str::to_owned),
        pair_ttl_secs: said.get("pair_ttl_secs").and_then(Value::as_u64),
        verify_args: words("verify_args"),
        browsers_args: words("browsers_args"),
        devices_args: words("devices_args"),
        smoke_test_args: words("smoke_test_args"),
        smoke_cleanup_args: words("smoke_cleanup_args"),
        pair_replace_args: words("pair_replace_args"),
        revoke_args: words("revoke_args"),
        revoke_one_args: words("revoke_one_args"),
        stop_args: words("stop_args"),
    })
}

/// Ruling 44: an extension is paired from the machine whose browser it is,
/// never from another device. `machine` names that machine for the owner.
pub fn pair_gate(client_on_host: bool, machine: &str) -> Result<(), String> {
    if client_on_host {
        Ok(())
    } else {
        Err(not_on_host(machine))
    }
}

/// What a screen not on the hosting machine is told (Ruling 44).
fn not_on_host(machine: &str) -> String {
    format!("Open Pill on {machine} to connect its browser.")
}

/// The owner's profile of an integration, by id, slug or name (any case),
/// or the only one; none for an integration with no profiles.
fn owners_profile<'a>(profiles: &'a [IntegrationProfileRow], named: Option<&str>, integration: &str) -> Result<Option<&'a IntegrationProfileRow>, String> {
    match named {
        Some(named) => profiles
            .iter()
            .find(|p| p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named))
            .map(Some)
            .ok_or_else(|| no_profile(integration, named)),
        None => match profiles {
            [] => Ok(None),
            [one] => Ok(Some(one)),
            _ => Err(profile_unnamed(integration)),
        },
    }
}

/// What a step naming a profile that is not there is told.
fn no_profile(integration: &str, named: &str) -> String {
    format!("{integration} has no profile {named:?}")
}

/// What a step is told that must name its profile.
fn profile_unnamed(integration: &str) -> String {
    format!("name the profile of {integration} to set up")
}

/// What a thread's step of an extension's setup is held to, once its machine
/// was weighed ([`weigh_for_thread`]): that machine and that profile, looked
/// at again as the step is run ([`PinnedPair::kept`]) and never looked up
/// anew by a name.
#[derive(Clone, Debug)]
pub(super) struct PinnedPair {
    thread: ThreadId,
    node: NodeId,
    /// None: the integration had no profile.
    profile: Option<pill_proto::IntegrationProfileId>,
}

/// Why a thread's step is not run once what was weighed for it is not so any
/// more: the same words whatever changed, so they tell of no profile the
/// thread does not see, nor of the machine one is on now.
const PAIR_SETUP_CHANGED: &str = "that extension's setup changed since this step was checked: try again";

impl PinnedPair {
    /// The profile the step is of (none: a new browser's setup) and its
    /// machine, only while both are as they were weighed: that very profile,
    /// by its id, or where there was none the only one there is by now, still
    /// one the thread sees and still on the machine weighed, itself still one
    /// the thread may set an integration up on ([`node_visible_to_thread_in`]).
    fn kept<'a>(&self, store: &SqliteStore, connection: Option<&IntegrationConnectionRow>, profiles: &'a [IntegrationProfileRow], integration: &str) -> Result<Result<Option<&'a IntegrationProfileRow>, String>, pill_record::StoreError> {
        let changed = || Ok(Err(PAIR_SETUP_CHANGED.to_owned()));
        let picked = match &self.profile {
            Some(id) => match profiles.iter().find(|p| p.id == *id) {
                Some(row) => Some(row),
                None => return changed(),
            },
            None => match owners_profile(profiles, None, integration) {
                Ok(picked) => picked,
                Err(_) => return changed(),
            },
        };
        if let Some(row) = picked {
            if !crate::reads::thread_sees_integration_profile(store, &self.thread, row)? {
                return changed();
            }
        }
        if pair_node(connection, picked).as_ref() != Some(&self.node) || !node_visible_to_thread_in(store, &self.thread, &self.node)? {
            return changed();
        }
        Ok(Ok(picked))
    }
}

/// The profile and the machine a thread's step of `integration`'s extension
/// setup acts on, by the very rule the step picks them ([`owners_profile`]),
/// the machine one `thread` may set an integration up on
/// ([`node_for_thread`]). A profile the thread does not see is refused before
/// its machine is weighed: named, as one that is not there; the only one
/// there is, as one to be named. One of the owner's plugins still in test is
/// no integration to it.
pub(super) async fn weigh_for_thread(way: &WayIn, thread: &ThreadId, integration: &str, profile: Option<&str>) -> Result<PinnedPair, Rejected> {
    let integration = integration.trim().to_lowercase();
    let name = crate::remote_mcp_oauth::known_to(way, Some(thread)).get(&integration).ok_or_else(|| Rejected::invalid(format!("no integration `{integration}` in the catalog")))?.name().to_owned();
    let (by, named) = (thread.clone(), profile.map(str::to_owned));
    let (profile, node) = way
        .record
        .read(move |store| {
            let (connection, profiles) = rows_of(store, &integration)?;
            let picked = match owners_profile(&profiles, named.as_deref(), &integration) {
                Ok(picked) => picked,
                Err(why) => return Ok(Err(why)),
            };
            if let Some(row) = picked {
                if !crate::reads::thread_sees_integration_profile(store, &by, row)? {
                    return Ok(Err(named.map_or_else(|| profile_unnamed(&integration), |named| no_profile(&integration, &named))));
                }
            }
            Ok(Ok((picked.map(|row| row.id.clone()), pair_node(connection.as_ref(), picked))))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?
        .map_err(Rejected::invalid)?;
    let node = node.ok_or_else(|| Rejected::invalid(format!("pick the machine {name} is set up on first")))?;
    node_for_thread(way, thread, &node).await?;
    Ok(PinnedPair { thread: thread.clone(), node, profile })
}

/// Which machine a step of an extension's setup is run on.
enum PairOn<'a> {
    /// The one its profile or its connection names.
    Kept,
    /// One the owner's screen names, for a new browser's checklist alone.
    Named(NodeId),
    /// A thread's: the one weighed for it, for the profile weighed.
    Weighed(&'a PinnedPair),
}

/// [`PairOn::Weighed`] for a thread's step, else [`PairOn::Kept`].
fn pair_on(pinned: Option<&PinnedPair>) -> PairOn<'_> {
    pinned.map_or(PairOn::Kept, PairOn::Weighed)
}

/// Whether the hub has the screen's proof to send at all: an empty or
/// missing one is turned away here, before the node is asked.
pub(super) fn proof_given(proof: Option<&HostProof>) -> bool {
    proof.is_some_and(|p| !p.0.trim().is_empty())
}

/// One live step of an integration's extension setup, from the owner's
/// screen: on the machine its profile (or its connection) names, with the
/// steps its manifest declares. The owner's alone, checked before anything
/// is read. A step that needs the owner's screen on that machine
/// ([`PairStep::needs_host`]) has `client_on_host` worked out here, never
/// taken from the client: the hosting node checks the screen's
/// `host_proof` (its own token, only readable on that machine), and a
/// screen without it is told to open Pill there (Ruling 44) before
/// anything runs.
pub async fn extension_pair_step(way: &WayIn, actor: &Actor, integration: &str, profile: Option<&str>, step: PairStep, host_proof: Option<HostProof>) -> Result<IntegrationResult, String> {
    pair_step_on(way, actor, integration, profile, PairOn::Kept, step, host_proof).await
}

/// [`extension_pair_step`], on `on`. A machine named ([`PairOn::Named`]):
/// only the checklist (`poll`, a read that changes nothing) of a new
/// browser's setup (no profile named), so the owner's screen can say which
/// browsers a machine has before anything is connected there. The machine
/// must be one of the workspace's, and not revoked; every other step keeps to
/// the machine its profile or connection names. A thread's
/// ([`PairOn::Weighed`]) is run for the profile and on the machine weighed
/// for it, or not at all ([`PinnedPair::kept`]); `profile` is what it named,
/// if anything, and picks nothing.
async fn pair_step_on(way: &WayIn, actor: &Actor, integration: &str, profile: Option<&str>, on: PairOn<'_>, step: PairStep, host_proof: Option<HostProof>) -> Result<IntegrationResult, String> {
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())? {
        return Err("an extension's setup is the owner's alone".into());
    }
    let (on, pinned) = match on {
        PairOn::Kept => (None, None),
        PairOn::Named(node) => (Some(node), None),
        PairOn::Weighed(pinned) => (None, Some(pinned.clone())),
    };
    if on.is_some() && (step != PairStep::Poll || profile.is_some()) {
        return Err(format!("{INVALID_ARG}: a `node` is named only to read a new browser's checklist (`\"step\": \"poll\"`, no `profile`)"));
    }
    let integration = integration.trim().to_lowercase();
    let entry = crate::remote_mcp_oauth::known_to(way, pinned.as_ref().map(|pinned| &pinned.thread)).get(&integration).ok_or_else(|| format!("no integration `{integration}` in the catalog"))?.clone();
    let (key, named) = (integration.clone(), profile.map(str::to_owned));
    let (node, picked, planned, machine, shared) = way
        .record
        .read(move |store| {
            let (connection, profiles) = rows_of(store, &key)?;
            // A machine named outright: one of the workspace's, never a
            // revoked one, read as a new browser's setup there (no profile).
            if let Some(on) = on {
                return Ok(match store.find::<pill_proto::Node>(on.as_str())? {
                    Some(n) if !n.revoked => {
                        let planned = Planned::setup(None, connection.as_ref(), &on);
                        Ok((Some(on), None, planned, n.name, false))
                    }
                    Some(_) => Err("that machine was removed from the workspace".to_owned()),
                    None => Err(format!("no machine `{on}` in the workspace")),
                });
            }
            let picked = match &pinned {
                Some(pinned) => pinned.kept(store, connection.as_ref(), &profiles, &key)?,
                None => owners_profile(&profiles, named.as_deref(), &key),
            };
            let picked = match picked {
                Ok(picked) => picked,
                Err(why) => return Ok(Err(why)),
            };
            let node = pair_node(connection.as_ref(), picked);
            let machine = match &node {
                Some(node) => store.find::<pill_proto::Node>(node.as_str())?.map_or_else(|| "that machine".to_owned(), |n| n.name),
                None => "that machine".to_owned(),
            };
            // A profile left unnamed (a new browser's setup, before its
            // profile exists) is none of them: every one on the machine counts.
            let shared = node.as_ref().is_some_and(|node| shared_on_node(connection.as_ref(), &profiles, named.as_deref().and(picked), node));
            Ok(Ok((node, picked.cloned(), Planned::of(picked, connection.as_ref()), machine, shared)))
        })
        .await
        .map_err(|err| err.to_string())??;
    let slug = picked.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let node = node.ok_or_else(|| format!("pick the machine {} is set up on first", entry.name()))?;
    // One helper serves every profile on a machine: a profile's cancel
    // never removes it, nor stops its service, under another's feet.
    let step = match step {
        PairStep::Cancel { remove_helper: true, .. } if shared => return Err("another profile on this machine still uses this helper: remove that profile first, or cancel without removing the helper".into()),
        PairStep::Cancel { remove_helper, .. } => PairStep::Cancel { remove_helper, stop_service: !shared },
        // A test that names no browser tests the profile's own, where it
        // keeps one (`fields.browser_id`, A3b-2); a test of a new browser's
        // setup (no profile named yet) never tests another profile's.
        PairStep::Test { browser: None } => PairStep::Test { browser: profile.and(picked.as_ref()).and_then(|p| p.fields.get("browser_id")).filter(|id| arg_id_check("browser", id).is_ok()).cloned() },
        other => other,
    };
    let run = plan_profile(&entry, picked.as_ref(), plan_setup(&entry, &slug)?)?;
    let pair = pair_spec_of(&entry, run).ok_or_else(|| format!("{} has no extension to pair", entry.name()))?;
    // The store page is the manifest's own, never one the client sends.
    let store_url = match &step {
        PairStep::OpenStore { browser } => Some(entry.store_url(browser).ok_or_else(|| format!("{} has no store page for {browser}", entry.name()))?),
        _ => None,
    };
    if step.needs_host() {
        // Worked out here: no proof, no screen on that machine; else the
        // node itself says whether the proof is its own.
        let client_on_host = proof_given(host_proof.as_ref()) && host_checked(way, &node, host_proof.clone()).await?;
        pair_gate(client_on_host, &machine)?;
    }
    let answer = extension_pair(way, actor, &node, &planned, step, pair, store_url, host_proof).await?;
    // The node's own word that the screen is not on it, in the owner's.
    match answer {
        IntegrationResult::Refused { reason } if reason.starts_with("not_on_host") => Err(not_on_host(&machine)),
        other => Ok(other),
    }
}

/// Whether `node` says `proof` is its own host proof.
async fn host_checked(way: &WayIn, node: &NodeId, proof: Option<HostProof>) -> Result<bool, String> {
    let files = way.files().ok_or("the hub is still starting: retry")?;
    match files.integration(node, IntegrationOp::HostCheck { host_proof: proof }, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await? {
        IntegrationResult::HostChecked { on_host } => Ok(on_host),
        // A node from before host proofs knows none: never on host.
        IntegrationResult::Refused { .. } | IntegrationResult::Unknown => Ok(false),
        other => Err(format!("the machine answered something else: {}", kind(&other))),
    }
}

/// One live step of `pair`'s setup on `node`, for the owner alone
/// ([`is_owner`]). The node puts a pairing link on its own clipboard; only
/// when it cannot does the answer hold the link, which goes to the owner's
/// screen as it is and is never kept or logged here. `store_url`: the
/// manifest's page for [`PairStep::OpenStore`]. `host_proof` goes on to the
/// node for the steps that need it, which checks it again. `planned`: what it
/// was planned for, no profile for a new browser's setup.
#[allow(clippy::too_many_arguments)] // A step as it is run, and whose.
pub async fn extension_pair(way: &WayIn, actor: &Actor, node: &NodeId, planned: &Planned, step: PairStep, pair: ExtensionPairSpec, store_url: Option<String>, host_proof: Option<HostProof>) -> Result<IntegrationResult, String> {
    let who = actor.clone();
    let owner = way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())?;
    if !owner {
        return Err("an extension's setup is the owner's alone".into());
    }
    program_check(&pair.run.program)?;
    pill_proto::integrations_exec::profile_key_check(&pair.run.profile)?;
    if step.needs_host() && !proof_given(host_proof.as_ref()) {
        return Err(not_on_host("that machine"));
    }
    let op = match step {
        PairStep::Start { replace } => IntegrationOp::ExtensionPairStart { pair, replace_browser_id: replace, host_proof },
        PairStep::Poll => IntegrationOp::ExtensionPairPoll { pair },
        PairStep::Test { browser } => IntegrationOp::ExtensionPairTest { pair, browser_id: browser },
        PairStep::Revoke { browser } => IntegrationOp::ExtensionPairRevoke { pair, browser_id: browser },
        PairStep::Cancel { remove_helper, stop_service } => IntegrationOp::ExtensionPairCancel { pair, remove_helper, stop_service },
        PairStep::OpenStore { browser } => IntegrationOp::ExtensionPairOpenStore { browser, url: store_url.ok_or("no store page for that browser")?, host_proof },
    };
    // A step runs a few of the helper's commands, each bounded on the node:
    // a start up to seven (the pairings kept, three checks, its service, the
    // link, the clipboard).
    let steps = if matches!(op, IntegrationOp::ExtensionPairStart { .. }) { 7 } else { 4 };
    let files = way.files().ok_or("the hub is still starting: retry")?;
    files.integration_planned(node, planned, op, Duration::from_millis(PAIR_STEP_MS * steps) + ANSWER_GRACE).await
}

/// The owner's command for a step of an extension's setup, intercepted by
/// the way in before any record command is read (`WayIn::send_now`): never
/// applied to the record, never kept.
pub const PAIR_COMMAND: &str = "integration.extension_pair";

/// `integration.extension_pair` as a command: the step's arguments as
/// [`client_extension_pair`] reads them (`host_proof`, never a
/// `client_on_host` flag). Done when the step did what it should; a link
/// the host's clipboard could not take goes back to this screen alone as
/// [`pill_proto::Output::SignInLink`]; the checklist, which a command's
/// answer cannot hold, is read with the `integration.extension_pair` read.
pub async fn pair_command(way: &WayIn, actor: &Actor, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    pair_command_by(way, actor, None, args).await
}

/// [`pair_command`] for a thread's step, held to what was weighed for it
/// (`pinned`), or the owner's own (none).
pub(super) async fn pair_command_by(way: &WayIn, actor: &Actor, pinned: Option<&PinnedPair>, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use pill_proto::{Applied, Output, Rejected};
    if !matches!(actor, Actor::Member { .. }) {
        return Err(Rejected::MembersOnly { command: PAIR_COMMAND.to_owned() });
    }
    let integration = text_arg(args, "integration").ok_or_else(|| Rejected::invalid("name the `integration`"))?.to_owned();
    let step = PairStep::of(text_arg(args, "step").ok_or_else(|| Rejected::invalid("name the `step`"))?, args).map_err(Rejected::invalid)?;
    if step == PairStep::Poll {
        return Err(Rejected::invalid("the checklist is read, not sent: the `integration.extension_pair` read with `\"step\": \"poll\"`"));
    }
    let proof = text_arg(args, "host_proof").map(|p| HostProof(p.to_owned()));
    let tested = match &step {
        PairStep::Test { browser } => Some(browser.clone()),
        _ => None,
    };
    let result = pair_step_on(way, actor, &integration, text_arg(args, "profile"), pair_on(pinned), step, proof).await.map_err(|why| if why.contains("owner's alone") { Rejected::not_allowed(why) } else { Rejected::Failed { error: why } })?;
    // What a browser's live test says of the profile it named: signed in
    // where it passed and that browser is paired; signed out where the
    // profile's own browser's pairing is gone; else left as it was.
    if let (Some(browser), IntegrationResult::PairTested { ok, .. }, Some(named)) = (tested, &result, text_arg(args, "profile")) {
        pair_tested(way, actor, &integration, named, pinned, browser, *ok).await;
    }
    let failed = |reason: Option<String>, said: &str| Err(Rejected::Failed { error: reason.unwrap_or_else(|| said.to_owned()) });
    let output = match result {
        IntegrationResult::PairStarted { pair_link: None, .. } => Output::Done,
        IntegrationResult::PairStarted { pair_link: Some(link), expires_at, .. } => Output::SignInLink { account: format!("{integration} extension"), link: link.0, lapses_at: pill_proto::Millis::try_from(expires_at).unwrap_or(pill_proto::Millis::MAX), code: None },
        IntegrationResult::PairTested { ok: true, .. } | IntegrationResult::PairRevoked { ok: true, .. } | IntegrationResult::PairCancelled { ok: true, .. } | IntegrationResult::StoreOpened { ok: true, .. } => Output::Done,
        IntegrationResult::PairTested { reason, .. } => return failed(reason, "the live test did not pass"),
        IntegrationResult::PairRevoked { reason, .. } => return failed(reason, "the pairing was not revoked"),
        IntegrationResult::PairCancelled { reason, .. } => return failed(reason, "the setup was not called off"),
        IntegrationResult::StoreOpened { reason, .. } => return failed(reason, "the store page did not open"),
        IntegrationResult::Refused { reason } => return Err(Rejected::Failed { error: reason }),
        other => return Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// The profile of `entry` a step of an extension's setup named, and where it
/// stood as it was read ([`Target::at`]).
pub(super) async fn pair_row(way: &WayIn, entry: &Entry, named: &str) -> Option<(IntegrationProfileRow, pill_proto::IntegrationCheckedAt)> {
    let (entry, named) = (entry.clone(), named.to_owned());
    way.record
        .read(move |store| {
            let profiles = store.integration_profiles_of(&entry.id)?;
            let Some(row) = owners_profile(&profiles, Some(&named), &entry.id).ok().flatten().cloned() else { return Ok(None) };
            let at = health::checked_at(store, &entry, &row)?;
            Ok(Some((row, at)))
        })
        .await
        .ok()
        .flatten()
}

/// After a browser's live test, what it says of the profile it named, by
/// which browsers are paired now: a test opens a window in any connected
/// browser, paired or not, so one that `passed` is no proof of a pairing.
///
/// - Passed, and the browser tested (`browser`, else the profile's own) is
///   paired: signed in. The browser tested, never the profile's alone: a
///   new browser's profile starts unchecked and is bound to its browser
///   only after its test (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
/// - Else, bound to a browser whose pairing is gone ([`pair_checked`]):
///   signed out, so it is offered to pair again.
/// - Else (only closed, being set up, the pairings not read): left as it was.
///
/// Best effort: the step's answer stands whatever this does. A profile
/// moved since it was read here is left alone ([`checked`]). A thread's test
/// (`pinned`) reads the pairings of the profile weighed for it alone, on the
/// machine weighed.
async fn pair_tested(way: &WayIn, actor: &Actor, integration: &str, named: &str, pinned: Option<&PinnedPair>, browser: Option<String>, passed: bool) {
    let weighed = pinned.and_then(|pinned| pinned.profile.as_ref());
    let Some(entry) = crate::remote_mcp_oauth::known_to(way, pinned.map(|pinned| &pinned.thread)).get(&integration.trim().to_lowercase()).cloned() else { return };
    let Some((row, at)) = pair_row(way, &entry, weighed.map_or(named, |id| id.as_str())).await else { return };
    if weighed.is_some_and(|id| *id != row.id) {
        return;
    }
    let own = row.fields.get("browser_id");
    if !passed && own.is_none() {
        return;
    }
    let Some(node) = at.node.clone() else { return };
    let Ok(status) = pair_step_on(way, actor, integration, Some(row.id.as_str()), pair_on(pinned), PairStep::Poll, None).await else { return };
    let IntegrationResult::PairStatus(pairings) = &status else { return };
    let signed_in = passed && browser_paired(pairings, browser.as_ref().or(own).map(String::as_str));
    let probed = if signed_in { IntegrationResult::Probed { found: true, ok: true, reason: None } } else { pair_checked(Some(&row), status, false) };
    let signed_out = || own.is_some() && matches!(health::classify(&entry, row.provider.as_deref(), &probed, false), health::Found::Broken { state: pill_proto::ProfileAuthState::Expired, .. });
    if signed_in || signed_out() {
        let planned = Planned::Profile(row.id.clone());
        checked(way, &Target { entry, row: Some(row), node, at: Some(at), planned }, &probed).await;
    }
}

/// Whether the browser `id` is paired, as its helper lists it. None: the
/// test named no browser (a helper from before per-browser tests), so
/// whether its one browser is.
fn browser_paired(status: &pill_proto::integrations_exec::ExtensionPairStatus, id: Option<&str>) -> bool {
    let Some(id) = id else { return status.paired };
    match &status.paired_ids {
        Some(ids) => ids.iter().any(|paired| paired == id),
        None => status.browsers.iter().any(|b| b.paired && b.browser_id.as_deref() == Some(id)),
    }
}

/// The member read `integration.extension_pair`: the checklist alone
/// (`"step": "poll"`), as JSON, for the owner. A read changes nothing: every
/// other step is the `integration.extension_pair` command
/// ([`pair_command`]).
///
/// `node` (or `node_id`), with no `profile`: the checklist of a new
/// browser's setup on that machine, read before anything is connected
/// there, so the sheet can offer the browsers it has ([`pair_step_on`]).
pub async fn client_extension_pair(way: &WayIn, actor: &Actor, args: &Value) -> Result<Value, String> {
    client_extension_pair_by(way, actor, None, args).await
}

/// [`client_extension_pair`] for a thread, the checklist of the profile and
/// the machine weighed for it (`pinned`) whatever `node` it names, or the
/// owner's own (none).
pub(super) async fn client_extension_pair_by(way: &WayIn, actor: &Actor, pinned: Option<&PinnedPair>, args: &Value) -> Result<Value, String> {
    let integration = text_arg(args, "integration").ok_or("name the `integration`")?.to_owned();
    let step = text_arg(args, "step").unwrap_or("poll");
    if step != "poll" {
        return Err(format!("the `integration.extension_pair` read only reads the checklist (`\"step\": \"poll\"`): send `{step}` as the `{PAIR_COMMAND}` command"));
    }
    let on = match text_arg(args, "node").or_else(|| text_arg(args, "node_id")) {
        Some(node) if pinned.is_none() => PairOn::Named(node.parse::<NodeId>().map_err(|_| format!("{INVALID_ARG}: `node` is not a machine's id"))?),
        _ => pair_on(pinned),
    };
    let result = pair_step_on(way, actor, &integration, text_arg(args, "profile"), on, PairStep::Poll, None).await?;
    serde_json::to_value(&result).map_err(|err| err.to_string())
}
