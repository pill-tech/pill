//! Watching limits: held turns waiting on a model or account, pill-router recovery, canaries.

use super::*;

/// What a harness's watch does with a canary out that has not got
/// through ([`canary_timeout`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CanaryTimeout {
    /// It is given longer.
    Keep,
    /// It is given up: another goes later.
    Fail,
    /// It is given up, and, an outage probe that never ran, stopped again
    /// with what it kept of its first stop, its message refused again.
    Repark,
}

/// Whether a canary out for `waited` ms (the watch looking every `every`
/// ms) that is not running (`state` the record's, `waits` held or waiting on
/// a lease or sign-in) is given up: past four looks, unless it is an outage
/// probe still queued for a room (the record admits it when there is one).
/// An outage probe that never ran and is at rest (not parked, archived or
/// gone, which a person did) is stopped again.
pub(super) fn canary_timeout(kind: Option<crate::limit_watch::StopKind>, state: Option<ThreadState>, waits: bool, waited: u64, every: u64) -> CanaryTimeout {
    let outage = kind == Some(crate::limit_watch::StopKind::Outage);
    let running = !waits && state == Some(ThreadState::Running);
    if running || waited <= every.saturating_mul(4) {
        return CanaryTimeout::Keep;
    }
    match state {
        Some(ThreadState::Queued) if outage => CanaryTimeout::Keep,
        Some(ThreadState::Warm | ThreadState::Asleep) if outage => CanaryTimeout::Repark,
        _ => CanaryTimeout::Fail,
    }
}

/// Whether an account's event may let a turn refused for how its harness
/// was signed in run now: the account added, changed (switched on, its
/// order), or set to a state it serves in (signed in again, a limit over).
/// Never what is only read of it, a model locked on it, nor a state it
/// does not serve in.
pub(super) fn account_usable_again(event: &Event) -> bool {
    if event.row.kind != RowKind::Account {
        return false;
    }
    let state_ok = || serde_json::from_value::<pill_proto::AccountState>(event.detail["state"].clone()).is_ok_and(|state| state == pill_proto::AccountState::Ok);
    match event.kind {
        EventKind::AccountAdded | EventKind::AccountRemoved => true,
        // Switched on, or its API changed: never a catalog, a warm-up or a
        // test of it.
        EventKind::AccountUpdated => state_ok() || event.detail.get("api").is_some(),
        // Signed in again, or a limit of its over: never a model locked on it.
        EventKind::AccountStateSet => event.detail.get("locked").is_none() && state_ok(),
        _ => false,
    }
}

/// Whether an account's event changes how it is set up, so a turn refused
/// for what its thread runs on (`runs_refused`) may run now: the account
/// added, removed, signed in to, switched on or off (off, one fewer may
/// leave the only harness that runs a model), or its API, address, format,
/// models or harnesses changed. Each is someone's own change. Never a limit
/// of its over, which [`account_usable_again`] takes too: that comes and
/// goes by itself, and names no harness or model.
pub(super) fn account_config_changed(event: &Event) -> bool {
    if event.row.kind != RowKind::Account {
        return false;
    }
    match event.kind {
        EventKind::AccountAdded | EventKind::AccountRemoved => true,
        EventKind::AccountUpdated => {
            account_usable_again(event) || event.detail["state"] == "off" || ["models", "harnesses", "api", "address", "format"].iter().any(|said| event.detail.get(said).is_some())
        }
        EventKind::AccountStateSet => event.detail["why"] == "signed in" && account_usable_again(event),
        _ => false,
    }
}

/// Whether a turn's limit is the workspace's pill-router's: the thread is
/// bound to one of its views, or runs in a harness put on it. Then no
/// account is locked and no model held limited for it: the gateway keeps
/// pill-router's limit on its view alone.
///
/// A multi-source harness (OpenCode, Pi) with pill-router among several
/// sources is pill-router's only where its turn went there: bound to one of
/// its views, or, bound to none, on pill-router alone
/// ([`pill_proto::api::only_on_pill_router`]). One bound to an API
/// provider's account never is, whatever else it may run on.
pub(super) fn limit_is_pill_routers(bound: Option<&str>, harness: Option<&str>, routing: &pill_proto::Routing) -> bool {
    if bound.is_some_and(pill_proto::api::pill_router_view_name) {
        return true;
    }
    harness.is_some_and(|h| match pill_proto::api::chosen_sources(h, routing) {
        Some(_) => bound.is_none() && pill_proto::api::only_on_pill_router(h, routing),
        None => pill_proto::api::harness_auth(h, routing, &[]) == pill_proto::api::EffectiveAuth::PillRouter,
    })
}

/// Whether `event` says pill-router answers as it should again after it
/// did not (`workspace.pill_router_synced`, `recovered`).
pub(super) fn pill_router_recovered(event: &Event) -> bool {
    event.kind == EventKind::PillRouterSynced && event.detail["recovered"] == true
}

/// Whether `event` says pill-router serves something it did not at its
/// last look: it answers again ([`pill_router_recovered`]), serves a model
/// again or anew (`available_again`), says what it serves where it did not
/// (`capabilities_gained`), or routes a model otherwise
/// ([`pill_router_routes_otherwise`]). Never an answer like the last.
pub(super) fn pill_router_serves_again(event: &Event) -> bool {
    pill_router_recovered(event)
        || pill_router_routes_otherwise(event)
        || (event.kind == EventKind::PillRouterSynced && (event.detail["capabilities_gained"] == true || event.detail["available_again"].as_array().is_some_and(|models| !models.is_empty())))
}

/// Whether `event` says pill-router serves a model it served at its last
/// look to other harnesses, by other aliases or in other wires
/// (`routing_changed`), which may name a harness for a thread that had none.
pub(super) fn pill_router_routes_otherwise(event: &Event) -> bool {
    event.kind == EventKind::PillRouterSynced && event.detail["routing_changed"].as_array().is_some_and(|models| !models.is_empty())
}

/// Whether `event` may change what the gateway is told of the accounts
/// beside an account's row or the routing: a model added, removed or its
/// names changed (what each harness on a provider may run, `withheld`), or
/// a harness added or removed (which harnesses a provider serves). Never a
/// model's state, or a harness's icon, version or settings.
pub(super) fn gateway_views_changed(event: &Event) -> bool {
    matches!(
        (event.kind, event.row.kind),
        (EventKind::ModelAdded | EventKind::ModelUpdated | EventKind::ModelRemoved, RowKind::Model) | (EventKind::HarnessAdded | EventKind::HarnessRemoved, RowKind::Harness)
    )
}

/// Whether an event may change what a refused thread's turn runs on: its
/// role updated, the workspace's default model or the Assistant's model
/// set, a model added or changed, a harness added or removed (one fewer may
/// leave the only one that runs its model), a model or harness it named
/// gone (its role's, or the default, is its own again), a model turned on
/// at pill-router, or a model up again (its role's, where it fell back on
/// another). A turn refused for naming no harness or model may start once
/// one of these names one. Never a harness's icon, version or settings:
/// none of those can name a harness for a thread that names none; nor a
/// model turned off, or in any state but up.
pub(super) fn runs_on_changed(event: &Event) -> bool {
    match (event.kind, event.row.kind) {
        (EventKind::RoleUpdated, RowKind::Role)
        | (EventKind::WorkspaceDefaultModelSet | EventKind::WorkspaceAssistantModelSet, RowKind::Workspace)
        | (EventKind::ModelAdded | EventKind::ModelUpdated, RowKind::Model)
        | (EventKind::HarnessAdded | EventKind::HarnessRemoved, RowKind::Harness)
        | (EventKind::ThreadModelCleared, RowKind::Thread) => true,
        (EventKind::PillRouterModelSet, RowKind::Workspace) => event.detail["enabled"] == true,
        (EventKind::ModelStateSet, RowKind::Model) => event.detail["to"]["state"] == "up",
        _ => false,
    }
}

/// The models `role` runs its threads on before `running`, the one a thread
/// of its fell back on: its own model, then each fallback ahead of that one.
/// None where the thread is on the role's own; the role's own alone where
/// it is on one the role does not name.
fn preferred_to<'a>(role: &'a Role, running: Option<&str>) -> Vec<&'a str> {
    let in_order: Vec<&str> = role.model.as_deref().into_iter().chain(role.fallbacks.iter().map(|fallback| fallback.model.as_str())).collect();
    match in_order.iter().position(|model| Some(*model) == running) {
        Some(at) => in_order[..at].to_vec(),
        None => role.model.as_deref().into_iter().collect(),
    }
}

/// Whether a change of what threads run on ([`runs_on_changed`]) may repair
/// what `row`'s message was refused for (`runs_refused`), so it is tried
/// again: one of what the thread itself runs on. Its role's counts only
/// while the thread runs on it: one put on a model of its own (`chosen`)
/// takes nothing from its role, nor from the workspace's default. A model
/// it does not name counts only where it names none, and a harness where it
/// names none (`default_harness` else), as either may then be what decides
/// it. A model up again counts only for one refused on what its `role` fell
/// back on, and only a model the role puts first ([`preferred_to`]): the
/// very model it was refused on coming back up changes nothing.
pub(super) fn runs_on_lifts_refusal(event: &Event, row: &Thread, role: Option<&Role>, default_harness: Option<&str>) -> bool {
    if !runs_on_changed(event) {
        return false;
    }
    let on_default = !row.chosen && row.model.is_none();
    match (event.kind, event.row.kind) {
        (EventKind::ThreadModelCleared, RowKind::Thread) => row.id.as_str() == event.row.id,
        (EventKind::RoleUpdated, RowKind::Role) => !row.chosen && row.role.as_ref().is_some_and(|role| role.as_str() == event.row.id),
        (EventKind::WorkspaceDefaultModelSet, RowKind::Workspace) => on_default,
        (EventKind::WorkspaceAssistantModelSet, RowKind::Workspace) => (row.follows_assistant == Some(true) && row.project.is_none()) || on_default,
        (EventKind::ModelAdded | EventKind::ModelUpdated, RowKind::Model) => row.model.as_deref().is_none_or(|model| model == event.row.id),
        (EventKind::HarnessAdded | EventKind::HarnessRemoved, RowKind::Harness) => {
            let same = |harness: &str| crate::limit_watch::harness_key(harness) == crate::limit_watch::harness_key(&event.row.id);
            row.harness.as_deref().or(default_harness).is_none_or(same)
        }
        (EventKind::PillRouterModelSet, RowKind::Workspace) => row.model.as_deref().is_none_or(|model| event.detail["model"] == model),
        (EventKind::ModelStateSet, RowKind::Model) => !row.chosen && role.is_some_and(|role| preferred_to(role, row.model.as_deref()).contains(&event.row.id.as_str())),
        _ => false,
    }
}

/// Whether an event may give a new project's setup discussion, held with
/// nothing to run on ([`super::Runner::wake_setups_held`]), something to:
/// all that lifts a refusal for that, and what a refused turn is not tried
/// again for each time, but the hub's own pick of a model reads (a model up
/// again, a harness's default model) or a thread is handed. One held is
/// only looked at, never failed, so looking too often costs a read.
pub(super) fn may_end_a_setups_wait(event: &Event) -> bool {
    runs_on_changed(event)
        || account_usable_again(event)
        || account_config_changed(event)
        || pill_router_serves_again(event)
        || matches!(
            (event.kind, event.row.kind),
            (EventKind::WorkspaceRoutingSet | EventKind::PillRouterSet, _)
                | (EventKind::ModelStateSet, RowKind::Model)
                | (EventKind::HarnessSettingsSet, RowKind::Harness)
                | (EventKind::ThreadHandedOff, RowKind::Thread)
        )
}

/// Whether a change of what threads run on ([`runs_on_changed`]) is of what
/// `row` runs on itself: its role, its model (or, naming none, the
/// workspace's default), or its harness (else `default_harness`).
pub(super) fn runs_on_touches(event: &Event, row: &Thread, default_harness: Option<&str>) -> bool {
    match (event.kind, event.row.kind) {
        (EventKind::RoleUpdated, RowKind::Role) => row.role.as_ref().is_some_and(|role| role.as_str() == event.row.id),
        (EventKind::WorkspaceDefaultModelSet | EventKind::WorkspaceAssistantModelSet, RowKind::Workspace) => row.model.is_none(),
        (EventKind::ModelAdded | EventKind::ModelUpdated, RowKind::Model) => row.model.as_deref() == Some(event.row.id.as_str()),
        (EventKind::HarnessAdded, RowKind::Harness) => row
            .harness
            .as_deref()
            .or(default_harness)
            .is_some_and(|harness| crate::limit_watch::harness_key(harness) == crate::limit_watch::harness_key(&event.row.id)),
        _ => false,
    }
}

/// What a change of where threads may run lets go of ([`placement_lift`],
/// itm_01M9XBNJKDJERC7D0XDQNBXXND).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PlacementLift {
    /// Whatever refused this thread's message, or holds its turn waiting
    /// for somewhere to run: its own target set, it moved to another
    /// project or place, or what reaches it moved.
    Thread(ThreadId),
    /// The same, where the message refused or waiting is this one: someone
    /// (never the hub itself) edited it in place (Review 1 M4). An edit
    /// that names no message is a [`PlacementLift::Thread`].
    Edited(ThreadId, String),
    /// The same, for every thread of this project: where its threads run
    /// was set.
    Project(String),
    /// The same, for every thread: where new runs start was set.
    Every,
    /// The same, for every thread of this role: the role's target changed
    /// (Review 1 P2-2).
    Role(String),
    /// A lasting placement refusal of a conversation of this contact: where
    /// the contact runs (its pin), or how, changed (Review 2).
    Contact(String),
    /// Every lasting placement refusal, and every message refused as its
    /// cloud sandbox could not be started (`sandbox_start_refused`): a node
    /// paired, joined, revoked, paused, resumed or its Isolated VM set, or a
    /// place, a sandbox provider or a reach changed. And every turn that
    /// waits for somewhere to run, but for its cloud sandbox
    /// ([`Runner::waiters`]): which it may run at may be others now.
    Placements,
}

/// What `event` lets go of among the refused, by changing where a thread
/// may run. Never a change of what it runs on (a model, an account, the
/// routing, pill-router): those lift refusals of their own
/// ([`runs_on_changed`], [`account_usable_again`]), never one for where
/// its target says it runs.
pub(super) fn placement_lift(event: &Event) -> Option<PlacementLift> {
    let thread = || ThreadId::parse(&event.row.id).ok().map(PlacementLift::Thread);
    match (event.kind, event.row.kind) {
        (EventKind::ThreadTargetSet | EventKind::ThreadMoved | EventKind::ThreadPlacePinned | EventKind::ThreadReachMoved, RowKind::Thread) => thread(),
        (EventKind::ThreadQueuedEdited, RowKind::Thread) if !matches!(event.actor, Actor::Hub) => match event.detail["message"].as_str() {
            Some(message) => ThreadId::parse(&event.row.id).ok().map(|of| PlacementLift::Edited(of, message.to_owned())),
            None => thread(),
        },
        (EventKind::ProjectTargetSet, RowKind::Project) => Some(PlacementLift::Project(event.row.id.clone())),
        (EventKind::WorkspaceTargetSet, _) => Some(PlacementLift::Every),
        // Only a change of the role's target says `target`.
        (EventKind::RoleUpdated, RowKind::Role) if event.detail.get("target").is_some() => Some(PlacementLift::Role(event.row.id.clone())),
        (EventKind::AssistantContactChanged, _) => event.detail["contact"].as_str().map(|contact| PlacementLift::Contact(contact.to_owned())),
        (EventKind::NodePaired | EventKind::NodeJoined | EventKind::NodeRevoked | EventKind::NodeStateSet | EventKind::NodeVmSet, RowKind::Node)
        | (EventKind::PlaceAdded | EventKind::PlaceUpdated | EventKind::PlaceRemoved, RowKind::Place)
        | (
            EventKind::ReachSet
            | EventKind::CompartmentUpdated
            | EventKind::CompartmentRemoved
            | EventKind::ProjectCompartmentSet
            | EventKind::SandboxProviderAdded
            | EventKind::SandboxProviderRemoved
            | EventKind::SandboxProviderUpdated
            | EventKind::SandboxProviderReordered,
            _,
        ) => Some(PlacementLift::Placements),
        _ => None,
    }
}

/// What a batch of events does to where threads may run
/// ([`PlacementLift::Placements`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlacementsChanged {
    Not,
    /// Machines were paused or turned off, and nothing else: a turn that
    /// waits for a machine has none it had not before.
    Fewer,
    Other,
}

pub(super) fn placements_changed(events: &[Event]) -> PlacementsChanged {
    let away = |event: &Event| event.kind == EventKind::NodeStateSet && serde_json::from_value::<pill_proto::NodeState>(event.detail["state"].clone()).is_ok_and(|state| !state.takes_work());
    let mut changed = PlacementsChanged::Not;
    for event in events.iter().filter(|event| placement_lift(event) == Some(PlacementLift::Placements)) {
        if !away(event) {
            return PlacementsChanged::Other;
        }
        changed = PlacementsChanged::Fewer;
    }
    changed
}

/// The thread whose turn `event` says was given room at another machine
/// while its own is away ([`Runner::waits_for_room`]).
pub(super) fn room_given(event: &Event) -> Option<ThreadId> {
    if event.kind != EventKind::QueueAdmitted || event.detail["stranded"] != true {
        return None;
    }
    event.row.id.strip_prefix("thread:").and_then(|id| ThreadId::parse(id).ok())
}

/// Whether `lift` lets go of `thread`'s refusal, or of its turn waiting
/// for somewhere to run: `head` the message refused or waiting (None: not
/// known), `lasting` when the refusal is one for where its target says it
/// runs, or its cloud sandbox could not be started
/// (`sandbox_start_refused`), `project`, `role` and `contact` (whose conversation it is) read of
/// its row when asked for (None: not read, or gone).
pub(super) fn placement_lifts(lift: &PlacementLift, thread: &ThreadId, head: Option<&str>, lasting: bool, project: Option<&str>, role: Option<&str>, contact: Option<&str>) -> bool {
    match lift {
        PlacementLift::Thread(of) => of == thread,
        PlacementLift::Edited(of, message) => of == thread && head == Some(message.as_str()),
        PlacementLift::Project(of) => project == Some(of.as_str()),
        PlacementLift::Every => true,
        PlacementLift::Role(of) => role == Some(of.as_str()),
        PlacementLift::Contact(of) => lasting && contact == Some(of.as_str()),
        PlacementLift::Placements => lasting,
    }
}

/// What a lift that matches a thread ([`placement_lifts`]) does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiftAction {
    /// Its refusal is let go, and its turn asked for again.
    Want,
    /// Its turn, waiting for somewhere to run, is placed again (after the
    /// batch, Review 1 M1).
    PlaceAgain,
    /// A limit's watch holds it: it stays held, and only the mark that its
    /// refusal lasts goes, so the watch letting it go lets it run (Review 1
    /// M3).
    Unmark,
}

/// What a matching lift does with a thread: `refused` when its message is
/// refused (else its turn waits for somewhere to run), `limit_held` when a
/// limit's watch waits on it or an outage parked it.
pub(super) fn lift_action(refused: bool, limit_held: bool) -> LiftAction {
    match (limit_held, refused) {
        (true, _) => LiftAction::Unmark,
        (false, true) => LiftAction::Want,
        (false, false) => LiftAction::PlaceAgain,
    }
}

/// The id a thread stopped at a limit is told to carry on under, when its
/// harness's watch resumes it with nothing of its own queued: one per stop
/// and resume, so it is never queued twice.
pub(super) const WATCH_RESUME: &str = "watch-resume:";

/// A failed end as its node wrote it: on what error, and whether its
/// harness wrote the turn's prompt into its session first.
struct FailedEnd {
    error: Option<String>,
    prompt_persisted: bool,
}

/// Whether what was last handed to a thread's node (`sent`) was handed for
/// `turn`, by name: one kept with no turn named is nobody's. A turn refused
/// before it ever reached its node has none, so the last end its node wrote
/// is an earlier turn's, whatever either clock says.
pub(super) fn sent_names_turn(sent: &str, turn: &pill_proto::TurnId) -> bool {
    let (of, message) = sent_parts(sent);
    of == Some(turn.as_str()) && !message.is_empty()
}

/// What a run again of the hub's was handed as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunAgain {
    /// Told to carry on (`again-<seq>`): its harness had the turn's message.
    /// So had that of a held turn's run again handed for a later turn: the
    /// hub keeps one refused only with nothing unread (what was unread goes
    /// back in the queue, [`Runner::fail_turn`]).
    CarryOn,
    /// A held turn's (`again-retry-<turn>-<seq>-<tries>`), from its end at
    /// `seq`, its `tries`th: told to carry on, or handed the message its
    /// harness never read.
    Held { seq: u64, tries: u32 },
}

/// The run again of the hub's last handed to a thread's node (`sent`) for
/// `turn`, where it was one: never a queued message, nor someone's words
/// that missed their turn (`again-steer-`).
pub(super) fn run_again_of(sent: &str, turn: &pill_proto::TurnId) -> Option<RunAgain> {
    if !sent_names_turn(sent, turn) {
        return None;
    }
    let again = sent_parts(sent).1.strip_prefix(AGAIN)?;
    let Some(held) = again.strip_prefix("retry-") else {
        return again.parse::<u64>().ok().map(|_| RunAgain::CarryOn);
    };
    let (of, end) = held.split_once('-')?;
    let (seq, tries) = end.split_once('-')?;
    let (seq, tries) = (seq.parse().ok()?, tries.parse().ok()?);
    if of == turn.as_str() {
        return Some(RunAgain::Held { seq, tries });
    }
    pill_proto::TurnId::parse(of).ok().map(|_| RunAgain::CarryOn)
}

/// The most pieces read back over a held turn's runs ([`held_runs_wrote`]).
const HELD_RUNS_MOST: u64 = 4_000;

/// Whether any of the `tries` runs of a held turn, the last of them ended at
/// `seq`, left its prompt or anything of its harness's own in the session,
/// from its thread's `pieces` up to there: each hold is of one failed end of
/// that very turn. Anything unclear (an end not there, or that did not fail)
/// is taken as nothing left.
pub(super) fn held_runs_wrote(pieces: &[wire::EntryFrame], seq: u64, tries: u32) -> bool {
    let mut ends = pieces.iter().rev().filter(|piece| piece.seq <= seq && matches!(piece.turn, Some(wire::TurnMark::Ended { .. }))).peekable();
    if ends.peek().is_none_or(|end| end.seq != seq) {
        return false;
    }
    for end in ends.take(tries as usize) {
        match &end.turn {
            Some(wire::TurnMark::Ended { outcome: TurnOutcome::Failed, error, prompt_persisted, .. }) => {
                if *prompt_persisted || harness_wrote(pieces, end.seq, error.as_deref()) {
                    return true;
                }
            }
            _ => return false,
        }
    }
    false
}

/// Whether an account's or a model's event says it serves again: the
/// account signed in, switched on or its limit over (as
/// [`account_usable_again`] reads it, or a read that took it from limited to
/// ok), or the model probed up.
pub(super) fn serves_again(event: &Event) -> bool {
    account_usable_again(event)
        || (event.kind == EventKind::AccountRead && event.detail["was"] == "limited" && event.detail["state"] == "ok")
        || (event.kind == EventKind::ModelStateSet && event.detail["to"]["state"] == "up")
}

/// How a turn of a harness's canary ended, for its watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CanaryEnd {
    /// A person stopped it: the thread is let go, its count of automatic
    /// resumes started again.
    Stopped,
    /// Cut under it (a node restart, a sign-in run once more), nobody
    /// asking, whatever its outcome says: it runs again as it was and
    /// leaves the watch with its count of automatic resumes kept.
    Cut,
    /// It got through: the others follow.
    Through,
    /// It failed (at the limit again, or anything else): no word that
    /// capacity is back.
    Failed,
}

/// How a turn that ended `outcome`, `how`, ends for its watch where it was
/// a canary: only a person stopping it (a stop, or an interruption that was
/// no cut) is a person acting.
pub(super) fn canary_end(outcome: TurnOutcome, how: Option<wire::TurnEnd>) -> CanaryEnd {
    match (outcome, how) {
        (_, Some(wire::TurnEnd::Cut)) => CanaryEnd::Cut,
        (_, Some(wire::TurnEnd::Stopped)) | (TurnOutcome::Interrupted, _) => CanaryEnd::Stopped,
        (TurnOutcome::Completed, _) => CanaryEnd::Through,
        _ => CanaryEnd::Failed,
    }
}

/// What a record event about a watched thread does to its watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WatchLeave {
    /// A person acted on it: it leaves, and its count of automatic resumes
    /// starts again.
    Forget(&'static str),
    /// It runs again by something else: it leaves, its count kept.
    Drop(&'static str),
}

/// What `event`, about a thread, does to that thread's watch: a stop, an
/// archive or a removal, or a member's new message, is a person acting; a
/// message a thread, a routine or a caller from outside queued has it run
/// that message, no person acting (its cap on automatic resumes is kept);
/// one the hub queued itself (one put back, or a resume) does nothing.
pub(super) fn watch_leave(event: &Event) -> Option<WatchLeave> {
    const NEW: &str = "a new message came";
    match event.kind {
        EventKind::ThreadInterruptAsked => Some(WatchLeave::Forget("it was stopped")),
        EventKind::ThreadArchived => Some(WatchLeave::Forget("it was archived")),
        EventKind::ThreadRemoved => Some(WatchLeave::Forget("it was removed")),
        EventKind::ThreadMessageQueued => match event.actor {
            Actor::Hub => None,
            Actor::Member { .. } => Some(WatchLeave::Forget(NEW)),
            Actor::Thread { .. } | Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => Some(WatchLeave::Drop(NEW)),
        },
        _ => None,
    }
}

/// Whether an item event of `kind` ends or hands on a claim a worker
/// parked on a watch may have held: taken back (reclaimed, its lease
/// lapsed, released), or the item settled or handed on (closed, dropped,
/// held for someone else, or parked).
pub(super) fn claim_settled(kind: EventKind) -> bool {
    matches!(kind, EventKind::ItemClaimReclaimed | EventKind::ItemLeaseLapsed | EventKind::ItemReleased | EventKind::ItemClosed | EventKind::ItemDropped | EventKind::ItemHeld | EventKind::ItemParked)
}

/// The threads whose claims on `item` ended at `at`, as the item notes them
/// (`past_claims`, by the record's clock, as its event is): none where the
/// event ended no claim.
pub(super) fn claims_ended_on(item: &Item, at: Millis) -> Vec<ThreadId> {
    item.past_claims.iter().filter(|past| past.ended_at == at).map(|past| past.thread.clone()).collect()
}

/// Whether `event` ends a claim, and whose where it says: one that settles
/// or hands on its item ([`claim_settled`]), or a claim that took over
/// another thread's lapsed one (`took_over_from`), which ends that one with
/// no event of its own.
pub(super) fn ends_claim(event: &Event) -> Option<Option<ThreadId>> {
    let named = |key: &str| event.detail[key].as_str().and_then(|thread| ThreadId::parse(thread).ok());
    match event.kind {
        EventKind::ItemClaimed => named("took_over_from").map(Some),
        kind if claim_settled(kind) => Some(named("thread")),
        _ => None,
    }
}

/// Whether a message someone sent `row`'s thread waits behind the head of
/// its queue: never the hub's own line, nor what the hub folded into the
/// queue or put back there (`folded-`, `failed-`: words of the turn that
/// stopped), nor word that a peer's question got no answer
/// ([`came_unanswered`]).
pub(super) fn someone_behind(row: &Thread) -> bool {
    let ours = |id: &str| id.starts_with(pill_record::FOLDED) || id.starts_with(pill_record::FAILED);
    row.queued.iter().skip(1).any(|behind| !hub_line(Some(behind)) && !ours(&behind.id) && !came_unanswered(behind))
}

/// Whether `message` says a question its thread put to a peer came back with
/// no answer: queued as the peer's, though nobody wrote it.
fn came_unanswered(message: &QueuedMessage) -> bool {
    let Some(question) = message.id.strip_prefix(pill_record::PEER_ANSWER_MSG).and_then(|rest| rest.rsplit_once(':')).map(|(question, _)| question) else { return false };
    let Actor::Thread { thread: by } = &message.by else { return false };
    !message.text.starts_with(&pill_record::peer_answer_text(question, by.as_str(), true, ""))
}

/// What settling a fenced worker's failed message did
/// ([`Runner::settle_fenced_head`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FencedHead {
    /// It had none.
    None,
    /// It left the queue for good, or is refused until someone acts.
    Settled,
    /// Someone's message waits behind it already, and lets go of it as one
    /// that came later would: it runs, that message after it. Or it left the
    /// queue, and what it told durably of claims taken waits there.
    LetGo,
}

/// Whether `row` is a thread at rest, or waiting for room, whose last turn
/// stopped at a limit or an outage and put its message back at the head of
/// its queue, a claim of its ended (`ended`) since: what a restart settles
/// too ([`Runner::rebuild_limit_watch`]). Never one that failed on anything
/// else, whose message is the member's to send on once that is put right.
pub(super) fn left_head(row: &Thread, ended: Millis) -> bool {
    !matches!(row.state, ThreadState::Running | ThreadState::Archived)
        && failed_head(row).is_some()
        && row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Failed && ended >= last.at && last.reason.as_deref().and_then(stop_kind_of).is_some())
}

/// Whether `by` is a person: a member, or someone outside.
pub(super) fn is_person(by: &Actor) -> bool {
    matches!(by, Actor::Member { .. } | Actor::Outside { .. })
}

/// Whether a person's words wait on a thread whose row is `row`, wherever
/// the hub keeps them: its queue (by who sent each message, and whose words
/// are folded into it, `queued`: one per queued message, as the hub noted
/// them); the message its held turn's harness never read (`in_flight`, the
/// same); the message it is run again with (`again`, the same); or a steer
/// kept for its next message (`kept`). Then it is run whatever became of
/// its claims.
pub(super) fn person_waits_in(row: &Thread, queued: &[Folded], in_flight: Option<(&QueuedMessage, &Folded)>, again: Option<(&QueuedMessage, &Folded)>, kept: &[crate::orders::KeptOrder]) -> bool {
    let holds = |(message, folded): (&QueuedMessage, &Folded)| is_person(&message.by) || folded.senders.iter().any(is_person);
    person_queued(row)
        || queued.iter().any(|folded| folded.senders.iter().any(is_person))
        || in_flight.is_some_and(holds)
        || again.is_some_and(holds)
        || kept.iter().any(|kept| matches!(&kept.order, Order::Steer { by, ephemeral: false, .. } if is_person(by)))
}

/// Whether `message` is shown to be one of the hub's own run-again prompts
/// and nothing else (`prompts`, [`hub_prompt_rest_for`]: one or more of
/// them, and what a carry-on says of the asks its cut withdrew and of its
/// thread's jobs still going), whatever its id:
/// the hub's, on no line, with no files, nobody else's words folded into it
/// (`folded`, as the hub noted them; after a restart, by its sender alone,
/// and its text the prompt alone then holds nobody's words). A held turn's
/// unread message that is (a carry-on of the hub's, `folded-`, too) goes
/// with a fenced turn ([`Runner::fence_held`]); any other is put back.
pub(super) fn pure_run_again_content(prompts: &[&str], message: &QueuedMessage, folded: &Folded) -> bool {
    hubs_rest(prompts, message, folded).is_some_and(|rest| rest.is_empty())
}

/// What `message` says after the hub's run-again prompts it starts with,
/// where all of it is the hub's own: as [`pure_run_again_content`] has it,
/// which is one with nothing after them. None for any other message.
fn hubs_rest(prompts: &[&str], message: &QueuedMessage, folded: &Folded) -> Option<String> {
    let hubs = matches!(message.by, Actor::Hub) && message.via.is_none() && message.attachments.is_empty() && folded.senders.iter().all(|by| matches!(by, Actor::Hub));
    hub_prompt_rest_for(&message.text, prompts, false).filter(|_| hubs)
}

/// What `message`, the hub's own ([`hubs_rest`]), tells of claims taken
/// after its run-again prompts, where it says nothing else. None where it
/// says none of it, or anything more.
pub(super) fn claims_told_alone(prompts: &[&str], message: &QueuedMessage, folded: &Folded) -> Option<String> {
    hubs_rest(prompts, message, folded).filter(|rest| rest.split("\n\n").all(pill_record::tells_claim_revoked))
}

/// Whether `head`, a message a failed turn put back (`failed-`), is a pure
/// run-again prompt of the hub's ([`pure_run_again_content`]). Only such a
/// head is taken off a fenced worker's queue for good; any other is
/// refused, never deleted: it may hold a person's or a peer's words.
pub(super) fn pure_run_again(prompts: &[&str], head: &QueuedMessage, folded: &Folded) -> bool {
    head.id.starts_with(pill_record::FAILED) && pure_run_again_content(prompts, head, folded)
}

/// Whether a person's message (a member's, or someone outside's) waits in
/// `row`'s queue: it is run whatever became of the thread's claims.
pub(super) fn person_queued(row: &Thread) -> bool {
    row.queued.iter().any(|message| is_person(&message.by))
}

/// Whether a recovery resume bound to `epoch` is stale for `row`: the
/// record's last turn of the thread is no longer the one it was due to
/// resume from (a newer turn ran and ended since; that end decides what
/// comes next). An epoch that names no turn is never stale by it.
pub(super) fn resume_stale(epoch: &crate::limit_watch::ResumeEpoch, row: &Thread) -> bool {
    epoch.turn.is_some() && row.last_turn.as_ref().map(|last| last.turn.to_string()) != epoch.turn
}

/// Whether a wake of a waiting turn ([`Runner::on_resume_due`]) carrying
/// `sent` still holds, `kept` the epoch kept for the thread
/// ([`Runner::resume_epochs`]) and `resumed` the end its latest run again
/// is from. One bound to an epoch holds while that epoch is the one kept
/// and no newer run again overtook it ([`run_again_superseded`]); one with
/// none (a crash's backoff) holds only while no run again's epoch is kept,
/// whose own wake hands it.
pub(super) fn resume_wake_holds(sent: Option<&crate::limit_watch::ResumeEpoch>, kept: Option<&crate::limit_watch::ResumeEpoch>, resumed: Option<u64>) -> bool {
    match sent {
        Some(epoch) => !run_again_superseded(epoch, resumed) && kept == Some(epoch),
        None => kept.is_none(),
    }
}

/// Where a reboot's stagger hands `thread` at `due` ([`Runner::stagger`]),
/// waiting already until `kept_due` (if at all) bound to `kept_epoch`: none
/// where it waits as long already; else the epoch its wake carries, the
/// one kept, so the stagger never hands a run again past its fence.
pub(super) fn staggered_wake(kept_due: Option<tokio::time::Instant>, due: tokio::time::Instant, kept_epoch: Option<&crate::limit_watch::ResumeEpoch>) -> Option<Option<crate::limit_watch::ResumeEpoch>> {
    if kept_due.is_some_and(|kept| kept >= due) {
        return None;
    }
    Some(kept_epoch.cloned())
}

/// Whether a run again after a passing fault bound to `epoch` was overtaken
/// by a newer one (`resumed`: the end the thread's latest run again is from,
/// [`KeptResume`]): that one hands itself over.
pub(super) fn run_again_superseded(epoch: &crate::limit_watch::ResumeEpoch, resumed: Option<u64>) -> bool {
    resumed.is_some_and(|seq| seq > epoch.seq)
}

/// Whether a recovery resume of `thread`, parked while it held `claims`,
/// is fenced by `items` (the record's items): it held claims, none of them
/// (nor any other) is its own any longer, and no person's words wait on it
/// (`person`, [`person_waits_in`]).
pub(super) fn fenced_by(thread: &ThreadId, person: bool, claims: &[(pill_proto::ItemId, u64)], items: &[Item]) -> bool {
    !claims.is_empty() && !person && !crate::limit_watch::claims_still_held(claims, thread, items)
}

/// The claims a turn held again is tracked by: those it held when first
/// held (`first`), then each it holds now (`now`, [`Runner::open_claims_of`])
/// taken since, as it ran again, each claim (item and epoch) once. A claim
/// taken while it ran again is kept alive while it is held again, as the
/// first ones are; one of the first since settled stays (it is never
/// renewed: its epoch is no longer live).
pub(super) fn held_again_claims(first: &[(pill_proto::ItemId, u64)], now: Vec<(pill_proto::ItemId, u64)>) -> Vec<(pill_proto::ItemId, u64)> {
    let mut claims = first.to_vec();
    for claim in now {
        if !claims.contains(&claim) {
            claims.push(claim);
        }
    }
    claims
}

/// Whether a pickup of `thread` kept to take up (`pending`: a turn ended
/// while its node was away, a carry-on held, or one parked in its queue,
/// HC-R2) is fenced by `items` (the record's items) and `claims_ended` (when
/// each thread's last claim ended, [`crate::limit_watch::claims_ended_at`];
/// read only where needed, none where unread).
///
/// Never while a person's words wait on it (`person`, [`person_waits_in`]),
/// nor where the words folded into its carry-on or its turn's message are a
/// person's (`pending.by`, kept on disk across a restart). Kept with the
/// claims its thread held (`Some`): fenced as a run again is
/// ([`fenced_by`]), none of them nor any newer one its own any longer;
/// never where it held none. Kept with none known (`None`: a hub from
/// before they were kept wrote it, or its node went away while it held
/// none, a lease maybe lapsing in the moments before): fenced only where it
/// holds no open claim now and its last claim ended at or after
/// [`pickup_claims_since`], so a claim settled in an earlier, finished turn
/// never fences it.
pub(super) fn pickup_fenced(thread: &ThreadId, person: bool, pending: &crate::transcripts::PendingRecovery, items: &[Item], claims_ended: Option<&HashMap<ThreadId, Millis>>, away_ms: u64) -> bool {
    // Someone's message whose turn never began (HC-R2 FU-2 `unstarted`)
    // is no pickup of the hub's: it is never fenced, whatever its claims.
    if person || pending.unstarted || pending.by.as_ref().is_some_and(is_person) {
        return false;
    }
    match &pending.claims {
        Some(claims) => fenced_by(thread, false, claims, items),
        None => {
            let since = pickup_claims_since(pending, away_ms);
            crate::limit_watch::open_claims(items, thread).is_empty() && claims_ended.and_then(|ended| ended.get(thread)).is_some_and(|ended| *ended >= since)
        }
    }
}

/// From when a claim's end fences a pickup kept with no claims known
/// ([`pickup_fenced`]): `away_ms` before it was kept. A turn ended as its
/// node went away was kept `away_ms` after the node went, its turn open on
/// that node before then, so a claim that ended since ended while that
/// very turn was under way (a lease lapsing while nobody could renew it).
/// A pickup kept by a hub from before claims were kept is read the same.
pub(super) fn pickup_claims_since(pending: &crate::transcripts::PendingRecovery, away_ms: u64) -> Millis {
    pending.at.saturating_sub(away_ms.min(i64::MAX as u64) as Millis)
}

/// Whether a pickup (`pending`) could be fenced at all ([`pickup_fenced`]):
/// never someone's unbegun message, words folded in by a person, or one
/// kept holding no claim.
pub(super) fn pickup_fenceable(pending: &crate::transcripts::PendingRecovery) -> bool {
    !pending.unstarted && !pending.by.as_ref().is_some_and(is_person) && !pending.claims.as_ref().is_some_and(Vec::is_empty)
}

/// Each scope's newest hidden thread ([`newest_check_ins`]), for the
/// scopes of the check-ins and workers among `rows` alone: each such
/// scope's threads made from its oldest one among them on, read through an
/// index (`after`, [`pill_record::SqliteStore::threads_of_scope_after`]),
/// never every thread of the workspace, nor of the project for an item's or
/// an outcome's worker. Whether one of `rows` is superseded
/// ([`superseded_check_in`]) reads the same as from every thread: only a
/// newer one of its own scope, in its own project, stands in for it.
pub(super) fn newest_check_ins_among<'a, E>(rows: impl IntoIterator<Item = &'a Thread>, mut after: impl FnMut(&pill_proto::ProjectId, &pill_proto::ReactionScope, &ThreadId) -> Result<Vec<Thread>, E>) -> Result<HashMap<WorkerScope, ThreadId>, E> {
    let mut oldest: std::collections::BTreeMap<WorkerScope, ThreadId> = std::collections::BTreeMap::new();
    let mut found: Vec<Thread> = Vec::new();
    for row in rows {
        let Some(scope) = worker_scope(row) else { continue };
        let first = oldest.entry(scope).or_insert_with(|| row.id.clone());
        if row.id.as_str() < first.as_str() {
            *first = row.id.clone();
        }
        found.push(row.clone());
    }
    for ((project, scope), first) in &oldest {
        found.extend(after(project, scope, first)?);
    }
    Ok(newest_check_ins(&found))
}

/// What a batch of pickups ([`Runner::claims_for`]) reads of the record
/// ([`claims_scope`]): the open claims of each thread that could be fenced,
/// by their index, and, where one was kept with no claims known, when the
/// claims of those threads that ended since the earliest such pickup's
/// [`pickup_claims_since`] ended (`ended`, by the index on an item's newest
/// ended claim): never every item (#46938).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ClaimsScope {
    pub(super) threads: Vec<ThreadId>,
    pub(super) ended: Option<(Vec<ThreadId>, Millis)>,
}

/// How a batch of pickups (`batch`) is checked against the record's items
/// ([`Runner::claims_for`]): `None` where none could be fenced (nothing is
/// read); else each fenceable pickup's thread, once, whose open claims, by
/// their index, say it (Review 2 Minor 3); and, where one was kept with no
/// claims known, its thread among those whose claim ends are read, from
/// the earliest such pickup's [`pickup_claims_since`] (`away_ms` before it
/// was kept) on: a later pickup's fence reads the same of them, since a
/// thread's newest end at or after its own time is at or after that one.
pub(super) fn claims_scope<'a>(batch: impl IntoIterator<Item = (&'a ThreadId, &'a crate::transcripts::PendingRecovery)>, away_ms: u64) -> Option<ClaimsScope> {
    let mut threads: Vec<ThreadId> = Vec::new();
    let mut ended: Option<(Vec<ThreadId>, Millis)> = None;
    for (thread, pending) in batch.into_iter().filter(|(_, pending)| pickup_fenceable(pending)) {
        if !threads.contains(thread) {
            threads.push(thread.clone());
        }
        if pending.claims.is_none() {
            let since = pickup_claims_since(pending, away_ms);
            let (of, from) = ended.get_or_insert_with(|| (Vec::new(), since));
            if !of.contains(thread) {
                of.push(thread.clone());
            }
            *from = (*from).min(since);
        }
    }
    (!threads.is_empty()).then_some(ClaimsScope { threads, ended })
}

/// The record's claims, read once for a batch of pickups ([`claims_scope`]):
/// the open items claimed by the batch's threads (`items`), and when each
/// of its threads kept with no claims known had its newest claim end, of
/// those that ended since the batch's earliest such pickup's time
/// (`ended`). Without `ended` (only pickups kept with their claims were
/// read for), a pickup kept with no claims known is never fenced on it.
pub(super) struct ClaimsNow {
    pub(super) items: Vec<Item>,
    ended: Option<HashMap<ThreadId, Millis>>,
}

impl ClaimsNow {
    /// Every item, as one read of them all says it: when claims ended worked
    /// out from all of them.
    #[cfg(test)]
    pub(super) fn of(items: Vec<Item>) -> Self {
        let ended = crate::limit_watch::claims_ended_at(&items);
        Self { items, ended: Some(ended) }
    }

    /// Only the open items claimed by a batch's threads ([`claims_scope`]).
    #[cfg(test)]
    pub(super) fn claimed(items: Vec<Item>) -> Self {
        Self { items, ended: None }
    }

    /// The open items claimed by a batch's threads, and when its threads'
    /// newest claims ended since its time ([`claims_scope`]).
    pub(super) fn read(items: Vec<Item>, ended: Option<HashMap<ThreadId, Millis>>) -> Self {
        Self { items, ended }
    }

    /// Whether when claims ended was read.
    #[cfg(test)]
    pub(super) fn ends_read(&self) -> bool {
        self.ended.is_some()
    }

    /// Whether `pending` of `thread` is fenced ([`pickup_fenced`]).
    pub(super) fn fences(&self, thread: &ThreadId, person: bool, pending: &crate::transcripts::PendingRecovery, away_ms: u64) -> bool {
        // Read for claimed threads alone: when claims ended is unknown.
        if self.ended.is_none() && pending.claims.is_none() {
            return false;
        }
        let ended = pending.claims.is_none().then_some(self.ended.as_ref()).flatten();
        pickup_fenced(thread, person, pending, &self.items, ended, away_ms)
    }
}

/// What [`Runner::pickup_fence_check`] found of a pickup's fence, by one
/// read of the record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PickupCheck {
    /// Fenced: its worker's claims settled or were taken back.
    Fenced,
    /// Verified clear, with the open claims (item and epoch) its thread
    /// held in the read that said so.
    Clear(Vec<(pill_proto::ItemId, u64)>),
}

impl PickupCheck {
    pub(super) fn of(fenced: bool, open: Vec<(pill_proto::ItemId, u64)>) -> Self {
        if fenced { Self::Fenced } else { Self::Clear(open) }
    }
}

/// The claims a pickup kept with none known (`pending.claims` `None`: the
/// grace window as its node went away, or a hub from before they were
/// kept) is kept with from now on, once `check` verified it clear of its
/// fence ([`PickupCheck::Clear`]): the open claims its thread held in that
/// very read (`Some` of none for a thread that held none), so every later
/// look reads its thread's own claims by their index, or nothing, never
/// every item again (Review 1 Minor 1). Never read a second time: a claim
/// taken after the cut that settles between the check and the pin (the
/// record written meanwhile: a crash counted, the carry-on queued) would be
/// pinned as none, and the pickup never fenced again (Review 2 Residual 1).
/// `None` (kept unknown) where it was not verified, where it was kept with
/// its claims already, or where the record did not answer: never pinned on
/// a guess.
pub(super) fn pinned_claims(pending: &crate::transcripts::PendingRecovery, check: Option<&PickupCheck>) -> Option<Vec<(pill_proto::ItemId, u64)>> {
    match check {
        Some(PickupCheck::Clear(open)) if pending.claims.is_none() => Some(open.clone()),
        _ => None,
    }
}

/// The claims of `thread` that a limit watch let go of it
/// ([`crate::limit_watch::LetGo`]) leaves stuck, each with its epoch: those
/// it held when it stopped (`captured`), still open, still its own at that
/// epoch and still live. A claim settled, reclaimed, taken again or lapsed
/// since is nobody's to say stuck for it.
pub(super) fn let_go_stuck_claims(items: &[Item], thread: &ThreadId, captured: &[(pill_proto::ItemId, u64)], now: Millis) -> Vec<(pill_proto::ItemId, u64)> {
    items
        .iter()
        .filter(|item| item.state == ItemState::Open)
        .filter_map(|item| {
            let claim = item.claim.as_ref().filter(|claim| claim.thread == *thread && claim.lease_until > now)?;
            captured.contains(&(item.id.clone(), claim.epoch)).then(|| (item.id.clone(), claim.epoch))
        })
        .collect()
}

/// Why an item whose worker a limit watch let go is stuck: what stopped it,
/// on which model, why nothing resumes it now, and that its claim is still
/// held. Shown as it is, in plain text, in a status chip or a tooltip: one
/// short line, no markup.
pub(super) fn let_go_reason(gone: &crate::limit_watch::LetGo) -> String {
    use crate::limit_watch::{LetGoWhy, StopKind, MOST_AUTO_RESUMES};
    let what = match gone.kind {
        StopKind::Limit => "at a usage or capacity limit",
        StopKind::Outage => "on a provider outage",
    };
    let on = gone.model.as_deref().map(|model| format!(" on {model}")).unwrap_or_default();
    let why = match gone.why {
        LetGoWhy::Spent => format!(" after {MOST_AUTO_RESUMES} automatic resumes"),
        LetGoWhy::Expired => " for longer than the hub waits".to_owned(),
        LetGoWhy::Refused => format!(", refused for good by {}'s account broker", gone.harness),
    };
    format!("Worker stopped {what}{on}{why}; claim still held")
}

/// How long before its lease ends a live claim of a waiting thread is
/// renewed by the hub ([`Runner::queue_parked_claim_renewals`]): one parked
/// on a usage limit or a passing overload (held, or stopped and watched) on
/// the limit watch's periodic look, and that one or any other the
/// orphaned-claim sweep keeps alive (waiting on a job whose end wakes it, or
/// on its role's room: [`Runner::keep_held_claims_alive`]) on that sweep,
/// each using at least twice its own period: a worker that waits never loses
/// its live claim to its lease lapsing.
pub(super) const LIMIT_LEASE_RENEW_MARGIN_MS: Millis = 10 * 60 * 1_000;

/// How long before its lease ends a live claim of a held turn run again
/// is renewed for the default lease ([`Runner::on_retry`]): the default
/// lease less the keepalive's margin, so the run starts with at least 20
/// minutes on each, and one a waker topped up moments before (well within
/// the 10 minutes that leaves) is not written twice in a row.
pub(super) const RUN_AGAIN_RENEW_MARGIN_MS: Millis = pill_proto::command::DEFAULT_ITEM_LEASE_MS - LIMIT_LEASE_RENEW_MARGIN_MS;

/// The lease a periodic keepalive (looking every `period_ms`, renewing a
/// claim with at most `margin_ms` left) renews a parked thread's claim
/// for: the default lease, or the margin and one period more where those
/// are longer (for a period `P` at the callers' margin
/// `m = max(10 min, 2P)`: `P > 10 min`, where `m = 2P` and
/// `m + P > 30 min`), never past the longest lease (`MAX_ITEM_LEASE_MS`,
/// 72 h, which the record would cut it to anyway). At that margin, for
/// `P <= 24 h` a renewed claim still has at least the margin left at the
/// next look; for `24 h < P < 72 h` the 72 h cap leaves it less than the
/// margin, though still live, at the next look. For every `P < 72 h` it
/// never lapses between two looks and every renewal moves its lease on
/// (none is a write that changes nothing).
pub(super) fn parked_renewal_lease(margin_ms: Millis, period_ms: Millis) -> Millis {
    use pill_proto::command::{DEFAULT_ITEM_LEASE_MS, MAX_ITEM_LEASE_MS};
    DEFAULT_ITEM_LEASE_MS.max(margin_ms.saturating_add(period_ms)).min(MAX_ITEM_LEASE_MS)
}

/// The claims of `thread` the hub renews while it waits (on a limit, a job
/// whose end wakes it, its role's room), each with its epoch and the lease
/// it has now: open items it holds whose lease is still live (a lapsed one
/// is never revived) and ends within `margin_ms`; with `tracked_epochs`,
/// only the claims (item and epoch) it held when it was parked, so a claim
/// settled, reclaimed or taken again since is never touched.
pub(super) fn claims_needing_limit_renewal(
    items: &[Item],
    thread: &ThreadId,
    tracked_epochs: Option<&[(pill_proto::ItemId, u64)]>,
    now: Millis,
    margin_ms: Millis,
) -> Vec<(pill_proto::ItemId, u64, Millis)> {
    items
        .iter()
        .filter(|item| item.state == ItemState::Open)
        .filter_map(|item| {
            let claim = item.claim.as_ref()?;
            let due = claim.thread == *thread && claim.lease_until > now && claim.lease_until.saturating_sub(now) <= margin_ms;
            let tracked = tracked_epochs.is_none_or(|tracked| tracked.contains(&(item.id.clone(), claim.epoch)));
            (due && tracked).then(|| (item.id.clone(), claim.epoch, claim.lease_until))
        })
        .collect()
}

/// Whether `thread` holds an open item's claim among `items`.
pub(super) fn holds_claim(items: &[Item], thread: &ThreadId) -> bool {
    items.iter().any(|item| item.state == ItemState::Open && item.claim.as_ref().is_some_and(|claim| &claim.thread == thread))
}

/// What a recovery drain does with a stopped thread whose row is `row`
/// (none: gone), stopped holding `claims`, by `items` and the newest
/// project check-ins (`newest`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum StoppedDrain {
    /// Let go as a person acting would (gone, archived, every claim it held
    /// settled): its count of automatic resumes starts again.
    Forget(&'static str),
    /// It runs again by something else: let go, its count kept.
    Drop(&'static str),
    /// A project check-in a newer one stands in for: let go, its failed
    /// message refused.
    Superseded,
    /// Resumed, in this place of the drain.
    Wake(crate::limit_watch::RecoveryPriority),
}

/// [`StoppedDrain`] of one stopped thread, a person's words waiting on it
/// or not (`person`).
pub(super) fn stopped_drain(row: Option<&Thread>, person: bool, claims: &[(pill_proto::ItemId, u64)], items: &[Item], newest: &HashMap<WorkerScope, ThreadId>) -> StoppedDrain {
    let Some(row) = row else { return StoppedDrain::Forget("it is gone") };
    match row.state {
        ThreadState::Archived => return StoppedDrain::Forget("it was archived"),
        ThreadState::Running => return StoppedDrain::Drop("it runs again"),
        _ => {}
    }
    if superseded_check_in(row, newest) {
        return StoppedDrain::Superseded;
    }
    if fenced_by(&row.id, person, claims, items) {
        return StoppedDrain::Forget(CLAIMS_SETTLED);
    }
    StoppedDrain::Wake(crate::limit_watch::recovery_priority(&row.origin, person, holds_claim(items, &row.id)))
}

/// A held turn's place in a recovery drain, by its row (none: not read, as
/// claimed work) and whether a person's words wait on it (`person`).
pub(super) fn held_priority(row: Option<&Thread>, person: bool, items: &[Item]) -> crate::limit_watch::RecoveryPriority {
    row.map_or(crate::limit_watch::RecoveryPriority::Claimed, |row| crate::limit_watch::recovery_priority(&row.origin, person, holds_claim(items, &row.id)))
}

/// Why a worker parked on a watch is let go once its claims are gone.
pub(super) const CLAIMS_SETTLED: &str = "every claim it held settled or was taken back while it waited";

/// Whether `event` changes the routing or pill-router: every watch's.
pub(super) fn routing_changed(event: &Event) -> bool {
    matches!(event.kind, EventKind::WorkspaceRoutingSet | EventKind::PillRouterSet)
}

/// Whether `event` is of an account's or a model's state a watch may
/// look again for.
pub(super) fn watch_touched(event: &Event) -> bool {
    matches!(event.row.kind, RowKind::Account | RowKind::Model) && matches!(event.kind, EventKind::ModelStateSet | EventKind::AccountStateSet | EventKind::AccountRead | EventKind::AccountAdded | EventKind::AccountUpdated)
}

/// The watches `events` have look again, each with whether any of them
/// says its harness serves again (`back`), from `watched` (each harness's
/// watch and the models its threads run on) and `serving` (the accounts
/// that serve each of those models). A model's event is the watches' whose
/// threads run on it; an account's, the watches' whose models it serves
/// (an account added serves whatever it serves: every watch's). The
/// routing or pill-router changing is every watch's, and `back`.
pub(super) fn watches_to_look(events: &[Event], watched: &[(String, std::collections::BTreeSet<String>)], serving: &HashMap<String, Vec<String>>) -> Vec<(String, bool)> {
    let routing = events.iter().any(routing_changed);
    let touched: Vec<&Event> = events.iter().filter(|event| watch_touched(event)).collect();
    let mut out = Vec::new();
    for (harness, models) in watched {
        let mine = |event: &Event| match event.row.kind {
            RowKind::Model => models.contains(&event.row.id),
            RowKind::Account => event.kind == EventKind::AccountAdded || models.iter().any(|model| serving.get(model).is_some_and(|accounts| accounts.contains(&event.row.id))),
            _ => false,
        };
        let relevant: Vec<&&Event> = touched.iter().filter(|event| mine(event)).collect();
        if !routing && relevant.is_empty() {
            continue;
        }
        out.push((harness.clone(), routing || relevant.iter().any(|event| serves_again(event))));
    }
    out.sort();
    out
}

/// A watch: its harness, the models its threads run on, and whether any
/// of them runs on a model that is not known.
pub(super) type Watched = (String, std::collections::BTreeSet<String>, bool);

/// The watches of harnesses put on pill-router (B133) apart from the
/// others, by how `routing` and `accounts` have each harness signed in.
pub(super) fn split_pill_router_watches(
    watched: Vec<Watched>,
    routing: &pill_proto::Routing,
    accounts: &[pill_proto::Account],
) -> (Vec<Watched>, Vec<Watched>) {
    watched.into_iter().partition(|(harness, _, _)| match pill_proto::api::chosen_sources(harness, routing) {
        // Several sources: its watch goes by pill-router's word only where
        // pill-router is all it runs on.
        Some(_) => pill_proto::api::only_on_pill_router(harness, routing),
        None => pill_proto::api::harness_auth(harness, routing, accounts) == pill_proto::api::EffectiveAuth::PillRouter,
    })
}

/// The model pill-router routes under `name`: by its id, else by one of
/// its aliases.
pub(super) fn pill_router_model<'a>(
    pill_router: &'a pill_proto::api::PillRouter,
    name: &str,
) -> Option<&'a pill_proto::api::PillRouterModel> {
    pill_router.models.get(name).or_else(|| {
        pill_router
            .models
            .values()
            .find(|model| model.aliases.iter().any(|alias| alias == name))
    })
}

/// The watches of harnesses put on pill-router that `events` have look
/// again, each with what they say serves again (B133). An account's or a
/// model's row says nothing of pill-router's capacity: never one of these.
/// The routing or pill-router changing, or pill-router answering ok again
/// (`recovered`), is every one's, for the whole harness. Pill-router
/// serving a model again (`available_again`), or a model turned on, is the
/// watch's whose threads run on it, for that model alone (by the names its
/// threads give it); where a thread's model is not known, any model
/// pill-router routes for that harness (never another harness's). A look
/// that found nothing new is none's: no look, so no loop of looks and syncs.
pub(super) fn pill_router_watches_to_look(
    events: &[Event],
    watched: &[Watched],
    pill_router: Option<&pill_proto::api::PillRouter>,
) -> Vec<(String, BackScope)> {
    let routing = events.iter().any(routing_changed);
    let mut out = Vec::new();
    for (harness, models, unknown) in watched {
        let own = pill_proto::api::harness_id(harness);
        // The names its threads give the model pill-router routes as `id`
        // (its id, or an alias of it), and `id` itself where a thread's
        // model is not known and pill-router routes `id` for the harness.
        let scope_of = |id: &serde_json::Value| {
            let Some(id) = id.as_str() else {
                return BackScope::None;
            };
            let routed = pill_router.and_then(|pr| pill_router_model(pr, id));
            let mut names: std::collections::BTreeSet<String> = models
                .iter()
                .filter(|name| {
                    name.as_str() == id
                        || pill_router
                            .and_then(|pr| pill_router_model(pr, name))
                            .is_some_and(|m| m.id == id)
                })
                .cloned()
                .collect();
            let for_harness = routed.is_some_and(|m| {
                m.harnesses.is_empty()
                    || m.harnesses
                        .iter()
                        .any(|h| pill_proto::api::harness_id(h) == own)
            });
            if *unknown && for_harness {
                names.insert(id.to_owned());
            }
            if names.is_empty() {
                BackScope::None
            } else {
                BackScope::Models(names)
            }
        };
        let mut back = BackScope::of(routing);
        for event in events {
            match event.kind {
                EventKind::PillRouterSynced if event.detail["recovered"] == true => {
                    back.merge(BackScope::All);
                }
                EventKind::PillRouterSynced => {
                    for id in event.detail["available_again"]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        back.merge(scope_of(id));
                    }
                }
                EventKind::PillRouterModelSet if event.detail["enabled"] == true => {
                    back.merge(scope_of(&event.detail["model"]));
                }
                _ => {}
            }
        }
        if back.is_back() {
            out.push((harness.clone(), back));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// What pill-router says of a harness's watch on it (B133), and whether
/// pill-router is to be looked at again now (`nudge`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PillRouterLook {
    pub(super) probe: LimitProbe,
    pub(super) nudge: bool,
}

/// Whether a harness put on pill-router has capacity again for the
/// watched `models` (none named: its threads' models are not known), by
/// what pill-router said at the last look, never by the accounts' or
/// models' rows of the record (those are not what it serves on). Not
/// connected, off, or not answering: none. A model it serves (on and
/// available): woken where a change says it serves again (`back`: the
/// whole harness, or that model by name), else one thread on such a model
/// goes first once any known reset is past (a 429 while it says it serves
/// is the canary's to try, with its backoff). A model it does not serve,
/// or does not route: none, and pill-router is looked at again on a
/// periodic look (never on one a change asked, so no loop; never for a
/// model the member turned off, which no look turns on).
pub(super) fn pill_router_probe(
    harness: &str,
    pill_router: Option<&pill_proto::api::PillRouter>,
    models: &[String],
    back: &BackScope,
    periodic: bool,
    reset_passed: bool,
) -> PillRouterLook {
    let waiting = |nudge: bool| PillRouterLook {
        probe: LimitProbe::Waiting,
        nudge: nudge && periodic,
    };
    let Some(pr) = pill_router.filter(|pr| pr.enabled) else {
        return waiting(false);
    };
    if pr.status.as_ref().is_none_or(|status| !status.ok) {
        return waiting(true);
    }
    if models.is_empty() {
        let id = pill_proto::api::harness_id(harness);
        let serves = pr.models.values().any(|m| {
            m.enabled
                && m.available
                && (m.harnesses.is_empty()
                    || m.harnesses
                        .iter()
                        .any(|h| pill_proto::api::harness_id(h) == id))
        });
        if !serves {
            return waiting(true);
        }
        let probe = if back.is_back() {
            LimitProbe::Recovered("pill-router has capacity again".into(), None)
        } else if reset_passed {
            LimitProbe::Unverified
        } else {
            LimitProbe::Waiting
        };
        return PillRouterLook {
            probe,
            nudge: false,
        };
    }
    let (serving, unavailable): (Vec<&String>, Vec<&String>) = models
        .iter()
        .partition(|name| pill_router_model(pr, name).is_some_and(|m| m.enabled && m.available));
    let nudge = periodic
        && unavailable
            .iter()
            .any(|name| pill_router_model(pr, name).is_none_or(|m| m.enabled));
    // Woken: the models served that a change says serve again, never one
    // it did not name (another model turned on says nothing of a 429).
    let recovered: Vec<String> = serving
        .iter()
        .filter(|name| match back {
            BackScope::None => false,
            BackScope::All => true,
            BackScope::Models(named) => named.contains(**name),
        })
        .map(|name| (*name).clone())
        .collect();
    let probe = if !recovered.is_empty() {
        LimitProbe::RecoveredOn(recovered)
    } else if !serving.is_empty() && reset_passed {
        LimitProbe::UnverifiedOn(serving.into_iter().cloned().collect())
    } else {
        LimitProbe::Waiting
    };
    PillRouterLook { probe, nudge }
}

/// Whose threads a canary of a harness put on pill-router that got through
/// wakes (B133): those on the watched `models` pill-router serves now (on
/// and available), and those whose model is not known where it serves the
/// harness any model. A canary on one model says nothing of another that
/// pill-router says it cannot serve. Not connected, off, or not answering
/// ok: nobody.
pub(super) fn pill_router_canary_scope(
    harness: &str,
    pill_router: Option<&pill_proto::api::PillRouter>,
    models: &std::collections::BTreeSet<String>,
) -> (std::collections::BTreeSet<String>, bool) {
    let Some(pr) = pill_router.filter(|pr| pr.enabled && pr.status.as_ref().is_some_and(|s| s.ok))
    else {
        return (Default::default(), false);
    };
    let serves = |m: &pill_proto::api::PillRouterModel| m.enabled && m.available;
    let allowed = models
        .iter()
        .filter(|name| pill_router_model(pr, name).is_some_and(serves))
        .cloned()
        .collect();
    let id = pill_proto::api::harness_id(harness);
    let wake_unknown = pr.models.values().any(|m| {
        serves(m)
            && (m.harnesses.is_empty()
                || m.harnesses
                    .iter()
                    .any(|h| pill_proto::api::harness_id(h) == id))
    });
    (allowed, wake_unknown)
}

/// What a harness's usage-limit watch found on a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LimitProbe {
    /// It has capacity again, as someone who knows says (why), for one
    /// model where it says so of one alone: every thread waiting on it (on
    /// that model) is woken.
    Recovered(String, Option<String>),
    /// pill-router serves each of these models again: the threads waiting
    /// on each (and those whose model is not known) are woken (B133).
    RecoveredOn(Vec<String>),
    /// The thread sent first is answering: the others follow it, those
    /// pill-router serves alone where the harness is on it (B133).
    CanaryAnswering(String),
    /// It may have: one thread goes first.
    Unverified,
    /// It may have on these models alone: one thread on one of them (or
    /// whose model is not known) goes first, never one on another (B133).
    UnverifiedOn(std::collections::BTreeSet<String>),
    /// Not yet, or the answer is on its way.
    Waiting,
}

impl Runner {
    // ------------------------------------------------ usage-limit watches

    /// How often a harness's usage-limit watch looks again.
    pub(super) fn limit_watch_every(&self) -> Duration {
        Duration::from_millis(self.config.limit_watch_ms.max(crate::limit_watch::LEAST_WATCH_MS))
    }

    /// The harness a thread runs in, by its watch's key: its row's, else
    /// the hub's default.
    pub(super) async fn watched_harness(&self, thread: &ThreadId) -> Option<(Thread, String)> {
        let row = self.thread(thread).await?;
        let harness = row.harness.clone().or_else(|| self.config.harness.clone())?;
        Some((row, crate::limit_watch::harness_key(&harness)))
    }

    /// What a change to a harness's watch says in the hub's log, and the
    /// first look of a watch that just began.
    pub(super) fn watch_lifecycle(&self, harness: &str, lifecycle: crate::limit_watch::Lifecycle, thread: &ThreadId) {
        use crate::limit_watch::Lifecycle;
        match lifecycle {
            Lifecycle::Started(generation) => {
                eprintln!("pill-hub: started the usage-limit watch of {harness}: thread {thread} waits on it; looking every {}s", self.limit_watch_every().as_secs());
                self.later(self.limit_watch_every(), Msg::LimitWatch { harness: harness.to_owned(), generation, periodic: true, back: false });
            }
            Lifecycle::Joined => eprintln!("pill-hub: thread {thread} joined the usage-limit watch of {harness}"),
            Lifecycle::Stopped => eprintln!("pill-hub: stopped the usage-limit watch of {harness}: nothing waits on it"),
            Lifecycle::Unchanged => {}
        }
    }

    /// A held turn of `thread` waits on its harness's capacity.
    pub(super) async fn watch_held(&mut self, thread: &ThreadId) {
        let Some((row, harness)) = self.watched_harness(thread).await else { return };
        let lifecycle = self.limit_watch.join_held(&harness, thread, row.model.as_deref(), self.clock.now());
        self.watch_lifecycle(&harness, lifecycle, thread);
    }

    /// `thread`'s turn, ended at `seq`, failed for good at a limit: its
    /// harness's watch resumes it once the harness has capacity again.
    /// `error` is read for a limit (and its reset) unless `limited` says so
    /// already; a reset it names counts from `stopped_at` where given (the
    /// turn stopped then), else from now. Never a turn someone stopped.
    pub(super) async fn watch_stopped(&mut self, thread: &ThreadId, seq: u64, error: &str, limited: bool, stopped_at: Option<Millis>) {
        self.watch_stopped_holding(thread, seq, error, limited, stopped_at, None).await;
    }

    /// [`Runner::watch_stopped`], keeping `claims` (the item claims its
    /// thread held when its turn was first held) where given, else those it
    /// holds now; and the record's last turn of it now (the one that just
    /// ended, or for a turn refused before it began, the one before), so a
    /// later resume can tell a newer turn ran since.
    pub(super) async fn watch_stopped_holding(&mut self, thread: &ThreadId, seq: u64, error: &str, limited: bool, stopped_at: Option<Millis>, claims: Option<Vec<(pill_proto::ItemId, u64)>>) {
        use crate::limit_watch::StopKind;
        let Some(kind) = (if limited { Some(StopKind::Limit) } else { stop_kind_of(error) }) else { return };
        let Some((row, harness)) = self.watched_harness(thread).await else { return };
        if row.state == ThreadState::Archived || stop_asked_for(self.stop_asked.get(thread), row.turn.as_ref()) {
            return;
        }
        let now = self.clock.now();
        let from = stopped_at.filter(|at| *at <= now).unwrap_or(now);
        let reset_at = retry_after_at(error, from).map(|after| from.saturating_add(after.as_millis().min(i64::MAX as u128) as Millis));
        let node = self.transcripts.view(thread).and_then(|view| view.node);
        let claims = match claims {
            Some(claims) => claims,
            None => self.open_claims_of(thread).await,
        };
        let turn = row.last_turn.as_ref().map(|last| last.turn.to_string());
        let carry_on = self.stop_carries_on(&row, seq, error).await;
        let stopped = crate::limit_watch::LimitStopped::of_kind(kind, now, reset_at, seq, row.model.clone(), node).with_claims(claims).with_turn(turn).with_carry_on(carry_on);
        let lifecycle = self.limit_watch.stop_limited(&harness, thread, stopped);
        self.tell_let_go().await;
        let what = match kind {
            StopKind::Limit => "at a limit",
            StopKind::Outage => "by a provider outage",
        };
        if self.limit_watch.harness_of(thread).is_none() {
            eprintln!("pill-hub: thread {thread} stopped {what} again after {} automatic resumes (or past its watch); it waits for a person", crate::limit_watch::MOST_AUTO_RESUMES);
            return;
        }
        let when = reset_at.map_or_else(|| "with no reset named".to_owned(), |at| format!("resetting in {}s", u64::try_from(at.saturating_sub(now)).unwrap_or(0) / 1_000));
        match kind {
            StopKind::Limit => eprintln!("pill-hub: thread {thread} stopped at a limit on {harness} ({when}); it is resumed once {harness} has capacity again"),
            StopKind::Outage => eprintln!("pill-hub: thread {thread} stopped by a provider outage on {harness} ({when}); it is resumed once a thread sent first gets through"),
        }
        self.watch_lifecycle(&harness, lifecycle, thread);
    }

    /// Whether the harness's session of `row`'s turn, stopped at `seq` on
    /// `error`, has something to carry on with, its queue empty: its
    /// harness wrote the prompt into it, or wrote anything of its own, or
    /// the run that stopped was itself told to carry on ([`run_again_of`]),
    /// an earlier run of the turn having read the message: never one that
    /// carried the message still unread, put back since or, where that
    /// failed, still kept as unread. A turn refused before it reached a node (`seq` 0) has only
    /// the run again the hub still keeps for it: a new message refused says
    /// nothing of the session, whatever an earlier turn left there.
    async fn stop_carries_on(&self, row: &Thread, seq: u64, error: &str) -> bool {
        let thread = &row.id;
        if seq == 0 {
            return self.again.contains_key(thread);
        }
        if self.end_wrote(thread, seq, error).await {
            return true;
        }
        let Some(view) = self.transcripts.view(thread) else { return false };
        let Some(turn) = row.last_turn.as_ref().map(|last| &last.turn) else { return false };
        let put_back = failed_head(row).is_some() || self.refused.get(thread).is_some_and(|head| head.starts_with(pill_record::FAILED));
        let unread = view.retry.as_ref().is_some_and(|kept| kept.turn == turn.as_str() && kept.unread.is_some());
        run_again_of(&view.sent, turn).is_some() && !put_back && !unread
    }

    /// Whether the run of `thread` that ended at `seq` left its prompt or
    /// anything of its harness's own in the session. Read with the error its
    /// end was written with, `error` where that end cannot be read: words
    /// the hub added since (how long it was held) never make a streamed
    /// error look like something written.
    async fn end_wrote(&self, thread: &ThreadId, seq: u64, error: &str) -> bool {
        let end = self.failed_end(thread, seq).await;
        if end.as_ref().is_some_and(|end| end.prompt_persisted) {
            return true;
        }
        let said = end.and_then(|end| end.error);
        self.ended_run_wrote(thread, seq, Some(said.as_deref().unwrap_or(error))).await
    }

    /// The failed end stored at `seq` of `thread`, where there is one.
    async fn failed_end(&self, thread: &ThreadId, seq: u64) -> Option<FailedEnd> {
        let before = seq.checked_sub(1)?;
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        tokio::task::spawn_blocking(move || {
            let pieces = transcripts.read(&id, before, 1, false).ok()?;
            pieces.into_iter().find(|piece| piece.seq == seq).and_then(|piece| match piece.turn {
                Some(wire::TurnMark::Ended { outcome: TurnOutcome::Failed, error, prompt_persisted, .. }) => Some(FailedEnd { error, prompt_persisted }),
                _ => None,
            })
        })
        .await
        .ok()
        .flatten()
    }

    /// [`Runner::stop_carries_on`] after a restart, for the last turn of
    /// `row`, `last`, nothing queued on it: from what was last handed to its
    /// node, where that was for this very turn ([`sent_names_turn`]), and the
    /// ends its node wrote. Told to carry on, its harness had the message;
    /// else its last run left something in the session, or, a held turn's
    /// run again, one of the runs before it did.
    async fn kept_stop_carries_on(&self, row: &Thread, last: &pill_proto::TurnOver) -> bool {
        let Some(view) = self.transcripts.view(&row.id).filter(|view| sent_names_turn(&view.sent, &last.turn)) else { return false };
        let again = run_again_of(&view.sent, &last.turn);
        if again == Some(RunAgain::CarryOn) {
            return true;
        }
        let Some(end) = self.failed_end(&row.id, view.ended_seq).await else { return false };
        let Some(error) = end.error.filter(|error| stop_kind_of(error).is_some()) else { return false };
        if end.prompt_persisted || self.ended_run_wrote(&row.id, view.ended_seq, Some(&error)).await {
            return true;
        }
        let Some(RunAgain::Held { seq, tries }) = again else { return false };
        let (transcripts, id) = (self.transcripts.clone(), row.id.clone());
        tokio::task::spawn_blocking(move || {
            let after = seq.saturating_sub(HELD_RUNS_MOST);
            transcripts.read(&id, after, (seq - after) as usize, false).is_ok_and(|pieces| held_runs_wrote(&pieces, seq, tries))
        })
        .await
        .unwrap_or(false)
    }

    /// Whether a turn of `thread` that failed on `error` is to be waited out
    /// by its harness's watch ([`Runner::watch_stopped`]): a limit or a
    /// provider outage, on a harness known, of a thread not archived, not
    /// stopped by a person, and not resumed by the watch as often as it may
    /// be already.
    pub(super) async fn keeps_watched(&mut self, thread: &ThreadId, error: Option<&str>) -> bool {
        if error.and_then(stop_kind_of).is_none() {
            return false;
        }
        // An outage probe past the window its thread was first stopped in
        // is let go by the watch ([`crate::limit_watch::LimitWatch::stop_limited`]).
        let now = self.clock.now();
        if error.is_some_and(outage_stop) && self.limit_watch.anchor_of(thread).is_some_and(|anchor| anchor.expires_at <= now) {
            return false;
        }
        self.keeps_watched_at_limit(thread).await
    }

    /// [`Runner::keeps_watched`] of a turn known to have failed at a limit,
    /// whatever its error says ([`Runner::watch_stopped`] told `limited`).
    pub(super) async fn keeps_watched_at_limit(&mut self, thread: &ThreadId) -> bool {
        if self.limit_watch.resumes_of(thread) >= crate::limit_watch::MOST_AUTO_RESUMES {
            return false;
        }
        let Some((row, _)) = self.watched_harness(thread).await else { return false };
        row.state != ThreadState::Archived && !stop_asked_for(self.stop_asked.get(thread), row.turn.as_ref())
    }

    /// An outage probe of `harness` that never ran (no node took it, or it
    /// was given up before it could start): stopped again on the watch with
    /// the window and backoff it kept of its first stop, its failed message
    /// refused again, so nothing but the watch sends it into the outage.
    pub(super) async fn repark_outage_probe(&mut self, harness: &str, thread: &ThreadId) {
        let Some(row) = self.thread(thread).await else { return };
        if row.state == ThreadState::Archived || self.limit_watch.anchor_of(thread).is_none() {
            return;
        }
        let node = self.transcripts.view(thread).and_then(|view| view.node);
        let claims = self.open_claims_of(thread).await;
        let turn = row.last_turn.as_ref().map(|last| last.turn.to_string());
        let carry_on = self.limit_watch.anchor_of(thread).is_some_and(|anchor| anchor.carry_on);
        let stopped = crate::limit_watch::LimitStopped::new_outage(self.clock.now(), None, 0, row.model.clone(), node).with_claims(claims).with_turn(turn).with_carry_on(carry_on);
        let lifecycle = self.limit_watch.stop_limited(harness, thread, stopped);
        self.tell_let_go().await;
        if !self.limit_watch.is_watching(thread) {
            return;
        }
        if let Some(head) = row.queued.first() {
            self.refused.insert(thread.clone(), head.id.clone());
        }
        eprintln!("pill-hub: thread {thread}, sent first on {harness}, never ran; it waits on the outage again");
        self.watch_lifecycle(harness, lifecycle, thread);
    }

    /// Whether a turn of `thread` that failed on `error` was a probe of an
    /// outage its harness's watch sent first, failing on the outage again
    /// ([`crate::limit_watch::OutageAnchor`]): it is neither held nor run
    /// again on a fresh process, but stopped again at once.
    pub(super) fn outage_probe_failed(&self, thread: &ThreadId, error: Option<&str>) -> bool {
        error.is_some_and(outage_stop) && self.limit_watch.anchor_of(thread).is_some()
    }

    /// A person acted on `thread` (a stop, a message, archived, removed):
    /// its harness's watch lets it go.
    pub(super) fn watch_forget(&mut self, thread: &ThreadId, why: &str) {
        let harness = self.limit_watch.harness_of(thread).map(str::to_owned).or_else(|| self.limit_watch.canary_harness(thread));
        let lifecycle = self.limit_watch.forget(thread);
        if let Some(harness) = harness {
            eprintln!("pill-hub: thread {thread} no longer waits on {harness}'s usage limit: {why}");
            self.watch_lifecycle(&harness, lifecycle, thread);
        }
    }

    /// After a restart, the threads whose last turn failed at a usage, rate
    /// or quota limit, and are still within the time a limit-stopped thread
    /// is watched, are watched again (its reset counted from when that turn
    /// ended): what the watch kept was in memory only. One past that time
    /// is not: the message its failed turn put back runs as the threads are
    /// reconciled, and where there is none, the items it still holds are
    /// said stuck ([`Runner::tell_let_go`]).
    ///
    /// Threads stopped by a provider outage are watched again too. Run
    /// before anything is reconciled: the message a watched thread's failed
    /// turn put back at the head of its queue is refused again first, so a
    /// hub restarted mid-outage never sends every such thread into it at
    /// once (the watch sends one first). A hidden hub thread that a newer
    /// one of its scope stands in for is not watched again, nor one with
    /// nothing queued and nothing in its session to carry on with. Nor one
    /// someone took out of the queue since it stopped, whether it left
    /// anything queued ([`Runner::rebuild_rests`], run before this) or not
    /// ([`Runner::wait_cancelled_since`]).
    pub(super) async fn rebuild_limit_watch(&mut self) {
        let now = self.clock.now();
        let rows = self.record.read(|store| store.all::<Thread>()).await.unwrap_or_default();
        // Read apart: unread, no thread is fenced by its claims, and the
        // rest is watched again as ever.
        let items = self.record.read(|store| store.all::<Item>()).await.unwrap_or_default();
        // When each thread's last claim ended, read once for them all.
        let claims_ended = crate::limit_watch::claims_ended_at(&items);
        let newest_check_ins = newest_check_ins(&rows);
        // Unread, none is taken for archived: the first look asks again.
        let archived: std::collections::HashSet<pill_proto::ProjectId> = self
            .record
            .read(|store| store.all::<pill_proto::Project>())
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|project| project.state == pill_proto::ProjectState::Archived)
            .map(|project| project.id)
            .collect();
        let (mut watched, mut outages) = (0, 0);
        for row in &rows {
            if matches!(row.state, ThreadState::Running | ThreadState::Archived) {
                continue;
            }
            // Its project archived, it is resumed no more than one archived
            // itself, nor sent first for the others.
            if row.project.as_ref().is_some_and(|project| archived.contains(project)) {
                continue;
            }
            // Superseded: never watched again, its failed message refused
            // until it is archived, so it never runs beside the newer one.
            if superseded_check_in(row, &newest_check_ins) {
                if let Some(head) = failed_head(row) {
                    self.refused.insert(row.id.clone(), head);
                }
                continue;
            }
            // Taken out of the queue by someone, it rests until something
            // new comes for it.
            if self.sweep_rested.contains_key(&row.id) {
                continue;
            }
            let Some(last) = row.last_turn.as_ref().filter(|last| last.how == HowEnded::Failed) else { continue };
            let Some((reason, kind)) = last.reason.as_deref().and_then(|reason| stop_kind_of(reason).map(|kind| (reason, kind))) else { continue };
            // A message queued since that is no failed turn's own: someone
            // asked it something new, and it runs as anything would.
            if row.queued.first().is_some_and(|head| !head.id.starts_with(pill_record::FAILED)) {
                continue;
            }
            let Some(harness) = row.harness.clone().or_else(|| self.config.harness.clone()).map(|h| crate::limit_watch::harness_key(&h)) else { continue };
            let reset_at = retry_after_at(reason, last.at).map(|after| last.at.saturating_add(after.as_millis().min(i64::MAX as u128) as Millis));
            let node = self.transcripts.view(&row.id).and_then(|view| view.node);
            let claims = crate::limit_watch::open_claims(&items, &row.id);
            let mut stopped = crate::limit_watch::LimitStopped::of_kind(kind, last.at, reset_at, 0, row.model.clone(), node).with_claims(claims).with_turn(Some(last.turn.to_string()));
            // A worker whose claim ended since its turn stopped, holding
            // none now and no person's words waiting: what it was stopped
            // on was settled meanwhile. Asked before its window is, as one
            // past it is no less settled. Never watched again; its failed
            // message leaves its queue for good where it is shown to be a
            // pure run-again prompt (the notes of whose words are folded
            // into it are gone with the restart), and is refused otherwise.
            // Never one told an answer to its own ask since: only it can act
            // on that ([`Runner::answer_waits`]).
            if stopped.claims.is_empty() && !person_queued(row) && claims_ended.get(&row.id).is_some_and(|ended| *ended >= last.at) && !self.answer_waits(row).await {
                eprintln!("pill-hub: thread {} is not watched again after the restart: {CLAIMS_SETTLED}", row.id);
                // Let go of for a message behind it, it is left to the
                // reconcile, which asks for its turn next.
                self.settle_fenced_head(row).await;
                continue;
            }
            // Past its window already, the hub away as it ran out: never
            // watched again, and the claims it still holds said stuck below
            // (once per stop: one said before the restart is not said again).
            // One whose failed message is queued still is not said stuck:
            // nothing refuses that message here, so the reconcile asks for
            // its turn next ([`Runner::want`]), unless a hold kept on disk
            // (a member's stop, a cut turn still to be taken up) keeps it.
            if stopped.expires_at <= now {
                if row.queued.is_empty() {
                    self.limit_watch.expired_unwatched(&harness, &row.id, &stopped);
                }
                continue;
            }
            // So does one whose cancelled wait left nothing queued, the
            // message it waited with taken back: never told to carry on.
            if self.wait_cancelled_since(row, last.at).await {
                self.sweep_rested.insert(row.id.clone(), false);
                continue;
            }
            // A hidden hub thread with nothing queued is resumed only to
            // carry on with what its session holds. Asked of such a thread
            // alone (any other is resumed whatever the answer), as it reads
            // transcripts while the hub starts.
            if row.origin.is_hidden_hub() && row.queued.is_empty() {
                if !self.kept_stop_carries_on(row, last).await {
                    eprintln!("pill-hub: hidden thread {} is not watched again after the restart: nothing is queued, and nothing shows its session has something to carry on with", row.id);
                    continue;
                }
                stopped = stopped.with_carry_on(true);
            }
            let lifecycle = self.limit_watch.stop_limited(&harness, &row.id, stopped);
            if !self.limit_watch.is_watching(&row.id) {
                continue;
            }
            if let Some(head) = row.queued.first() {
                self.refused.insert(row.id.clone(), head.id.clone());
            }
            self.watch_lifecycle(&harness, lifecycle, &row.id);
            match kind {
                crate::limit_watch::StopKind::Limit => watched += 1,
                crate::limit_watch::StopKind::Outage => outages += 1,
            }
        }
        self.tell_let_go().await;
        if watched > 0 {
            eprintln!("pill-hub: {watched} threads stopped at a limit before the restart are watched again");
        }
        if outages > 0 {
            eprintln!("pill-hub: {outages} threads stopped by a provider outage before the restart are watched again");
        }
    }

    /// Whether someone took `row`'s thread out of the queue after its last
    /// turn ended at `ended`, and nothing is queued on it now, so its row no
    /// longer says so (`Thread::wait_cancelled_at`): told by the event of
    /// its place there. Never a place the record took for a reason of its
    /// own (`why`). Where the record does not answer, none did.
    async fn wait_cancelled_since(&self, row: &Thread, ended: Millis) -> bool {
        if !row.queued.is_empty() || !matches!(row.state, ThreadState::Asleep | ThreadState::Parked) {
            return false;
        }
        let entry = pill_proto::RowRef::new(RowKind::QueueEntry, pill_proto::Runner::Thread { thread: row.id.clone() }.key());
        let cancels = self.record.read(move |store| store.events_of_kinds(&entry, &[EventKind::QueueCancelled])).await.unwrap_or_default();
        cancels.iter().any(|event| event.at >= ended && event.detail.get("why").is_none())
    }

    /// `thread` leaves its harness's watch without a person acting (it runs
    /// again, or is gone): its count of automatic resumes is kept.
    pub(super) fn watch_drop(&mut self, thread: &ThreadId, why: &str) {
        let harness = self.limit_watch.harness_of(thread).map(str::to_owned).or_else(|| self.limit_watch.canary_harness(thread));
        let lifecycle = self.limit_watch.drop_thread(thread);
        if let Some(harness) = harness {
            eprintln!("pill-hub: thread {thread} no longer waits on {harness}'s usage limit: {why}");
            self.watch_lifecycle(&harness, lifecycle, thread);
        }
    }

    /// What the record just took that bears on the watches: a person
    /// acting on a watched thread lets it go; a claim ended fences its
    /// worker, watched still or let go already
    /// ([`Runner::settle_ended_claims`]); an account, model, routing or
    /// harness change has every watch look again at once.
    pub(super) async fn watch_events(&mut self, events: &[Event]) {
        // Read of the batch only while something waits on a watch.
        let watching = !self.limit_watch.is_empty();
        for event in events.iter().filter(|_| watching) {
            let Some(thread) = (event.row.kind == RowKind::Thread).then(|| ThreadId::parse(&event.row.id).ok()).flatten() else { continue };
            match watch_leave(event) {
                Some(WatchLeave::Forget(why)) => self.watch_forget(&thread, why),
                Some(WatchLeave::Drop(why)) => self.watch_drop(&thread, why),
                None => {}
            }
        }
        self.settle_ended_claims(events).await;
        // Nothing waits on a watch: none to have look again.
        if self.limit_watch.is_empty() {
            return;
        }
        // What changed of the accounts and models a watch's threads run
        // on, by watch ([`watches_to_look`]).
        let routing = events.iter().any(routing_changed);
        let touched: Vec<&Event> = events.iter().filter(|event| watch_touched(event)).collect();
        let pill_router_looked = events.iter().any(|event| {
            matches!(
                event.kind,
                EventKind::PillRouterSynced | EventKind::PillRouterModelSet
            )
        });
        if !routing && touched.is_empty() && !pill_router_looked {
            return;
        }
        let watched: Vec<Watched> = self
            .limit_watch
            .harnesses
            .iter()
            .map(|(harness, watch)| (harness.clone(), watch.models(), watch.any_model_unknown()))
            .collect();
        // The watches of harnesses put on pill-router go by what pill-router
        // says alone, never by the accounts' or models' rows (B133).
        let (signed_in, accounts, pill_router) = self
            .record
            .read(|store| {
                let workspace = store.find::<Workspace>(WORKSPACE_KEY)?;
                Ok::<_, StoreError>((
                    workspace
                        .as_ref()
                        .map(|w| w.routing.clone())
                        .unwrap_or_default(),
                    store.all::<pill_proto::Account>()?,
                    workspace.and_then(|w| w.pill_router),
                ))
            })
            .await
            .unwrap_or_default();
        let (on_pill_router, others) = split_pill_router_watches(watched, &signed_in, &accounts);
        let watched: Vec<(String, std::collections::BTreeSet<String>)> = others
            .into_iter()
            .map(|(harness, models, _)| (harness, models))
            .collect();
        // The accounts that serve each watched model, read once.
        let models: Vec<String> = watched.iter().flat_map(|(_, models)| models.iter().cloned()).collect();
        let serving: HashMap<String, Vec<String>> = if touched.iter().any(|event| event.row.kind == RowKind::Account) && !models.is_empty() {
            self.record
                .read(move |store| {
                    let mut out = HashMap::new();
                    for name in &models {
                        if let Some(model) = store.find::<pill_proto::Model>(name)? {
                            out.insert(name.clone(), model.accounts.clone());
                        }
                    }
                    Ok(out)
                })
                .await
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        let now = self.clock.now();
        let mut looks: Vec<(String, BackScope)> = watches_to_look(events, &watched, &serving)
            .into_iter()
            .map(|(harness, back)| (harness, BackScope::of(back)))
            .collect();
        looks.extend(pill_router_watches_to_look(
            events,
            &on_pill_router,
            pill_router.as_ref(),
        ));
        looks.sort_by(|a, b| a.0.cmp(&b.0));
        for (harness, back) in looks {
            if back.is_back() {
                self.limit_watch.changed(&harness);
            }
            self.watch_look_soon(&harness, back, now);
        }
    }

    /// A worker whose item's claim was taken back (reclaimed, its lease
    /// lapsed, released), or whose item settled or was handed on (closed,
    /// dropped, held, parked), after its turn stopped at a limit or an
    /// outage: the Hive places the item again, or nothing is left to do.
    ///
    /// Waiting on a watch, it is let go of rather than resumed beside that.
    /// Let go of already (its window ran out, or its resumes were spent),
    /// nothing watches it, but the message its turn put back
    /// ([`left_head`]) would run by itself once its refusal is lifted. In
    /// either case that message is settled ([`Runner::settle_fenced_head`]),
    /// so nothing runs it, a restart included, unless someone's message
    /// waits behind it ([`Runner::settle_fenced`]). Never one with another
    /// open claim, a person's words waiting, or an answer to its own ask
    /// told it since ([`Runner::fenced_worker`]).
    async fn settle_ended_claims(&mut self, events: &[Event]) {
        // Claimed for a thread again: what it was refused as fenced is held
        // as any refusal is from now on.
        for event in events.iter().filter(|event| event.kind == EventKind::ItemClaimed) {
            if let Some(thread) = event.detail["thread"].as_str().and_then(|thread| ThreadId::parse(thread).ok()) {
                self.fenced_refused.remove(&thread);
            }
        }
        for (thread, ended) in self.claims_ended_by(events).await {
            if self.limit_watch.is_watching(&thread) || self.limit_watch.is_outage_parked(&thread) {
                if let Some(row) = self.fenced_worker(&thread).await {
                    self.watch_forget(&thread, "its item's claim was settled or taken back");
                    self.settle_fenced(&row).await;
                }
                continue;
            }
            if !self.thread(&thread).await.is_some_and(|row| left_head(&row, ended)) {
                continue;
            }
            let Some(row) = self.fenced_worker(&thread).await.filter(|row| left_head(row, ended)) else { continue };
            if self.settle_fenced(&row).await != FencedHead::Settled {
                continue;
            }
            eprintln!("pill-hub: thread {thread}'s failed message no longer runs by itself: its item's claim was settled or taken back");
            // Asked for already, waiting for room: it gives up its place,
            // as its turn would run what was just settled.
            if row.state == ThreadState::Queued {
                if let Some(row) = self.thread(&thread).await {
                    let refused = row.queued.first().is_some_and(|head| self.refused.get(&thread) == Some(&head.id));
                    let why = format!("claim-ended:{}", self.record.revision());
                    Box::pin(self.leave_queue_if_idle(&thread, &row, &why, refused)).await;
                }
            }
        }
    }

    /// The threads whose claims `events` ended ([`ends_claim`]), each with
    /// when (the last of them): the one the event names, those stopped on a
    /// watch that held a claim on its item, and, where the event names none
    /// (a close, a drop, a hold, a park), those whose claims the item itself
    /// notes as ended then ([`claims_ended_on`]). Those items alone are
    /// read, in one read.
    async fn claims_ended_by(&self, events: &[Event]) -> std::collections::BTreeMap<ThreadId, Millis> {
        let mut ended: std::collections::BTreeMap<ThreadId, Millis> = std::collections::BTreeMap::new();
        let mut note = |thread: ThreadId, at: Millis| {
            let last = ended.entry(thread).or_insert(at);
            *last = (*last).max(at);
        };
        let mut unnamed: Vec<(String, Millis)> = Vec::new();
        for (event, named) in events.iter().filter_map(|event| ends_claim(event).map(|named| (event, named))) {
            if event.row.kind == RowKind::Item {
                for thread in self.limit_watch.stopped_on_item(&event.row.id) {
                    note(thread, event.at);
                }
                if named.is_none() {
                    unnamed.push((event.row.id.clone(), event.at));
                }
            }
            if let Some(thread) = named {
                note(thread, event.at);
            }
        }
        if !unnamed.is_empty() {
            let read = self.record.read_fast(move |store| {
                let mut found: Vec<(ThreadId, Millis)> = Vec::new();
                for (id, at) in unnamed {
                    if let Some(item) = store.find::<Item>(&id)? {
                        found.extend(claims_ended_on(&item, at).into_iter().map(|thread| (thread, at)));
                    }
                }
                Ok::<_, StoreError>(found)
            });
            match read.await {
                Ok(found) => found.into_iter().for_each(|(thread, at)| note(thread, at)),
                Err(why) => eprintln!("pill-hub: the items just settled were not read for whose claims ended: {why}"),
            }
        }
        ended
    }

    /// Whether what `thread` is refused is a failed message its fence left
    /// queued ([`Runner::settle_fenced_head`]): held until someone else
    /// writes to it, its own ask is answered, or it is claimed for again.
    pub(super) fn fence_holds(&self, thread: &ThreadId) -> bool {
        self.refused.get(thread).is_some_and(|head| self.fenced_refused.get(thread) == Some(head))
    }

    /// Whether `row`'s thread was told an answer to an ask of its own since
    /// its last turn ended: no turn of it has read that answer, and no other
    /// thread is told it, so it is never fenced. Unread, it is taken to have
    /// been (nothing is fenced on a guess).
    pub(super) async fn answer_waits(&self, row: &Thread) -> bool {
        let Some(since) = row.last_turn.as_ref().map(|last| last.at) else { return false };
        let id = row.id.clone();
        self.record.read_fast(move |store| store.answered_since(&id, since)).await.unwrap_or(true)
    }

    /// An answer to `ask`, or to a part of it: the thread that asked is told
    /// it as the hub's own line, which alone never lets go of a failed
    /// message its fence left queued. Its answer does: that thread's fence
    /// goes and its turn is asked for, by the ask rather than by the line,
    /// which may have joined one waiting already (no event says so) and may
    /// share its revision with lines for other threads. Never where the
    /// thread was told nothing of it, nor for an answer older than its last
    /// turn.
    pub(super) async fn answer_lifts_fence(&mut self, ask: &AskId) {
        if self.fenced_refused.is_empty() {
            return;
        }
        let id = ask.clone();
        let (thread, at) = match self.record.read_fast(move |store| store.answer_told(&id)).await {
            Ok(Some(told)) => told,
            Ok(None) => return,
            Err(why) => {
                eprintln!("pill-hub: ask {ask} was not read for whose answer it is: {why}");
                return;
            }
        };
        if !self.fence_holds(&thread) || !self.thread(&thread).await.is_some_and(|row| row.last_turn.as_ref().is_some_and(|last| at >= last.at)) {
            return;
        }
        eprintln!("pill-hub: thread {thread}'s failed message runs after all: its ask {ask} was answered");
        self.swept_idle.remove(&thread);
        self.unrefuse(&thread);
        self.want(&thread).await;
    }

    /// Whether `thread`, whose item's claim was taken back, is left with no
    /// reason of its own to be resumed: it holds no other open item's claim,
    /// has no message of a person's (a member's, or someone outside's)
    /// waiting, and was told no answer to an ask of its own since its last
    /// turn ended ([`Runner::answer_waits`]).
    ///
    /// Its row where it is fenced (none where it is not, or is gone: the
    /// watch lets a gone thread go on its own look).
    pub(super) async fn fenced_worker(&self, thread: &ThreadId) -> Option<Thread> {
        let row = self.thread(thread).await?;
        if self.person_waits(thread, &row) {
            return None;
        }
        let id = thread.clone();
        // By the claim's thread's index: no other item is read.
        let holds = self.record.read(move |store| Ok::<_, StoreError>(!store.open_items_claimed_by(&id)?.is_empty())).await.unwrap_or(true);
        if holds || self.answer_waits(&row).await {
            return None;
        }
        Some(row)
    }

    /// Whether a person's words wait on `thread` (its row `row`), wherever
    /// the hub keeps them ([`person_waits_in`]): then it is run whatever
    /// became of its claims.
    pub(super) fn person_waits(&self, thread: &ThreadId, row: &Thread) -> bool {
        let in_flight = self.in_flight.get(thread).map(|flight| (&flight.message, self.folded_in(thread, &flight.message)));
        let again = self.again.get(thread).map(|message| (message, self.folded_in(thread, message)));
        let kept = self.kept.get(thread).map(Vec::as_slice).unwrap_or_default();
        let queued: Vec<Folded> = row.queued.iter().map(|message| self.folded_in(thread, message)).collect();
        person_waits_in(row, &queued, in_flight.as_ref().map(|(message, folded)| (*message, folded)), again.as_ref().map(|(message, folded)| (*message, folded)), kept)
    }

    /// Whether `message` of `thread`'s is a pure run-again prompt of the
    /// hub's ([`pure_run_again`]), by the notes the hub keeps of it: what it
    /// was told only for its turn is no more than that
    /// ([`Runner::without_its_turns`]).
    pub(super) fn is_pure_run_again(&self, thread: &ThreadId, message: &QueuedMessage) -> bool {
        let prompts = self.run_again_prompts();
        pure_run_again(&prompts, &self.without_its_turns(thread, message), &self.folded_in(thread, message))
    }

    /// Whether `message` of `thread`'s is a pure run-again prompt of the
    /// hub's whatever its id ([`pure_run_again_content`]), by the notes the
    /// hub keeps of it, as [`Runner::is_pure_run_again`] has it.
    pub(super) fn is_pure_run_again_content(&self, thread: &ThreadId, message: &QueuedMessage) -> bool {
        let prompts = self.run_again_prompts();
        pure_run_again_content(&prompts, &self.without_its_turns(thread, message), &self.folded_in(thread, message))
    }

    /// `message` of `thread`'s with none of what it was told of claims taken
    /// only for its turn ([`Steered::turn_words`]). What it was told durably
    /// of them, or is not noted as only for its turn, stays.
    pub(super) fn without_its_turns(&self, thread: &ThreadId, message: &QueuedMessage) -> QueuedMessage {
        QueuedMessage { text: without_turn_words(&message.text, &self.turn_words(thread, &message.id)), ..message.clone() }
    }

    /// What `message` of `thread`'s, a run-again prompt of the hub's, was
    /// told durably of claims taken, where it says nothing else
    /// ([`claims_told_alone`]): its thread is told that by a line of its own
    /// where the run again is let go ([`Runner::queue_claims_told`]).
    pub(super) fn claims_told(&self, thread: &ThreadId, message: &QueuedMessage) -> Option<String> {
        let prompts = self.run_again_prompts();
        claims_told_alone(&prompts, &self.without_its_turns(thread, message), &self.folded_in(thread, message))
    }

    /// `told`, what a run again of `thread`'s let go (`of`, its message's
    /// id) was told durably of claims taken, queued as the hub's own line,
    /// as a steer that misses its turn is ([`Runner::fold`]): behind what
    /// the hub put back, ahead of the rest. Nothing holds it: the thread's
    /// next turn reads it. Its being queued lifts no refusal, nor asks for
    /// that turn ([`REQUEUE_FAILED`]): whoever let the run again go does.
    /// Once for each `of`, and false only where the record did not take it.
    pub(super) async fn queue_claims_told(&mut self, thread: &ThreadId, of: &str, told: String) -> bool {
        let id = format!("{REQUEUE_FAILED}claims-told:{thread}:{of}");
        let line = recovery_message(format!("claims-told-{of}"), told, self.clock.now());
        Box::pin(self.requeue(thread, id.clone(), &line, false, false)).await.is_some() || Box::pin(self.recorded(id)).await
    }

    /// A fenced worker's failed message (one a failed turn put back at the
    /// head of its queue, [`failed_head`]). A pure run-again prompt of the
    /// hub's ([`Runner::is_pure_run_again`]) leaves the queue for good: a
    /// refusal held in memory alone would let it run again by itself (a
    /// node welcomed, routing changed, a restart). Any other (a peer's
    /// message, a routine's, a handoff, or one a person's words may be
    /// folded into) is refused, never deleted: what it says is kept, and
    /// refused through those lifts too (`fenced_refused`) until someone
    /// writes to the thread or its own ask is answered. Where someone's
    /// message waits behind it already ([`someone_behind`]), that has been
    /// done: its refusal goes, and the caller has its turn asked for
    /// ([`Runner::settle_fenced`]; at the hub's start, the reconcile). So
    /// it has where the prompt tells durably of claims taken: it leaves, and
    /// that waits as a line of its own ([`Runner::queue_claims_told`]).
    pub(super) async fn settle_fenced_head(&mut self, row: &Thread) -> FencedHead {
        let Some(head) = row.queued.first().filter(|head| head.id.starts_with(pill_record::FAILED)) else { return FencedHead::None };
        let thread = row.id.clone();
        let told = match self.claims_told(&thread, head) {
            Some(told) => self.queue_claims_told(&thread, &head.id, told).await,
            None => false,
        };
        if !told && !self.is_pure_run_again(&thread, head) {
            if someone_behind(row) {
                self.unrefuse(&thread);
                return FencedHead::LetGo;
            }
            self.refused.insert(thread.clone(), head.id.clone());
            self.fenced_refused.insert(thread, head.id.clone());
            return FencedHead::Settled;
        }
        let head = head.id.clone();
        self.requeue_tries.remove(&head);
        self.clear_steered(&thread, &head);
        if self.refused.get(&thread) == Some(&head) {
            self.unrefuse(&thread);
        }
        let turn = row.turn.as_ref().map(ToString::to_string);
        let sent = Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head.clone() });
        let _ = self.record.hub(queued_sent_id(&thread, turn.as_deref(), &head), sent).await;
        if told {
            return FencedHead::LetGo;
        }
        FencedHead::Settled
    }

    /// [`Runner::settle_fenced_head`] while the hub runs: a head let go of
    /// for someone's message behind it has its turn asked for at once.
    pub(super) async fn settle_fenced(&mut self, row: &Thread) -> FencedHead {
        let settled = self.settle_fenced_head(row).await;
        if settled == FencedHead::LetGo {
            Box::pin(self.want(&row.id)).await;
        }
        settled
    }

    /// The open item claims `thread` holds now, each with its epoch: none
    /// where the record does not answer (nothing is fenced on a guess).
    pub(super) async fn open_claims_of(&self, thread: &ThreadId) -> Vec<(pill_proto::ItemId, u64)> {
        let id = thread.clone();
        // By the claim's thread's index: no other item is read.
        self.record.read(move |store| Ok::<_, StoreError>(crate::limit_watch::open_claims(&store.open_items_claimed_by(&id)?, &id))).await.unwrap_or_default()
    }

    /// Says stuck, as its claim's own thread, each item a limit watch's
    /// let-go thread still holds ([`crate::limit_watch::LimitWatch::take_let_go`]):
    /// nothing resumes that worker of itself any more, so its project's Hive
    /// sees the item in its check-in, and a parent waiting on it is woken
    /// on the block, rather than find it later gone quiet on a live claim.
    /// The claim itself stays: no watch of the hub's ever lets one go.
    ///
    /// Once per claim epoch and stop ([`crate::limit_watch::LetGo::stop_key`]):
    /// a worker another thread sent on that stops again on the same claim is
    /// said stuck again, while the same stop let go again (its probe parked
    /// again, a hub restarted since, for whichever reason then) is not.
    pub(super) async fn tell_let_go(&mut self) {
        let let_go = self.limit_watch.take_let_go();
        for gone in let_go {
            let id = gone.thread.clone();
            let items = match self.record.read_fast(move |store| store.open_items_claimed_by(&id)).await {
                Ok(items) => items,
                Err(why) => {
                    eprintln!("pill-hub: thread {} is no longer resumed by the watch of {}, but its claims were not read to say them stuck: {why}", gone.thread, gone.harness);
                    continue;
                }
            };
            let stuck = let_go_stuck_claims(&items, &gone.thread, &gone.claims, self.clock.now());
            if stuck.is_empty() {
                continue;
            }
            let reason = let_go_reason(&gone);
            for (item, epoch) in stuck {
                let said = Command::ItemStuck(pill_proto::command::ItemStuck { item: item.clone(), reason: reason.clone(), epoch: Some(epoch), retention_sources: Vec::new() });
                let envelope = pill_proto::Envelope::new(format!("limit-let-go:{item}:{epoch}:{}", gone.stop_key()), Actor::Thread { thread: gone.thread.clone() }, said);
                match self.record.apply(envelope).await {
                    // Said for this very stop, for the same reason or another.
                    Ok(pill_proto::Applied { replayed: true, .. }) | Err(pill_proto::Rejected::IdReused { .. }) => {
                        eprintln!("pill-hub: thread {}'s item {item} was said to be stuck for this stop already", gone.thread);
                    }
                    Ok(_) => eprintln!("pill-hub: thread {} is no longer resumed by the watch of {}; its item {item} is said to be stuck", gone.thread, gone.harness),
                    Err(err) => eprintln!("pill-hub: thread {}'s item {item} was not said to be stuck: {err:?}", gone.thread),
                }
            }
        }
    }

    /// Queues the hub's renewal of each live claim of `thread`, which waits
    /// (parked on a usage limit or a passing overload, or on a job or its
    /// role's room: [`Runner::keep_held_claims_alive`]), whose lease ends
    /// within `margin_ms` among `items` (the record's, read by the caller:
    /// [`claims_needing_limit_renewal`]): each for `lease_ms` (the default
    /// lease on a wake or a resume, [`parked_renewal_lease`] on a periodic
    /// look), once per claim epoch, lease end and renewal lease (a wake's
    /// and a long period's look never share a command id), never awaited
    /// (the record's writer takes them in order, ahead of whatever the
    /// caller queues next). The hub's renewal only extends `lease_until`: it
    /// never touches the claim (`active_at`, `nudged_at` and
    /// `idle_check_ins` stay as they were, as does a failed turn's reclaim
    /// clock), never shortens a longer lease, and a lapsed or reclaimed
    /// claim is refused.
    pub(super) fn queue_parked_claim_renewals(&self, items: &[Item], thread: &ThreadId, tracked: Option<&[(pill_proto::ItemId, u64)]>, now: Millis, margin_ms: Millis, lease_ms: Millis) {
        for (item, epoch, lease_until) in claims_needing_limit_renewal(items, thread, tracked, now, margin_ms) {
            let renew = Command::ItemRenew(pill_proto::command::ItemClaim { item: item.clone(), thread: Some(thread.clone()), lease: lease_ms });
            self.record.hub_detached(format!("limit-lease-renew:{item}:{epoch}:{lease_until}:{lease_ms}"), renew, format!("thread {thread}'s claim on {item} was not renewed by the hub's parked-claim keepalive"));
        }
    }

    /// The open items `thread` holds a claim on, read on the fast lane
    /// for a parked thread's keepalive; none (said) where the record does
    /// not answer.
    pub(super) async fn parked_claim_items(&self, thread: &ThreadId) -> Vec<Item> {
        let id = thread.clone();
        match self.record.read_fast(move |store| store.open_items_claimed_by(&id)).await {
            Ok(items) => items,
            Err(why) => {
                eprintln!("pill-hub: thread {thread}'s claims were not read to keep them alive while parked: {why}");
                Vec::new()
            }
        }
    }

    /// Whether a recovery resume of `row`, parked while it held `claims`,
    /// is fenced: it held claims, none of them (nor any other) is its own
    /// any longer, and no person's message waits on it. Unread, nothing is
    /// fenced.
    pub(super) async fn resume_fenced(&self, row: &Thread, claims: &[(pill_proto::ItemId, u64)]) -> bool {
        self.resume_fence_read(row, claims).await.0
    }

    /// [`Runner::resume_fenced`], with the open items its thread holds a
    /// claim on as it read them for it ([`Runner::parked_claim_items`]'s
    /// read), so a caller renewing those claims next never reads them twice.
    /// None where nothing was read: it held no claims, a person's words
    /// wait on it, or the record did not answer.
    pub(super) async fn resume_fence_read(&self, row: &Thread, claims: &[(pill_proto::ItemId, u64)]) -> (bool, Option<Vec<Item>>) {
        if claims.is_empty() || self.person_waits(&row.id, row) {
            return (false, None);
        }
        let thread = row.id.clone();
        // Only its own open claims say whether it holds one still.
        match self.record.read_fast(move |store| store.open_items_claimed_by(&thread)).await {
            Ok(items) => (fenced_by(&row.id, false, claims, &items), Some(items)),
            Err(_) => (false, None),
        }
    }

    /// The record's claims for `scope` read once, in one snapshot
    /// ([`pill_record::SqliteStore::pickup_claims`]): its threads' open
    /// claims by their index, and when its threads' claims ended since its
    /// time by the index on an item's newest ended claim, never every item
    /// (#46938). None where the record does not answer (nothing is fenced
    /// on a guess).
    pub(super) async fn claims_now(&self, scope: ClaimsScope) -> Option<ClaimsNow> {
        let read = self.record.read(move |store| {
            let ended = scope.ended.as_ref().map(|(of, since)| (of.as_slice(), *since));
            store.pickup_claims(&scope.threads, ended)
        });
        read.await.ok().map(|(items, ended)| ClaimsNow::read(items, ended))
    }

    /// What a batch of pickups (`batch`) is checked by ([`ClaimsNow`]),
    /// read as narrowly as it can be ([`claims_scope`]): nothing where none
    /// could be fenced; else by each thread's index, and when claims ended
    /// only where one kept with none known needs it. None where the record
    /// does not answer.
    pub(super) async fn claims_for<'a>(&self, batch: impl IntoIterator<Item = (&'a ThreadId, &'a crate::transcripts::PendingRecovery)>) -> Option<ClaimsNow> {
        let scope = claims_scope(batch, self.config.node_away_ms)?;
        self.claims_now(scope).await
    }

    /// Whether `row`'s pickup kept to take up (`pending`) is fenced by its
    /// claims ([`pickup_fenced`]), by the record's items read once
    /// (`claims`, [`Runner::claims_now`]). Unread, nothing is fenced.
    pub(super) fn pickup_fenced_by(&self, row: &Thread, pending: &crate::transcripts::PendingRecovery, claims: Option<&ClaimsNow>) -> bool {
        let Some(claims) = claims else { return false };
        claims.fences(&row.id, self.person_waits(&row.id, row), pending, self.config.node_away_ms)
    }

    /// [`Runner::pickup_fenced_by`], the record read for it alone.
    pub(super) async fn pickup_fenced_now(&self, row: &Thread, pending: &crate::transcripts::PendingRecovery) -> bool {
        matches!(self.pickup_fence_check(row, pending).await, Some(PickupCheck::Fenced))
    }

    /// [`Runner::pickup_fenced_now`], told apart: `Some` where the record
    /// answered for this pickup's claims, fenced or verified clear with the
    /// open claims its thread held in that very read; `None` where nothing
    /// was looked at (a person's words wait on it, someone's unbegun
    /// message, a person's words folded in, held with no claims) or the
    /// record did not answer. Only [`PickupCheck::Clear`] says a pickup is
    /// verified clear of its fence ([`pinned_claims`]).
    pub(super) async fn pickup_fence_check(&self, row: &Thread, pending: &crate::transcripts::PendingRecovery) -> Option<PickupCheck> {
        // Nobody's to fence, or held with no claims: no read.
        if self.person_waits(&row.id, row) || !pickup_fenceable(pending) {
            return None;
        }
        // Kept with its claims: its own open claims alone say it.
        if let Some(captured) = &pending.claims {
            let (thread, captured) = (row.id.clone(), captured.clone());
            return self
                .record
                .read(move |store| {
                    let open = store.open_items_claimed_by(&thread)?;
                    Ok::<_, StoreError>(PickupCheck::of(fenced_by(&thread, false, &captured, &open), crate::limit_watch::open_claims(&open, &thread)))
                })
                .await
                .ok();
        }
        // Kept with none known: its own open claims, and when its claims
        // ended since its time, never every item (#46938).
        let scope = claims_scope([(&row.id, pending)], self.config.node_away_ms)?;
        let claims = self.claims_now(scope).await?;
        let fenced = self.pickup_fenced_by(row, pending, Some(&claims));
        Some(PickupCheck::of(fenced, crate::limit_watch::open_claims(&claims.items, &row.id)))
    }

    /// The person whose words `thread`'s turn took or was steered with,
    /// as the hub notes them now: its turn's message (`in_flight`) and
    /// whose words were folded into it, or a steer kept for its next
    /// message. Kept on disk with a pickup of the turn (P2-2), so a hub
    /// restarted before it is taken up still never fences it.
    pub(super) fn person_of_turn(&self, thread: &ThreadId) -> Option<Actor> {
        let message = self.in_flight.get(thread).and_then(|flight| {
            if is_person(&flight.message.by) {
                return Some(flight.message.by.clone());
            }
            self.folded_in(thread, &flight.message).senders.iter().find(|by| is_person(by)).cloned()
        });
        message.or_else(|| {
            self.kept.get(thread).and_then(|kept| {
                kept.iter().find_map(|kept| match &kept.order {
                    Order::Steer { by, ephemeral: false, .. } if is_person(by) => Some(by.clone()),
                    _ => None,
                })
            })
        })
    }

    /// A look at `harness`'s watch asked by a change in the record: at most
    /// one every [`crate::limit_watch::EVENT_LOOK_EVERY_MS`], the changes
    /// between joined into it ([`crate::limit_watch::LimitWatch::look_soon`]),
    /// so a burst of reads never turns into a burst of lease probes.
    pub(super) fn watch_look_soon(&mut self, harness: &str, back: BackScope, now: Millis) {
        if let Some((generation, after)) = self.limit_watch.look_soon_for(harness, back, now) {
            self.later(Duration::from_millis(after), Msg::LimitWatch { harness: harness.to_owned(), generation, periodic: false, back: false });
        }
    }

    /// A turn of `thread` ended: where it was the canary of its harness's
    /// watch, the others follow it (it got through) or wait longer (it hit
    /// the limit again). A turn that got through counts its thread's
    /// automatic resumes again from none.
    pub(super) async fn watch_turn_end(&mut self, thread: &ThreadId, outcome: TurnOutcome, how: Option<wire::TurnEnd>, error: Option<&str>) {
        let limited = outcome == TurnOutcome::Failed && error.is_some_and(limit_stop);
        // A turn failed on a limit or a provider outage did not get through:
        // its count of automatic resumes, and what an outage canary keeps
        // of its first stop, stay.
        let watched_failure = limited || (outcome == TurnOutcome::Failed && error.is_some_and(outage_stop));
        let end = canary_end(outcome, how);
        if !watched_failure && end != CanaryEnd::Stopped && end != CanaryEnd::Cut {
            self.limit_watch.got_through(thread);
        }
        let Some(harness) = self.limit_watch.canary_harness(thread) else { return };
        if end == CanaryEnd::Stopped {
            self.watch_forget(thread, "its turn was stopped");
        } else if end == CanaryEnd::Cut {
            // Cut under it, nobody asking: it runs again as it was, no
            // person having acted, so its count of automatic resumes stays.
            self.watch_drop(thread, "its turn was cut");
        } else if end == CanaryEnd::Through {
            self.watch_canary_succeeded(
                &harness,
                &format!("thread {thread}, sent first, got through"),
            )
            .await;
        } else {
            // At the limit again, or failed on anything else (an overload, a
            // crash, the silence watchdog): no word that capacity is back, so
            // nobody else is woken into it.
            let every = self.limit_watch_every().as_millis() as u64;
            self.limit_watch.canary_failed(&harness, self.clock.now(), every);
            let said = if limited {
                "stopped at it again"
            } else if watched_failure {
                "failed on the provider again"
            } else {
                "did not get through"
            };
            eprintln!("pill-hub: {harness} is not shown to have capacity again: thread {thread}, sent first, {said}");
        }
    }

    /// A harness's watch looks whether the harness has capacity again: once
    /// for the harness, however many threads wait on it.
    pub(super) async fn on_limit_watch(&mut self, harness: String, generation: u64, periodic: bool, back: bool) {
        if self.limit_watch.generation(&harness) != Some(generation) {
            return;
        }
        let now = self.clock.now();
        // A look asked by changes: what they carried, and when it ran.
        let carried = if periodic {
            BackScope::None
        } else {
            self.limit_watch.look_ran_for(&harness, now)
        };
        let back = if back { BackScope::All } else { carried };
        let every = self.limit_watch_every();
        // Held turns held no longer leave; so do stopped threads that run
        // again, or are gone.
        let (held, stopped) = match self.limit_watch.harnesses.get(&harness) {
            Some(watch) => (watch.held.iter().cloned().collect::<Vec<_>>(), watch.stopped.keys().cloned().collect::<Vec<_>>()),
            None => return,
        };
        // Those still held, or still watched stopped, keep their live
        // claims: on a periodic look only, renewed as their lease nears its
        // end, by one read of the record's claimed items.
        let mut parked = Vec::new();
        for thread in held {
            let tracked = match self.retrying.get(&thread).filter(|held| held.held) {
                Some(held) => Some(held.claims.clone()),
                None if self.lease_held.contains_key(&thread) || self.signin_held.contains_key(&thread) => None,
                None => {
                    self.limit_watch.release_held(&thread);
                    continue;
                }
            };
            parked.push((thread, tracked));
        }
        for thread in stopped {
            match self.thread(&thread).await {
                None => self.watch_forget(&thread, "it is gone"),
                Some(row) if row.state == ThreadState::Archived => self.watch_forget(&thread, "it was archived"),
                Some(row) if row.state == ThreadState::Running => self.watch_drop(&thread, "it runs again"),
                // Never sent first: refused its turn, it would hold the
                // others back until the look gave it up.
                Some(_) if self.thread_let_go(&thread).await == Some(true) => self.watch_forget(&thread, "its project was archived"),
                Some(_) => {
                    let claims = self.limit_watch.harnesses.get(&harness).and_then(|watch| watch.stopped.get(&thread)).map(|stopped| stopped.claims.clone());
                    if let Some(claims) = claims {
                        parked.push((thread, Some(claims)));
                    }
                }
            }
        }
        if periodic && !parked.is_empty() {
            match self.record.read_fast(|store| store.claimed_open_items()).await {
                Ok(items) => {
                    let every_ms = Millis::try_from(every.as_millis()).unwrap_or(LIMIT_LEASE_RENEW_MARGIN_MS);
                    let margin = LIMIT_LEASE_RENEW_MARGIN_MS.max(every_ms.saturating_mul(2));
                    let lease = parked_renewal_lease(margin, every_ms);
                    for (thread, tracked) in &parked {
                        self.queue_parked_claim_renewals(&items, thread, tracked.as_deref(), now, margin, lease);
                    }
                }
                Err(why) => eprintln!("pill-hub: the claims of {} threads parked on {harness} were not read to keep them alive: {why}", parked.len()),
            }
        }
        // A canary that never got going (its turn never started, or waits
        // on something else) is given up after a while: another goes later.
        if let Some(canary) = self.limit_watch.canary_of(&harness).cloned() {
            // Held again after a limit, or waiting on a lease, is not running.
            let waits = self.retrying.get(&canary.thread).is_some_and(|held| held.held) || self.lease_held.contains_key(&canary.thread) || self.signin_held.contains_key(&canary.thread);
            let state = self.thread(&canary.thread).await.map(|row| row.state);
            let waited = u64::try_from(now.saturating_sub(canary.since)).unwrap_or(0);
            match canary_timeout(canary.kind, state, waits, waited, every.as_millis() as u64) {
                CanaryTimeout::Keep => {}
                CanaryTimeout::Fail => self.limit_watch.canary_failed(&harness, now, every.as_millis() as u64),
                CanaryTimeout::Repark => {
                    self.limit_watch.canary_failed(&harness, now, every.as_millis() as u64);
                    self.repark_outage_probe(&harness, &canary.thread).await;
                }
            }
        }
        for ended in self.limit_watch.expire(now) {
            eprintln!("pill-hub: stopped the usage-limit watch of {ended}: nothing waits on it");
        }
        self.tell_let_go().await;
        if self.limit_watch.generation(&harness) != Some(generation) {
            return;
        }
        match self.limit_probe(&harness, &back, periodic).await {
            LimitProbe::Recovered(why, model) => self.watch_fan_out(&harness, &why, model.as_deref()).await,
            LimitProbe::CanaryAnswering(why) => self.watch_canary_succeeded(&harness, &why).await,
            LimitProbe::RecoveredOn(models) => {
                for model in models {
                    self.watch_fan_out(
                        &harness,
                        &format!("pill-router serves `{model}` again"),
                        Some(&model),
                    )
                    .await;
                }
            }
            LimitProbe::Unverified => {
                let outbox = &self.outbox;
                if let Some(thread) = self.limit_watch.canary_due_where(&harness, None, now, &|node| outbox.connected(node)) {
                    self.watch_canary(&harness, &thread).await;
                }
            }
            LimitProbe::UnverifiedOn(models) => {
                let outbox = &self.outbox;
                if let Some(thread) = self
                    .limit_watch
                    .canary_due_where(&harness, Some(&models), now, &|node| outbox.connected(node))
                {
                    self.watch_canary(&harness, &thread).await;
                }
            }
            LimitProbe::Waiting => {}
        }
        if periodic && self.limit_watch.generation(&harness) == Some(generation) {
            self.later(every, Msg::LimitWatch { harness, generation, periodic: true, back: false });
        }
    }

    /// Whether `harness` has capacity again, by the best word there is:
    /// the grant broker's (a lease), the record's (a model up, an account
    /// serving), or nobody's (the canary decides). Recovered names the model
    /// it is known for, where it is known for one alone. A harness put on
    /// pill-router goes by pill-router's word alone ([`pill_router_probe`]),
    /// which a `periodic` look may ask again for.
    pub(super) async fn limit_probe(
        &mut self,
        harness: &str,
        scope: &BackScope,
        periodic: bool,
    ) -> LimitProbe {
        let back = scope.is_back();
        let Some(watch) = self.limit_watch.harnesses.get(harness) else { return LimitProbe::Waiting };
        let now = self.clock.now();
        // The canary is answering: the others follow it.
        if let Some(canary) = watch.canary.clone() {
            if let Some(view) = self.transcripts.view(&canary.thread).filter(|view| view.last_seq > canary.from_seq) {
                let (transcripts, id) = (self.transcripts.clone(), canary.thread.clone());
                let from = view.started_seq.max(canary.from_seq + 1);
                let last = view.last_seq;
                if tokio::task::spawn_blocking(move || turn_has_harness_output(&transcripts, &id, from, last, None)).await.unwrap_or(false) {
                    return LimitProbe::CanaryAnswering(format!("thread {}, sent first, is answering", canary.thread));
                }
            }
            return LimitProbe::Waiting;
        }
        let models: Vec<String> = watch.models().into_iter().collect();
        let reset_passed = watch.earliest_reset().is_none_or(|reset| reset <= now) || !watch.all_timed();
        // Unread, the harness's routing and accounts are never taken as
        // empty: the watch looks again next time.
        let Ok((workspace, accounts)) = self
            .record
            .read(|store| Ok::<_, StoreError>((store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<pill_proto::Account>()?)))
            .await
        else {
            return LimitProbe::Waiting;
        };
        let routing = workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
        // A harness on accounts leased from a grant broker: one lease asked,
        // for the next of its threads' models in turn, on the node of a
        // thread on it. Granted, that model has capacity: its threads (and
        // any whose model is not known) are woken, and the other models are
        // asked for on the looks after.
        if self.grants.runs_on_lease(harness, &routing, &accounts) {
            if self.limit_watch.probing.contains(harness) {
                return LimitProbe::Waiting;
            }
            let Some(watch) = self.limit_watch.harnesses.get_mut(harness) else { return LimitProbe::Waiting };
            let probe_model = watch.next_probe_model();
            let on_model: Vec<ThreadId> = watch.stopped.keys().chain(watch.held.iter()).filter(|thread| probe_model.is_none() || watch.model_of(thread) == probe_model.as_deref()).cloned().collect();
            let mut node = on_model.iter().find_map(|thread| watch.stopped.get(thread).and_then(|stopped| stopped.node.clone()));
            for thread in &on_model {
                if node.is_some() {
                    break;
                }
                node = self.transcripts.view(thread).and_then(|view| view.node);
            }
            let Some(node) = node else { return LimitProbe::Unverified };
            if self.leasing.contains_key(&node) {
                return LimitProbe::Waiting;
            }
            let oldest_model = probe_model;
            let Ok((_, _, named)) = self.lease_context(harness, oldest_model.clone(), None).await else { return LimitProbe::Waiting };
            let probe = crate::grants::TurnOf { thread: None, message: None, turn: None, model: named.as_deref(), keeps_grant: false };
            let Some(request) = self.grants.lease_needed(&node, harness, &routing, &accounts, &probe, now) else {
                return LimitProbe::Recovered(format!("node {node} holds a good lease"), oldest_model);
            };
            let Some(broker) = self.grants.broker_for(&request.source) else { return LimitProbe::Waiting };
            let Some(generation) = self.limit_watch.generation(harness) else { return LimitProbe::Waiting };
            self.limit_watch.probing.insert(harness.to_owned());
            let (tx, harness) = (self.tx.clone(), harness.to_owned());
            tokio::spawn(async move {
                let result = broker.lease(&request).await;
                let _ = tx.send(Msg::LimitProbe { harness, generation, node, model: oldest_model, request, result });
            });
            return LimitProbe::Waiting;
        }
        // A harness put on pill-router: what pill-router says, never the
        // accounts' or models' rows, which say nothing of what it serves on
        // (B133: a legacy account left ok had every look wake every thread).
        let on_pill_router_alone = match pill_proto::api::chosen_sources(harness, &routing) {
            Some(_) => pill_proto::api::only_on_pill_router(harness, &routing),
            None => pill_proto::api::harness_auth(harness, &routing, &accounts) == pill_proto::api::EffectiveAuth::PillRouter,
        };
        if on_pill_router_alone {
            let look = pill_router_probe(
                harness,
                workspace.as_ref().and_then(|w| w.pill_router.as_ref()),
                &models,
                scope,
                periodic,
                reset_passed,
            );
            if look.nudge {
                self.ask_pill_router();
            }
            return look.probe;
        }
        // A harness whose models the record holds (the gateway's accounts,
        // sign-ins the hub keeps): their limits are read again, and the
        // record says whether they serve.
        let rows = {
            let names = models.clone();
            self.record
                .read(move |store| {
                    let mut out = Vec::new();
                    for name in &names {
                        let Some(model) = store.find::<pill_proto::Model>(name)? else { continue };
                        let mut serving = Vec::new();
                        for account in &model.accounts {
                            if let Some(account) = store.find::<pill_proto::Account>(account)? {
                                serving.push(account);
                            }
                        }
                        out.push((model, serving));
                    }
                    Ok(out)
                })
                .await
                .unwrap_or_default()
        };
        if rows.is_empty() {
            // Nothing the hub can read: the canary decides, once any known
            // reset is past.
            return LimitProbe::Unverified;
        }
        let mut verdict = LimitProbe::Waiting;
        for (model, serving) in rows {
            let free = |account: &pill_proto::Account| account.state == pill_proto::AccountState::Ok && !account.locks.iter().any(|lock| lock.model == model.name && lock.until > now);
            // Their limits read again soon, at most once a moment each.
            if let Some(gateway) = &self.gateway {
                use pill_gateway::hub::Reports as _;
                for account in serving.iter().filter(|account| !free(account)) {
                    gateway.feed().quota_stale(&account.name);
                }
            }
            // A model with no account the hub knows says nothing of its
            // capacity: never more than a canary.
            let any_free = serving.iter().any(free);
            match model.state {
                pill_proto::ModelState::Up if any_free && (back || reset_passed) => {
                    return LimitProbe::Recovered(format!("`{}` serves again", model.name), Some(model.name.clone()));
                }
                pill_proto::ModelState::Up => verdict = LimitProbe::Unverified,
                pill_proto::ModelState::Limited { until: Some(until) } if until <= now => verdict = LimitProbe::Unverified,
                pill_proto::ModelState::Limited { until: None } => verdict = LimitProbe::Unverified,
                _ => {}
            }
        }
        verdict
    }

    /// The broker answered the lease a harness's watch asked for `model`:
    /// granted, it is the node's lease from now, and the threads on that
    /// model are woken; refused for good, the threads stopped on the harness
    /// (on that model alone, where it refused the model) are let go.
    pub(super) async fn on_limit_probe(&mut self, harness: String, generation: u64, node: NodeId, model: Option<String>, request: crate::grant_broker::LeaseRequest, result: Result<crate::grant_broker::Lease, crate::grant_broker::LeaseError>) {
        self.limit_watch.probing.remove(&harness);
        let taken = self.grants.lease_taken(&node, &request, result, self.clock.now());
        if self.limit_watch.generation(&harness) != Some(generation) {
            return;
        }
        match taken {
            Ok(crate::grants::LeaseTaken::Leased) => self.watch_fan_out(&harness, &format!("the grant broker leased an account for node {node}"), model.as_deref()).await,
            Ok(crate::grants::LeaseTaken::KeptUnconfirmed) => self.watch_fan_out(&harness, &format!("node {node} kept its cached lease while the grant broker could not confirm it"), model.as_deref()).await,
            Err(crate::grant_broker::LeaseError::Retryable { .. }) => {}
            Err(err @ crate::grant_broker::LeaseError::Permanent { .. }) => {
                // A refusal of the model asked for alone lets only its
                // threads go; the others keep waiting on their own models.
                let refused = model.as_deref().filter(|_| err.model_only());
                let let_go = self.limit_watch.give_up_stopped_on(&harness, refused);
                match refused {
                    Some(model) => eprintln!("pill-hub: {harness}'s grant broker refused `{model}` for good ({err}); {} threads stopped at its limit on it are no longer resumed", let_go.len()),
                    None => eprintln!("pill-hub: {harness}'s grant broker refused for good ({err}); {} threads stopped at its limit are no longer resumed", let_go.len()),
                }
                for ended in self.limit_watch.drop_empty() {
                    eprintln!("pill-hub: stopped the usage-limit watch of {ended}: nothing waits on it");
                }
                self.tell_let_go().await;
            }
        }
    }

    /// One thread of `harness` goes first, its capacity unverified.
    pub(super) async fn watch_canary(&mut self, harness: &str, thread: &ThreadId) {
        let now = self.clock.now();
        let from_seq = self.transcripts.view(thread).map_or(0, |view| view.last_seq);
        let stopped = self.limit_watch.canary_sent(harness, thread, now, from_seq);
        eprintln!("pill-hub: {harness} may have capacity again: thread {thread} goes first");
        match stopped {
            Some(stopped) => {
                // Bound to the turn it stopped at: one run and ended since
                // makes this resume stale.
                let epoch = crate::limit_watch::ResumeEpoch { seq: self.transcripts.view(thread).map_or(0, |view| view.ended_seq), turn: stopped.turn, claims: stopped.claims, carry_on: stopped.carry_on };
                self.resume_stopped(thread, &epoch).await;
            }
            None => {
                // Woken with a whole default lease ahead of its claims.
                let items = self.parked_claim_items(thread).await;
                let tracked = self.retrying.get(thread).map(|held| held.claims.as_slice());
                self.queue_parked_claim_renewals(&items, thread, tracked, now, pill_proto::command::DEFAULT_ITEM_LEASE_MS, pill_proto::command::DEFAULT_ITEM_LEASE_MS);
                self.wake_held(thread, Duration::ZERO);
            }
        }
    }

    /// `harness` has capacity again: every thread waiting on it is woken,
    /// each after its own share of a moment, never all at once.
    ///
    /// Threads stopped by a provider outage are not woken by it (a model
    /// up, a lease or pill-router saying a model is available hold all
    /// through an outage): one of them on `model` (any, where none is
    /// named) goes first, once its backoff allows, and only once it gets
    /// through do the others follow.
    pub(super) async fn watch_fan_out(&mut self, harness: &str, why: &str, model: Option<&str>) {
        let fan = self.limit_watch.recovered_on(harness, model);
        if !(fan.held.is_empty() && fan.stopped.is_empty()) {
            self.watch_wake(harness, why, fan).await;
        }
        self.watch_outage_canary(harness, model).await;
    }

    /// One thread stopped by an outage on `harness` (on `model`, where one
    /// is named) goes first, where one is due
    /// ([`crate::limit_watch::LimitWatch::outage_canary_due`]): never more
    /// than one at a time, nor before its backoff is over.
    pub(super) async fn watch_outage_canary(&mut self, harness: &str, model: Option<&str>) {
        if !self.limit_watch.has_outage(harness) {
            return;
        }
        let allowed: Option<std::collections::BTreeSet<String>> = model.map(|model| [model.to_owned()].into());
        let now = self.clock.now();
        let outbox = &self.outbox;
        if let Some(thread) = self.limit_watch.outage_canary_due(harness, allowed.as_ref(), now, &|node| outbox.connected(node)) {
            eprintln!("pill-hub: {harness} answers, but that says nothing of its provider's outage: thread {thread} goes first");
            self.watch_canary(harness, &thread).await;
        }
    }

    /// The canary of `harness` got through (it is answering, or its turn
    /// ended through): the others follow. On pill-router (not on a lease),
    /// only those on a model pill-router serves now, as it says it fresh
    /// ([`pill_router_canary_scope`]); a canary on one model says nothing
    /// of another it cannot serve (B133). The canary and its backoff start
    /// again whoever is woken.
    pub(super) async fn watch_canary_succeeded(&mut self, harness: &str, why: &str) {
        let Some(models) = self
            .limit_watch
            .harnesses
            .get(harness)
            .map(|watch| watch.models())
        else {
            return;
        };
        let (workspace, accounts) = self
            .record
            .read(|store| {
                Ok::<_, StoreError>((
                    store.find::<Workspace>(WORKSPACE_KEY)?,
                    store.all::<pill_proto::Account>()?,
                ))
            })
            .await
            .unwrap_or_default();
        let routing = workspace
            .as_ref()
            .map(|w| w.routing.clone())
            .unwrap_or_default();
        let on_pill_router = !self.grants.runs_on_lease(harness, &routing, &accounts)
            && match pill_proto::api::chosen_sources(harness, &routing) {
                Some(_) => pill_proto::api::only_on_pill_router(harness, &routing),
                None => pill_proto::api::harness_auth(harness, &routing, &accounts) == pill_proto::api::EffectiveAuth::PillRouter,
            };
        let fan = if on_pill_router {
            let (allowed, wake_unknown) = pill_router_canary_scope(
                harness,
                workspace.as_ref().and_then(|w| w.pill_router.as_ref()),
                &models,
            );
            self.limit_watch
                .canary_succeeded(harness, Some(&allowed), wake_unknown)
        } else {
            self.limit_watch.canary_succeeded(harness, None, true)
        };
        if fan.held.is_empty() && fan.stopped.is_empty() {
            if on_pill_router {
                eprintln!("pill-hub: {harness}'s first thread got through ({why}), but pill-router serves none of the models its other threads wait on: they keep waiting");
            }
            for ended in self.limit_watch.drop_empty() {
                eprintln!(
                    "pill-hub: stopped the usage-limit watch of {ended}: nothing waits on it"
                );
            }
            return;
        }
        self.watch_wake(harness, why, fan).await;
    }

    /// Wakes the threads of `fan`, which waited on `harness`, one after
    /// another in priority order ([`crate::limit_watch::drain_order`]):
    /// what a person waits on first, then claimed and coordinated work,
    /// then background routines and hidden check-ins, each `step` after the
    /// one before, within its own bounded share of a moment
    /// ([`crate::limit_watch::drain_delay`]), never all at once. One read of
    /// the record for the whole drain classifies them, and lets go first of
    /// the threads with nothing left to resume (gone, archived, running
    /// again, a check-in a newer one stands in for, a worker whose claims
    /// all settled), so they take no slot. A stop whose resume is scheduled
    /// already is never scheduled twice.
    pub(super) async fn watch_wake(&mut self, harness: &str, why: &str, fan: crate::limit_watch::FanOut) {
        use crate::limit_watch::{drain_schedule, DrainSlot, RecoveryPriority, ResumeEpoch};
        eprintln!("pill-hub: {harness} has capacity again ({why}): waking {} held turns and resuming {} stopped threads", fan.held.len(), fan.stopped.len());
        // Held turns held no longer take no slot.
        let mut held = Vec::new();
        for thread in fan.held {
            if self.retrying.get(&thread).is_some_and(|held| held.held) || self.lease_held.contains_key(&thread) || self.signin_held.contains_key(&thread) {
                held.push(thread);
            } else {
                self.limit_watch.release_held(&thread);
            }
        }
        let ids: Vec<ThreadId> = held.iter().cloned().chain(fan.stopped.iter().map(|(thread, _)| thread.clone())).collect();
        // Unread, nothing is let go on a guess: every thread keeps its slot,
        // as claimed work.
        let read = self
            .record
            .read(move |store| {
                let mut rows = HashMap::new();
                for id in &ids {
                    if let Some(row) = store.find::<Thread>(id.as_str())? {
                        rows.insert(id.clone(), row);
                    }
                }
                // The open claimed items alone, by the `claim_thread` index.
                let items: Vec<Item> = store.claimed_open_items()?;
                // Each check-in's or worker's scope's newer ones alone,
                // through an index: never every thread of the workspace.
                let newest = newest_check_ins_among(rows.values(), |project, scope, after| store.threads_of_scope_after(project, scope, after))?;
                Ok::<_, StoreError>((rows, items, newest))
            })
            .await
            .ok();
        let now = self.clock.now();
        let mut slots = Vec::new();
        let mut epochs: HashMap<ThreadId, ResumeEpoch> = HashMap::new();
        for thread in held {
            let priority = match &read {
                Some((rows, items, _)) => {
                    // Gone, archived or no longer running: nothing to wake,
                    // no slot.
                    let Some(row) = rows.get(&thread).filter(|row| row.state == ThreadState::Running) else {
                        self.limit_watch.release_held(&thread);
                        continue;
                    };
                    let person = self.person_waits(&thread, row);
                    // A worker whose claims all settled while its turn was
                    // held ends here, never woken into a slot.
                    if let Some(held) = self.retrying.get(&thread).filter(|held| held.held && fenced_by(&thread, person, &held.claims, items)) {
                        let seq = held.seq;
                        self.fence_held(&thread, seq).await;
                        continue;
                    }
                    held_priority(Some(row), person, items)
                }
                None => RecoveryPriority::Claimed,
            };
            let held = self.retrying.get(&thread);
            let since = held.map(|held| held.since).or_else(|| self.lease_held.get(&thread).or_else(|| self.signin_held.get(&thread)).map(|held| held.since)).unwrap_or(now);
            let attempts = held.map_or(1, |held| held.attempts);
            slots.push(DrainSlot { thread, priority, held: true, since, attempts });
        }
        for (thread, stopped) in fan.stopped {
            let seq = self.transcripts.view(&thread).map_or(0, |view| view.ended_seq);
            // Its resume from this end is scheduled already: no second
            // slot, nor a second timer.
            if self.limit_watch.is_resume_pending_at(&thread, seq) {
                eprintln!("pill-hub: thread {thread}'s resume from its end at {seq} is scheduled already; not scheduled again");
                continue;
            }
            let priority = match &read {
                Some((rows, items, newest)) => {
                    let row = rows.get(&thread);
                    let person = row.is_some_and(|row| self.person_waits(&thread, row));
                    let mut drain = stopped_drain(row, person, &stopped.claims, items, newest);
                    // Told an answer to its own ask since it stopped: resumed
                    // with it, whatever became of its claims.
                    if let Some(row) = row.filter(|_| drain == StoppedDrain::Forget(CLAIMS_SETTLED)) {
                        if self.answer_waits(row).await {
                            drain = stopped_drain(Some(row), person, &[], items, newest);
                        }
                    }
                    match drain {
                        StoppedDrain::Forget(why) => {
                            self.watch_forget(&thread, why);
                            // Its failed message leaves its queue for good:
                            // nothing runs it beside an item placed again.
                            if why == CLAIMS_SETTLED {
                                if let Some(row) = row {
                                    self.settle_fenced(row).await;
                                }
                            }
                            continue;
                        }
                        StoppedDrain::Drop(why) => {
                            self.watch_drop(&thread, why);
                            continue;
                        }
                        StoppedDrain::Superseded => {
                            if let Some(head) = row.and_then(failed_head) {
                                self.refused.insert(thread.clone(), head);
                            }
                            self.watch_forget(&thread, "a newer check-in stands in for it");
                            continue;
                        }
                        StoppedDrain::Wake(priority) => priority,
                    }
                }
                None => RecoveryPriority::Claimed,
            };
            // Bound to the turn it stopped at, as kept when it stopped: one
            // run and ended since makes the resume stale.
            epochs.insert(thread.clone(), ResumeEpoch { seq, turn: stopped.turn.clone(), claims: stopped.claims, carry_on: stopped.carry_on });
            slots.push(DrainSlot { thread, priority, held: false, since: stopped.since, attempts: 1 });
        }
        let (step, jitter, most) = (self.config.limit_drain_step_ms, self.config.limit_drain_jitter_ms, self.config.limit_drain_max_delay_ms);
        for (slot, after) in drain_schedule(slots, step, jitter, most) {
            if slot.held {
                // Woken with a whole default lease ahead of its claims, by
                // the items read above (unread: left to the periodic look).
                if let Some((_, items, _)) = &read {
                    let tracked = self.retrying.get(&slot.thread).map(|held| held.claims.as_slice());
                    self.queue_parked_claim_renewals(items, &slot.thread, tracked, now, pill_proto::command::DEFAULT_ITEM_LEASE_MS, pill_proto::command::DEFAULT_ITEM_LEASE_MS);
                }
                self.wake_held(&slot.thread, after);
                continue;
            }
            let Some(epoch) = epochs.remove(&slot.thread) else { continue };
            self.limit_watch.resume_pending(&slot.thread, epoch.seq);
            self.later(after, Msg::LimitResume { thread: slot.thread.clone(), epoch });
        }
        for ended in self.limit_watch.drop_empty() {
            eprintln!("pill-hub: stopped the usage-limit watch of {ended}: nothing waits on it");
        }
    }

    /// A held turn of `thread` looks again after `after`: one held after a
    /// limit is run again where its model is free; one waiting on a lease
    /// asks again.
    ///
    /// The accounts its turn was limited on are no longer left out of its
    /// leases from now (any try before `after` sees that too): the watch
    /// saw capacity again, and leaving them out would refuse the node's
    /// healthy lease and ask the broker for none of them, at a limit again.
    pub(super) fn wake_held(&mut self, thread: &ThreadId, after: Duration) {
        let wake = if let Some(held) = self.retrying.get(thread).filter(|held| held.held) {
            Msg::Wake { thread: thread.clone(), seq: held.seq }
        } else if let Some(held) = self.lease_held.get(thread) {
            Msg::LeaseRetry { thread: thread.clone(), message: held.message.clone() }
        } else if let Some(held) = self.signin_held.get(thread) {
            Msg::SigninRetry { thread: thread.clone(), message: held.message.clone() }
        } else {
            return;
        };
        self.let_limited_back(thread, "woken");
        self.later(after, wake);
    }

    /// The accounts `thread`'s turn was limited on are leased to it again,
    /// its watch having seen capacity: said in the log where there were any.
    pub(super) fn let_limited_back(&self, thread: &ThreadId, how: &str) {
        let cleared = self.grants.clear_limited_for_wake(thread.as_str());
        if cleared > 0 {
            eprintln!("pill-hub: thread {thread} {how} by its usage-limit watch: {cleared} Antigravity accounts its turn was limited on are leased to it again");
        }
    }

    /// A thread stopped at a limit is due to be resumed, from the end and
    /// claims of `epoch`: only the resume its drain scheduled (never a
    /// duplicate, nor one let go since).
    pub(super) async fn on_limit_resume(&mut self, thread: ThreadId, epoch: crate::limit_watch::ResumeEpoch) {
        if !self.limit_watch.resume_due(&thread, epoch.seq) {
            return;
        }
        self.resume_stopped(&thread, &epoch).await;
    }

    /// A thread stopped at a limit runs again: with the message its harness
    /// never read, where that is back in its queue (never queued twice);
    /// else told to carry on, under an id of its own so it is queued once.
    /// Not a thread that runs, is archived or gone, nor a hidden hub thread
    /// a newer one of its scope stands in for (let go, never resumed). Nor one `epoch`
    /// no longer holds for: a newer turn of it ended since (that turn's end
    /// decides what comes next), or a worker every claim of which settled
    /// or was taken back, no person's words waiting on it (let go, its
    /// failed message taken off its queue for good).
    pub(super) async fn resume_stopped(&mut self, thread: &ThreadId, epoch: &crate::limit_watch::ResumeEpoch) {
        let Some(row) = self.thread(thread).await else { return };
        if matches!(row.state, ThreadState::Running | ThreadState::Archived) {
            return;
        }
        // Taken out of the queue by someone since it was sent on (a probe of
        // an outage that waited for room, say): never put back in it. Not
        // one whose running turn's wait for a resource was cancelled, which
        // rests the sweep too, before that turn stopped at its limit.
        let ended = row.last_turn.as_ref().map_or(0, |last| last.at);
        if self.sweep_rested.contains_key(thread) && (row.wait_cancelled_at.is_some() || self.wait_cancelled_since(&row, ended).await) {
            self.watch_forget(thread, "it was taken out of the queue, and rests until something new comes for it");
            return;
        }
        if resume_stale(epoch, &row) {
            // Let go, its count kept, and the canary it may have been sent
            // as cleared: never left out to time out as one that failed.
            self.watch_drop(thread, "it ran another turn since it was due to be resumed after its limit");
            return;
        }
        if self.resume_fenced(&row, &epoch.claims).await && !self.answer_waits(&row).await {
            // Its failed message leaves its queue for good: nothing runs it
            // beside an item placed again, a restart included.
            self.watch_forget(thread, CLAIMS_SETTLED);
            self.settle_fenced(&row).await;
            return;
        }
        if let Some((project, scope)) = worker_scope(&row) {
            // Only its scope's threads made after it can stand in for it:
            // read through an index, never every thread.
            let id = row.id.clone();
            let rows = self.record.read(move |store| store.threads_of_scope_after(&project, &scope, &id)).await.unwrap_or_default();
            if superseded_check_in(&row, &newest_check_ins(&rows)) {
                // Its failed message stays refused until it is archived:
                // never run beside the newer check-in.
                if let Some(head) = failed_head(&row) {
                    self.refused.insert(thread.clone(), head);
                }
                self.watch_forget(thread, "a newer check-in stands in for it");
                return;
            }
        }
        // A hidden hub thread with nothing queued (a check-in whose hub
        // messages were taken off it) is never told to carry on blind: only
        // one whose session has its prompt, or work of the turn that stopped.
        if row.origin.is_hidden_hub() && !self.again.contains_key(thread) && row.queued.is_empty() && !epoch.carry_on {
            self.watch_forget(thread, "hidden check-in has nothing queued to resume");
            return;
        }
        // Resumed with a whole default lease ahead of the claims it held.
        let items = self.parked_claim_items(thread).await;
        self.queue_parked_claim_renewals(&items, thread, Some(&epoch.claims), self.clock.now(), pill_proto::command::DEFAULT_ITEM_LEASE_MS, pill_proto::command::DEFAULT_ITEM_LEASE_MS);
        let attempt = self.limit_watch.resumes_of(thread);
        if self.again.contains_key(thread) || !row.queued.is_empty() {
            eprintln!("pill-hub: resuming thread {thread} after its limit with what waits in its queue (resume {attempt})");
        } else {
            let carry_on = QueuedMessage { id: String::new(), text: self.config.retry_text.clone(), by: Actor::Hub, at: self.clock.now(), via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: false, attached: Some(false), opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false };
            let seq = self.transcripts.view(thread).map_or(0, |view| view.ended_seq);
            if self.requeue(thread, format!("{WATCH_RESUME}{thread}:{seq}:{attempt}"), &carry_on, true, false).await.is_none() {
                return;
            }
            eprintln!("pill-hub: resuming thread {thread} after its limit, told to carry on (resume {attempt})");
        }
        // Its watch saw capacity again: the accounts its turn was limited
        // on are leased again (those Google turned away stay left out).
        self.let_limited_back(thread, "resumed");
        self.unrefuse(thread);
        self.want(thread).await;
    }

    /// The threads whose message, refused for what they run on
    /// (`runs_refused`), one of `runs_on` may repair
    /// ([`runs_on_lifts_refusal`]), or, of all its `events`, one of
    /// pill-router's: serving again ([`pill_router_serves_again`]), or any
    /// model turned on there, where its word may have refused it (whatever
    /// the model: a thread may name it by an alias, and the event by its
    /// id); or a model routed otherwise ([`pill_router_routes_otherwise`]),
    /// where no harness was named for it either.
    pub(super) async fn runs_refused_lifted_by(&self, runs_on: &[&Event], events: &[Event]) -> std::collections::HashSet<ThreadId> {
        let mut lifted = std::collections::HashSet::new();
        let router_back = events.iter().any(pill_router_serves_again) || runs_on.iter().any(|event| event.kind == EventKind::PillRouterModelSet);
        let routed_otherwise = events.iter().any(pill_router_routes_otherwise);
        if runs_on.is_empty() && !router_back {
            return lifted;
        }
        // Only a model up again is weighed by the role's order.
        let by_role = runs_on.iter().any(|event| event.kind == EventKind::ModelStateSet);
        for (thread, runs) in self.runs_refused.iter().filter(|(thread, _)| self.runs_refusal_holds(thread)) {
            let by_router = match runs.kind {
                RunsRefusalKind::PolicyOrRouter => router_back,
                RunsRefusalKind::NoHarness => routed_otherwise,
            };
            if by_router {
                lifted.insert(thread.clone());
                continue;
            }
            if runs_on.is_empty() {
                continue;
            }
            let Some(row) = self.thread(thread).await else { continue };
            let role = match row.role.clone().filter(|_| by_role && !row.chosen) {
                Some(role) => self.record.read_fast(move |store| store.find::<Role>(role.as_str())).await.ok().flatten(),
                None => None,
            };
            if runs_on.iter().any(|event| runs_on_lifts_refusal(event, &row, role.as_ref(), self.config.harness.as_deref())) {
                lifted.insert(thread.clone());
            }
        }
        lifted
    }

    /// Lets go of what `events` change where threads may run
    /// ([`placement_lift`]): each thread let go of asks for its turn again
    /// at once. Returns the threads whose turn waits for somewhere to run
    /// and is to be placed again now rather than at the end of its wait:
    /// the caller places them once the rest of the batch is taken up
    /// (Review 1 M1). A thread its harness's watch holds stays held, and
    /// only loses the mark that its refusal lasts, so the watch letting it
    /// go lets it run (Review 1 M3).
    pub(super) async fn lift_placements(&mut self, events: &[Event]) -> Vec<ThreadId> {
        let lifts: Vec<PlacementLift> = events.iter().filter_map(placement_lift).collect();
        if lifts.is_empty() {
            return Vec::new();
        }
        // A project's or a role's lift, or a waiting turn's edited message,
        // reads the thread's row, once.
        let reads_row = lifts.iter().any(|lift| matches!(lift, PlacementLift::Project(_) | PlacementLift::Role(_) | PlacementLift::Contact(_) | PlacementLift::Edited(..)));
        let refused: Vec<(ThreadId, String)> = self.refused.iter().map(|(thread, head)| (thread.clone(), head.clone())).collect();
        // Every waiting turn, refused or not: one refused for an earlier head
        // (a queue moved since) still waits, and is placed again (Review 2
        // Minor-A).
        let waiting: Vec<ThreadId> = self.waiting.keys().cloned().collect();
        let mut wanted = Vec::new();
        let mut placed_again = Vec::new();
        for (thread, refused_head) in refused.into_iter().map(|(t, h)| (t, Some(h))).chain(waiting.into_iter().map(|t| (t, None))) {
            // One whose sandbox could not be started is let go by a change
            // of a provider too: no node coming up tries it again.
            let lasting = refused_head.is_some() && [self.placement_refused.get(&thread), self.sandbox_start_refused.get(&thread)].contains(&refused_head.as_ref());
            let row = match reads_row {
                true => self.thread(&thread).await,
                false => None,
            };
            // A waiting turn's message is its carry-on, else its queue's head.
            let head = refused_head.clone().or_else(|| self.again.get(&thread).map(|again| again.id.clone()).or_else(|| row.as_ref().and_then(|row| row.queued.first()).map(|first| first.id.clone())));
            let project = row.as_ref().and_then(|row| row.project.as_ref()).map(|p| p.as_str().to_owned());
            let role = row.as_ref().and_then(|row| row.role.as_ref()).map(|r| r.as_str().to_owned());
            let contact = row.as_ref().and_then(|row| row.assistant.as_ref()).map(|tag| tag.contact_id.as_str().to_owned());
            // A failed message its fence left queued is let go only by what
            // is done to its own thread, never by a change for many.
            // Nor is one refused for what the thread runs on: where many may
            // run says nothing of that.
            let own_only = refused_head.is_some() && (self.fence_holds(&thread) || self.runs_refusal_holds(&thread));
            let lifts_it = |lift: &PlacementLift| (!own_only || matches!(lift, PlacementLift::Thread(_) | PlacementLift::Edited(..))) && placement_lifts(lift, &thread, head.as_deref(), lasting, project.as_deref(), role.as_deref(), contact.as_deref());
            if !lifts.iter().any(lifts_it) {
                continue;
            }
            let limit_held = self.limit_watch.is_watching(&thread) || self.limit_watch.is_outage_parked(&thread);
            match lift_action(refused_head.is_some(), limit_held) {
                LiftAction::Unmark => {
                    self.placement_refused.remove(&thread);
                    self.sandbox_parked.remove(&thread);
                    self.sandbox_start_refused.remove(&thread);
                    self.runs_refused.remove(&thread);
                }
                LiftAction::Want => {
                    // Its cut turn is taken up where it runs now, ahead of
                    // what was refused behind it.
                    if Box::pin(self.wake_for_cut(&thread)).await {
                        continue;
                    }
                    self.unrefuse(&thread);
                    // Any lift of where it may run (its own target, its
                    // project's, the workspace's or its role's, a reach, a
                    // provider, an edit of its head), whether or not its
                    // effective target changed: a message parked unstarted
                    // for its sandbox is let go of that park, its backoff
                    // and its time to live started afresh, so one moved off
                    // a paused provider starts where it runs now (#48008).
                    // Rare enough that a reset with no move costs little.
                    if self.transcripts.view(&thread).and_then(|view| view.pending_recovery).is_some_and(|p| p.parked && p.unstarted) {
                        self.transcripts.set_durable(&thread, Meta::PendingRecovery(None)).await;
                    }
                    wanted.push(thread);
                }
                LiftAction::PlaceAgain if !placed_again.contains(&thread) => placed_again.push(thread),
                LiftAction::PlaceAgain => {}
            }
        }
        // Moved with nothing refused (its queue empty): its cut turn is
        // taken up all the same, so nothing that comes later waits for one
        // no wake is armed for.
        for lift in &lifts {
            if let PlacementLift::Thread(thread) = lift {
                if !self.refused.contains_key(thread) && !wanted.contains(thread) {
                    Box::pin(self.wake_for_cut(thread)).await;
                }
            }
        }
        for thread in wanted {
            self.want(&thread).await;
        }
        placed_again
    }

    /// The turns waiting for room at another machine while theirs is away
    /// ([`Runner::waits_for_room`]), in the order of their ids.
    pub(super) fn room_waiters(&self) -> Vec<ThreadId> {
        let mut threads: Vec<ThreadId> = self.waits_for_room.iter().cloned().collect();
        threads.sort();
        threads
    }

    /// The threads whose turn waits for somewhere to run, for room or for
    /// want of any machine, in the order of their ids. Never one that waits
    /// for its cloud sandbox to be made ready ([`Runner::sandbox_said`]):
    /// it is placed as that ends, and placed again before, it would say it
    /// is being made ready over why it could not be
    /// ([`Msg::SandboxFailed`]), a refusal for good taken as one for now.
    pub(super) fn waiters(&self) -> Vec<ThreadId> {
        let mut threads: Vec<ThreadId> = self.waiting.keys().filter(|thread| !self.sandbox_said.contains_key(*thread)).cloned().collect();
        threads.sort();
        threads
    }

    /// A machine went away: each turn waiting for room at another looks
    /// again at which are up. With one left it waits on for that; with none
    /// it waits for a node from now, as any turn does, and fails once that
    /// wait is over ([`Runner::on_no_node`]).
    pub(super) async fn look_again_for_room(&mut self) {
        self.place_again(self.room_waiters()).await;
    }

    /// Places again each turn [`Runner::lift_placements`] let go of that
    /// still waits for somewhere to run.
    pub(super) async fn place_again(&mut self, threads: Vec<ThreadId>) {
        for thread in threads {
            if self.waiting.contains_key(&thread) {
                self.dispatch(&thread, None, false).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P2-1: a carry-on saying what its cut withdrew is the hub's alone:
    /// pure, so a fenced worker's queue lets it go, cut once or twice
    /// before its pickup; never with someone's words in it, nor an older
    /// hub's carry-on the prompts do not name. It is never coalesced into
    /// a later run-again prompt: what it says outlives a second cut.
    #[test]
    fn a_carry_on_saying_withdrawn_asks_is_pure_and_never_coalesced() {
        let config = crate::config::Config::at("/nowhere");
        let prompts = [config.retry_text.as_str(), config.transient_again.as_str(), config.signin_again.as_str(), config.carry_on.as_str()];
        let hub_only = Folded::of([&Actor::Hub]);
        let note = format!("{WITHDRAWN_ASKS_HEADER}\n- `ask_01ARZ3NDEKTSV4RRFFQ69G5FA1` \u{2014} May I tag the release?");
        let carry_on = &config.carry_on;
        let noted = recovery_message("failed-req-1".into(), format!("{carry_on}\n\n{note}"), 0);
        assert!(pure_run_again_content(&prompts, &noted, &hub_only), "carry-on and what its cut withdrew");
        assert!(pure_run_again(&prompts, &noted, &hub_only), "put back by a failed turn");
        let twice = recovery_message("failed-req-2".into(), format!("{carry_on}\n\n{note}\n\n{carry_on}\n\n{note}"), 0);
        assert!(pure_run_again_content(&prompts, &twice, &hub_only), "cut twice before its pickup");
        let jobs = format!("{ACTIVE_JOBS_HEADER}\n- `job_01ARZ3NDEKTSV4RRFFQ69G5FA1` (running) \u{2014} cargo test");
        for said in [format!("{carry_on}\n\n{jobs}"), format!("{carry_on}\n\n{jobs}\n\n{note}")] {
            assert!(pure_run_again_content(&prompts, &recovery_message("failed-req-5".into(), said, 0), &hub_only), "its thread's jobs still going are the hub's words too");
        }
        assert!(!pure_run_again_content(&prompts, &recovery_message("failed-req-6".into(), format!("{carry_on}\n\n{jobs}\n\nShip it"), 0), &hub_only), "a steer after them");
        let steered = recovery_message("failed-req-3".into(), format!("{carry_on}\n\n{note}\n\nShip it"), 0);
        assert!(!pure_run_again_content(&prompts, &steered, &hub_only), "a steer in its text");
        let member = Actor::Member { member: pill_proto::IdGen::new().id(1) };
        assert!(!pure_run_again_content(&prompts, &noted, &Folded::of([&Actor::Hub, &member])), "a member's words folded in");
        let older = recovery_message("failed-req-4".into(), "Continue where you left off.".into(), 0);
        assert!(!pure_run_again_content(&prompts, &older, &hub_only), "an older hub's carry-on is none of these prompts");

        // What a run again says of the claims taken: no part of a pure one.
        // What was told only for its turn is taken out before it is asked.
        let taken = "What happened:\n- Claim revoked: your claim on `itm_01ARZ3NDEKTSV4RRFFQ69G5FA1` (Count the files) was taken: Mine now. Stop your work on it now.";
        let lapsed = "What happened:\n- Lease lapsed: your lease on `itm_01ARZ3NDEKTSV4RRFFQ69G5FA1` (Count the files) lapsed.";
        let again = |rest: &str| recovery_message("failed-req-7".into(), format!("{}\n\n{rest}", config.retry_text), 0);
        let told = |message: &QueuedMessage, folded: &Folded| claims_told_alone(&prompts, message, folded);
        assert!(!pure_run_again_content(&prompts, &again(taken), &hub_only), "a claim taken");
        assert_eq!(told(&again(taken), &hub_only).as_deref(), Some(taken), "a claim taken");
        let two = format!("{taken}\n\n{taken}");
        assert_eq!(told(&again(&two), &hub_only), Some(two), "two, one after the other");
        assert_eq!(told(&again(&format!("{taken}\n\nShip it")), &hub_only), None, "a steer after it");
        assert_eq!(told(&again(&format!("{taken}\n- An answer came")), &hub_only), None, "what else it was told");
        assert_eq!(told(&again(lapsed), &hub_only), None, "nor any other line");
        assert_eq!(told(&again(taken), &Folded::of([&Actor::Hub, &member])), None, "a member's words folded in");
        assert_eq!(told(&recovery_message("failed-req-8".into(), taken.into(), 0), &hub_only), None, "with no prompt of the hub's before it");
        assert_eq!(told(&recovery_message("failed-req-9".into(), carry_on.clone(), 0), &hub_only), None, "a bare carry-on tells none");

        let bare = recovery_message("again-2".into(), carry_on.clone(), 0);
        assert!(coalesces_run_again(&prompts, carry_on, None, &bare, true), "a bare carry-on is one with the next");
        assert!(!coalesces_run_again(&prompts, carry_on, None, &noted, true), "one saying withdrawn asks is kept");
        assert!(!is_run_again_prompt(&prompts, &noted.text));
    }

    /// A store with one open item claimed by a thread for `lease` ms at
    /// `now`, as the record keeps them.
    fn claimed_for(lease: Millis) -> (SqliteStore, pill_proto::ItemId, ThreadId, Millis) {
        use pill_proto::command::{ItemFile, NewClaim, ThreadCreate};
        use pill_record::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Worker" })).unwrap();
        let thread: ThreadId = match store.apply(&pill_proto::Envelope::new("c1", me.clone(), Command::ThreadCreate(create)), now).unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let mut file: ItemFile = serde_json::from_value(serde_json::json!({ "thread": thread, "title": "Write the notes" })).unwrap();
        file.claim = Some(serde_json::from_value::<NewClaim>(serde_json::json!({ "thread": thread, "lease": lease })).unwrap());
        store.apply(&pill_proto::Envelope::new("c2", me, Command::ItemFile(file)), now).unwrap();
        let item = store.all::<Item>().unwrap().into_iter().next().expect("the item").id;
        (store, item, thread, now)
    }

    fn item_of(store: &SqliteStore, item: &pill_proto::ItemId) -> Item {
        store.find::<Item>(item.as_str()).unwrap().expect("the item")
    }

    /// Only a live claim of the thread's own, on an open item, whose lease
    /// ends within the margin (and, tracked, of the epoch it was parked
    /// with) is due: never one with more time left, a lapsed one, another
    /// thread's, a later epoch's or one on an item no longer open.
    #[test]
    fn only_an_expiring_live_tracked_claim_is_due_for_renewal() {
        let (store, id, thread, now) = claimed_for(3_600_000);
        let item = item_of(&store, &id);
        let claim = item.claim.clone().expect("claimed");
        let (epoch, until) = (claim.epoch, claim.lease_until);
        assert_eq!(until, now + 3_600_000);
        let items = [item.clone()];
        let margin = LIMIT_LEASE_RENEW_MARGIN_MS;
        let due = vec![(id.clone(), epoch, until)];

        // Within the margin: due; its last live millisecond too.
        assert_eq!(claims_needing_limit_renewal(&items, &thread, None, until - margin, margin), due);
        assert_eq!(claims_needing_limit_renewal(&items, &thread, None, until - 5 * 60_000, margin), due);
        assert_eq!(claims_needing_limit_renewal(&items, &thread, None, until - 1, margin), due);
        // More than the margin left: not yet.
        assert!(claims_needing_limit_renewal(&items, &thread, None, until - margin - 1, margin).is_empty());
        assert!(claims_needing_limit_renewal(&items, &thread, None, now, margin).is_empty());
        // Lapsed: never revived.
        assert!(claims_needing_limit_renewal(&items, &thread, None, until, margin).is_empty());
        assert!(claims_needing_limit_renewal(&items, &thread, None, until + 60_000, margin).is_empty());
        // Tracked: only the epoch it was parked with.
        let at = until - 5 * 60_000;
        assert_eq!(claims_needing_limit_renewal(&items, &thread, Some(&[(id.clone(), epoch)]), at, margin), due);
        assert!(claims_needing_limit_renewal(&items, &thread, Some(&[(id.clone(), epoch + 1)]), at, margin).is_empty(), "a later epoch is never touched");
        assert!(claims_needing_limit_renewal(&items, &thread, Some(&[]), at, margin).is_empty(), "parked holding nothing");
        // Another thread's claim.
        let other: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();
        assert!(claims_needing_limit_renewal(&items, &other, None, at, margin).is_empty());
        // An item no longer open.
        for state in [ItemState::Closed, ItemState::Dropped, ItemState::Later] {
            let mut gone = item.clone();
            gone.state = state;
            assert!(claims_needing_limit_renewal(&[gone], &thread, None, at, margin).is_empty(), "{state:?}");
        }
        // No claim at all.
        let mut unclaimed = item.clone();
        unclaimed.claim = None;
        assert!(claims_needing_limit_renewal(&[unclaimed], &thread, None, at, margin).is_empty());
    }

    /// A turn held again is tracked by the claims it held when first held
    /// and those it took as it ran again, in that order, each claim (item
    /// and epoch) once; one taken again on the same item is a claim more.
    #[test]
    fn a_turn_held_again_tracks_the_claims_it_took_as_it_ran_again() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (pill_proto::ItemId, pill_proto::ItemId) = (ids.id(1), ids.id(2));
        let first = [(a.clone(), 1)];
        assert_eq!(held_again_claims(&first, vec![(a.clone(), 1), (b.clone(), 4)]), vec![(a.clone(), 1), (b.clone(), 4)], "one taken as it ran again joins");
        assert_eq!(held_again_claims(&first, Vec::new()), first.to_vec(), "unread or settled since: the first are kept");
        assert_eq!(held_again_claims(&[], vec![(b.clone(), 4)]), vec![(b.clone(), 4)], "first held holding none");
        assert_eq!(held_again_claims(&first, vec![(a.clone(), 2)]), vec![(a.clone(), 1), (a.clone(), 2)], "the same item taken again");
        assert_eq!(held_again_claims(&[(a.clone(), 1), (b.clone(), 4)], vec![(b.clone(), 4), (a.clone(), 1)]), vec![(a, 1), (b, 4)], "never twice");
    }

    /// A held turn run again renews only a claim with no more than 20
    /// minutes left: one a waker just topped up to the default lease is
    /// left as it is; one with 20 minutes or less is due.
    #[test]
    fn a_run_again_renews_only_a_claim_with_less_than_twenty_minutes_left() {
        const MINUTE: Millis = 60_000;
        assert_eq!(RUN_AGAIN_RENEW_MARGIN_MS, 20 * MINUTE);
        let (store, id, thread, _) = claimed_for(pill_proto::command::DEFAULT_ITEM_LEASE_MS);
        let item = item_of(&store, &id);
        let until = item.claim.as_ref().expect("claimed").lease_until;
        let items = [item];
        assert!(claims_needing_limit_renewal(&items, &thread, None, until - pill_proto::command::DEFAULT_ITEM_LEASE_MS + MINUTE, RUN_AGAIN_RENEW_MARGIN_MS).is_empty(), "topped up a minute ago");
        assert_eq!(claims_needing_limit_renewal(&items, &thread, None, until - 20 * MINUTE, RUN_AGAIN_RENEW_MARGIN_MS).len(), 1, "20 minutes left");
    }

    /// The hub's renewal of a due claim (`item.renew`, as the hub, for the
    /// default lease) extends it, its epoch kept; it never shortens a
    /// longer lease, and a lapsed one is refused.
    #[test]
    fn the_hubs_renewal_extends_an_expiring_claim_and_never_shortens_a_longer_one() {
        use pill_proto::command::{ItemClaim, DEFAULT_ITEM_LEASE_MS};
        use pill_record::RecordStore;
        let renew = |item: &pill_proto::ItemId, thread: &ThreadId| Command::ItemRenew(ItemClaim { item: item.clone(), thread: Some(thread.clone()), lease: DEFAULT_ITEM_LEASE_MS });

        // Expiring: renewed for the default lease from now, the same claim.
        let (mut store, id, thread, _) = claimed_for(3_600_000);
        let before = item_of(&store, &id).claim.expect("claimed");
        let at = before.lease_until - 5 * 60_000;
        let due = claims_needing_limit_renewal(&[item_of(&store, &id)], &thread, Some(&[(id.clone(), before.epoch)]), at, LIMIT_LEASE_RENEW_MARGIN_MS);
        assert_eq!(due.len(), 1);
        store.apply(&pill_proto::Envelope::new("renew", Actor::Hub, renew(&id, &thread)), at).unwrap();
        let after = item_of(&store, &id).claim.expect("still claimed");
        assert_eq!((after.thread.clone(), after.epoch, after.lease_until), (thread.clone(), before.epoch, at + DEFAULT_ITEM_LEASE_MS));
        assert_eq!((after.active_at, after.nudged_at, after.idle_check_ins), (before.active_at, before.nudged_at, before.idle_check_ins), "the hub's keepalive is no activity on the claim");
        assert!(after.lease_until > before.lease_until);
        // Now well inside its lease: not due again.
        assert!(claims_needing_limit_renewal(&[item_of(&store, &id)], &thread, None, at + 60_000, LIMIT_LEASE_RENEW_MARGIN_MS).is_empty());

        // A longer lease is never shortened by the default one.
        let (mut store, id, thread, now) = claimed_for(4 * 3_600_000);
        let long = item_of(&store, &id).claim.expect("claimed");
        store.apply(&pill_proto::Envelope::new("renew", Actor::Hub, renew(&id, &thread)), now + 60_000).unwrap();
        let kept = item_of(&store, &id).claim.expect("still claimed");
        assert_eq!((kept.epoch, kept.lease_until), (long.epoch, long.lease_until), "never shortened");

        // Lapsed: refused, never revived.
        let (mut store, id, thread, now) = claimed_for(3_600_000);
        assert!(store.apply(&pill_proto::Envelope::new("renew", Actor::Hub, renew(&id, &thread)), now + 3_600_000).is_err(), "a lapsed lease is never honoured");
    }

    /// A periodic keepalive's renewal lasts the default lease, or the
    /// margin and a period more where the period is long (an override of
    /// half an hour or more): look after look, a parked thread's claim
    /// never lapses between two, and each renewal moves its lease on (no
    /// renewal is a write that changes nothing).
    #[test]
    fn a_periodic_keepalive_never_lets_a_claim_lapse_between_looks_nor_renews_for_nothing() {
        use pill_proto::command::{ItemClaim, DEFAULT_ITEM_LEASE_MS};
        use pill_record::RecordStore;
        const MINUTE: Millis = 60_000;
        // The defaults (the limit watch's 30 s, the sweep's 15 s) renew for
        // the default lease.
        for every in [15_000, 30_000, 5 * MINUTE] {
            let margin = LIMIT_LEASE_RENEW_MARGIN_MS.max(2 * every);
            assert_eq!(parked_renewal_lease(margin, every), DEFAULT_ITEM_LEASE_MS, "{every}");
        }
        assert_eq!(parked_renewal_lease(Millis::MAX, Millis::MAX), pill_proto::command::MAX_ITEM_LEASE_MS, "saturates, then capped at the longest lease");
        assert_eq!(parked_renewal_lease(48 * 60 * MINUTE, 48 * 60 * MINUTE), pill_proto::command::MAX_ITEM_LEASE_MS, "never past the longest lease");
        for every in [15_000, 30_000, 10 * MINUTE, 20 * MINUTE, 30 * MINUTE, 45 * MINUTE, 2 * 60 * MINUTE] {
            let margin = LIMIT_LEASE_RENEW_MARGIN_MS.max(2 * every);
            let lease = parked_renewal_lease(margin, every);
            assert!(lease >= DEFAULT_ITEM_LEASE_MS && lease > margin && lease >= margin + every, "{every}: {lease}");
            // Claimed with just the margin left: due at the first look.
            let (mut store, id, thread, now) = claimed_for(margin);
            let epoch = item_of(&store, &id).claim.expect("claimed").epoch;
            let mut renewals = 0;
            for look in 0..12 {
                let at = now + look * every;
                let before = item_of(&store, &id).claim.expect("still claimed");
                assert!(before.lease_until > at, "{every}: lapsed before look {look}: {before:?}");
                for (item, _, _) in claims_needing_limit_renewal(&[item_of(&store, &id)], &thread, Some(&[(id.clone(), epoch)]), at, margin) {
                    let renew = Command::ItemRenew(ItemClaim { item, thread: Some(thread.clone()), lease });
                    store.apply(&pill_proto::Envelope::new(format!("renew-{look}"), Actor::Hub, renew), at).unwrap();
                    let after = item_of(&store, &id).claim.expect("still claimed");
                    assert!(after.lease_until > before.lease_until, "{every}: a renewal at look {look} changed nothing: {after:?}");
                    assert_eq!(after.epoch, epoch);
                    renewals += 1;
                }
            }
            assert!(renewals >= 1, "{every}: never renewed");
        }
    }
}
