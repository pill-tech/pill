//! The Layer-2 tools ([`call`]; listed by [`specs`]): `integration_catalog`,
//! `integration_exec` and `integration_request_access`, what a thread is told
//! it may use, asking the owner to reach a machine's integration from
//! elsewhere, and bringing kept connections to the catalog this hub ships.

use super::*;
use super::planning::{input_files_check, plan_run_held, plugin_tier, proxy_clamp_said, scope_to_thread, stdin_check_held, INPUTS_CONFINED};
use super::suggest::{blocked_by, suggest, usage_hints};

/// One call of a Layer-2 tool by `thread`: its answer, or why not.
pub async fn call(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> (String, Option<String>) {
    let done = match tool {
        CATALOG_TOOL if args.get("setup").and_then(Value::as_bool) == Some(true) => catalog_for_thread(way, thread, args).await,
        CATALOG_TOOL => list(way, thread, args).await,
        setup if SETUP_TOOLS.contains(&setup) => built_on_heap(|| setup_tool(way, thread, setup, args)).await,
        SUGGEST_TOOL => suggest(way, thread, args).await,
        EXEC_TOOL => exec(way, thread, args).await,
        REQUEST_ACCESS_TOOL => request_access(way, thread, args).await,
        appdrop if appdrop::TOOLS.contains(&appdrop) => Box::pin(appdrop::call(way, thread, appdrop, args)).await,
        render if media_render::TOOLS.contains(&render) => Box::pin(media_render::call(way, thread, render, args)).await,
        forge if git_forge::TOOLS.contains(&forge) => Box::pin(git_forge::call(way, thread, forge, args)).await,
        outward_email_cal::OUTWARD_SEND_TOOL => Box::pin(outward_email_cal::send(way, thread, args)).await,
        live if subscriptions::TOOLS.contains(&live) => Box::pin(subscriptions::call(way, thread, live, args)).await,
        other => Err(format!("`{other}` is not an integration tool")),
    };
    match done {
        Ok(value) if tool == SUGGEST_TOOL => (not_offered_first(value), None),
        Ok(value) => (value.to_string(), None),
        // Where a locked vault is unlocked is left out where it is not.
        Err(why) if !way.offers_feature(vault_lease::FEATURE) => (String::new(), Some(vault_lease::without_unlock_said(&why))),
        Err(why) => (String::new(), Some(why)),
    }
}

/// What [`suggest`] answers, as text: those it could not read, then those a
/// member said Not now to, then whether the best fit is one it could not read,
/// said before everything else. In that order: a client from before the last
/// of them reads the other two only where the answer begins with them. A harness that keeps
/// only the start of a long answer (OpenCode, 4 KB) then keeps them whole, and
/// the card reads them there (`answerOf` in the client's
/// `ThreadSuggestCard.tsx`): an answer cut short that does not begin with them
/// had none.
pub(super) fn not_offered_first(mut said: Value) -> String {
    let Some(fields) = said.as_object_mut() else { return said.to_string() };
    let first: Vec<String> = ["unreadable", "dismissed", "best_unreadable"].iter().filter_map(|key| fields.remove(*key).map(|said| format!("\"{key}\":{said}"))).collect();
    let rest = said.to_string();
    if first.is_empty() {
        return rest;
    }
    let rest = rest.strip_prefix('{').filter(|rest| *rest != "}").map_or_else(|| "}".to_owned(), |rest| format!(",{rest}"));
    format!("{{{}{rest}", first.join(","))
}

pub(super) fn text_arg<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Why a thread whose runtime the record does not know uses nothing (a
/// sandbox whose provider is gone, a target not chosen yet): as skills and
/// MCP servers refuse it, under any scope.
pub const RUNTIME_UNKNOWN: &str = "where this thread runs is not known: it uses no integration until it runs on a machine, a sandbox or an Isolated VM the workspace knows";

/// The profiles of an integration `thread` may use where it runs, each
/// with its access (for one with no profiles, its whole use); none for a
/// runtime not known. A profile not listed here is invisible to it. Read
/// from this integration's rows alone: another's that does not read is no
/// error, and its own is.
pub(super) fn usable(store: &SqliteStore, thread: &ThreadId, integration: &str, profiles: &[IntegrationProfileRow], runtime: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Vec<Usable>, pill_record::StoreError> {
    Ok(granted(store, thread, integration, profiles, runtime, now)?.usable)
}

/// One use a thread may make of an integration: the profile (none for an
/// integration with no profiles) and its access.
pub(super) type Usable = (Option<IntegrationProfileRow>, EffectiveIntegrationAccess);

/// One use a thread is given that cannot run now, and why: its profile's
/// sign-in is not good, or the connection's vault is locked.
pub(super) type Unavailable = (Option<IntegrationProfileRow>, EffectiveIntegrationAccess, IntegrationUnavailableReason);

/// What a thread is given of an integration where it runs. A profile it is
/// not given is in neither: nothing of it is ever said.
#[derive(Default)]
pub(super) struct Granted {
    /// The uses that run now.
    pub(super) usable: Vec<Usable>,
    /// Those that cannot until the owner puts them right.
    pub(super) unavailable: Vec<Unavailable>,
}

/// What `thread` is given of an integration where it runs ([`Granted`]);
/// nothing for a runtime not known. Read from this integration's rows alone:
/// another's that does not read is no error, and its own is.
pub(super) fn granted(store: &SqliteStore, thread: &ThreadId, integration: &str, profiles: &[IntegrationProfileRow], runtime: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Granted, pill_record::StoreError> {
    if runtime.is_none() {
        return Ok(Granted::default());
    }
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Granted::default()) };
    let connection = store.integration_connection_of(integration)?;
    ThreadUse::read(store, &row)?.granted(integration, connection.as_ref(), profiles, runtime, now)
}

/// What a thread's use of every integration is resolved from
/// ([`pill_proto::resolve_integration_access_status`], as
/// `pill_record::resolve_integration_access_for_thread` resolves one): the
/// reach of its work, read once, as its opening asks of each integration
/// connected as every turn starts; and, for each asked of, what the places
/// may use of that one (`SqliteStore::integration_policies_of`) and the
/// thread's Allow once grants of it (`SqliteStore::integration_grants_of_in`),
/// each by its index: fit for the record's short readers.
pub(super) struct ThreadUse<'a> {
    store: &'a SqliteStore,
    row: &'a Thread,
    reaching: pill_proto::Reaching,
}

impl ThreadUse<'_> {
    fn read<'a>(store: &'a SqliteStore, row: &'a Thread) -> Result<ThreadUse<'a>, pill_record::StoreError> {
        Ok(ThreadUse { store, row, reaching: crate::reach::reaching(store, row)? })
    }

    /// The uses that run now of what the thread is [`Self::granted`].
    fn usable(&self, integration: &str, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow], runtime: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Vec<Usable>, pill_record::StoreError> {
        Ok(self.granted(integration, connection, profiles, runtime, now)?.usable)
    }

    /// [`granted`], from the integration's `connection` and the `profiles`
    /// given.
    fn granted(&self, integration: &str, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow], runtime: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Granted, pill_record::StoreError> {
        let mut given = Granted::default();
        if runtime.is_none() {
            return Ok(given);
        }
        let (policies, thread_grants) = (self.store.integration_policies_of(integration)?, self.store.integration_grants_of_in(&self.row.id, integration)?);
        let view = pill_proto::IntegrationAccessView { connections: connection.map_or(&[], std::slice::from_ref), profiles, policies: &policies, thread_grants: &thread_grants };
        let work = pill_proto::IntegrationWork::thread(&self.reaching, self.row, runtime);
        let own: Vec<&IntegrationProfileRow> = profiles.iter().filter(|p| p.integration_id == integration).collect();
        let asked: Vec<Option<&IntegrationProfileRow>> = if own.is_empty() { vec![None] } else { own.into_iter().map(Some).collect() };
        for p in asked {
            match pill_proto::resolve_integration_access_status(&view, &work, integration, p.map(|p| &p.id), now) {
                IntegrationAccessOutcome::Usable(access) => given.usable.push((p.cloned(), access)),
                IntegrationAccessOutcome::Unavailable { access, reason } => given.unavailable.push((p.cloned(), access, reason)),
                IntegrationAccessOutcome::Denied => {}
            }
        }
        Ok(given)
    }
}

/// Whether `named` names a profile (by id, slug or name, any case), or the
/// whole use of an integration with none ([`DEFAULT_PROFILE`]).
fn names_profile(p: Option<&IntegrationProfileRow>, named: &str) -> bool {
    match p {
        Some(p) => p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named),
        None => named.eq_ignore_ascii_case(DEFAULT_PROFILE),
    }
}

/// The one a call names among the profiles it may use (by id, slug or
/// name, any case), or the only one. A profile that is not there and one
/// that is not this thread's get the same words: no other profile's name
/// is ever said.
pub(super) fn pick<'a>(usable: &'a [Usable], named: Option<&str>, integration: &str) -> Result<&'a Usable, String> {
    let slug = |(p, _): &Usable| p.as_ref().map_or(DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    match named {
        Some(named) => usable
            .iter()
            .find(|(p, _)| names_profile(p.as_ref(), named))
            .ok_or_else(|| format!("{integration} has no profile {named:?} this thread may use (not found, or not given to its place): `integration_catalog` lists those it may")),
        None => match usable {
            [] => Err(format!("this thread may not use {integration} here: ask the owner (`integration_request_access`)")),
            [one] => Ok(one),
            _ => Err(format!("name one of {integration}'s profiles (`profile`): {}", usable.iter().map(slug).collect::<Vec<_>>().join(", "))),
        },
    }
}

/// The longest reason a check kept that a thread is told, in characters.
pub(super) const UNAVAILABLE_REASON_MOST: usize = 240;

/// A check's reason as a thread is told it: one line, its spaces run
/// together, cut to [`UNAVAILABLE_REASON_MOST`] characters.
pub(super) fn reason_said(reason: &str) -> Option<String> {
    let line = reason.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= UNAVAILABLE_REASON_MOST {
        return Some(line);
    }
    Some(format!("{}…", line.chars().take(UNAVAILABLE_REASON_MOST).collect::<String>().trim_end()))
}

/// What is wrong with a use given but not running, and what the owner does
/// about it: as the record's own refusal says it (`unusable_words` in
/// `pill_record`). A hub that unlocks no vault in Inbox leaves that out
/// ([`vault_lease::without_unlock_said`], [`vault_lease::leave_out_unlock`]).
fn unavailable_words(reason: &IntegrationUnavailableReason) -> (&'static str, &'static str) {
    use pill_proto::ProfileAuthState as S;
    let (state, why) = match reason {
        IntegrationUnavailableReason::VaultLocked => (S::Locked, None),
        IntegrationUnavailableReason::AuthNotOk { state, reason } => (*state, reason.as_deref()),
    };
    match state {
        S::Expired => ("its sign-in expired", "signs it in again in Settings, Integrations"),
        S::Locked => ("its vault is locked", "unlocks it in Inbox"),
        S::PermissionRevoked => ("a machine permission it needs was taken back", "allows it again on that machine, then runs Test connection in Settings, Integrations"),
        // No test has macOS ask: only the owner's press in its setup does.
        S::Unchecked if why.is_some_and(|why| why.contains(pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED)) => {
            ("it needs a permission macOS has not asked for yet", "chooses Allow access in its setup in Settings, Integrations, then Allow on that Mac's screen (a test never has macOS ask)")
        }
        S::Unchecked => ("its sign-in is not checked yet", "runs Test connection in Settings, Integrations"),
        S::MissingBinary => ("its program is missing on the machine that keeps it", "installs it there, then runs Test connection in Settings, Integrations"),
        // Usable, so never unavailable: said for completeness.
        S::Ok | S::Unreachable => ("its sign-in cannot be used now", "runs Test connection in Settings, Integrations"),
    }
}

/// The name of the machine that keeps a use. One whose row does not read is
/// said by its id alone: a name never costs a thread the rest of its answer.
fn node_name(store: &SqliteStore, node: &NodeId) -> Option<String> {
    store.find::<pill_proto::Node>(node.as_str()).ok().flatten().map(|n| n.name)
}

/// How [`unavailable_said`] ends where the owner's fix is all a call waits on.
const TRY_AGAIN: &str = ": try again once the owner has fixed it";

/// [`unavailable_said`] as a thread is told it of a subscription that ended
/// with it: the owner's fix brings none back, so it is to subscribe again.
/// One said with no "try again" promises nothing here either.
pub(super) fn subscribe_again_said(outage: String) -> String {
    match outage.strip_suffix(TRY_AGAIN) {
        Some(said) => format!("{said}: subscribe again once the owner has fixed it, if you still wait on it"),
        None => outage,
    }
}

/// What a thread is told when every use it is given of `integration` that
/// fits its call cannot run now: each profile, what is wrong, the machine
/// that keeps it and the check's reason, and that the owner, not an access
/// request, puts it right. Each comes with why this thread could not reach
/// it from where it runs even once fixed (none: it could): said with it,
/// and then no "try again" is promised. Only ever said of uses the thread
/// is given.
pub(super) fn unavailable_said(store: &SqliteStore, integration: &str, unavailable: &[(&Unavailable, Option<&str>)]) -> String {
    let mut parts = Vec::new();
    for ((p, access, reason), unreachable) in unavailable {
        let slug = p.as_ref().map_or(DEFAULT_PROFILE, |p| p.slug.as_str());
        let (wrong, fix) = unavailable_words(reason);
        let mut part = format!("profile `{slug}`: {wrong}");
        if let Some(node) = &access.node_id {
            part.push_str(&match node_name(store, node) {
                Some(name) => format!(" on {name} ({node})"),
                None => format!(" on {node}"),
            });
        }
        if let IntegrationUnavailableReason::AuthNotOk { reason: Some(why), .. } = reason {
            if let Some(why) = reason_said(why) {
                part.push_str(&format!(" ({why})"));
            }
        }
        part.push_str(&format!("; the owner {fix}"));
        if let Some(unreachable) = unreachable {
            part.push_str(&format!("; even once fixed, from where this thread runs: {unreachable}"));
        }
        parts.push(part);
    }
    let then = if unavailable.iter().any(|(_, unreachable)| unreachable.is_some()) { "" } else { TRY_AGAIN };
    format!("{integration} is given to this thread but cannot run now: {}. This thread already has access (no access request needed){then}", parts.join("; "))
}

/// One use given but not running, as the catalog lists it at `tier`, the
/// level it would run at from here once fixed ([`described_tier`]).
pub(super) fn unavailable_json(store: &SqliteStore, (p, access, reason): &Unavailable, tier: CapabilityTier) -> Value {
    let mut one = match p {
        Some(p) => json!({ "profile": p.slug, "name": p.name, "tier": tier.as_str() }),
        None => json!({ "profile": DEFAULT_PROFILE, "tier": tier.as_str() }),
    };
    match reason {
        IntegrationUnavailableReason::VaultLocked => one["vault_locked"] = json!(true),
        IntegrationUnavailableReason::AuthNotOk { state, reason } => {
            one["auth_state"] = json!(state.as_str());
            if let Some(why) = reason.as_deref().and_then(reason_said) {
                one["reason"] = json!(why);
            }
        }
    }
    if let Some(node) = &access.node_id {
        one["node_id"] = json!(node);
        if let Some(name) = node_name(store, node) {
            one["node"] = json!(name);
        }
    }
    one["fix"] = json!(format!("the owner {}", unavailable_words(reason).1));
    one
}

/// Why a call that [`pick`] found nothing for did not run, where what it
/// fits is given but not running: the profile it names, or, naming none,
/// all the thread has. None where nothing given fits it, and [`pick`]'s own
/// words stand: a profile the thread is not given is never told apart.
/// `unavailable` is held to the live manifest's levels first ([`live`]).
pub(super) fn outage_said(store: &SqliteStore, entry: &Entry, remote_ok: bool, runtime: &EffectiveRuntime, unavailable: &[Unavailable], named: Option<&str>, integration: &str) -> Option<String> {
    let offered = entry.offered_tiers();
    let fits: Vec<(&Unavailable, Option<String>)> = unavailable
        .iter()
        .filter(|(p, access, _)| live(&offered, p.as_ref(), access) && named.is_none_or(|named| names_profile(p.as_ref(), named)))
        // Why it could not be reached from here even once fixed: said with
        // it, never left to read as a use the thread is not given. A hosted
        // server is called by the hub itself, from anywhere.
        .map(|one| (one, if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp { None } else { hosting_node(entry, remote_ok, &one.1, Some(runtime)).err() }))
        .collect();
    let fits: Vec<(&Unavailable, Option<&str>)> = fits.iter().map(|(one, unreachable)| (*one, unreachable.as_deref())).collect();
    (!fits.is_empty()).then(|| unavailable_said(store, integration, &fits))
}

/// Why a thread that was given a use of an integration (the profile `named`,
/// else any) runs none of it: its grant, or the profile's own level, is
/// below every level offered, in the words of
/// [`pill_proto::integrations_exec::tier_allows_offered`]. The record gives
/// it nothing then, as it gives one with no grant, so it is read apart
/// ([`pill_record::integration_given_level_for_thread`]). None where it was
/// given none, or given one offered: no profile is spoken of to a thread
/// that was not given it.
#[allow(clippy::too_many_arguments)]
fn given_below_offered(store: &SqliteStore, thread: &ThreadId, integration: &str, profiles: &[IntegrationProfileRow], named: Option<&str>, runtime: &EffectiveRuntime, offered: &[CapabilityTier], now: pill_proto::Millis) -> Result<Option<String>, pill_record::StoreError> {
    let candidates: Vec<Option<&IntegrationProfileRow>> = if profiles.is_empty() { vec![None] } else { profiles.iter().map(Some).collect() };
    let asked = |p: Option<&IntegrationProfileRow>| named.is_none_or(|named| names_profile(p, named));
    for p in candidates.into_iter().filter(|p| asked(*p)) {
        let Some(given) = pill_record::integration_given_level_for_thread(store, thread, integration, p.map(|p| &p.id), Some(runtime), now)? else { continue };
        if clamp_to_offered(offered, given).is_some() {
            continue;
        }
        // The profile's own level is what is below, not only its grant:
        // asking for more would not help.
        let own = p.map_or(CapabilityTier::Admin, |p| p.capability_tier);
        let granted = if clamp_to_offered(offered, own).is_none() { highest_offered_tier(offered) } else { given };
        return Ok(tier_allows_offered(&IntegrationTierRules::default(), offered, granted, own, &[]).err());
    }
    Ok(None)
}

/// `integration_exec`'s `stdin`: absent or null for none, else text of at
/// most [`EXEC_STDIN_MOST`] bytes. What it says when refused names only its
/// size, never what it holds.
pub fn exec_stdin(args: &Value) -> Result<Option<String>, String> {
    match args.get("stdin") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.len() <= EXEC_STDIN_MOST => Ok(Some(text.clone())),
        Some(Value::String(text)) => Err(format!("`stdin` is {} bytes: at most {} KiB", text.len(), EXEC_STDIN_MOST / 1024)),
        Some(_) => Err("`stdin` is text".into()),
    }
}

/// `integration_exec`'s `output_file`: absent or null for none, else a
/// path [`crate::file_write::output_file_path_check`] passes.
pub fn exec_output_file(args: &Value) -> Result<Option<String>, String> {
    match args.get("output_file") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(path)) => crate::file_write::output_file_path_check(path).map(Some),
        Some(_) => Err("`output_file` is a path, as text".into()),
    }
}

/// `integration_exec`'s `folder`: one inside the thread's own, as text
/// ([`pill_proto::integrations_exec::run_folder_within_check`]); its machine
/// follows its links.
pub fn exec_folder(args: &Value) -> Result<Option<String>, String> {
    match args.get("folder") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(folder)) => pill_proto::integrations_exec::run_folder_within_check(folder).map(|()| Some(folder.clone())),
        Some(_) => Err("`folder` is a path, as text".into()),
    }
}

/// Where a run starts and, where a tool that works on the files beside it
/// was given only an empty folder, what its caller is told of that.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct RunPlace {
    pub(super) folder: Option<RunFolder>,
    pub(super) hint: Option<String>,
}

/// What [`place_run`] goes by: where the run is, and what its machine can do.
pub(super) struct RunSite<'a> {
    /// The integration, as its owner reads it.
    pub(super) name: &'a str,
    /// Its manifest's word (`runtime.run_folder`).
    pub(super) rule: Option<RunFolderRule>,
    /// A call from elsewhere.
    pub(super) proxied: bool,
    pub(super) thread: &'a ThreadId,
    /// The folder the thread was given there, if it was, or why it starts
    /// nothing in its own ([`crate::file_write::run_folder`]).
    pub(super) own: Result<Option<String>, &'static str>,
    /// Its machine starts a run in the folder it names, or what it is told.
    pub(super) ready: Result<(), String>,
}

/// Where a run starts, `asked` the caller's `folder`. A tool whose manifest
/// names no folder never starts among a thread's files, asked or not: what it
/// finds there may steer it. Only a folder that was asked for and cannot be
/// given refuses the call; one that was not is an empty folder, as ever, and
/// said to be.
pub(super) fn place_run(site: RunSite<'_>, asked: Option<String>) -> Result<RunPlace, String> {
    let RunSite { name, rule, proxied, thread, own, ready } = site;
    let Some(rule) = rule else {
        return match asked {
            Some(_) => Err(format!("{name} starts in an empty folder of its own: leave `folder` out and name files by their full paths")),
            None => Ok(RunPlace::default()),
        };
    };
    if proxied {
        if asked.is_some() {
            return Err(format!("`folder` is this thread's own, and {name} runs on another machine: {RUN_ELSEWHERE_FILES}"));
        }
        return Ok(match (rule, ready) {
            (RunFolderRule::ThreadOrProfile, Ok(())) => RunPlace { folder: Some(RunFolder::Profile), hint: None },
            _ => RunPlace { folder: None, hint: Some(format!("It ran on another machine, in an empty folder that is gone now: {RUN_ELSEWHERE_FILES}")) },
        });
    }
    let root = match (ready, own) {
        (Ok(()), Ok(root)) => root,
        (Err(why), _) => return no_run_folder(asked, why),
        (_, Err(why)) => return no_run_folder(asked, format!("{why}: name files by their full paths")),
    };
    Ok(RunPlace { folder: Some(RunFolder::Thread { thread: thread.clone(), root, within: asked }), hint: None })
}

/// How a thread on another machine gives a tool a file, and keeps one.
const RUN_ELSEWHERE_FILES: &str = "pipe input with `stdin` and keep what it prints with `output_file`, or run it from a thread on that machine";

fn no_run_folder(asked: Option<String>, why: String) -> Result<RunPlace, String> {
    match asked {
        Some(_) => Err(format!("`folder` was not used and nothing was run: {why}")),
        None => Ok(RunPlace { folder: None, hint: Some(format!("It ran in an empty folder that is gone now, as {why}")) }),
    }
}

/// Why a machine may not be sent an order (`gates`), or that it is `away`
/// (`online` says not): read twice before it is refused for what it runs, as
/// [`check_feature_or_away`] reads one feature, so a machine that leaves, or
/// leaves and comes back, meanwhile is never said to need an update.
pub(super) fn integration_gates_or_away(online: impl Fn() -> bool, gates: impl Fn() -> Result<(), String>, away: impl FnOnce() -> String) -> Result<(), String> {
    let mut refused = Ok(());
    for _ in 0..2 {
        if !online() {
            return Err(away());
        }
        refused = gates();
        if refused.is_ok() {
            break;
        }
    }
    refused
}

/// What a machine that starts no run in a folder it names is said to need.
pub(crate) fn run_folder_update(machine: &str) -> String {
    format!("{machine} runs a pill.dev from before integrations start in a thread's folder: update pill.dev on that machine")
}

/// What a call from elsewhere whose browser did not start is told on a hub that
/// offers no browser for one ([`REMOTE_BROWSER_PRODUCT_FEATURE`]): it is held
/// as any other is, with no program but Agent Browser's own and no Unix socket,
/// so its service never starts and says little of why.
///
/// [`REMOTE_BROWSER_PRODUCT_FEATURE`]: pill_proto::integrations_exec::REMOTE_BROWSER_PRODUCT_FEATURE
pub(crate) const AGENT_BROWSER_HERE_ALONE_HINT: &str = "Web Browser opens a browser only for threads on its own machine: a call from another machine or a sandbox is held where none can start. Run it from a thread on that machine, use a browser in your own sandbox, or a hosted one (Browser Use Cloud).";

/// What a call from elsewhere whose browser did not start is told, beside
/// its own output: its host holds one for such a call
/// (`runtime.remote_browser`), and it did not come up there.
pub(crate) const AGENT_BROWSER_ELSEWHERE_HINT: &str = "Web Browser could not start its browser for a call from another machine or a sandbox. Run `close`, then `open` again. If it still does not start, run it from a thread on that machine, or use a browser in your own sandbox.";

/// The same of a cloud browser's: its host's sandbox reaches no browser but
/// the one held on it.
pub(crate) const AGENT_BROWSER_CLOUD_ELSEWHERE_HINT: &str = "Web Browser drives a cloud browser only for threads on its own machine. Leave the provider (`-p`) out to use a browser held on that machine, or run it from a thread there.";

/// Whether a call from elsewhere, of the integration `entry` is, drives a
/// browser its host holds for it: an audited built-in's that says so
/// (`runtime.remote_browser`), and not one that names a cloud browser, itself
/// or in its profile, nor one sure to open none (`skills get core`,
/// [`AgentBrowserCall::opens_no_browser`]): either runs held as any other call
/// from elsewhere does, on a machine that holds no browser too.
///
/// [`AgentBrowserCall::opens_no_browser`]: pill_proto::AgentBrowserCall::opens_no_browser
fn drives_held_browser(entry: &Entry, profile: Option<&IntegrationProfileRow>, argv: &[String]) -> bool {
    let manifest = &entry.manifest;
    if !manifest.runtime.remote_browser || !manifest.built_in || manifest.tier == IntegrationTier::Custom || pill_proto::AgentBrowserCall::opens_no_browser(argv) {
        return false;
    }
    let call = pill_proto::AgentBrowserCall::read(argv);
    let kept = || profile.and_then(|row| row.fields.iter().find(|(name, _)| name.eq_ignore_ascii_case("agent_browser_provider"))).map(|(_, value)| value.as_str());
    call.provider.or_else(kept).is_none_or(|provider| provider.trim().is_empty())
}

/// Whether `machine` may be sent `op`: one that drives a browser held for a
/// call from elsewhere goes only to one that says it holds them (`holds`,
/// asked of no other order), and never with files: no manifest that drives one
/// takes any ([`IntegrationManifest::check`]), and none is sent all the same.
pub(crate) fn held_browser_gate(op: &IntegrationOp, holds: impl FnOnce() -> bool, machine: &str) -> Result<(), String> {
    if !op.needs_remote_browser_feature() {
        return Ok(());
    }
    if op.needs_exec_input_files_feature() {
        return Err("a call that drives a browser held for another machine or a sandbox takes no `input_files`".into());
    }
    if !holds() {
        return Err(no_held_browser(machine));
    }
    Ok(())
}

/// Why `machine`, which does not say it holds a browser for a call from
/// elsewhere, is not sent one.
fn no_held_browser(machine: &str) -> String {
    format!("{machine} cannot open a browser for another machine or a sandbox: it needs an up to date pill.dev on macOS, or on Linux 6.12 or later with unprivileged user namespaces turned on. Update it, use Web Browser from a thread on {machine} itself, or use a browser in your own sandbox")
}

/// Whether a run of Agent Browser ended for want of its service or its
/// browser, by what it said.
fn browser_not_started(stderr: &str) -> bool {
    let said = stderr.to_lowercase();
    ["daemon", "socket", "launch"].iter().any(|word| said.contains(word))
}

/// One entry of `integration_exec`'s `input_files`: what is read, and where
/// it goes in the run's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputEntry {
    /// A file or folder of the thread's, as named: in the folder it works
    /// in, or by a full path inside what it may read.
    pub from: String,
    /// Its path in the run's folder; none: that folder itself, for what lies
    /// in a folder.
    pub to: Option<String>,
    /// Only a folder fits it: either was named with a `/` at its end, or
    /// `to` is `.`.
    pub folder: bool,
}

/// `integration_exec`'s `input_files`: absent, null or empty for none, else
/// at most [`EXEC_INPUT_ENTRIES_MOST`], each a path in the thread's folder
/// that keeps its place in the run's (`"dist"`), or
/// `{ "from", "to"? }`. Checked as written, before anything is looked at.
pub fn exec_input_files(args: &Value) -> Result<Vec<InputEntry>, String> {
    let entries = match args.get("input_files") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(_) => return Err("`input_files` is a list: [\"dist\"] or [{ \"from\": \"build/out\", \"to\": \"dist\" }]".into()),
    };
    if entries.len() > EXEC_INPUT_ENTRIES_MOST {
        return Err(format!("`input_files` names at most {EXEC_INPUT_ENTRIES_MOST} files or folders: name the folder that holds them"));
    }
    entries.iter().map(|entry| input_entry(entry).map_err(|why| format!("`input_files`: {why}"))).collect()
}

fn input_entry(entry: &Value) -> Result<InputEntry, String> {
    // A path without its leading `./` and trailing `/`, and whether it had
    // the last.
    let plain = |path: &str| {
        let bare = path.strip_prefix("./").unwrap_or(path);
        let named = bare.trim_end_matches('/');
        (named.to_owned(), named.len() != bare.len())
    };
    // Its machine reads a path without the space around it: another file.
    let spaced = |path: &str| path.trim() != path || path.chars().any(char::is_control);
    let (from, to) = match entry {
        Value::String(path) => {
            if spaced(path) {
                return Err("a path is one line, with no space around it".into());
            }
            let (path, folder) = plain(path);
            let path = exec_input_rel_path_check(&path)?;
            return Ok(InputEntry { from: path.clone(), to: Some(path), folder });
        }
        Value::Object(fields) => {
            if let Some(other) = fields.keys().find(|key| !matches!(key.as_str(), "from" | "to")) {
                return Err(format!("{other:?} is not one of an entry's fields: `from`, `to`"));
            }
            let from = fields.get("from").and_then(Value::as_str).ok_or("an entry names its `from`, a path as text")?;
            let to = match fields.get("to") {
                None | Some(Value::Null) => None,
                Some(Value::String(to)) => Some(to.as_str()),
                Some(_) => return Err("`to` is a path, as text".into()),
            };
            (from, to)
        }
        _ => return Err("each entry is a path, or { \"from\", \"to\"? }".into()),
    };
    if spaced(from) {
        return Err("`from` is one line, with no space around it".into());
    }
    if from.len() > 4_096 {
        return Err("`from` is at most 4096 bytes".into());
    }
    let (from, from_folder) = plain(from);
    if from.is_empty() {
        return Err("`from` names no file or folder".into());
    }
    if from.starts_with('~') || from.starts_with("file:") {
        return Err(format!("{from:?} is not a path in the thread's folder: name it from there, or in full"));
    }
    if from.split(['/', '\\']).any(|part| part == "..") {
        return Err(format!("{from:?} may not climb out with `..`"));
    }
    let Some(to) = to else {
        let to = exec_input_rel_path_check(&from).map_err(|why| format!("name where it goes in the run's folder (`to`): {why}"))?;
        return Ok(InputEntry { from, to: Some(to), folder: from_folder });
    };
    if matches!(to, "." | "./") {
        return Ok(InputEntry { from, to: None, folder: true });
    }
    let (to, to_folder) = plain(to);
    Ok(InputEntry { from, to: Some(exec_input_rel_path_check(&to)?), folder: from_folder || to_folder })
}

/// A file found for a run, not read yet.
struct FoundInput {
    /// Which of the call's entries it is of.
    entry: usize,
    /// Where it is read.
    path: String,
    /// Where it goes.
    to: String,
}

/// A run's files, as its order says them.
#[derive(Default)]
struct StagedInputs {
    inline: Vec<ExecInputFile>,
    /// Those staged on its machine already, let go of there unless its run
    /// took them.
    spool: Option<InputSpool>,
    files: usize,
    bytes: u64,
}

/// Files staged on a run's machine ([`IntegrationOp::StageInputPiece`]):
/// however the call ends before its run is answered (a file that could not
/// be read, a yes not given, the call itself given up), that machine is
/// told to let go of them when this is dropped, best effort: it does by
/// itself in a few minutes.
struct InputSpool {
    files: std::sync::Arc<crate::files::Files>,
    host: NodeId,
    /// None once its run took them.
    token: Option<String>,
}

impl InputSpool {
    /// Its run was answered: nothing is left to let go of.
    fn used(&mut self) {
        self.token = None;
    }
}

impl Drop for InputSpool {
    fn drop(&mut self) {
        let (Some(token), Ok(runtime)) = (self.token.take(), tokio::runtime::Handle::try_current()) else { return };
        let (files, host) = (self.files.clone(), self.host.clone());
        runtime.spawn(async move {
            let _ = files.integration(&host, IntegrationOp::ReleaseInputSpool { token }, RELEASE_WAIT).await;
        });
    }
}

/// Puts a run's files together for its order: held here up to
/// [`EXEC_INPUT_INLINE_MOST`], and from the byte past it, or from the first
/// where more is known to come, staged on its machine a piece at a time, so
/// never more than that is held.
struct InputStager<'a> {
    files: &'a std::sync::Arc<crate::files::Files>,
    host: &'a NodeId,
    held: Vec<(String, Vec<u8>)>,
    spool: Option<InputSpool>,
    /// Staged on its machine, whatever its size.
    large: bool,
    bytes: u64,
    /// How many of them its machine has.
    staged: u64,
}

impl InputStager<'_> {
    /// The next `piece` of `to`, from `offset`; `sha256` with its last.
    async fn put(&mut self, to: &str, offset: u64, piece: Vec<u8>, sha256: Option<String>) -> Result<(), String> {
        self.bytes += piece.len() as u64;
        if self.bytes > EXEC_INPUT_TOTAL_MOST as u64 {
            return Err(input_over_total());
        }
        if !self.large && self.bytes <= EXEC_INPUT_INLINE_MOST as u64 {
            if offset == 0 {
                self.held.push((to.to_owned(), piece));
            } else if let Some((_, held)) = self.held.last_mut() {
                held.extend_from_slice(&piece);
            }
            return Ok(());
        }
        // Past what an order carries: what is held goes first, the start of
        // this very file last of it.
        self.large = true;
        let held = std::mem::take(&mut self.held);
        let whole = held.len() - usize::from(offset > 0 && !held.is_empty());
        for (at, (path, bytes)) in held.into_iter().enumerate() {
            let sha256 = (at < whole).then(|| sha256_hex(&bytes));
            let last = bytes.len().div_ceil(EXEC_INPUT_PIECE_MOST).max(1) - 1;
            for n in 0..=last {
                let from = n * EXEC_INPUT_PIECE_MOST;
                let piece = &bytes[from..bytes.len().min(from + EXEC_INPUT_PIECE_MOST)];
                self.stage(&path, from as u64, piece, sha256.clone().filter(|_| n == last)).await?;
            }
        }
        self.stage(to, offset, &piece, sha256).await
    }

    /// One piece kept on the run's machine, asked once: a machine gone
    /// meanwhile, or that says it keeps other than it was sent, ends it.
    async fn stage(&mut self, path: &str, offset: u64, piece: &[u8], sha256: Option<String>) -> Result<(), String> {
        let token = self.spool.as_ref().and_then(|spool| spool.token.clone());
        let op = IntegrationOp::StageInputPiece { token: token.clone(), path: path.to_owned(), offset, base64: crate::pictures::base64_encode(piece), last: sha256.is_some(), sha256 };
        match self.files.integration(self.host, op, INPUT_PIECE_WAIT).await? {
            IntegrationResult::InputStaged { token: kept, bytes } => {
                if !input_spool_token_check(&kept) || token.is_some_and(|token| token != kept) {
                    return Err("the machine said nothing that can be read of the files it was sent".into());
                }
                if self.spool.is_none() {
                    self.spool = Some(InputSpool { files: self.files.clone(), host: self.host.clone(), token: Some(kept) });
                }
                self.staged += piece.len() as u64;
                if bytes != self.staged {
                    return Err("the machine did not keep every byte of the files it was sent".into());
                }
                Ok(())
            }
            IntegrationResult::Refused { reason } => Err(reason),
            other => Err(format!("the machine answered something else: {}", kind(&other))),
        }
    }
}

/// A folder gone into for `entry`, as its caller would name it: by what the
/// call says, never by where its machine has it. `to`: where it goes.
pub(super) fn input_folder_said(entry: &InputEntry, to: Option<&str>) -> String {
    let below = match (&entry.to, to) {
        (Some(top), Some(to)) => to.strip_prefix(top.as_str()).unwrap_or_default().trim_start_matches('/'),
        (None, Some(to)) => to,
        _ => "",
    };
    if below.is_empty() { entry.from.clone() } else { format!("{}/{below}", entry.from) }
}

fn input_over_total() -> String {
    format!("the files come to more than {} MiB, the most a run is given", EXEC_INPUT_TOTAL_MOST >> 20)
}

/// Reads a call's `input_files` for `thread` and has them ready for its run
/// on `host`: each found where the thread runs, held to what it may read
/// there, and every one of them known (how many, how large, where each
/// goes, none of it `blocked` nor what no run is given) before a byte of any
/// is sent. Nothing is left staged where it fails.
async fn stage_input_files(way: &WayIn, thread: &ThreadId, host: &NodeId, inputs: &[InputEntry], blocked: &[String]) -> Result<StagedInputs, String> {
    let files = way.files().ok_or("the hub is still starting: retry")?;
    // A contact's conversation reads its own folder alone, and is told
    // nothing of what its machine says.
    let own_only = matches!(way.sender_of(&Actor::Thread { thread: thread.clone() }).await, crate::attachments::Sender::Contact(_));
    let failed = |entry: &InputEntry, why: crate::files::FileError| match &why {
        crate::files::FileError::Machine(_) if own_only && !why.sandbox_away() => format!("`input_files`: {} could not be read from this conversation's folder", entry.from),
        _ => format!("`input_files`: {} could not be read: {why}", entry.from),
    };
    let mut sources = Vec::with_capacity(inputs.len());
    let (mut found, mut taken) = (Vec::new(), ExecInputPaths::default());
    let (mut folders, mut estimated) = (0usize, 0u64);
    for (at, entry) in inputs.iter().enumerate() {
        let source = files.input_source(&way.record, thread, &entry.from, own_only).await.map_err(|why| failed(entry, why))?;
        let allowed = |to: &str| exec_input_allowed(to, blocked).map_err(|why| format!("`input_files`: {why}"));
        let mut take = |path: String, to: String, size: u64| -> Result<(), String> {
            allowed(&to)?;
            taken.insert(&to).map_err(|why| format!("`input_files`: {why}"))?;
            estimated = estimated.saturating_add(size);
            if estimated > EXEC_INPUT_TOTAL_MOST as u64 {
                return Err(format!("`input_files`: {}", input_over_total()));
            }
            found.push(FoundInput { entry: at, path, to });
            Ok(())
        };
        let mut inside = 0usize;
        // Its folders, each with where it goes and how deep it lies.
        let mut waiting = std::collections::VecDeque::from([(source.path().to_owned(), entry.to.clone(), 0usize)]);
        while let Some((folder, to, depth)) = waiting.pop_front() {
            folders += 1;
            if folders > INPUT_FOLDERS_MOST {
                return Err(format!("`input_files`: more than {INPUT_FOLDERS_MOST} folders: name fewer"));
            }
            let mut after: Option<String> = None;
            loop {
                let page = match files.input_list(&way.record, &source, &folder, after.clone()).await.map_err(|why| failed(entry, why))? {
                    Ok(page) => page,
                    // What is named itself may be a file: told by reading
                    // it, never by the words of a machine.
                    Err(not_listed) if depth == 0 && after.is_none() => {
                        let (size, _) = match files.input_piece(&way.record, &source, &folder, 0, 1).await {
                            Ok(read) => read,
                            Err(crate::files::FileError::Machine(why)) if !crate::files::FileError::Machine(why.clone()).machine_away() && why != crate::files::SANDBOX_AWAY && why != not_listed => {
                                return Err(failed(entry, crate::files::FileError::Machine(format!("as a folder: {not_listed}; as a file: {why}"))));
                            }
                            Err(why) => return Err(failed(entry, why)),
                        };
                        let Some(to) = to.clone().filter(|_| !entry.folder) else {
                            return Err(format!("`input_files`: {} is a file: name where it goes, itself, in `to`", entry.from));
                        };
                        take(folder.clone(), to, size)?;
                        inside += 1;
                        break;
                    }
                    Err(why) => return Err(failed(entry, crate::files::FileError::Machine(why))),
                };
                // A key or a login in it is never read, so the folder is not
                // given without it, unsaid: which it is stays unsaid too.
                if page.withheld {
                    return Err(format!("`input_files`: {} holds a key, a login or another file Pill never reads out, and is not given without it: name what to give from it one by one", input_folder_said(entry, to.as_deref())));
                }
                for item in page.entries {
                    // One part of a path and no more, whatever its machine says.
                    if item.name.contains('/') || exec_input_rel_path_check(&item.name).is_err() {
                        return Err(format!("`input_files`: {} holds {:?}, a name a run's folder cannot", entry.from, item.name));
                    }
                    let path = format!("{}/{}", folder.trim_end_matches('/'), item.name);
                    let to = to.as_ref().map_or_else(|| item.name.clone(), |to| format!("{to}/{}", item.name));
                    match item.kind {
                        pill_proto::wire::FileKind::File => {
                            take(path, to, item.size)?;
                            inside += 1;
                        }
                        pill_proto::wire::FileKind::Folder if depth + 1 > EXEC_INPUT_DEPTH_MOST => {
                            return Err(format!("`input_files`: {} holds folders more than {EXEC_INPUT_DEPTH_MOST} deep", entry.from));
                        }
                        pill_proto::wire::FileKind::Folder => {
                            allowed(&to)?;
                            waiting.push_back((path, Some(to), depth + 1));
                        }
                        pill_proto::wire::FileKind::Link => {
                            return Err(format!("`input_files`: {} holds a link, {to}: links are never followed nor left out. Put what it leads to there instead", entry.from));
                        }
                        pill_proto::wire::FileKind::Other => {
                            return Err(format!("`input_files`: {} holds {to}, which is neither a file nor a folder", entry.from));
                        }
                    }
                }
                match page.after {
                    // Each page starts past the last, or they never end.
                    Some(next) if after.as_ref().is_none_or(|after| next > *after) => after = Some(next),
                    Some(_) => return Err(failed(entry, crate::files::FileError::Machine("the machine listed a folder that does not end".into()))),
                    None => break,
                }
            }
        }
        if inside == 0 {
            return Err(format!("`input_files`: {} holds no files", entry.from));
        }
        sources.push(source);
    }
    let mut stager = InputStager { files, host, held: Vec::new(), spool: None, large: estimated > EXEC_INPUT_INLINE_MOST as u64, bytes: 0, staged: 0 };
    for FoundInput { entry, path, to } in &found {
        use sha2::Digest as _;
        let (entry, source) = (&inputs[*entry], &sources[*entry]);
        let changed = || format!("`input_files`: {} changed while it was read: try again", entry.from);
        let (mut offset, mut size, mut hash) = (0u64, None, sha2::Sha256::new());
        loop {
            let (whole, piece) = files.input_piece(&way.record, source, path, offset, EXEC_INPUT_PIECE_MOST as u64).await.map_err(|why| failed(entry, why))?;
            let ends = offset + piece.len() as u64;
            if *size.get_or_insert(whole) != whole || ends > whole || (piece.is_empty() && ends < whole) {
                return Err(changed());
            }
            // Refused by its size, before the rest of it is read.
            if stager.bytes.saturating_add(whole - offset) > EXEC_INPUT_TOTAL_MOST as u64 {
                return Err(format!("`input_files`: {}", input_over_total()));
            }
            hash.update(&piece);
            let sha256 = (ends == whole).then(|| hex(&hash.finalize_reset()));
            let last = sha256.is_some();
            stager.put(to, offset, piece, sha256).await.map_err(|why| format!("`input_files`: {why}"))?;
            if last {
                break;
            }
            offset = ends;
        }
    }
    let InputStager { held, spool, bytes, .. } = stager;
    let inline = held.into_iter().map(|(path, bytes)| ExecInputFile { path, base64: crate::pictures::base64_encode(&bytes) }).collect();
    Ok(StagedInputs { inline, spool, files: found.len(), bytes })
}

/// `integration_exec`'s `output_kb` in bytes, where asked.
fn asked_output_bytes(args: &Value) -> Option<usize> {
    args.get("output_kb").and_then(Value::as_u64).map(|kb| usize::try_from(kb.saturating_mul(1024)).unwrap_or(usize::MAX))
}

/// How much of each stream comes back inline: `output_kb`, 1 to 1024 KiB,
/// 64 KiB when not asked.
pub fn exec_max_output_bytes(args: &Value) -> usize {
    asked_output_bytes(args).map_or(EXEC_OUTPUT_DEFAULT, |bytes| bytes.clamp(1024, EXEC_OUTPUT_ASKED_MOST))
}

/// How much standard output goes to an `output_file`: `output_kb`, up to
/// [`EXEC_OUTPUT_FILE_MOST`], all of it when not asked. From a machine that
/// gives back none past its answer (`streams` false), up to
/// [`EXEC_OUTPUT_FILE_INLINE_MOST`]: none where more was asked for, which it
/// would cut.
pub fn exec_output_file_bytes(args: &Value, streams: bool) -> Option<usize> {
    match asked_output_bytes(args).map(|bytes| bytes.clamp(1024, EXEC_OUTPUT_FILE_MOST)) {
        Some(bytes) => (streams || bytes <= EXEC_OUTPUT_FILE_INLINE_MOST).then_some(bytes),
        None if streams => Some(EXEC_OUTPUT_FILE_DEFAULT),
        None => Some(EXEC_OUTPUT_FILE_INLINE_MOST),
    }
}

/// What the answer of a run whose output was cut at `max_bytes` says of
/// seeing more, as `job_output` does: `output_kb`, which not every thread is
/// shown (`tools::cli_omitted`), where asking for more would give more.
/// `to_file`: for an `output_file`, whether the machine that ran it streams
/// one, as its cap was worked out ([`exec_output_file_bytes`]); none for a
/// run answered inline ([`exec_max_output_bytes`]). A run may have changed
/// something, so only one that reads is to be run again.
pub(super) fn exec_cut_note(max_bytes: usize, to_file: Option<bool>) -> String {
    let kb = max_bytes / 1024;
    let (kept, most, of) = match to_file {
        // `output_kb` is its standard output's alone.
        Some(streams) => (format!("{kb} KB of stdout and {} KB of stderr", EXEC_OUTPUT_DEFAULT / 1024), if streams { EXEC_OUTPUT_FILE_MOST } else { EXEC_OUTPUT_FILE_INLINE_MOST }, " for more stdout"),
        None => (format!("{kb} KB per stream"), EXEC_OUTPUT_ASKED_MOST, ""),
    };
    let wider = if max_bytes < most { format!(", or with `output_kb` (up to {}){of}", most / 1024) } else { String::new() };
    format!("kept up to {kept}: if the command only reads, run it again narrower{wider}")
}

/// The bytes a run with `raw_stdout` gave back in its answer for its
/// `output_file`: none, more than an answer holds or than was asked
/// (`most`), or not base64 fails closed, nothing written.
pub(super) fn output_file_bytes(out: &pill_proto::integrations_exec::IntegrationRunOutput, most: usize) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let most = most.min(EXEC_OUTPUT_FILE_INLINE_MOST);
    let Some(encoded) = out.stdout_base64.as_deref() else { return Err("the machine gave back no bytes for `output_file`: update pill.dev on it, then retry".into()) };
    if encoded.len() > most.div_ceil(3) * 4 {
        return Err("the machine gave back more than `output_file` holds".into());
    }
    let raw = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "the machine gave back bytes that are not base64: `output_file` was not written".to_owned())?;
    if raw.len() > most {
        return Err("the machine gave back more than `output_file` holds".into());
    }
    Ok(raw)
}

/// A run's output past what its answer holds, kept on the machine it ran on
/// ([`OutputSpool`]) for the hub to write to its `output_file` a piece at a
/// time: never held whole here, its token never said.
struct KeptOutput<'a> {
    files: &'a crate::files::Files,
    host: &'a NodeId,
    spool: OutputSpool,
}

impl KeptOutput<'_> {
    /// Written to `lease`'s file, whole or not at all: its size and SHA-256.
    /// `most`: what the run was asked for. `seen` is given its first
    /// [`EXEC_OUTPUT_MOST`] bytes, for what follows the run. Given up on, its
    /// stage is dropped where it lands and the output where it is kept.
    async fn write(&self, way: &WayIn, thread: &ThreadId, lease: &crate::file_write::OutputFileLease, most: usize, seen: Option<&mut Vec<u8>>) -> Result<(u64, String), String> {
        let (mut stage, mut released) = (None, false);
        let staged = match self.check(most) {
            Ok(()) => self.stage(lease, &mut stage, &mut released, seen).await,
            Err(why) => Err(why),
        };
        match (staged, stage) {
            (Ok(()), Some(stage)) => {
                self.files.writes().commit_output_file_stage(way, thread, lease, &stage).await?;
                Ok((self.spool.bytes, self.spool.sha256.clone()))
            }
            (staged, stage) => {
                let drop_stage = async {
                    if let Some(stage) = &stage {
                        self.files.writes().abort_output_file_stage(lease, stage).await;
                    }
                };
                let release = async {
                    if !released {
                        self.release().await;
                    }
                };
                tokio::join!(drop_stage, release);
                Err(staged.err().unwrap_or_else(|| "nothing was staged".into()))
            }
        }
    }

    /// Whether what the machine says of it can be so.
    fn check(&self, most: usize) -> Result<(), String> {
        let OutputSpool { token, bytes, sha256 } = &self.spool;
        if !output_spool_token_check(token) || *bytes == 0 || sha256.len() != 64 || !sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err("the machine said nothing that can be read of a large output".into());
        }
        if *bytes > most.min(EXEC_OUTPUT_FILE_MOST) as u64 {
            return Err("the machine gave back more than `output_file` holds".into());
        }
        Ok(())
    }

    /// Every piece read and staged in turn. The last is staged only once all
    /// of them are what the machine said they were; `released` once they
    /// are, the machine having let go of it as it gave the last.
    async fn stage(&self, lease: &crate::file_write::OutputFileLease, stage: &mut Option<String>, released: &mut bool, mut seen: Option<&mut Vec<u8>>) -> Result<(), String> {
        use base64::Engine as _;
        use sha2::Digest as _;
        let size = self.spool.bytes;
        let mut hash = sha2::Sha256::new();
        let mut offset = 0;
        while offset < size {
            let want = EXEC_OUTPUT_PIECE_MOST.min(size - offset);
            let last = offset + want == size;
            let encoded = match self.piece(offset, want, last).await? {
                IntegrationResult::OutputPiece { offset: at, size: whole, base64 } if at == offset && whole == size => base64,
                IntegrationResult::Refused { reason } => return Err(piece_unread(reason)),
                _ => return Err("the machine gave back something else than the rest of its output".into()),
            };
            // Held to its size before it is decoded.
            if encoded.len() as u64 > want.div_ceil(3) * 4 {
                return Err("the machine gave back more than was asked of its output".into());
            }
            let piece = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "the machine gave back bytes that are not base64".to_owned())?;
            if piece.len() as u64 != want {
                return Err("the machine gave back only part of its output".into());
            }
            hash.update(&piece);
            if let Some(seen) = seen.as_deref_mut() {
                let room = EXEC_OUTPUT_MOST.saturating_sub(seen.len());
                seen.extend_from_slice(&piece[..piece.len().min(room)]);
            }
            let sha256 = last.then(|| hex(&hash.finalize_reset()));
            if let Some(found) = &sha256 {
                if *found != self.spool.sha256 {
                    return Err("the output read back is not the one the machine kept".into());
                }
                *released = true;
            }
            *stage = Some(self.files.writes().stage_output_chunk(lease, stage.as_deref(), offset, &piece, last, sha256.as_deref()).await?);
            offset += want;
        }
        Ok(())
    }

    /// One piece read. One before the last changes nothing there, so where
    /// its machine went away or did not answer it is asked for once more, the
    /// machine back within [`PIECE_RECONNECT_WAIT`]: a dropped connection
    /// costs no paid output. The last, let go of as it is given, is asked
    /// for once alone, but only once its machine is back where it went away
    /// before that: nothing is let go of until it is sent.
    async fn piece(&self, offset: u64, length: u64, last: bool) -> Result<IntegrationResult, String> {
        let op = IntegrationOp::ReadOutputPiece { token: self.spool.token.clone(), offset, length, release: last };
        if last {
            self.back(&op).await;
            return self.files.integration(self.host, op, PIECE_WAIT).await.map_err(piece_unread);
        }
        match self.files.integration_read(self.host, op.clone(), PIECE_WAIT).await {
            Err(err) if err.is_transport() => {}
            answered => return answered.map_err(|err| piece_unread(err.into_message())),
        }
        self.back(&op).await;
        self.files.integration_read(self.host, op, PIECE_WAIT).await.map_err(|err| piece_unread(err.into_message()))
    }

    /// Waits until its machine is there to be sent `op`: not at all where it
    /// is, [`PIECE_RECONNECT_WAIT`] at most.
    async fn back(&self, op: &IntegrationOp) {
        let back = async {
            while self.files.integration_ready(self.host, op).is_err() {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        };
        let _ = tokio::time::timeout(PIECE_RECONNECT_WAIT, back).await;
    }

    /// Has the machine let go of it now, best effort: it does by itself in a
    /// few minutes.
    async fn release(&self) {
        if output_spool_token_check(&self.spool.token) {
            let op = IntegrationOp::ReadOutputPiece { token: self.spool.token.clone(), offset: 0, length: 0, release: true };
            let _ = self.files.integration(self.host, op, RELEASE_WAIT).await;
        }
    }
}

/// Why a piece of a run's output could not be read. A machine that restarts
/// or stops says of the order it refuses that it never ran, which is so of the
/// read alone: beside a run that took effect, it would have it run again.
fn piece_unread(why: String) -> String {
    if refused_for_restart(&why) { OUTPUT_LOST_TO_RESTART.to_owned() } else { why }
}

/// Said of an output its machine's restart or stop took with it.
const OUTPUT_LOST_TO_RESTART: &str = "its machine restarted or stopped before the rest of its output could be read. The command itself did run: check what it did before running it again";

/// What is said of a run whose `output_file` could not be written: that it
/// ran, and how it ended, so a step not safe to repeat is not run again
/// blind.
fn output_file_unwritten(program: &str, exit_code: Option<i32>, why: &str) -> String {
    match exit_code {
        Some(code) => format!("{program} ran (exit {code}) but `output_file` was not written: {why}"),
        None => format!("{program} ran (exited without a code) but `output_file` was not written: {why}"),
    }
}

/// `bytes`' SHA-256, lowercase hex.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex(&sha2::Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Who a run is planned for: what [`exec_inner`] holds it to beside the
/// thread's access.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExecFor {
    /// An agent's own `integration_exec`: on a hub that offers renders, a
    /// metered one runs only for a render it started
    /// ([`media_render::direct_check`]).
    Agent,
    /// A render the hub runs, estimated and carded already.
    MediaRender,
    /// Nothing runs: only where it would ([`exec_plan`]).
    Plan,
}

/// The thread's working folders a run carries to its machine
/// ([`IntegrationRunSpec::working_folders`]): the folders it may write
/// (`roots`, [`crate::file_write::writable_roots`]), on a run of an
/// integration that names variables for them
/// (`runtime.working_folder_envs`) on the thread's own machine alone, each
/// [`pill_proto::integrations_exec::working_folder_check`] (one that is
/// not is left out, never sent), at most
/// [`pill_proto::integrations_exec::WORKING_FOLDERS_MOST`]. A call from
/// elsewhere (a cloud sandbox, an Isolated VM, another machine), or one
/// given `input_files`, is held to its run's own folder, and gets none. A
/// thread with no such folder (a chat started with none) gets its own in
/// Pill's state (`~/.pill/node/threads/<thread>`), where its `output_file`
/// lands too.
pub(crate) fn working_folders_for(run: &IntegrationRunSpec, roots: Vec<String>, thread: &ThreadId) -> Vec<String> {
    if run.proxied || run.working_folder_envs.is_empty() {
        return Vec::new();
    }
    let mut folders: Vec<String> = Vec::new();
    for root in roots {
        if pill_proto::integrations_exec::working_folder_check(&root).is_ok() && !folders.contains(&root) {
            folders.push(root);
        }
    }
    if folders.is_empty() {
        let own = format!("~/.pill/node/threads/{thread}");
        if pill_proto::integrations_exec::working_folder_check(&own).is_ok() {
            folders.push(own);
        }
    }
    folders.truncate(pill_proto::integrations_exec::WORKING_FOLDERS_MOST);
    folders
}

/// `integration_exec`: held to the thread's access, then run on the
/// machine that keeps it. A send as the member through a mail or calendar
/// integration is refused here before anything else
/// ([`outward_email_cal::exec_gate`]): it goes through an approved draft.
pub async fn exec(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::Agent, None).await
}

/// [`exec`] for a render `media_render_start` tracks: held to the same
/// access and checks, but not turned back to the render tools it came from.
pub(crate) async fn exec_for_media_render(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::MediaRender, None).await
}

/// Where `integration_exec` with `args` would run, held to the same access
/// and checks, without running anything: `{"proxied": bool}`, `true` when
/// its machine is not where the thread runs (a metered render's output
/// could not be read back, `media_render`).
pub async fn exec_plan(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::Plan, None).await
}

/// Whether a connected hosted (`remote_mcp`) integration has no sign-in to
/// use now, so no thread is given its MCP tools: on, one that signs in, and
/// none of its profiles (or, with none, its whole use) both found good and
/// signed in as the bridge reads it ([`crate::mcp_proxy::remote_ready`]).
fn hosted_signed_out(entry: &Entry, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow], tokens: &crate::remote_mcp::RemoteMcpTokenStore) -> bool {
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || !connection.is_some_and(|c| c.enabled) {
        return false;
    }
    let own: Vec<&IntegrationProfileRow> = profiles.iter().filter(|p| p.integration_id == entry.id).collect();
    if own.is_empty() {
        return hosted_signs_in(entry, None) && !crate::mcp_proxy::remote_ready(entry, None, Some(tokens));
    }
    own.into_iter().all(|p| hosted_signs_in(entry, p.provider.as_deref()) && !(p.auth_state.usable() && crate::mcp_proxy::remote_ready(entry, Some(p), Some(tokens))))
}

/// Whether a hosted server's way in is one to sign in by. One its manifest
/// no longer names is: it is signed in again before it is of use.
fn hosted_signs_in(entry: &Entry, provider: Option<&str>) -> bool {
    remote_mcp_auth(entry, provider).map_or(true, |auth| auth.signs_in)
}

/// Why `integration_exec` runs no MCP server: it is used through its MCP
/// tools, or, for a hosted one whose sign-in is not active, whose tools no
/// thread is given, what brings them back.
pub(super) async fn mcp_not_run(way: &WayIn, entry: &Entry) -> String {
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        let id = entry.id.clone();
        if let Ok((connection, profiles)) = way.record.read(move |store| rows_of(store, &id)).await {
            let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone());
            if hosted_signed_out(entry, connection.as_ref(), &profiles, &tokens) {
                return format!("{} is a hosted MCP server (not a CLI program), and its sign-in is not active — reconnect it in Settings → Integrations so its MCP tools appear", entry.name());
            }
        }
    }
    format!("{} is an MCP server, not a program run once per call: use it through its MCP tools", entry.name())
}

/// [`exec`] of an argv the hub built itself from a draft the member
/// approved (`integration_outward_send`): every access check held as for
/// any call, then `claim` (the yes spent) awaited right before the machine
/// is sent the run, so a refusal never spends it.
pub(crate) async fn exec_claiming(way: &WayIn, thread: &ThreadId, args: &Value, claim: outward_email_cal::Claim<'_>) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::Agent, Some(claim)).await
}

/// What a thread's run of an integration uses: where it runs, the profile
/// and its access, and the connection (and whether other machines may reach
/// it).
pub(super) struct RunAs {
    runtime: EffectiveRuntime,
    pub(super) profile: Option<IntegrationProfileRow>,
    access: EffectiveIntegrationAccess,
    connection: (pill_proto::IntegrationConnectionId, Option<bool>),
}

/// What `thread` runs the integration `key` as, naming the profile `named`
/// or none: the one it may use, or why there is no such one (`withheld`: as
/// [`not_connected`] is told). The one copy:
/// a run ([`exec_inner`]) and what is checked before it ([`run_profile`]).
pub(super) fn run_as(store: &SqliteStore, thread: &ThreadId, key: &str, named: Option<&str>, entry: &Entry, withheld: bool, now: pill_proto::Millis) -> Result<Result<RunAs, String>, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Err(format!("there is no thread {thread}"))) };
    let runtime = crate::access_policy::runtime_of(store, &row)?;
    let Some(runtime) = runtime else { return Ok(Err(RUNTIME_UNKNOWN.to_owned())) };
    let Some(connection) = store.integration_connection_of(key)? else {
        return Ok(Err(not_connected(key, withheld)));
    };
    let profiles = store.integration_profiles_of(key)?;
    let Granted { usable, unavailable } = granted(store, thread, key, &profiles, Some(&runtime), now)?;
    let offered = entry.offered_tiers();
    // Picked among those the live manifest lets run, as the catalog
    // lists them: one held below every offered level never asks a
    // call to name a profile, nor is named. A lone one still falls
    // through, to be refused below in words.
    let live_usable: Vec<Usable> = usable.iter().filter(|(p, access)| live(&offered, p.as_ref(), access)).cloned().collect();
    let among = if live_usable.is_empty() { &usable } else { &live_usable };
    let picked = match pick(among, named, key) {
        // One of several to be named is asked for as it is; a use given
        // below every level offered is said to be that, and one given that
        // is signed out or locked, to be that.
        Err(why) if usable.is_empty() || named.is_some() => Err(match outage_said(store, entry, entry.proxy_allowed_for(Some(&connection)), &runtime, &unavailable, named, key) {
            Some(outage) => outage,
            None => given_below_offered(store, thread, key, &profiles, named, &runtime, &offered, now)?.unwrap_or(why),
        }),
        picked => picked,
    };
    Ok(picked.map(|(profile, access)| RunAs { runtime, profile: profile.clone(), access: access.clone(), connection: (connection.id, connection.proxy_allowed) }))
}

/// What is said of a run given `given_ms` of the `asked_ms` it asked for, so
/// that its answer comes before its thread's harness gives up on the call
/// ([`crate::call_hold::run_within`]).
fn timeout_cut_note(asked_ms: u64, given_ms: u64) -> String {
    format!("its time was cut from {} s to {} s: this thread's harness gives up on a tool call soon after that, and its output would be lost. Split longer work into shorter calls", asked_ms / 1_000, given_ms / 1_000)
}

/// What of a profile its runs are planned on ([`plan_profile`]), its machine
/// aside (its access names that): changed while a run waits, the run is not
/// the one that was checked.
fn planned_on(p: &IntegrationProfileRow) -> (&pill_proto::IntegrationProfileId, CapabilityTier, &str, Option<&str>, &std::collections::BTreeMap<String, String>) {
    (&p.id, p.capability_tier, &p.slug, p.provider.as_deref(), &p.fields)
}

/// Whether every use `thread` is given of the integration `key` runs, from
/// where it is, at read-only with no list of reads ([`read_only_unlisted`]):
/// no run of its own could be given a leased value as things stand. One whose
/// sign-in is not good now counts as it would once put right, and one its
/// owner turned off from elsewhere as it would turned back on. False where it
/// is given none (it may ask for one yet), or where it runs is not known.
pub(super) fn held_to_reads_alone(store: &SqliteStore, thread: &ThreadId, key: &str, entry: &Entry, now: pill_proto::Millis) -> Result<bool, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(false) };
    let Some(runtime) = crate::access_policy::runtime_of(store, &row)? else { return Ok(false) };
    let profiles = store.integration_profiles_of(key)?;
    let Granted { usable, unavailable } = granted(store, thread, key, &profiles, Some(&runtime), now)?;
    let uses = usable.into_iter().chain(unavailable.into_iter().map(|(profile, access, _)| (profile, access))).collect();
    let (rules, levels) = (entry.tier_rules(), described_tiers(entry, true, uses, Some(&runtime)));
    Ok(!levels.is_empty() && levels.iter().all(|(profile, tier)| read_only_unlisted(&rules, *tier, profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier))))
}

/// The profile a run of `integration` by `thread` naming `named` would use
/// now ([`run_as`]); none where it has no profiles. A record that could not
/// be read is said to be tried again.
pub(crate) async fn run_profile(way: &WayIn, thread: &ThreadId, integration: &str, named: Option<&str>) -> Result<Option<IntegrationProfileRow>, String> {
    let entry = way.custom_plugins.for_agents().get(integration).ok_or_else(|| format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"))?.clone();
    let withheld = is_withheld_built_in(integration, |feature| way.offers_feature(feature));
    let (thread, key, named, now) = (thread.clone(), integration.to_owned(), named.map(str::to_owned), way.clock.now());
    let run = way.record.read(move |store| run_as(store, &thread, &key, named.as_deref(), &entry, withheld, now)).await.map_err(|err| {
        eprintln!("pill-hub: which profile of {integration} a thread may use could not be read: {err}");
        format!("the hub could not check which profile of `{integration}` this thread may use: retry this same call in a moment")
    })?;
    run.map(|run| run.profile)
}

/// An approved draft's yes spent (`claim`) once its machine is `ready` for
/// the run: where either refuses, nothing was sent, and a pre-flight held
/// with it says so too.
pub(crate) async fn spend_when_ready(ready: Result<(), String>, claim: outward_email_cal::Claim<'_>, preflight: &mut Option<preflight::Guard>) -> Result<(), String> {
    let spent = match ready {
        Ok(()) => claim.await,
        Err(why) => Err(why),
    };
    spent.map_err(|why| preflight::refused_unsent(preflight, why))
}

async fn exec_inner(way: &WayIn, thread: &ThreadId, args: &Value, run_for: ExecFor, claim: Option<outward_email_cal::Claim<'_>>) -> Result<Value, String> {
    let integration = text_arg(args, "integration").ok_or("name the `integration`, by its id")?.to_lowercase();
    let argv: Vec<String> = match args.get("args") {
        Some(Value::Array(items)) => items.iter().map(|item| item.as_str().map(str::to_owned).ok_or("`args` is a list of strings")).collect::<Result<_, _>>()?,
        Some(Value::String(_)) => return Err("`args` is a list of words, never a command line: [\"pr\", \"list\"]".into()),
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err("`args` is a list of strings".into()),
    };
    // A send as the member, on a thread's word alone: refused before
    // anything runs (NI-W5). The hub's own send of an approved draft
    // carries its claim instead. Where drafts are not offered, none is held.
    let drafts = way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE);
    if claim.is_none() && drafts {
        outward_email_cal::exec_gate(&integration, &argv)?;
    }
    let timeout_ms = match args.get("timeout_s").and_then(Value::as_u64) {
        Some(secs) => secs.saturating_mul(1_000).clamp(1_000, EXEC_TIMEOUT_MOST_MS),
        None => EXEC_TIMEOUT_DEFAULT_MS,
    };
    // Its standard output written to a file in the thread's own folder,
    // never inline: the path checked before anything else is looked at.
    let output_file = exec_output_file(args)?;
    // Its own standard input: never logged, never kept, never in an error.
    let stdin = exec_stdin(args)?;
    // A folder of the thread's own to start in, read as text alone here.
    let asked_folder = exec_folder(args)?;
    // Files of the thread's put in its folder: only how each is named is
    // looked at here.
    let inputs = exec_input_files(args)?;
    // An approved Inbox secret lease (NI-W4), checked for its shape now and
    // taken only once every other check passed, right before it runs.
    let secret_lease = vault_lease::exec_lease_arg(args)?;
    if secret_lease.is_some() && !way.offers_feature(vault_lease::FEATURE) {
        return Err(vault_lease::NOT_OFFERED.into());
    }
    // The built-ins and the owner's approved plugins: one in test is never run.
    let entry = way.custom_plugins.for_agents().get(&integration).ok_or_else(|| format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"))?.clone();
    let entry = if drafts { entry } else { outward_email_cal::before_drafts(&entry).into_owned() };
    // An MCP server is used through its MCP tools, wherever its caller is:
    // said before any machine is looked for, as `plan_program` says it.
    if is_mcp(&entry) {
        return Err(mcp_not_run(way, &entry).await);
    }
    // A file outlives what a retention policy purges from the record:
    // refused before anything runs, the thread left untainted.
    if output_file.is_some() && entry.manifest.retention.is_some() {
        return Err("this integration bounds how long Pill keeps its data and cannot write stdout to `output_file`".into());
    }
    // A card's number never lands in a run's output, and so never in the
    // transcript: Stripe Link's `--include card` only with `--output-file`.
    stripe_link::include_card_check(&integration, &argv)?;
    let mut argv = argv;
    // `gh api /user` names its endpoint from the root, as `gh` reads it:
    // its one leading `/` goes before any level or path check reads it, and
    // nothing else does (a flag's value never; the path check unchanged).
    if integration == "github" {
        normalize_github_api_endpoint(&mut argv);
    }
    let named = text_arg(args, "profile").map(str::to_owned);
    let withheld = is_withheld_built_in(&integration, |feature| way.offers_feature(feature));
    // Read again where the run then waits, on its files or its secret lease,
    // so it is the one way each is worked out.
    let decide = async || {
        let (id, key, named, entry, now) = (thread.clone(), integration.clone(), named.clone(), entry.clone(), way.clock.now());
        way.record.read(move |store| run_as(store, &id, &key, named.as_deref(), &entry, withheld, now)).await.map_err(|err| err.to_string())?
    };
    let RunAs { runtime, profile, access, connection: (connection_id, owner_proxy) } = decide().await?;
    // A run of an integration that bounds what Pill keeps of its data
    // taints the thread: what it writes to the record from now on is
    // tagged with it, and purged with it.
    if entry.manifest.retention.is_some() {
        // No bare name kept for it: a run is matched by what it was given
        // (its integration), never by `integration_exec` alone.
        way.transcripts.taint(thread, &integration, profile.as_ref().map(|p| &p.id), None, way.clock.now());
    }
    let own_tier = profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let slug = profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let proxy_allowed = owner_proxy.unwrap_or_else(|| entry.proxy_allowed());
    let host = match hosting_node(&entry, proxy_allowed, &access, Some(&runtime)) {
        Ok(host) => host,
        // Its owner turned off Other machines and sandboxes, and this thread
        // is elsewhere (`#26009`): the owner is asked to turn it back on,
        // never a dead end.
        // Asked only where turning it back on would open something: a tool
        // from elsewhere runs held in its host's own sandbox (m2), an
        // offline one on Windows without its setup too.
        Err(_) if owner_proxy == Some(false) && hosting_node(&entry, true, &access, Some(&runtime)).is_ok_and(|host| way.files.get().is_some_and(|files| files.lets_manifest_in(&host, &entry.manifest))) => {
            return ask_to_reach(way, thread, &entry, &connection_id).await;
        }
        Err(why) => return Err(why),
    };
    // A caller not on the host is contained there (`proxied`), and runs no
    // higher than the manifest lets a call from elsewhere
    // (`runtime.proxy_max_tier`): its grant held down before any level's
    // rules are read.
    let proxied = runtime != EffectiveRuntime::Node { node: host.clone() };
    if run_for == ExecFor::Plan {
        return Ok(json!({ "proxied": proxied }));
    }
    // A run given files is contained there wherever its caller is: no list
    // of names tells every file a build tool runs as code (`cf deploy`
    // installs what a given lockfile says), so what it starts is held
    // instead. Its level stays its caller's: only where a call comes from
    // clamps that, or lets it reach the machine at all.
    let confined = proxied || !inputs.is_empty();
    let confined_said = |why: String| if confined && !proxied { format!("{why}. {INPUTS_CONFINED}") } else { why };
    let granted = proxy_granted(&entry, access.capability_tier, proxied);
    // The blocked flags that hold at the level it runs at, here and on the
    // node: a level's own (Stripe Link's read-only `--include`) too.
    let tier = effective_tier(&entry, granted).unwrap_or(granted);
    let mut run = plan_profile(&entry, profile.as_ref(), plan_run_held(&entry, &slug, access.capability_tier, granted, tier, &argv)?)?;
    scope_to_thread(&entry, &mut run, thread);
    // Held to the live manifest's levels too: a connection kept before the
    // record kept them, and a legacy grant past them, run no higher.
    tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), granted, own_tier, &argv).map_err(|why| proxy_clamp_said(&entry, access.capability_tier, granted, why))?;
    // A secret lease could write where only the profile's own sign-in keeps
    // the run to reads: refused before anything is read, sent or spent.
    if secret_lease.is_some() && read_only_unlisted(&entry.tier_rules(), tier, own_tier) {
        return Err(proxy_clamp_said(&entry, access.capability_tier, granted, vault_lease::read_only_takes_none(&entry)));
    }
    // A metered render is tracked, estimated and carded, never run from
    // here: said only to a thread that may run it (one not connected or
    // below its level is told that above), before anything is sent or spent.
    if run_for == ExecFor::Agent && way.offers_feature(media_render::FEATURE) {
        media_render::direct_check(way, thread, &integration, &entry.tier_rules(), &argv)?;
    }
    // A call its profile's bound value fills, refused here when the
    // profile has none yet (the node refuses it again).
    bound_args(&run, &argv)?;
    // A read-only profile holds its calls to read-only whatever the grant:
    // no `stdin` either, unless the manifest lets a read-only call pipe it;
    // and none at any level where the manifest refuses it.
    if entry.manifest.runtime.refuses_stdin_at(Some(plugin_tier(own_tier))) {
        run.disallow_stdin = true;
    }
    // Nor any files, at read-only by its grant or by its profile, whatever
    // its manifest lets it pipe.
    if [granted, own_tier, tier].contains(&CapabilityTier::ReadOnly) {
        run.disallow_input_files = true;
    }
    // NI-W6: whether this run waits on a member's pre-flight yes.
    let gate = preflight::classify_cli(&integration, &argv);
    input_files_check(&entry, &run, &inputs, asked_folder.as_deref(), &gate, secret_lease.is_some()).map_err(|why| proxy_clamp_said(&entry, access.capability_tier, granted, why))?;
    // Refused here, before the call leaves the hub (the node refuses it
    // again), saying why a call from elsewhere ran at read-only.
    stdin_check_held(&entry, &run, stdin.as_deref(), access.capability_tier, granted)?;
    run.proxied = confined;
    // The folder it may write, as its `output_file` is: where a tool that
    // keeps to the folders a variable lists may open files, on a run of the
    // thread's own machine that nothing confines (one given files is held to
    // the folder they are put in). Looked up only for an integration that
    // names variables for it.
    if !confined && !run.working_folder_envs.is_empty() {
        let id = thread.clone();
        let roots = way.record.read(move |store| store.find::<Thread>(id.as_str())?.map_or(Ok(Err("this thread is gone")), |row| crate::file_write::writable_roots(store, &row).map(Ok))).await.map_err(|err| err.to_string())??;
        run.working_folders = working_folders_for(&run, roots, thread);
    }
    let holds_browsers = way.offers_feature(pill_proto::integrations_exec::REMOTE_BROWSER_PRODUCT_FEATURE);
    run.remote_browser = proxied && holds_browsers && drives_held_browser(&entry, profile.as_ref(), &argv);
    let held_browser = run.remote_browser;
    // The machine itself, paired and not revoked: never left to a runtime
    // scope of `All` to turn a revoked one away.
    // Read again where the run then waits on its files or its secret lease.
    let paired = async || {
        let asked = host.clone();
        way.record.read(move |store| Ok(store.find::<pill_proto::Node>(asked.as_str())?.filter(|row| !row.revoked))).await.map_err(|err| err.to_string())
    };
    let unpaired = || format!("the machine that keeps {} is no longer paired: the owner picks another in Settings, Integrations", entry.name());
    // After a wait (`while_`): the thread's use of the integration still what
    // the run was planned on, so every check made on it above still holds,
    // and its machine's access not taken away meanwhile; else it is not sent.
    let unchanged = async |while_: &'static str| -> Result<(), String> {
        let now = decide().await?;
        let same = now.runtime == runtime
            && now.profile.as_ref().map(planned_on) == profile.as_ref().map(planned_on)
            && now.access.capability_tier == access.capability_tier
            && now.access.node_id == access.node_id
            && now.connection == (connection_id.clone(), owner_proxy);
        if !same {
            return Err(format!("this thread's use of {} changed while {while_}, and nothing was run: call it again", entry.name()));
        }
        paired().await?.map(|_| ()).ok_or_else(unpaired)
    };
    let hosting = paired().await?;
    // Refused here, before the call leaves the hub, and again on the node:
    // a drive-relative path or a bare `%NAME%` where it is Windows.
    proxied_path_check_for_os(&run, hosting.as_ref().map(|node| node.os.as_str())).map_err(confined_said)?;
    // A `gh` subcommand that always spawns the host's blocked `git`, said
    // with the way that works from elsewhere, before the round trip.
    proxied_github_git_check(&run).map_err(confined_said)?;
    if hosting.is_none() {
        return Err(unpaired());
    }
    // `input_files`: only to a machine that is there and puts them in a
    // run's folder, asked before one of them is read.
    if !inputs.is_empty() {
        way.files().ok_or("the hub is still starting: retry")?.takes_input_files(&host)?;
    }
    let placed = {
        let files = way.files().ok_or("the hub is still starting: retry")?;
        let rule = entry.manifest.runtime.run_folder;
        let own = match rule {
            Some(_) if !proxied => {
                let id = thread.clone();
                way.record.read(move |store| store.find::<Thread>(id.as_str())?.map_or(Ok(Err("this thread is gone")), |row| crate::file_write::run_folder(store, &row))).await.map_err(|err| err.to_string())?
            }
            _ => Err("it was not looked for"),
        };
        let windows = hosting.as_ref().and_then(|node| pill_proto::integrations_exec::os_kind_of(&node.os)) == Some("windows");
        let ready = if windows {
            Err("a Windows machine starts it in none of a thread's: name files by their full paths".to_owned())
        } else {
            match check_feature_or_away(|| way.outbox.connected(&host), || files.starts_integrations_in_a_folder(&host)) {
                FeatureGate::Supported => Ok(()),
                FeatureGate::Away => Err(format!("{} is away", files.name_of(&host))),
                FeatureGate::Unsupported => Err(run_folder_update(&files.name_of(&host))),
            }
        };
        place_run(RunSite { name: entry.name(), rule, proxied, thread, own, ready }, asked_folder)?
    };
    run.run_folder = placed.folder;
    // `output_file`: the host gives back bytes, as many as are asked for.
    // `streams`: whether that machine gives back a large one, read once, for
    // the cap here and for what is said of a cut one after the run.
    let (max_output_bytes, streams) = match &output_file {
        Some(_) => {
            let files = way.files().ok_or("the hub is still starting: retry")?;
            match check_feature_or_away(|| way.outbox.connected(&host), || files.runs_integration_exec_output_file(&host)) {
                FeatureGate::Supported => {}
                FeatureGate::Away => return Err(format!("{} is away", files.name_of(&host))),
                FeatureGate::Unsupported => return Err(format!("{} runs a pill.dev from before integration output files: update pill.dev on that machine, then retry", files.name_of(&host))),
            }
            let mut streams = files.streams_integration_exec_output_file(&host);
            let mut most = exec_output_file_bytes(args, streams);
            if most.is_none() {
                // More than it is known to give back: gone since, or back,
                // before it is said to be from before large ones.
                match check_feature_or_away(|| way.outbox.connected(&host), || files.streams_integration_exec_output_file(&host)) {
                    FeatureGate::Supported => {
                        streams = true;
                        most = exec_output_file_bytes(args, streams);
                    }
                    FeatureGate::Away => return Err(format!("{} is away", files.name_of(&host))),
                    FeatureGate::Unsupported => {}
                }
            }
            let Some(most) = most else {
                return Err(crate::files::large_output_refused(&files.name_of(&host)));
            };
            (most, Some(streams))
        }
        None => (exec_max_output_bytes(args), None),
    };
    // A sign-in the hub keeps for the program (`oauth_pkce`): renewed and
    // handed to the machine before the call, never after it fails.
    if let Some(row) = profile.as_ref() {
        oauth_pkce::ensure_fresh(way, &entry, row, &host).await?;
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    // Sent to a machine that says it holds one, and to no other: one from
    // before would run it where no browser starts. (One that is away is said
    // to be, below.)
    if run.needs_remote_browser_feature() && way.outbox.connected(&host) {
        let nodes = way.places.nodes.get().ok_or("the hub is still starting: retry")?;
        if !nodes.says(&host, pill_proto::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE) {
            return Err(no_held_browser(&files.name_of(&host)));
        }
    }
    // A cloud browser whose live view the hub wants: its machine looks it
    // up after the run.
    let mut grace = ANSWER_GRACE;
    if integration == sessions::AGENT_BROWSER {
        if let Some(supervised) = way.sessions.get() {
            run.resolve_browser_use_live_view = Box::pin(supervised.needs_agent_browser_live_view(thread, profile.as_ref(), &host, &argv)).await;
        }
    }
    let live_view = run.resolve_browser_use_live_view;
    if live_view {
        grace += LIVE_VIEW_GRACE;
    }
    // Named in what is said of a run whose output could not be written.
    let program = run.program.clone();
    let ephemeral_secrets = std::collections::BTreeMap::new();
    let blocked = run.blocked_input_files.clone();
    let mut op = match &output_file {
        Some(_) => IntegrationOp::Exec { run, timeout_ms, max_output_bytes: max_output_bytes.min(EXEC_OUTPUT_FILE_MOST), stdin, raw_stdout: true, ephemeral_secrets, input_files: Vec::new(), input_spool: None },
        None => IntegrationOp::Exec { run, timeout_ms, max_output_bytes: max_output_bytes.min(EXEC_OUTPUT_MOST), stdin, raw_stdout: false, ephemeral_secrets, input_files: Vec::new(), input_spool: None },
    };
    // NI-W6: a run that waits on a member's pre-flight yes takes no lease
    // (it signs in as its profile alone, and a leased variable could turn it
    // elsewhere after the yes), and its machine is there and may be sent it:
    // all said before a lease or a yes is spent.
    if let preflight::Gate::Held(need) = &gate {
        if secret_lease.is_some() {
            return Err(format!("{} `{}` takes no secret lease: it signs in as its profile alone", need.integration, need.op));
        }
        integration_gates_or_away(|| way.outbox.connected(&host), || files.integration_gates(&host, &op).map_err(confined_said), || format!("{} is away: nothing was run and no approval was used. Retry once it is back.", files.name_of(&host)))?;
    }
    // Never a vault's own run: a vault is read for a lease by the hub alone.
    if let Some(asked) = &secret_lease {
        if pill_proto::integrations_exec::VaultKind::of_integration(&integration).is_some() {
            return Err(vault_lease::vault_takes_none(entry.name()));
        }
        // The lease itself first: one that is over, or never this run's, is
        // said to be, never kept for when its machine is back.
        if let IntegrationOp::Exec { run, .. } = &op {
            vault_lease::check_exec_lease(way, thread, asked, &integration, run).await?;
        }
        integration_gates_or_away(|| way.outbox.connected(&host), || files.integration_gates(&host, &op).map_err(confined_said), || format!("{} is away: the secret lease is kept for when it is back", files.name_of(&host)))?;
    }
    // The run's files, read and ready before anything good once is spent (an
    // approved draft's yes; a call with a lease or a pre-flight's is given
    // none): one that is missing or too large costs nothing. Staged on its
    // machine, they are let go of there should anything below refuse the run
    // (`staged` dropped).
    let mut staged = StagedInputs::default();
    if !inputs.is_empty() {
        // One that cannot contain a run is given no files.
        files.integration_ready(&host, &op).map_err(confined_said)?;
        // Bounded, so nothing runs once its caller has stopped waiting; given
        // up on, what was staged is let go of as it is dropped.
        staged = tokio::time::timeout(Duration::from_millis(EXEC_INPUT_STAGE_MOST_MS), Box::pin(stage_input_files(way, thread, &host, &inputs, &blocked)))
            .await
            .map_err(|_| format!("`input_files` were not ready within {} minutes, and nothing was run: give fewer or smaller files", EXEC_INPUT_STAGE_MOST_MS / 60_000))??;
    }
    // `output_file`: the thread's to write where it lands, its version read
    // and its lease minted before the program runs, so nothing runs when it
    // is not; and once the run's files are ready, which may take minutes the
    // lease has to last past.
    let output_lease = match &output_file {
        Some(path) => Some(files.writes().output_file_lease(way, thread, path).await?),
        None => None,
    };
    if !inputs.is_empty() {
        // Reading them may have taken minutes.
        Box::pin(unchanged("`input_files` were read")).await?;
        if let IntegrationOp::Exec { input_files, input_spool, .. } = &mut op {
            *input_files = std::mem::take(&mut staged.inline);
            *input_spool = staged.spool.as_ref().and_then(|spool| spool.token.clone());
        }
    }
    // The lease, last: its thread, integration, host, variable and machine
    // checked before the one-shot lease is taken, its value given to this
    // run's environment alone. Its item may be read only now, from a vault
    // slow to answer: a grant lowered or taken back meanwhile spends nothing.
    let mut leased_env: Option<String> = None;
    if let Some(asked) = &secret_lease {
        if let IntegrationOp::Exec { run, ephemeral_secrets, .. } = &mut op {
            let still = async { unchanged("the secret lease was readied").await.map_err(|why| format!("{why} (the secret lease was not used)")) };
            let (env, value) = vault_lease::lease_for_exec(way, thread, asked, &integration, run, &host, Box::pin(still)).await?;
            leased_env = Some(env.clone());
            ephemeral_secrets.insert(env, value);
        }
    }
    // NI-W6: a live financial change waits on a member's pre-flight yes,
    // used once and told to the record as used before the program runs;
    // none fails closed, nothing run. The hub's own checks are behind it,
    // its machine connected and able to run this (above) among them, so a
    // call refused by one never spends a yes. A machine that drops between
    // that check and the send was never sent it, and its action says so.
    // However it ends from here (ran, refused, timed out, dropped), its
    // outward action says how ([`preflight::Guard`]).
    let mut preflight = match gate {
        preflight::Gate::Held(need) => Some(preflight::Guard::new(&way.record, preflight::claim(&way.record, thread, need, profile.as_ref().map(|p| &p.id), preflight::Call::Cli(&argv)).await?)),
        preflight::Gate::Pass => None,
    };
    // An approved draft's yes, spent only now: after every check, its
    // machine there and able to run it, right before it is sent the run.
    let claimed = claim.is_some();
    if let Some(claim) = claim {
        spend_when_ready(files.integration_ready(&host, &op).map_err(confined_said), claim, &mut preflight).await?;
    }
    // Under its harness's ceiling, last: what came before (its files staged,
    // a lease taken) spent some of the call's hold already.
    let given_ms = crate::call_hold::run_within(timeout_ms, grace);
    let cut = (given_ms < timeout_ms).then(|| timeout_cut_note(timeout_ms, given_ms));
    if let IntegrationOp::Exec { timeout_ms, .. } = &mut op {
        *timeout_ms = given_ms;
    }
    // Lost on the way (a timeout, the machine gone): it may have run, so the
    // guard keeps its outcome unknown. Refused here, as what it was planned
    // for is gone, what a removed profile left there could not be wiped
    // first, or its machine went before it was queued: it was never sent.
    let planned = profile.as_ref().map_or_else(|| Planned::Connection(connection_id.clone()), |row| Planned::Profile(row.id.clone()));
    let result = match files.integration_checked_planned(&host, &planned, op, Duration::from_millis(given_ms) + grace).await {
        Ok(result) => result,
        Err(why) if why.not_sent() => {
            let why = preflight::refused_unsent(&mut preflight, why.into_message());
            // The hub's own send, its yes spent, is told it never ran: an
            // error alone is a lost answer there (`outward_email_cal::send_via`).
            return if claimed { Ok(json!({ (outward_email_cal::NOT_SENT_KEY): why })) } else { Err(why) };
        }
        Err(why) => return Err(why.into_message()),
    };
    // Answered: its machine took what was staged as it read the order.
    if let Some(spool) = &mut staged.spool {
        spool.used();
    }
    oauth_pkce::missed(way, &host, &result);
    if matches!(&result, IntegrationResult::Refused { reason } if !refused_after_start(reason)) {
        // The machine refused it before it ran. One refused once its
        // program had started (it ran out of time, its output could not be
        // given back) may have gone through: its outcome stays unknown.
        preflight::mark(&mut preflight, preflight::Ended::NotSent);
    }
    match result {
        // `out.live_view_url` is for the sessions' memory alone: `answer`
        // below names each field it says, and never that one.
        IntegrationResult::Ran(mut out) => {
            // `output_file`: written whatever its exit code (a failing run's
            // output is its own to read), never inline. The run happened
            // either way, so what follows a run (a spend request kept, a
            // cloud browser supervised) runs even when the file could not
            // be written; only then is that said, with how the run ended.
            let mut unwritten: Option<String> = None;
            // Taken out here, so nothing that follows ever sees its token.
            let spool = out.stdout_spool.take();
            // Why its machine lost a large output, where it did.
            let lost = out.stdout_spool_error.take();
            // A web deploy is read and kept only where the hub offers it (NI-W1).
            let web_deploys = web_deploy::is_provider(&integration) && way.offers_feature(web_deploy::FEATURE);
            let mut answer = match &output_lease {
                Some(lease) => {
                    // A view of the bytes for the hooks alone, never said
                    // back, and made only for those that read it.
                    let needs_hook_stdout = integration == stripe_link::INTEGRATION || integration == sessions::AGENT_BROWSER || (web_deploys && web_deploy::reads_output(&integration, &argv)) || preflight.is_some();
                    let inline = out.stdout_base64.is_some();
                    let written = match spool {
                        // Past what its answer holds: read from its machine
                        // and written a piece at a time.
                        Some(spool) => {
                            let kept = KeptOutput { files, host: &host, spool };
                            if inline {
                                out.stdout_base64 = None;
                                kept.release().await;
                                Err("the machine gave back its output twice over".to_owned())
                            } else {
                                let mut seen = Vec::new();
                                let written = Box::pin(kept.write(way, thread, lease, max_output_bytes, needs_hook_stdout.then_some(&mut seen))).await;
                                out.stdout = String::from_utf8_lossy(&seen).into_owned();
                                written
                            }
                        }
                        // It ran, and nothing it printed is left to write.
                        None if lost.is_some() => {
                            out.stdout_base64 = None;
                            Err(format!("its output was not kept on the machine it ran on: {}", lost.unwrap_or_default()))
                        }
                        None => {
                            let raw = output_file_bytes(&out, max_output_bytes);
                            if let (true, Ok(raw)) = (needs_hook_stdout, &raw) {
                                out.stdout = String::from_utf8_lossy(raw).into_owned();
                            }
                            out.stdout_base64 = None;
                            match &raw {
                                Ok(raw) => files.writes().write_output_file(way, thread, lease, raw).await.map(|()| (raw.len() as u64, sha256_hex(raw))),
                                Err(why) => Err(why.clone()),
                            }
                        }
                    };
                    match written {
                        Ok((bytes, sha256)) => json!({
                            "integration": integration,
                            "profile": profile.as_ref().map(|p| p.slug.clone()),
                            "exit_code": out.exit_code,
                            "output_file": lease.path(),
                            "bytes": bytes,
                            "sha256": sha256,
                            "stderr": out.stderr,
                            "truncated": out.truncated,
                            "duration_ms": out.duration_ms,
                        }),
                        Err(why) => {
                            unwritten = Some(why);
                            json!({})
                        }
                    }
                }
                None => json!({
                    "integration": integration,
                    "profile": profile.as_ref().map(|p| p.slug.clone()),
                    "exit_code": out.exit_code,
                    "stdout": out.stdout,
                    "stderr": out.stderr,
                    "truncated": out.truncated,
                    "duration_ms": out.duration_ms,
                }),
            };
            if out.truncated {
                answer["note"] = json!(exec_cut_note(max_output_bytes, streams));
            }
            if let Some(cut) = &cut {
                answer["timeout_note"] = json!(cut);
            }
            // One that spawned `git` only at run time (`gh repo sync` with
            // no repo, `gh repo fork --clone`): its output as it was, and
            // the way that works from elsewhere beside it.
            if confined && integration == "github" && out.exit_code != Some(0) && github_git_blocked_stderr(&out.stderr) {
                answer["hint"] = json!(GITHUB_GIT_BLOCKED_HINT);
            }
            if proxied && integration == sessions::AGENT_BROWSER && out.exit_code != Some(0) && browser_not_started(&out.stderr) && !pill_proto::AgentBrowserCall::opens_no_browser(&argv) {
                answer["hint"] = json!(match (holds_browsers, held_browser) {
                    (false, _) => AGENT_BROWSER_HERE_ALONE_HINT,
                    (true, true) => AGENT_BROWSER_ELSEWHERE_HINT,
                    (true, false) => AGENT_BROWSER_CLOUD_ELSEWHERE_HINT,
                });
            }
            // It worked on none of the thread's files, and kept none it made:
            // said where nothing more to the point is.
            if let Some(hint) = placed.hint.as_ref().filter(|_| answer.get("hint").is_none()) {
                answer["hint"] = json!(hint);
            }
            if let Some(env) = &leased_env {
                answer["secret_lease_env"] = json!(env);
            }
            if !inputs.is_empty() {
                answer["staged_files"] = json!(staged.files);
                answer["staged_bytes"] = json!(staged.bytes);
            }
            // A Stripe Link spend request kept as an outward action and,
            // waiting on the member, an Inbox ask that settles by itself.
            if integration == stripe_link::INTEGRATION {
                let extra = Box::pin(stripe_link::after_exec(way, thread, profile.as_ref(), &planned, &host, &argv, &out)).await;
                if let Some(map) = answer.as_object_mut() {
                    map.extend(extra);
                }
            }
            // A web deploy, promotion or rollback kept as its release card (NI-W1).
            if web_deploys {
                let extra = Box::pin(web_deploy::after_exec(way, thread, profile.as_ref(), &integration, &argv, &out)).await;
                if let Some(map) = answer.as_object_mut() {
                    map.extend(extra);
                }
            }
            // A Browser Use cloud browser kept, touched or ended (NI-P4); a
            // local run is never kept.
            if integration == sessions::AGENT_BROWSER {
                if let Some(supervised) = way.sessions.get() {
                    Box::pin(supervised.agent_browser_ran(thread, profile.as_ref(), &host, &argv, live_view, &out)).await;
                }
            }
            // A held run's outward action brought up to date with the
            // provider's ids and how it ended (NI-W6).
            if let Some(guard) = preflight.take() {
                let extracted = preflight::extract(&out.stdout);
                let ended = match out.exit_code {
                    Some(0) => preflight::Ended::Done,
                    // Killed by a timeout (or a signal): it may have gone through.
                    Some(124 | 137 | 143) | None => preflight::Ended::Unknown,
                    Some(_) => preflight::failure_ended(&format!("{}\n{}", out.stderr, out.stdout)),
                };
                if let Some(oac) = guard.finish(&extracted, ended).await {
                    answer["outward_action_id"] = json!(oac);
                }
            }
            if let Some(why) = unwritten {
                return Err(output_file_unwritten(&program, out.exit_code, &why));
            }
            Ok(answer)
        }
        // A refusal of the hub's own send is told from a lost answer
        // (`outward_email_cal::send_via`).
        IntegrationResult::Refused { reason } if claimed => Ok(json!({ "refused": reason })),
        // Out of a time it did not ask for: why it was given less.
        IntegrationResult::Refused { reason } => Err(match cut {
            Some(cut) if reason.contains(" timed out after ") => format!("{reason}. {cut}"),
            _ => reason,
        }),
        other => Err(format!("the machine answered something else: {}", kind(&other))),
    }
}

pub(super) fn kind(result: &IntegrationResult) -> &'static str {
    match result {
        IntegrationResult::Ran(_) => "a run",
        IntegrationResult::Probed { .. } => "a probe",
        IntegrationResult::PairStarted { .. } => "a pairing link",
        IntegrationResult::PairStatus(_) => "a pairing status",
        IntegrationResult::PairTested { .. } => "a pairing test",
        IntegrationResult::PairRevoked { .. } => "a revoked pairing",
        IntegrationResult::PairCancelled { .. } => "a cancelled setup",
        IntegrationResult::StoreOpened { .. } => "a store page opened",
        IntegrationResult::HostChecked { .. } => "a host check",
        IntegrationResult::LocalPermissionAsked { .. } => "a permission asked for",
        IntegrationResult::PrivacyPaneOpened { .. } => "a settings pane opened",
        IntegrationResult::Installed { .. } => "an install",
        IntegrationResult::SecretsStatus { .. } => "a profile's kept secrets",
        IntegrationResult::SecretsSaved { .. } => "secrets kept",
        IntegrationResult::SecretImported { .. } => "a secret read on its machine",
        IntegrationResult::LocalSigninDetected { .. } => "a sign-in looked for",
        IntegrationResult::LocalSigninAdopted { .. } => "a sign-in on its machine used",
        IntegrationResult::LocalSigninCancelled { .. } => "a sign-in on its machine canceled",
        IntegrationResult::SecretsCleared { .. } => "secrets forgotten",
        IntegrationResult::ProfileWiped { .. } => "a profile wiped",
        IntegrationResult::ThreadSessionsPurged { .. } => "threads' sessions purged",
        IntegrationResult::TriggerStateCleared { .. } => "a trigger's state forgotten",
        IntegrationResult::PluginChecked { .. } => "a plugin's file",
        IntegrationResult::GitToken { .. } => "a Git token",
        IntegrationResult::VaultUnlocked { .. } => "a vault opened",
        IntegrationResult::VaultItem { .. } => "a vault item",
        IntegrationResult::VaultLocked => "a vault locked",
        IntegrationResult::OutputPiece { .. } => "a piece of an output",
        IntegrationResult::InputStaged { .. } => "a piece of a run's files kept",
        IntegrationResult::InputReleased => "a run's files let go of",
        IntegrationResult::OwnerStepStarted { .. } => "a sign-in session started",
        IntegrationResult::OwnerStepEvents { .. } => "a sign-in session's output",
        IntegrationResult::OwnerStepCancelled { .. } => "a sign-in session called off",
        IntegrationResult::OwnerStepInputAccepted { .. } => "a sign-in session's answer taken",
        IntegrationResult::AppDropInspected(_) => "an AppDrop build read",
        IntegrationResult::AppDropUploaded { .. } => "an AppDrop build uploaded",
        IntegrationResult::Refused { .. } => "a refusal",
        IntegrationResult::Unknown => "an answer it does not know",
    }
}

/// Whether a use the record resolved still runs under the live manifest's
/// levels: neither its grant nor its profile's own tier (profileless:
/// `admin`) is below every one offered.
pub(super) fn live(offered: &[CapabilityTier], profile: Option<&IntegrationProfileRow>, access: &EffectiveIntegrationAccess) -> bool {
    let own = profile.map_or(CapabilityTier::Admin, |p| p.capability_tier);
    clamp_to_offered(offered, access.capability_tier).is_some() && clamp_to_offered(offered, own).is_some()
}

/// The level a thread at `runtime` uses one of an integration's profiles
/// at, said as it runs: a CLI as `exec` holds it, an MCP server as
/// `crate::mcp_proxy`'s `bridged` lists its tools. None where the thread
/// may not use it from there (`remote_ok`: [`reach_allowed`]), or where the
/// grant or the profile is below every level the manifest offers.
pub(super) fn described_tier(entry: &Entry, remote_ok: bool, offered: &[CapabilityTier], profile: Option<&IntegrationProfileRow>, access: &EffectiveIntegrationAccess, runtime: Option<&EffectiveRuntime>) -> Option<CapabilityTier> {
    // A thread whose runtime is not known uses nothing.
    runtime?;
    let proxied = match entry.manifest.runtime.mode {
        // Called by the hub, never by a machine: no host to be on, and
        // held as a call from elsewhere wherever its caller is.
        RuntimeMode::RemoteMcp => true,
        // A `stdio_mcp` server runs only on a machine that keeps it.
        RuntimeMode::StdioMcp if access.node_id.is_none() => return None,
        RuntimeMode::StdioMcp | RuntimeMode::Cli => {
            let host = hosting_node(entry, remote_ok, access, runtime).ok()?;
            runtime != Some(&EffectiveRuntime::Node { node: host })
        }
    };
    // Within the manifest's levels, and not at all where the grant or the
    // profile is below them.
    if !live(offered, profile, access) {
        return None;
    }
    // From another machine, no higher than `runtime.proxy_max_tier`.
    clamp_to_offered(offered, proxy_granted(entry, access.capability_tier, proxied))
}

/// Each profile a thread may use (`uses`: [`usable`]) with the level it uses
/// it at ([`described_tier`]), without those it may not use from there.
fn described_tiers(entry: &Entry, remote_ok: bool, uses: Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)>, runtime: Option<&EffectiveRuntime>) -> Vec<(Option<IntegrationProfileRow>, CapabilityTier)> {
    let offered = entry.offered_tiers();
    uses.into_iter()
        .filter_map(|(p, access)| {
            let tier = described_tier(entry, remote_ok, &offered, p.as_ref(), &access, runtime)?;
            Some((p, tier))
        })
        .collect()
}

/// Whether a command-line integration can be used by someone, as
/// [`described`] says it: on, and kept with no profiles (used as a whole) or
/// with one signed in ([`pill_proto::ProfileAuthState::usable`]). Never asked
/// of a hosted MCP server, whose sign-in the hub's key store says.
fn is_connected(integration: &str, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow]) -> bool {
    let mut kept = profiles.iter().filter(|p| p.integration_id == integration).peekable();
    connection.is_some_and(|c| c.enabled) && (kept.peek().is_none() || kept.any(|p| p.auth_state.usable()))
}

/// What a thread is told of one integration: what it is, whether it is
/// connected, and the profiles it may use from where it runs. A tool its
/// owner turned off for other machines is usable only by a thread on the
/// machine that keeps it; a hosted MCP server, by a thread anywhere; a thread
/// whose runtime is not known uses none.
///
/// Connected only once it can be used by someone: on, and kept with no
/// profiles (used as a whole) or with one signed in
/// ([`pill_proto::ProfileAuthState::usable`]). One on whose profiles are
/// none of them signed in is not connected, and says why (`state`):
/// `not_checked` (one is not checked yet: just added, or moved to another
/// machine or way in) or `not_ready` (each is signed out, locked, missing
/// its program or a permission).
///
/// A hosted MCP server's sign-in is read from the hub's key store (`tokens`)
/// as the bridge that gives its tools reads it
/// ([`crate::mcp_proxy::remote_ready`]), never from its last check alone: one
/// whose sign-in is not kept is signed out here too, whatever its row says.
///
/// A use the thread is given that cannot run now, beside one signed in or
/// behind the connection's locked vault, is listed apart (`unavailable`,
/// left out where there is none), with what the owner puts right: `usable`
/// stays what runs. One it is not given, or could not reach from where it
/// runs, is in neither.
///
/// One whose own policies, or the thread's grants of it, do not read is told
/// of as one the thread may use nothing of (`usable` empty), said in the
/// hub's log. Any other error is the whole's: one of what the thread's use of
/// every integration is resolved from (its project's row, or its
/// compartment's) among them.
#[allow(clippy::too_many_arguments)]
pub fn described(store: &SqliteStore, entry: &Entry, thread: &ThreadId, runtime: Option<&EffectiveRuntime>, connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow], tokens: Option<&crate::remote_mcp::RemoteMcpTokenStore>, now: pill_proto::Millis) -> Result<Value, pill_record::StoreError> {
    let row = store.find::<Thread>(thread.as_str())?;
    // A thread that is not there uses nothing.
    let to = DescribedTo { store, row: row.as_ref(), runtime: runtime.filter(|_| row.is_some()), tokens, now };
    Ok(described_with_use(&to, &mut None, entry, connections, profiles)?.said)
}

/// Whom integrations are told of ([`described_with_use`]): a thread, by its
/// row, where it runs, and the hub's key store.
pub(super) struct DescribedTo<'a> {
    pub(super) store: &'a SqliteStore,
    pub(super) row: Option<&'a Thread>,
    pub(super) runtime: Option<&'a EffectiveRuntime>,
    pub(super) tokens: Option<&'a crate::remote_mcp::RemoteMcpTokenStore>,
    pub(super) now: pill_proto::Millis,
}

/// What a thread is told of one integration ([`described`]).
pub(super) struct Described {
    pub(super) said: Value,
    /// What it may use of it could not be read: `usable` is empty for that,
    /// never as it was given none.
    pub(super) unread: bool,
}

/// [`described`], of each of several to one thread: what its use of them all
/// is resolved from is read once into `uses`, with the first that is
/// connected, and outside what one integration's own rows are held apart by,
/// so an error there is never taken for one integration's.
pub(super) fn described_with_use<'a>(to: &DescribedTo<'a>, uses: &mut Option<ThreadUse<'a>>, entry: &Entry, connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow]) -> Result<Described, pill_record::StoreError> {
    let DescribedTo { store, row, runtime, tokens, now } = *to;
    let connection = connections.iter().find(|c| c.integration_id == entry.id);
    let on = connection.is_some_and(|c| c.enabled);
    let mut kept = profiles.iter().filter(|p| p.integration_id == entry.id).peekable();
    let none_kept = kept.peek().is_none();
    let ready = |p: Option<&IntegrationProfileRow>| !on || entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || crate::mcp_proxy::remote_ready(entry, p, tokens);
    let mut unchecked = false;
    let mut signed_in: Vec<&pill_proto::IntegrationProfileId> = Vec::new();
    let mut states = Vec::new();
    for p in kept {
        let state = if p.auth_state.usable() && !ready(Some(p)) { pill_proto::ProfileAuthState::Expired } else { p.auth_state };
        if state.usable() {
            signed_in.push(&p.id);
        }
        unchecked |= state == pill_proto::ProfileAuthState::Unchecked;
        states.push(state);
    }
    let connected = on && if none_kept { ready(None) } else { !signed_in.is_empty() };
    let remote_ok = reach_allowed(entry, connection);
    let (mut listed, mut not_running, mut unread) = (Vec::new(), Vec::new(), false);
    // A thread whose runtime is not known uses nothing: nothing more is read.
    if let (true, Some(row), Some(runtime)) = (connected, row, runtime) {
        let uses: &ThreadUse<'_> = match uses {
            Some(uses) => uses,
            None => uses.insert(ThreadUse::read(store, row)?),
        };
        let Granted { usable, mut unavailable } = match uses.granted(&entry.id, connection, profiles, Some(runtime), now) {
            Ok(given) => given,
            Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => {
                eprintln!("pill-hub: {} is listed to thread {} as none it may use, as what it may use of it could not be read: {err}", entry.name(), row.id);
                unread = true;
                Granted::default()
            }
            Err(err) => return Err(err),
        };
        // A hosted server's profile whose sign-in is not kept is signed out,
        // whatever its row says.
        let (used, lost): (Vec<Usable>, Vec<Usable>) = usable.into_iter().partition(|(p, _)| p.as_ref().is_none_or(|p| signed_in.contains(&&p.id)));
        unavailable.extend(lost.into_iter().map(|(p, access)| (p, access, IntegrationUnavailableReason::AuthNotOk { state: pill_proto::ProfileAuthState::Expired, reason: None })));
        let offered = entry.offered_tiers();
        for one in &unavailable {
            let Some(tier) = described_tier(entry, remote_ok, &offered, one.0.as_ref(), &one.1, Some(runtime)) else { continue };
            not_running.push(unavailable_json(store, one, tier));
        }
        for (p, tier) in described_tiers(entry, remote_ok, used, Some(runtime)) {
            listed.push(match p {
                Some(p) => json!({ "profile": p.slug, "name": p.name, "tier": tier.as_str() }),
                None => json!({ "profile": DEFAULT_PROFILE, "tier": tier.as_str() }),
            });
        }
    }
    let mut said = json!({
        "id": entry.id,
        "name": entry.name(),
        "summary": entry.summary(),
        "connected": connected,
        "usable": listed,
        "remote_ok": remote_ok,
    });
    if !not_running.is_empty() {
        said["unavailable"] = json!(not_running);
    }
    if on && !connected {
        said["state"] = json!(if unchecked { "not_checked" } else { "not_ready" });
        if !unchecked {
            said["blocked"] = json!(blocked_by(&states));
        }
    }
    Ok(Described { said, unread })
}

/// Where a thread's next turn runs, before it is placed: what the record
/// says of it now (`access_policy::runtime_of`), else what its target will
/// make of it. An opening is built before `hub.turn_started` marks the turn
/// placed, and the record clears that mark as each turn ends, so a thread
/// in a cloud sandbox, or one that inherits where it runs, is on no known
/// runtime then. Resolved so, its first opening and every later one say the
/// same of its integrations, and its cached prompt holds.
///
/// A thread its own target takes off the machine it lives on (Thread
/// Mobility) is read by that target, as `runner::context::runs_in_sandbox`
/// reads it. One on a machine that is gone, or whose running turn's
/// provider is, has none: it uses no integration. Which provider of several
/// is named changes nothing a thread may use (a scope holds `sandboxes`,
/// never one provider), so a failover to the next says the same.
///
/// A sandbox its row still names for the work its last turn left running
/// there (`Thread::holds_work`) says where that work runs, never where the
/// next turn will: until that one is placed (`Thread::turn_unsaid`) its
/// target decides, as `runs_in_sandbox` has it. Nor does the Isolated VM its
/// last turn was in ([`pill_record::left_in_vm`]), or that of a thread it
/// helps: the hub places the next itself, as `file_write::opens_in_vm` reads it.
///
/// A target is read as `targets::place_classified` places it: a sandbox
/// only of a provider whose reach covers the work, and one that runs jobs
/// alone only where the target names it, never for `sandbox:auto` or a list.
/// With no target, only a place that names its machine says where it runs:
/// the runner puts any other on whichever machine is least busy, so it is on
/// none until then, and is told what it may run there once placed. Never a
/// contact's conversation, which uses no integration.
///
/// For what a thread is told and listed, and what its subscriptions wait on
/// between turns ([`subscriptions::listens_from`]). What runs a tool
/// ([`exec`]) holds the call to `runtime_of` itself.
pub fn effective_runtime_for_opening(store: &SqliteStore, row: &Thread) -> Result<Option<EffectiveRuntime>, pill_record::StoreError> {
    use pill_proto::targets::{leaves_node, provider_covers, thread_candidates_for, ExecTarget};
    if row.contact_conversation() {
        return Ok(None);
    }
    let known = |runtime: EffectiveRuntime| crate::access_policy::known_runtime(store, &runtime);
    let left_there = row.turn_in_sandbox && (row.turn_unsaid || (row.holds_work && row.state != pill_proto::ThreadState::Running));
    let placed_yet = crate::file_write::placed_yet(row);
    let left_in_vm = !placed_yet && (row.turn_in_vm || pill_record::left_in_vm(row));
    let next = (left_there || left_in_vm).then(|| {
        let mut next = row.clone();
        if left_there {
            (next.turn_in_sandbox, next.turn_sandbox_provider) = (false, None);
        }
        if left_in_vm {
            (next.turn_in_vm, next.turn_placed_in_vm, next.turn_vm_host, next.turn_vm_marked) = (false, None, None, false);
        }
        next
    });
    let row = next.as_ref().unwrap_or(row);
    let moving = match (&row.target, &row.node) {
        (Some(target), Some(on)) => leaves_node(target, on, store.find::<pill_proto::Node>(on.as_str())?.and_then(|node| node.sandbox).as_ref()),
        _ => false,
    };
    if !moving {
        let now = if placed_yet { crate::access_policy::runtime_of(store, row)? } else { crate::access_policy::runtime_of_its_own(store, row)? };
        let placed = row.node.is_some() || (row.turn_in_sandbox && row.turn_sandbox_provider.is_some());
        if now.is_some() || placed {
            return Ok(now);
        }
    }
    let Some(workspace) = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)? else { return Ok(None) };
    let project = match &row.project {
        Some(project) => store.find::<pill_proto::Project>(project.as_str())?,
        None => None,
    };
    let target = crate::targets::effective_of(store, row, project.as_ref().and_then(|p| p.target.as_ref()), workspace.default_target.as_ref())?;
    match target {
        Some(ExecTarget::Vm { node }) => known(EffectiveRuntime::Vm { host_node: node }),
        Some(ExecTarget::Node { node }) => known(EffectiveRuntime::Node { node }),
        // The first that runs threads and covers the work; else, for one
        // named alone, a provider that runs jobs alone, whose pool's node
        // (that provider's sandbox too) the turn is put on. No pool sandbox
        // has a place of its own, so none reaches sealed work.
        Some(target) => {
            let (providers, reaching) = (&workspace.sandbox_providers, crate::reach::reaching(store, row)?);
            let pool = |p: &&pill_proto::SandboxProvider| matches!(&target, ExecTarget::Sandbox { provider } if provider == &p.id) && !p.supports_threads() && !reaching.sealed() && provider_covers(Some(&reaching), p);
            let first = thread_candidates_for(&target, providers, false, Some(&reaching)).into_iter().next().or_else(|| providers.iter().find(pool));
            first.map_or(Ok(None), |provider| known(EffectiveRuntime::Sandbox { provider: provider.id.clone() }))
        }
        None => {
            let place = match &row.place {
                Some(place) => store.find::<pill_proto::Place>(place.as_str())?.and_then(|place| place.node),
                None => None,
            };
            place.map_or(Ok(None), |node| known(EffectiveRuntime::Node { node }))
        }
    }
}

/// A command-line integration a thread may run now through [`EXEC_TOOL`],
/// for its opening ([`usable_clis`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsableCli {
    /// The catalog's id, as `integration_exec` takes it.
    pub id: String,
    pub name: String,
    /// The program a person would type (`gh`).
    pub program: String,
    pub summary: String,
    /// The profiles it may use, by slug, each with the level it uses it at;
    /// [`DEFAULT_PROFILE`] alone for one kept with none.
    pub profiles: Vec<(String, CapabilityTier)>,
}

/// The command-line integrations (built-ins and the owner's approved
/// plugins, `catalog`) a thread may run where its turn runs
/// ([`effective_runtime_for_opening`]), exactly those `integration_catalog`
/// calls usable by it ([`described`]): never one this hub holds back
/// ([`ToldOf::withholds`], though connected before), an MCP server
/// (its tools are the thread's already), one off or with no profile signed
/// in, one its work or runtime is not let use, nor a profile it is not
/// given. By name, then id, each one's profiles by slug: nothing said of
/// them moves with a check that finds them as they were. What the clock
/// alone ends goes as it ends: an Allow once past its day, a vault past the
/// time it was opened until.
pub fn usable_clis(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis) -> Result<Vec<UsableCli>, pill_record::StoreError> {
    Ok(opening_integrations(store, row, catalog, now, true, false)?.clis)
}

/// Whether a thread may run any command-line integration ([`usable_clis`]),
/// read no further than the first.
pub fn has_usable_cli(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis) -> Result<bool, pill_record::StoreError> {
    Ok(!usable_up_to(store, row, catalog, now, 1, is_cli, |_, _| Some(()))?.is_empty())
}

/// Whether a thread may use, where its turn runs, any integration with an
/// event it could subscribe to (`integration_subscribe`): one of either kind,
/// a hosted or local MCP server too, whose manifest declares a trigger this
/// hub runs, at the level it is given (`trigger_level_allows`: WhatsApp's
/// needs Standard), and that lets its events be kept. What it is given is read
/// as [`usable_clis`] reads it. A hosted server's sign-in is read by its last
/// check alone: the call itself is held to the key store's.
pub fn has_usable_events(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis) -> Result<bool, pill_record::StoreError> {
    Ok(opening_integrations(store, row, catalog, now, false, true)?.has_events)
}

/// What a thread's opening says of the integrations it may use
/// ([`opening_integrations`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpeningIntegrations {
    /// [`usable_clis`]; none where they were not asked for.
    pub clis: Vec<UsableCli>,
    /// [`has_usable_events`]; false where it was not asked.
    pub has_events: bool,
}

/// [`usable_clis`] (`want_clis`) and [`has_usable_events`] (`want_events`) in
/// one read of the record: what an opening says of both. Neither asked for,
/// nothing is read; events alone, no further than the first.
pub fn opening_integrations(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis, want_clis: bool, want_events: bool) -> Result<OpeningIntegrations, pill_record::StoreError> {
    if !want_clis && !want_events {
        return Ok(OpeningIntegrations::default());
    }
    let polls = catalog.polls_tools();
    let wanted = |entry: &Entry| (want_clis && is_cli(entry)) || (want_events && tells_events(entry, polls));
    let most = if want_clis { usize::MAX } else { 1 };
    let found = usable_up_to(store, row, catalog, now, most, wanted, |entry, given| {
        let events = want_events && tells_events(entry, polls) && may_subscribe(entry, polls, &given);
        let cli = (want_clis && is_cli(entry)).then(|| usable_cli(entry, given));
        (events || cli.is_some()).then_some((cli, events))
    })?;
    let has_events = found.iter().any(|(_, events)| *events);
    let mut clis: Vec<UsableCli> = found.into_iter().filter_map(|(cli, _)| cli).collect();
    clis.sort_by_cached_key(|cli| (cli.name.to_lowercase(), cli.id.clone()));
    Ok(OpeningIntegrations { clis, has_events })
}

fn is_cli(entry: &Entry) -> bool {
    entry.manifest.runtime.mode == RuntimeMode::Cli
}

/// Whether an integration lets its events be kept and declares a trigger this
/// hub runs (`polls`: [`ToldOf::polls_tools`]).
fn tells_events(entry: &Entry, polls: bool) -> bool {
    subscriptions::keeps_no_events(entry).is_none() && subscriptions::offered_triggers(entry, polls).next().is_some()
}

/// Whether any of those triggers may be subscribed to at a level `given`.
fn may_subscribe(entry: &Entry, polls: bool, given: &[(Option<IntegrationProfileRow>, CapabilityTier)]) -> bool {
    subscriptions::offered_triggers(entry, polls).any(|spec| given.iter().any(|(profile, tier)| subscribable_at(entry, spec, profile.as_ref(), *tier)))
}

/// A command-line integration as [`usable_clis`] says it, its profiles by slug.
fn usable_cli(entry: &Entry, mut given: Vec<(Option<IntegrationProfileRow>, CapabilityTier)>) -> UsableCli {
    given.sort_by(|(a, _), (b, _)| a.as_ref().map(|p| (&p.slug, &p.id)).cmp(&b.as_ref().map(|p| (&p.slug, &p.id))));
    let program = [entry.manifest.binary_name.as_deref(), entry.manifest.runtime.command.as_deref()].into_iter().flatten().map(str::trim).find(|p| !p.is_empty()).unwrap_or(&entry.id);
    UsableCli {
        id: entry.id.clone(),
        name: entry.name().to_owned(),
        program: program.to_owned(),
        summary: entry.summary().to_owned(),
        profiles: given.into_iter().map(|(p, tier)| (p.map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug), tier)).collect(),
    }
}

/// The first `most` integrations `wanted` picks that a thread may use where
/// its turn runs, each as `said` puts it with the profiles it is given and the
/// level of each, or left out where that says none. A workspace with none on
/// reads its connections alone, and one with none signed in its profiles
/// besides: never where the thread runs, nor what it is given.
///
/// Each is read alone, its connection and profiles as what it is given of it
/// ([`ThreadUse::usable`]): one whose own rows, or the thread's grants of it,
/// do not read is left out, said in the hub's log, and keeps no other from
/// being. Any other error is the whole's.
pub(super) fn usable_up_to<T>(
    store: &SqliteStore,
    row: &Thread,
    catalog: &dyn ToldOf,
    now: pill_proto::Millis,
    most: usize,
    wanted: impl Fn(&Entry) -> bool,
    said: impl Fn(&Entry, Vec<(Option<IntegrationProfileRow>, CapabilityTier)>) -> Option<T>,
) -> Result<Vec<T>, pill_record::StoreError> {
    if most == 0 || row.contact_conversation() {
        return Ok(Vec::new());
    }
    // Where the thread runs and its work's reach, read once, with the first
    // that is on and signed in.
    let mut at: Option<(EffectiveRuntime, ThreadUse<'_>)> = None;
    let mut found = Vec::new();
    for entry in catalog.catalog().iter().filter(|entry| !catalog.withholds(&entry.id) && wanted(entry)) {
        let (connection, profiles) = match signed_in_rows_of(store, &entry.id) {
            Ok(Some(rows)) => rows,
            Ok(None) => continue,
            Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => {
                eprintln!("pill-hub: thread {} is not told of {}, as what the record holds of it could not be read: {err}", row.id, entry.name());
                continue;
            }
            Err(err) => return Err(err),
        };
        let (runtime, uses): &(EffectiveRuntime, ThreadUse<'_>) = match &mut at {
            Some(at) => at,
            None => {
                let Some(runtime) = effective_runtime_for_opening(store, row)? else { return Ok(Vec::new()) };
                at.insert((runtime, ThreadUse::read(store, row)?))
            }
        };
        let used = match uses.usable(&entry.id, Some(&connection), &profiles, Some(runtime), now) {
            Ok(used) => used,
            Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => {
                eprintln!("pill-hub: thread {} is not told of {}, as what it may use of it could not be read: {err}", row.id, entry.name());
                continue;
            }
            Err(err) => return Err(err),
        };
        let given = described_tiers(entry, reach_allowed(entry, Some(&connection)), used, Some(runtime));
        if !given.is_empty() {
            found.extend(said(entry, given));
            if found.len() >= most {
                break;
            }
        }
    }
    Ok(found)
}

/// The connection of `integration` and its profiles, where it can be used by
/// someone ([`is_connected`]): its profiles are read only where it is on, and
/// no other integration's row is.
fn signed_in_rows_of(store: &SqliteStore, integration: &str) -> Result<Option<(IntegrationConnectionRow, Vec<IntegrationProfileRow>)>, pill_record::StoreError> {
    let Some(connection) = store.integration_connection_of(integration)?.filter(|c| c.enabled) else { return Ok(None) };
    let profiles = store.integration_profiles_of(integration)?;
    Ok(is_connected(integration, Some(&connection), &profiles).then_some((connection, profiles)))
}

/// An integration's connection, if it has one, and its profiles.
type OwnRows = (Option<IntegrationConnectionRow>, Vec<IntegrationProfileRow>);

/// The connection of `integration`, if it has one, and its profiles, on or
/// not: no other integration's row is read. One with no connection has no
/// profile either (a disconnect removes them, and one is added only to a
/// connection), so none is looked for.
pub(super) fn rows_of(store: &SqliteStore, integration: &str) -> Result<OwnRows, pill_record::StoreError> {
    let Some(connection) = store.integration_connection_of(integration)? else { return Ok((None, Vec::new())) };
    Ok((Some(connection), store.integration_profiles_of(integration)?))
}

/// [`rows_of`] one of those a thread is listed: none where its own do not
/// read, which leaves it out of the list, said in the hub's log, and keeps no
/// other from being on it. Any other error is the whole's.
pub(super) fn listed_rows_of(store: &SqliteStore, entry: &Entry, thread: &ThreadId) -> Result<Option<OwnRows>, pill_record::StoreError> {
    match rows_of(store, &entry.id) {
        Ok(rows) => Ok(Some(rows)),
        Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => {
            eprintln!("pill-hub: {} is not listed to thread {thread}, as what the record holds of it could not be read: {err}", entry.name());
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

/// Whether every way in to an integration is finished with a code its page
/// shows (`AuthWay::pastes_code`: Google Cloud, Firebase), so a hub that does
/// not offer that sign-in ([`CODE_SIGN_IN`]) gives its owner no way to
/// connect it.
pub(super) fn signs_in_by_code_alone(entry: &Entry) -> bool {
    let ways = entry.manifest.auth.ways();
    !ways.is_empty() && ways.iter().all(|way| way.pastes_code())
}

/// Whether an agent is told of an integration: not of one its owner cannot
/// connect here (`code_sign_in`: this hub offers [`CODE_SIGN_IN`]), unless he
/// has connected it already.
pub(super) fn told_of(entry: &Entry, code_sign_in: bool, connected: &BTreeSet<String>) -> bool {
    code_sign_in || connected.contains(&entry.id) || !signs_in_by_code_alone(entry)
}

/// Those of `known` the owner has a connection to, by id, of the ones told of
/// only once connected: held back ([`is_withheld_built_in`]), or signed in to
/// with a code alone where this hub offers no such sign-in ([`told_of`]). No
/// other is looked up, and nothing is read where there is none. One whose
/// connection does not read is taken for one not connected, said in the hub's
/// log, and keeps no other from being told. Any other error is the whole's.
pub(super) async fn connected_ids(way: &WayIn, known: &crate::custom_plugins::Known, code_sign_in: bool) -> Result<BTreeSet<String>, String> {
    let asked: Vec<(String, String)> = known
        .iter()
        .filter(|e| is_withheld_built_in(&e.id, |feature| way.offers_feature(feature)) || (!code_sign_in && signs_in_by_code_alone(e)))
        .map(|e| (e.id.clone(), e.name().to_owned()))
        .collect();
    if asked.is_empty() {
        return Ok(BTreeSet::new());
    }
    way.record
        .read(move |store| {
            let mut connected = BTreeSet::new();
            for (id, name) in asked {
                match store.integration_connection_of(&id) {
                    Ok(Some(_)) => {
                        connected.insert(id);
                    }
                    Ok(None) => {}
                    Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => {
                        eprintln!("pill-hub: {name} is taken for not connected, as its connection could not be read: {err}");
                    }
                    Err(err) => return Err(err),
                }
            }
            Ok(connected)
        })
        .await
        .map_err(|err| err.to_string())
}

/// `integration_catalog`.
pub(super) async fn list(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let query = text_arg(args, "query").map(str::to_lowercase);
    let usable_only = args.get("usable_only").and_then(Value::as_bool).unwrap_or(false);
    // The built-ins and the owner's approved plugins: one in test is never
    // listed. One held back ([`is_withheld_built_in`]) is never offered:
    // listed only where it was connected before and is on still.
    let known = way.custom_plugins.for_agents();
    let all = &*known;
    let code_sign_in = way.offers_feature(CODE_SIGN_IN);
    let connected = connected_ids(way, &known, code_sign_in).await?;
    let withheld = |id: &str| is_withheld_built_in(id, |feature| way.offers_feature(feature));
    let entries: Vec<Entry> = all.iter().filter(|e| !withheld(&e.id) || connected.contains(&e.id)).filter(|e| told_of(e, code_sign_in, &connected)).filter(|e| query.as_deref().is_none_or(|q| asked_for(all, e, q))).cloned().collect();
    let mut listed = described_for(way, thread, entries, usable_only).await?;
    // One held back and turned off is as one not connected.
    listed.retain(|one| catalog_rank(one) < 2 || !one["id"].as_str().is_some_and(withheld));
    let total = listed.len();
    // A few looked up by name are about to be used: how to use them well is
    // said too. A broad listing stays compact, but always says which are
    // run through the render tools.
    let narrow = query.is_some() && total <= CATALOG_NARROW_MOST;
    let renders = way.offers_feature(media_render::FEATURE);
    let leases = way.offers_feature(vault_lease::FEATURE);
    let subscribes = way.offers_feature(subscriptions::FEATURE);
    let polls_tools = way.offers_feature(pill_proto::wire::INTEGRATION_MCP_TRIGGERS_FEATURE);
    for one in &mut listed {
        let Some(entry) = one["id"].as_str().and_then(|id| known.get(id)) else { continue };
        // The one the query names is what was asked for, however many others
        // its words match: its triggers are said in full.
        let in_full = narrow || query.as_deref().is_some_and(|q| is_named(one, q));
        let Some(fields) = one.as_object_mut() else { continue };
        if let Some(triggers) = subscriptions::catalog_triggers(entry, in_full, polls_tools).filter(|_| subscribes) {
            fields.insert("triggers".into(), triggers);
        }
        if narrow {
            fields.extend(usage_hints(entry, renders));
        }
        if !leases {
            vault_lease::leave_out_unlock(fields);
        }
        if let Some(marker) = media_render::catalog_marker(&entry.id).filter(|_| renders) {
            fields.insert("media_render".into(), marker);
        }
    }
    let listed = prioritize_catalog(listed, query.as_deref());
    let whole = json!({ "integrations": listed, "total": total });
    if listed.len() == total && json_bytes(&whole) <= AGENT_READ_BYTE_CAP {
        return Ok(whole);
    }
    // Past what a harness keeps inline: the index, and with a query as many
    // of its matches in full as fit.
    let note = if query.is_some() {
        "Cut short: a row without `recommend_when` is its index line. Pass its id as `query` for all of it, or narrower words."
    } else {
        "The index alone, cut short: pass `query` (an id or a few words) for what one does and any not listed here, or `usable_only: true`."
    };
    let named = query.as_deref().is_some_and(|q| listed.first().is_some_and(|one| is_named(one, q)));
    let rows = listed.into_iter().map(|one| FitRow { brief: index_row(&one, &["id", "name", "connected", "usable", "unavailable", ACCESS_UNREADABLE, "state", "media_render"]), full: query.is_some().then_some(one) }).collect();
    Ok(fit_rows(rows, named, |shown| listing(shown, total, note)))
}

/// The plain listing's answer of the rows `shown` of `total`: `truncated`,
/// with `note` on how to read on, only where something was left out (a row,
/// or all but its line of the index). One that matched alone and is over the
/// cap by itself goes out whole, so nothing is said to be cut.
pub(super) fn listing(shown: &[Value], total: usize, note: &str) -> Value {
    let mut said = json!({ "integrations": shown, "total": total });
    // [`catalog_note`] says when to reach for each one given in full.
    if shown.len() < total || shown.iter().any(|one| one.get("recommend_when").is_none()) {
        said["truncated"] = json!(true);
        said["note"] = json!(note);
    }
    said
}

/// Said, true, of a catalog row whose access could not be read
/// ([`Described::unread`]): its `usable` is empty for that, never as the
/// thread was given none. Left out of every other.
pub(super) const ACCESS_UNREADABLE: &str = "access_unreadable";

/// Whether the thread a catalog row was described for may use it now: what
/// `usable_only` keeps.
pub(super) fn usable_now(one: &Value) -> bool {
    one["usable"].as_array().is_some_and(|usable| !usable.is_empty())
}

/// What `thread` is told of each of `entries` ([`described`], with its
/// [`catalog_note`]), in their order; with `usable_only`, only of those it
/// may use now. One whose own connection or profiles do not read is left out
/// ([`listed_rows_of`]); one whose access does not is marked
/// [`ACCESS_UNREADABLE`].
pub(super) async fn described_for(way: &WayIn, thread: &ThreadId, entries: Vec<Entry>, usable_only: bool) -> Result<Vec<Value>, String> {
    let (id, now) = (thread.clone(), way.clock.now());
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone());
    way.record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            let runtime = crate::access_policy::runtime_of(store, &row)?;
            let to = DescribedTo { store, row: Some(&row), runtime: runtime.as_ref(), tokens: Some(&tokens), now };
            let (mut uses, mut out) = (None, Vec::new());
            for entry in &entries {
                let Some((connection, profiles)) = listed_rows_of(store, entry, &id)? else { continue };
                let Described { said: mut one, unread } = described_with_use(&to, &mut uses, entry, connection.as_slice(), &profiles)?;
                if unread {
                    one[ACCESS_UNREADABLE] = json!(true);
                }
                if !usable_only || usable_now(&one) {
                    if let Some(fields) = one.as_object_mut() {
                        fields.extend(catalog_note(entry));
                    }
                    out.push(one);
                }
            }
            Ok(Some(out))
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("there is no thread {thread}"))
}

/// Whether a query is the name of the integration `one` tells of: its id,
/// name or display name, word for word (`run cloud`, `run-cloud`). Such a
/// one is what was asked for, whatever else its words match.
pub(super) fn is_named(one: &Value, query: &str) -> bool {
    let asked: Vec<String> = raw_words(query).collect();
    !asked.is_empty() && ["id", "name", "display_name"].iter().filter_map(|key| one[*key].as_str()).any(|name| raw_words(name).eq(asked.iter().cloned()))
}

/// Whether a thread's catalog query finds `entry`: its words match
/// ([`matches_query`]), or it is named whole ([`is_named`]), so its id finds
/// it even where a word of that is one no query is matched on
/// (`scancode-toolkit`, [`PROGRAM_WORDS`]).
pub(super) fn asked_for(catalog: &Catalog, entry: &Entry, query: &str) -> bool {
    catalog.words(&entry.id).is_some_and(|words| matches_query(words, query)) || is_named(&json!({ "id": entry.id, "name": entry.name(), "display_name": entry.manifest.display_name }), query)
}

/// A catalog row's line in an index: those of `keys` it has.
pub(super) fn index_row(one: &Value, keys: &[&str]) -> Value {
    Value::Object(keys.iter().filter_map(|key| one.get(*key).map(|value| ((*key).to_owned(), value.clone()))).collect())
}

/// One row of a catalog answer held to [`AGENT_READ_BYTE_CAP`]
/// ([`fit_rows`]): its line of the index, and all of it where the answer may
/// give that.
pub(super) struct FitRow {
    pub(super) brief: Value,
    pub(super) full: Option<Value>,
}

/// What the index beside a row that is over the cap by itself may take: that
/// answer is past the cap whatever is left out, so what else matched is
/// still said, in short.
pub(super) const INDEX_BESIDE_OVER_CAP: usize = 1_024;

/// `answer` of as much of `rows` as [`AGENT_READ_BYTE_CAP`] holds, measured
/// as it is sent. `answer` is given the rows shown, in order.
///
/// Where rows have a `full`, one always goes out whole, never cut inside,
/// even past the cap: the first when `lead` (the one asked for by name),
/// else the first that fits, else the first; it is put first. The rest go
/// in the index while they fit, and then each in full that still fits. At
/// least one row is always kept.
pub(super) fn fit_rows(mut rows: Vec<FitRow>, lead: bool, answer: impl Fn(&[Value]) -> Value) -> Value {
    if rows.is_empty() {
        return answer(&[]);
    }
    let size = |shown: &[Value]| json_bytes(&answer(shown));
    // All of them, where that fits: measured first, as only a cut answer
    // says how to read on.
    let whole: Vec<Value> = rows.iter().map(|row| row.full.as_ref().unwrap_or(&row.brief).clone()).collect();
    if size(&whole) <= AGENT_READ_BYTE_CAP {
        return answer(&whole);
    }
    if !lead {
        if let Some(at) = rows.iter().position(|row| row.full.as_ref().is_some_and(|full| size(std::slice::from_ref(full)) <= AGENT_READ_BYTE_CAP)) {
            let first = rows.remove(at);
            rows.insert(0, first);
        }
    }
    let mut shown = vec![rows[0].full.clone().unwrap_or_else(|| rows[0].brief.clone())];
    let alone = size(&shown);
    let most = if alone > AGENT_READ_BYTE_CAP { alone + INDEX_BESIDE_OVER_CAP } else { AGENT_READ_BYTE_CAP };
    let indexed: Vec<Value> = shown.iter().cloned().chain(rows[1..].iter().map(|row| row.brief.clone())).collect();
    if size(&indexed) <= most {
        shown = indexed;
    } else {
        for row in &rows[1..] {
            shown.push(row.brief.clone());
            if size(&shown) > most {
                shown.pop();
                break;
            }
        }
    }
    if alone <= AGENT_READ_BYTE_CAP {
        for at in 1..shown.len() {
            let Some(full) = rows[at].full.clone() else { continue };
            let brief = std::mem::replace(&mut shown[at], full);
            if size(&shown) > AGENT_READ_BYTE_CAP {
                shown[at] = brief;
            }
        }
    }
    answer(&shown)
}

/// Where a catalog entry ([`described`]) ranks: 0, usable by this thread; 1,
/// connected and on but not usable from here (its owner turned off other
/// machines, or the place was given none of it), or on with none of its
/// profiles signed in yet (`state`), still listed so the agent may ask for
/// it (`integration_request_access`) or say what it waits for; 2, neither.
pub(super) fn catalog_rank(one: &Value) -> u8 {
    if one["usable"].as_array().is_some_and(|u| !u.is_empty()) {
        0
    } else if one["connected"].as_bool().unwrap_or(false) || one.get("state").is_some() {
        1
    } else {
        2
    }
}

/// The first [`CATALOG_MOST`] of `listed`: the one `query` names
/// ([`is_named`]), then by [`catalog_rank`] what a thread may use, what is
/// connected and the rest, each in the order given (the catalog's, by id),
/// so a connected integration is never cut behind unconnected ones that
/// sort before it.
pub(super) fn prioritize_catalog(mut listed: Vec<Value>, query: Option<&str>) -> Vec<Value> {
    // Stable: the order within each rank holds.
    listed.sort_by_key(|one| (!query.is_some_and(|q| is_named(one, q)), catalog_rank(one)));
    listed.truncate(CATALOG_MOST);
    listed
}

/// The machines that keep an integration, or one of its profiles: the
/// profile's, else the connection's; for the whole integration, the
/// connection's and every profile's.
pub fn hosts_of(connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow], integration: &str, profile: Option<&IntegrationProfileRow>) -> Vec<NodeId> {
    let connection = connections.iter().find(|c| c.integration_id == integration);
    let mut hosts: Vec<NodeId> = match profile {
        Some(p) => pair_node(connection, Some(p)).into_iter().collect(),
        None => connection
            .and_then(|c| c.default_node_id.clone())
            .into_iter()
            .chain(profiles.iter().filter(|p| p.integration_id == integration).filter_map(|p| p.node_id.clone()))
            .collect(),
    };
    hosts.sort();
    hosts.dedup();
    hosts
}

/// Whether a thread at `runtime` could ever use an integration kept on
/// `hosts` that its owner turned off for other machines: only on one of them
/// (or, with none chosen yet, on a machine at all). A hosted MCP server
/// (`remote_mcp`) is the hub's to call, never a machine's: from anywhere.
/// `Err` names where it runs.
pub fn reachable_from(entry: &Entry, proxy_allowed: bool, hosts: &[NodeId], names: &[String], runtime: Option<&EffectiveRuntime>) -> Result<(), String> {
    if proxy_allowed || entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        return Ok(());
    }
    let on = match runtime {
        Some(EffectiveRuntime::Node { node }) => Some(node),
        _ => None,
    };
    let fits = match on {
        Some(node) => hosts.is_empty() || hosts.contains(node),
        None => false,
    };
    if fits {
        return Ok(());
    }
    let place = if names.is_empty() { "a machine of the owner's".to_owned() } else { names.join(" or ") };
    Err(format!(
        "{} runs only on {place}, the machine that keeps it: its owner turned off Other machines and sandboxes, so no grant lets this thread use it",
        entry.name()
    ))
}

/// A thread elsewhere that may use an integration whose owner turned off
/// Other machines and sandboxes (`#26009`): the owner is asked, once, to
/// turn it back on (`integration.update`, `proxy_allowed: true`, as the
/// thread's setting: the owner's yes applies it as theirs). An ask still
/// open for the same thread and connection is said again, never raised
/// twice. What the thread is told: asked, the ask, and to call again once
/// it is answered.
async fn ask_to_reach(way: &WayIn, thread: &ThreadId, entry: &Entry, connection: &pill_proto::IntegrationConnectionId) -> Result<Value, String> {
    // One at a time per thread and connection: two calls at once never
    // raise two asks for the same thing (Review 1 P2-3).
    let lock = reach_lock(thread, connection);
    let _held = lock.lock().await;
    let (by, conn) = (thread.clone(), connection.clone());
    let (open, refused) = way
        .record
        .read(move |store| {
            let asks = store.all::<pill_proto::Ask>()?;
            let since = proxy_changed_at(store, &conn)?;
            Ok((open_reach_ask(&asks, &by, &conn), refused_reach(&asks, &by, &conn, since)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let ask = match (open, refused) {
        (Some(ask), _) => ask,
        // Its owner said no to this thread since the switch last moved:
        // told so, never asked again until it moves.
        (None, true) => {
            return Ok(json!({
                "asked": false,
                "refused": true,
                "integration": entry.id,
                "proxy_allowed": false,
                "why": format!("{} runs only on the machine that keeps it: its owner said no to other machines and sandboxes. Use it from that machine, or work without it", entry.name()),
            }));
        }
        (None, false) => {
            let command = Command::IntegrationUpdate(pill_proto::IntegrationUpdate { label: Some(display_name(entry)), connection: connection.clone(), default_node: None, way: None, vault: None, enabled: None, proxy_allowed: Some(true), clear: Vec::new(), reset_unchecked: Vec::new() });
            let id = way.command_id("integration-reach", &format!("{thread}:{connection}"));
            let applied = way.record.apply(pill_proto::Envelope::new(id, Actor::Thread { thread: thread.clone() }, command)).await.map_err(|err| err.to_string())?;
            match applied.output {
                pill_proto::Output::Raised { ask } => ask.id,
                // So already, or applied outright: it may be reached now.
                _ => return Ok(json!({ "asked": false, "integration": entry.id, "proxy_allowed": true, "why": format!("{} may be used from other machines and sandboxes again: call it again", entry.name()) })),
            }
        }
    };
    Ok(json!({
        "asked": true,
        "ask": ask,
        "integration": entry.id,
        "proxy_allowed": false,
        "why": format!("{} runs only on the machine that keeps it: its owner turned off Other machines and sandboxes, and is asked to turn it back on. Wait for the answer, then call again", entry.name()),
    }))
}

/// The locks [`ask_to_reach`] holds, by thread and connection, kept only
/// while one is held.
type ReachLocks = std::collections::HashMap<(ThreadId, pill_proto::IntegrationConnectionId), std::sync::Weak<tokio::sync::Mutex<()>>>;

/// The lock [`ask_to_reach`] holds for one thread and connection.
fn reach_lock(thread: &ThreadId, connection: &pill_proto::IntegrationConnectionId) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<std::sync::Mutex<ReachLocks>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    locks.retain(|_, held| held.strong_count() > 0);
    let key = (thread.clone(), connection.clone());
    if let Some(lock) = locks.get(&key).and_then(std::sync::Weak::upgrade) {
        return lock;
    }
    let lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(key, std::sync::Arc::downgrade(&lock));
    lock
}

/// When `connection`'s "Other machines and sandboxes" switch last moved
/// (Review 2 m-1): its newest `IntegrationUpdated` that changed
/// `proxy_allowed`, so a write to its machine, route or vault never lapses
/// an owner's no. History compacted away falls back to its last write at
/// all: a no then lapses sooner, never sticks past a move.
pub fn proxy_changed_at(store: &SqliteStore, connection: &pill_proto::IntegrationConnectionId) -> Result<pill_proto::Millis, pill_record::StoreError> {
    use pill_record::RecordStore;
    let Some(row) = store.find::<IntegrationConnectionRow>(connection.as_str())? else { return Ok(0) };
    let at = store
        .events_of(&pill_proto::RowRef::new(pill_proto::RowKind::IntegrationConnection, connection.to_string()), pill_proto::EventKind::IntegrationUpdated)?
        .into_iter()
        .rev()
        .find(|event| event.detail["changed"].as_array().is_some_and(|changed| changed.iter().any(|field| field == "proxy_allowed")))
        .map_or(row.updated_at, |event| event.at);
    Ok(at)
}

/// Whether the owner said no to `thread`'s ask to turn Other machines and
/// sandboxes back on for `connection`, at or after `since` (the
/// connection's last change): a no stands until the switch moves again.
pub fn refused_reach(asks: &[pill_proto::Ask], thread: &ThreadId, connection: &pill_proto::IntegrationConnectionId, since: pill_proto::Millis) -> bool {
    asks.iter().filter(|ask| ask.thread.as_ref() == Some(thread)).any(|ask| {
        ask.parts.iter().any(|part| {
            part.answer.as_ref().is_some_and(|given| matches!(given.value, pill_proto::AnswerValue::No) && given.at >= since)
                && matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. }
                    if matches!(command.as_ref(), Command::IntegrationUpdate(u) if &u.connection == connection && u.proxy_allowed == Some(true)))
        })
    })
}

/// The open ask `thread` raised to turn Other machines and sandboxes back
/// on for `connection` ([`ask_to_reach`]), if there is one.
pub fn open_reach_ask(asks: &[pill_proto::Ask], thread: &ThreadId, connection: &pill_proto::IntegrationConnectionId) -> Option<pill_proto::AskId> {
    asks.iter()
        .find(|ask| {
            matches!(ask.state, pill_proto::AskState::Open)
                && ask.thread.as_ref() == Some(thread)
                && ask.parts.iter().any(|part| {
                    part.answer.is_none()
                        && matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. }
                            if matches!(command.as_ref(), Command::IntegrationUpdate(u) if &u.connection == connection && u.proxy_allowed == Some(true)))
                })
        })
        .map(|ask| ask.id.clone())
}

/// The command id `hub.integration_migrate_proxy_default` is always sent
/// under. The record keeps a mark of its own
/// (`Workspace::integrations_proxy_default_migrated`), so it is done once
/// even after the command log forgets this id.
pub const MIGRATE_PROXY_DEFAULT_ID: &str = "migrate-integrations-proxy-default-v1";

/// The key the owner's one notice of the change is posted under: told once.
pub const PROXY_DEFAULT_NOTICE_KEY: &str = "integrations-proxy-default-v1";

/// What a person calls an integration: its display name, else its name.
pub(super) fn display_name(entry: &Entry) -> String {
    entry.raw.get("display_name").as_ref().and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or_else(|| entry.name()).to_owned()
}

/// The connections the move to on-by-default (`#26009`) opens to other
/// machines and sandboxes, sorted by name: each enabled, its owner having
/// said nothing (`proxy_allowed` none), and unreachable from elsewhere
/// before, as the old rule read it: a hosted server never (the hub called
/// it from anywhere already), a CLI or a confined `stdio_mcp` server unless
/// its manifest opted in with `"proxy_allowed": true`, and an unconfined
/// one (Dia, Flighty) always. One its owner turned off stays off, and one
/// the catalog does not know is left out.
pub fn proxy_default_turned_on(catalog: &Catalog, connections: &[IntegrationConnectionRow]) -> Vec<(String, pill_proto::IntegrationConnectionId)> {
    let opted_in = |entry: &Entry| entry.raw.get("runtime").as_ref().and_then(|runtime| runtime.get("proxy_allowed")).and_then(Value::as_bool) == Some(true);
    let was_reachable = |entry: &Entry| match entry.manifest.runtime.mode {
        RuntimeMode::RemoteMcp => true,
        RuntimeMode::StdioMcp if entry.machine_local() || !mcp_confined(entry) => false,
        RuntimeMode::StdioMcp | RuntimeMode::Cli => opted_in(entry),
    };
    let mut turned: Vec<(String, pill_proto::IntegrationConnectionId)> = connections
        .iter()
        .filter(|c| c.enabled && c.proxy_allowed.is_none())
        .filter_map(|c| catalog.get(&c.integration_id.to_lowercase()).filter(|entry| !was_reachable(entry)).map(|entry| (display_name(entry), c.id.clone())))
        .collect();
    turned.sort();
    turned.dedup();
    turned
}

/// The owner's notice of the move to on-by-default, naming what it turned on.
pub fn proxy_default_notice(turned_on: &[String]) -> String {
    format!(
        "Connected integrations now work from your other machines and cloud sandboxes by default. Each still runs on the machine that keeps it; Pill never copies your sign-in files or saved secrets to other machines or sandboxes, and agents still need a project access grant before calling it.\n\nNow on for other machines and sandboxes: {}.\n\nTo keep one on its own machine, open Settings → Integrations and turn off Other machines and sandboxes.",
        turned_on.join(", ")
    )
}

/// What one start's [`migrate_proxy_default`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyDefaultMove {
    /// Done before (a new workspace, or an earlier start): nothing sent.
    AlreadyDone,
    /// Recorded now; it opened nothing, so nothing was told.
    Recorded,
    /// Recorded now, and the owner told once of what it opened, by name.
    Told(Vec<String>),
    /// Recorded now, but the notice of what it opened, by name, could not
    /// be written: the owner was not told, and no later start tells them.
    NoticeFailed(Vec<String>),
    /// It could not be read or written: the next start tries again.
    Failed(String),
}

/// Records the move to on-by-default for other machines and sandboxes
/// (`hub.integration_migrate_proxy_default`), once per record, naming the
/// connections it opens, and tells the owner once when it opened any. A
/// record marked done already sends nothing (Review 2 P2-A): a later start
/// that would name other connections never meets its own command id.
pub async fn migrate_proxy_default(record: &crate::record::Record, catalog: &Catalog) -> ProxyDefaultMove {
    migrate_proxy_default_lazy(record, || catalog).await
}

/// [`migrate_proxy_default`], asking for the catalog only where a connection
/// is kept that it may turn on: a start with none, or done before, never
/// reads the built-ins' manifests for it.
pub async fn migrate_proxy_default_lazy<C: std::ops::Deref<Target = Catalog>>(record: &crate::record::Record, catalog: impl FnOnce() -> C) -> ProxyDefaultMove {
    let read = record
        .read(|store| {
            let done = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.is_none_or(|w| w.integrations_proxy_default_migrated);
            Ok((done, if done { Vec::new() } else { store.all::<IntegrationConnectionRow>()? }))
        })
        .await;
    let connections = match read {
        Ok((true, _)) => return ProxyDefaultMove::AlreadyDone,
        Ok((false, rows)) => rows,
        Err(err) => {
            eprintln!("pill-hub: integrations were not turned on for other machines: {err}");
            return ProxyDefaultMove::Failed(err.to_string());
        }
    };
    let turned = if connections.is_empty() { Vec::new() } else { proxy_default_turned_on(&catalog(), &connections) };
    let command = Command::HubIntegrationMigrateProxyDefault(pill_proto::IntegrationMigrateProxyDefault { turned_on: turned.iter().map(|(_, id)| id.clone()).collect() });
    match record.hub(MIGRATE_PROXY_DEFAULT_ID, command).await {
        Ok(applied) if applied.replayed || matches!(applied.output, pill_proto::Output::Skipped { .. }) => ProxyDefaultMove::AlreadyDone,
        Ok(_) if turned.is_empty() => ProxyDefaultMove::Recorded,
        Ok(_) => {
            let names: Vec<String> = turned.into_iter().map(|(name, _)| name).collect();
            eprintln!("pill-hub: integrations turned on for other machines and sandboxes: {}", names.join(", "));
            let key = PROXY_DEFAULT_NOTICE_KEY.to_owned();
            let notice = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: proxy_default_notice(&names), key: Some(key.clone()), project: None, thread: None, supersedes: Vec::new() });
            if let Err(err) = record.hub(format!("notice:{key}"), notice).await {
                eprintln!("pill-hub: the notice of integrations on for other machines could not be written: {err}");
                return ProxyDefaultMove::NoticeFailed(names);
            }
            ProxyDefaultMove::Told(names)
        }
        Err(err) => {
            eprintln!("pill-hub: integrations were not turned on for other machines: {err}");
            ProxyDefaultMove::Failed(err.to_string())
        }
    }
}

/// Where an entry comes from, as the record keeps it on its connection.
pub(super) fn record_tier(entry: &Entry) -> pill_proto::IntegrationTier {
    use pill_plugin::integration::IntegrationTier as Said;
    match entry.manifest.tier {
        Said::OpenSourceCli => pill_proto::IntegrationTier::OpenSourceCli,
        Said::OpenSourceMcp => pill_proto::IntegrationTier::OpenSourceMcp,
        Said::OfficialRemoteMcp => pill_proto::IntegrationTier::OfficialRemoteMcp,
        Said::Custom => pill_proto::IntegrationTier::Custom,
    }
}

/// The command id `hub.integration_sync_catalog` is sent under at a start,
/// with the start's time after it, and each profile's sign-out found then,
/// with its id after that: run at every start, as any release may move a
/// manifest.
pub const SYNC_CATALOG_ID: &str = "integration-sync-catalog-v1";

/// The connected integrations whose rows no longer say what their manifests
/// do. A built-in's: a connection's tier or levels, its or a profile's machine
/// for a hosted server (which runs on none), a way in no longer named, or a
/// profile above every offered level at or below its own. One of the owner's
/// plugins': its levels alone, which its update left behind where the hub
/// stopped between keeping its new file and telling the record
/// (`integration.plugin_update`), brought to it as that would have
/// (`plugin_sha256`). Never one a built-in by the row's word and the owner's
/// by the catalog's, or the other way, nor one the catalog does not hold.
pub fn catalog_drift(catalog: &Catalog, connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow]) -> Vec<pill_proto::IntegrationCatalogSyncEntry> {
    let custom = pill_proto::IntegrationTier::Custom;
    connections
        .iter()
        .filter_map(|c| {
            let entry = catalog.get(&c.integration_id.to_lowercase())?;
            let (tier, offered) = (record_tier(entry), entry.offered_tiers());
            let above = |p: &IntegrationProfileRow| clamp_to_offered(&offered, p.capability_tier).is_some_and(|held| held != p.capability_tier);
            match (c.tier == custom, tier == custom) {
                (false, false) => {}
                (true, true) => {
                    let drifted = c.capability_tiers != offered || profiles.iter().any(|p| p.integration_id == c.integration_id && above(p));
                    let plugin_sha256 = Some(crate::custom_plugins::sha256_of(&entry.raw.text()));
                    return drifted.then(|| pill_proto::IntegrationCatalogSyncEntry { connection: c.id.clone(), tier, capability_tiers: offered.clone(), clear_default_node: false, valid_providers: None, clear_profile_nodes: false, plugin_sha256 });
                }
                _ => return None,
            }
            let hosted = entry.manifest.runtime.mode == RuntimeMode::RemoteMcp;
            let ways: Vec<String> = entry.manifest.auth.providers.iter().map(|way| way.id.clone()).collect();
            let drifted = c.tier != tier
                || c.capability_tiers != offered
                || (hosted && c.default_node_id.is_some())
                || profiles.iter().filter(|p| p.integration_id == c.integration_id).any(|p| {
                    (hosted && p.node_id.is_some()) || p.provider.as_ref().is_some_and(|way| !ways.contains(way)) || above(p)
                });
            drifted.then(|| pill_proto::IntegrationCatalogSyncEntry { connection: c.id.clone(), tier, capability_tiers: offered.clone(), clear_default_node: hosted, valid_providers: Some(ways), clear_profile_nodes: hosted, plugin_sha256: None })
        })
        .collect()
}

/// Whether a drifted connection was kept by a manifest that did not run the
/// vendor's hosted server. The kept `tier` alone does not tell: the app
/// never named one, so a server hosted all along was kept as a CLI's too.
/// Its levels were always the manifest's of its day, so other levels say
/// the manifest itself changed. Where neither tells, it is not said.
fn moved_to_hosted(connection: &IntegrationConnectionRow, now: &pill_proto::IntegrationCatalogSyncEntry) -> bool {
    let hosted = pill_proto::IntegrationTier::OfficialRemoteMcp;
    now.tier == hosted && connection.tier != hosted && !connection.capability_tiers.is_empty() && connection.capability_tiers != now.capability_tiers
}

/// What one start's [`sync_catalog`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogSync {
    /// The record's rows were brought to the catalog's manifests.
    pub synced: bool,
    /// The profiles found signed out, by id.
    pub expired: Vec<pill_proto::IntegrationProfileId>,
}

/// Brings connected built-ins to the manifests this hub ships
/// (`hub.integration_sync_catalog`), then marks each profile of a hosted
/// server that says it is signed in, with no sign-in kept for any server it
/// reaches, as signed out: at once, so the owner is told on the health
/// loop's first pass, not once its next check is due. So is a profile run on
/// a machine whose way in its manifest dropped, which no check may be able
/// to plan any more. The owner's own plugins are left to those checks, but
/// for their levels, where a stop cut an update of one short. Run at every
/// start; with nothing changed it sends nothing.
pub async fn sync_catalog(record: &crate::record::Record, catalog: &Catalog, keys: &std::sync::Arc<crate::keys::Keys>) -> CatalogSync {
    sync_catalog_lazy(record, || catalog, keys).await
}

/// [`sync_catalog`], asking for the catalog only where a connection or a
/// profile is kept to hold to it: a start with neither never reads the
/// built-ins' manifests for it.
pub async fn sync_catalog_lazy<C: std::ops::Deref<Target = Catalog>>(record: &crate::record::Record, catalog: impl FnOnce() -> C, keys: &std::sync::Arc<crate::keys::Keys>) -> CatalogSync {
    let mut did = CatalogSync::default();
    let rows = || record.read(|store| Ok((store.all::<IntegrationConnectionRow>()?, store.all::<IntegrationProfileRow>()?)));
    let (connections, profiles) = match rows().await {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("pill-hub: connected integrations were not held to the catalog: {err}");
            return did;
        }
    };
    if connections.is_empty() && profiles.is_empty() {
        return did;
    }
    let catalog = catalog();
    let catalog: &Catalog = &catalog;
    let now = record.now();
    let entries = catalog_drift(catalog, &connections, &profiles);
    let mut moved: BTreeSet<String> = entries.iter().filter_map(|entry| connections.iter().find(|c| c.id == entry.connection && moved_to_hosted(c, entry))).map(|c| c.integration_id.clone()).collect();
    // The profiles whose way in goes with the sync, where the integration
    // still signs in; a hosted server's are looked over by their sign-in.
    let mut cleared: Vec<pill_proto::IntegrationProfileId> = Vec::new();
    for entry in entries.iter().filter(|entry| !entry.clear_profile_nodes) {
        let (Some(c), Some(ways)) = (connections.iter().find(|c| c.id == entry.connection), &entry.valid_providers) else { continue };
        if starts_unchecked(catalog, &c.integration_id.to_lowercase(), None) {
            cleared.extend(profiles.iter().filter(|p| p.integration_id == c.integration_id && p.provider.as_ref().is_some_and(|way| !ways.contains(way))).map(|p| p.id.clone()));
        }
    }
    if !entries.is_empty() {
        let command = Command::HubIntegrationSyncCatalog(pill_proto::IntegrationSyncCatalog { entries });
        match record.hub(format!("{SYNC_CATALOG_ID}:{now}"), command).await {
            Ok(applied) if applied.replayed || matches!(applied.output, pill_proto::Output::Skipped { .. }) => {}
            Ok(_) => {
                did.synced = true;
                eprintln!("pill-hub: connected integrations were brought to their manifests as they are now");
            }
            Err(err) => eprintln!("pill-hub: connected integrations were not brought to their manifests as they are now: {err}"),
        }
    }
    // Neither is so where the sync did not go through.
    if !did.synced {
        moved.clear();
        cleared.clear();
    }
    // Read again: a way in or a machine may have gone with the sync.
    let (connections, profiles) = match rows().await {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("pill-hub: hosted integrations' sign-ins were not looked over: {err}");
            return did;
        }
    };
    let mut found = Vec::new();
    for row in profiles.iter().filter(|p| cleared.contains(&p.id) && p.auth_state.usable()) {
        let Some(entry) = catalog.get(&row.integration_id.to_lowercase()) else { continue };
        let why = format!("{} no longer signs in the way this profile did — sign in again in Settings → Integrations", display_name(entry));
        // Said once, as the sync clears it once: of a paused one too, with
        // no incident to tell the owner of.
        let paused = !connections.iter().any(|c| c.integration_id == row.integration_id && c.enabled);
        found.push(pill_proto::IntegrationProfileChecked { quiet: paused, ..pill_proto::IntegrationProfileChecked::found(row.id.clone(), pill_proto::ProfileAuthState::Expired, Some(why)) });
    }
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(keys.clone());
    let custom = pill_proto::IntegrationTier::Custom;
    for connection in connections.iter().filter(|c| c.enabled && c.tier != custom) {
        let Some(entry) = catalog.get(&connection.integration_id.to_lowercase()).filter(|entry| entry.manifest.runtime.mode == RuntimeMode::RemoteMcp && record_tier(entry) != custom) else { continue };
        for row in profiles.iter().filter(|p| p.integration_id == connection.integration_id && p.auth_state.usable()) {
            if !hosted_signs_in(entry, row.provider.as_deref()) || crate::mcp_proxy::remote_ready(entry, Some(row), Some(&tokens)) {
                continue;
            }
            let name = display_name(entry);
            let why = if moved.contains(&connection.integration_id) { format!("{name} moved to hosted sign-in — sign in again in Settings → Integrations") } else { format!("{name} is not signed in — sign in again in Settings → Integrations") };
            found.push(pill_proto::IntegrationProfileChecked::found(row.id.clone(), pill_proto::ProfileAuthState::Expired, Some(why)));
        }
    }
    for checked in found {
        let profile = checked.profile.clone();
        match record.hub(format!("{SYNC_CATALOG_ID}:{now}:{profile}"), Command::HubIntegrationProfileChecked(checked)).await {
            Ok(_) => did.expired.push(profile),
            Err(err) => eprintln!("pill-hub: the integration profile {profile} was not marked signed out: {err}"),
        }
    }
    did
}

/// The level an access request that names none asks for: the most the
/// manifest offers (`admin` of three, `standard` of `read_only` and
/// `standard`; none offered: `standard`).
pub fn default_request_tier(offered: &[CapabilityTier]) -> CapabilityTier {
    highest_offered_tier(offered)
}

/// `integration_request_access`: the record keeps the request with the
/// thread's own place, for the owner to answer.
pub(super) async fn request_access(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let integration = text_arg(args, "integration").ok_or("name the `integration`, by its id")?.to_lowercase();
    let reason = text_arg(args, "reason").ok_or("say why (`reason`): the owner reads it")?.to_owned();
    let entry = way.custom_plugins.for_agents().get(&integration).cloned();
    // One of the owner's plugins still in test, or kept but no longer
    // passing its checks, is not one an agent may ask for: said as any
    // integration not in the catalog is, and so is an id nothing has: the
    // two are never told apart by what is refused, or in what order.
    if entry.is_none() {
        let key = integration.clone();
        let there = way.custom_plugins.kept_as(&integration).is_none() && way.record.read(move |store| store.integration_connection_of(&key)).await.map_err(|err| err.to_string())?.is_some();
        if !there {
            return Err(format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"));
        }
    }
    // Asked within the manifest's levels: none named, the most it offers;
    // one it does not offer is refused before any card is made.
    let offered = entry.as_ref().map(Entry::offered_tiers).unwrap_or_default();
    let requested_tier = match text_arg(args, "tier") {
        None => default_request_tier(&offered),
        Some(tier) => serde_json::from_value::<CapabilityTier>(json!(tier)).map_err(|_| "`tier` is `read_only`, `standard` or `admin`".to_owned())?,
    };
    if !tier_offered(&offered, requested_tier) {
        return Err(format!("{integration} offers only {}: ask for one of them (`tier`)", format_offered_tiers(&offered)));
    }
    let named = text_arg(args, "profile").map(str::to_owned);
    let (id, key, now, kept) = (thread.clone(), integration.clone(), way.clock.now(), entry.clone());
    let withheld = is_withheld_built_in(&integration, |feature| way.offers_feature(feature));
    let asked = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Err(format!("there is no thread {id}"))) };
            let runtime = crate::access_policy::runtime_of(store, &row)?;
            // A thread whose runtime is not known uses nothing, and is told
            // so before any card is made for the owner (`#11571` note 7).
            if runtime.is_none() {
                return Ok(Err(RUNTIME_UNKNOWN.to_owned()));
            }
            let (connection, profiles) = rows_of(store, &key)?;
            // One held back is never one to suggest connecting instead, as
            // the record says of any other not connected.
            if withheld && connection.is_none() {
                return Ok(Err(not_connected(&key, withheld)));
            }
            // A profile is asked for by name; one not found is said so with
            // no other's name.
            let profile = match named.as_deref() {
                None => None,
                Some(named) => match profiles.iter().find(|p| p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named)) {
                    Some(p) => Some(p.clone()),
                    None => return Ok(Err(format!("{key} has no profile {named:?} to ask for: ask for the whole integration instead"))),
                },
            };
            // A grant alone could never let this thread reach a tool kept
            // elsewhere that its owner turned off for other machines.
            if let Some(entry) = &entry {
                let hosts = hosts_of(connection.as_slice(), &profiles, &key, profile.as_ref());
                let mut names = Vec::new();
                for host in &hosts {
                    names.push(store.find::<pill_proto::Node>(host.as_str())?.map_or_else(|| host.to_string(), |n| n.name));
                }
                let connection = connection.as_ref();
                let remote_ok = reach_allowed(entry, connection);
                if let Err(why) = reachable_from(entry, remote_ok, &hosts, &names, runtime.as_ref()) {
                    // Its owner turned off Other machines and sandboxes
                    // (`#26009`): a thread that may use it already asks the
                    // owner to turn it back on; one that may not asks for
                    // it as any thread does, and the owner's card offers to
                    // turn it back on with the grant.
                    let Some(off) = connection.filter(|c| c.proxy_allowed == Some(false)) else { return Ok(Err(why)) };
                    if !usable(store, &id, &key, &profiles, runtime.as_ref(), now)?.is_empty() {
                        // Asked only where a machine keeps it (Review 1 m2):
                        // with none, the switch would open nothing.
                        if hosts.is_empty() {
                            return Ok(Err(why));
                        }
                        return Ok(Ok(Err((off.id.clone(), hosts, why))));
                    }
                }
            }
            Ok(Ok(Ok(profile.map(|p| p.id))))
        })
        .await
        .map_err(|err| err.to_string())??;
    let profile = match asked {
        Ok(profile) => profile,
        Err((connection, hosts, why)) => {
            let entry = kept.ok_or_else(|| format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"))?;
            // A tool runs held in its host's own sandbox from elsewhere: a
            // host that cannot hold it is told, never asked for (m2).
            let lets_in = |host: &NodeId| way.files.get().is_some_and(|files| files.lets_manifest_in(host, &entry.manifest));
            if entry.manifest.runtime.mode == RuntimeMode::Cli && !hosts.iter().all(lets_in) {
                return Err(why);
            }
            return ask_to_reach(way, thread, &entry, &connection).await;
        }
    };
    let all_profiles = profile.is_none();
    let command = Command::HubIntegrationRequestAccess(IntegrationRequestAccess { thread: thread.clone(), integration_id: integration.clone(), profile, all_profiles, requested_tier, reason, blocking: false });
    let applied = way.record.hub(request_command_id(way, thread, &integration), command).await.map_err(|err| err.to_string())?;
    // The level the record keeps it at, held to the profile's own (or the
    // highest signed-in profile's): what the agent was asked for, never
    // the default it named none for. Nothing kept (already given or
    // asked): the level asked.
    let tier = asked_tier_of(&applied).unwrap_or_else(|| requested_tier.as_str().to_owned());
    Ok(json!({ "asked": true, "integration": integration, "tier": tier, "output": applied.output }))
}

/// The level an access request was kept at, from the record's event.
fn asked_tier_of(applied: &pill_proto::Applied) -> Option<String> {
    applied.events.iter().find(|e| e.kind == pill_proto::EventKind::IntegrationAccessRequested).and_then(|e| e.detail.get("tier")).and_then(Value::as_str).map(str::to_owned)
}

/// An access request's command id: a fresh ULID each time, never the
/// clock alone, so two asks from one thread in one millisecond are two
/// requests. On the clock alone the second shared the first's id: the same
/// ask was taken for a replay and dropped, a different one (another tier
/// or reason) refused outright as `IdReused` (IC-3 follow-up Minor #2, as
/// M-c).
pub(super) fn request_command_id(way: &WayIn, thread: &ThreadId, integration: &str) -> String {
    way.command_id("integration-request", &format!("{thread}:{integration}"))
}
