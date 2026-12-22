//! An item an open blocking ask is about waits on that ask: it is not
//! ready (`hub::ready_now`, the check-in digest's ready items and the
//! ready counts of its roles), not started by the hub (`auto_dispatch`),
//! and no wake for room or a resolved wait names or counts it, gated item
//! or not, whatever gate the ask names, and whoever raised it (a thread of
//! another project too). A non-blocking ask about an ungated item holds
//! nothing back; any open ask about a gated item still does. Settled, the
//! ask holds it back no more: approved (a yes, or withdrawn by a standing
//! approval that covers it), the hub starts it as before; declined (a "No",
//! or words instead of a yes) or otherwise withdrawn, the hub never starts
//! it on its own (`auto_dispatch` off) and Hive places it. An item, claimed or not, waiting on
//! the member's blocking ask (or, gated, on any ask of the member's) is no
//! work of Hive's, so a check-in skipped when inactive stays quiet; one
//! stuck, or whose ask is Hive's, still wakes it. A stalled
//! claim taken back from an item an ask holds is neither told to Hive to
//! place nor named in the digest to recover. Only an ask the project's work sees counts: one moved
//! behind a sealed wall or raised in a conversation of the owner's
//! assistant held from work holds nothing back and changes nothing, nor
//! does it as its thread is removed, with whatever kept it from work.
//!
//! `itm_01MA867D00A8D7TWHWZT1J7RKR` (`waves/active #33326`),
//! `itm_01MB1X0X01Q6G2Q6Q4PYHS9B84` (`bugs/triage #90519`).
//!
//! Run with `cargo nextest run -p pill-record --test ask_flows blocking_ask_ready::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, SqliteStore, CHECK_IN, EVENT_COALESCE_MS, TOLD};
use serde_json::{json, Value};

const DEPLOY: &str = "deploy_prod";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

// ----------------------------------------------------------------- setup

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// A project with the gate [`DEPLOY`] the member decides, an outcome, its
/// workhorse and its Hive discussion.
struct Lab {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    hive: ThreadId,
}

fn lab() -> Lab {
    lab_in(World::new())
}

fn lab_in(mut w: World) -> Lab {
    let project = w.project("Spring launch");
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides: Decides::Ask { member: None } });
    w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates }));
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    Lab { w, project, outcome, workhorse, hive }
}

impl Lab {
    /// Files an item held for the workhorse, started by the hub only when
    /// `auto`, gated by `gates`.
    fn file(&mut self, title: &str, auto: bool, gates: &[&str]) -> ItemId {
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(self.workhorse.clone()) });
        file.auto_dispatch = Some(auto);
        file.gate = gates.iter().map(|g| (*g).to_owned()).collect();
        self.w.file(self.w.member(), file).0
    }

    /// Hive asks the member about `item`: an approval, `blocking` or not,
    /// for `gate` when one is named.
    fn hive_asks(&mut self, item: &ItemId, blocking: bool, gate: Option<&str>) -> AskId {
        self.hive_asks_with(item, blocking, gate, approve())
    }

    /// [`Lab::hive_asks`], with `part` in place of the approval.
    fn hive_asks_with(&mut self, item: &ItemId, blocking: bool, gate: Option<&str>, part: NewPart) -> AskId {
        let hive = self.hive.clone();
        let ask = raised(&self.w.ok(World::agent(&hive), raising(None, item, blocking, gate, part)));
        assert_eq!(ask.for_hive, None, "the premise: the member's");
        assert_eq!((ask.blocking, ask.state), (blocking, AskState::Open), "the premise");
        ask.id
    }

    fn digest(&self) -> (CheckInDigest, String) {
        self.w.store.check_in_digest(&self.project, self.w.now, None, Some(&pill_record::ReadGate::open())).unwrap()
    }

    /// Whether the digest names `item` among the ready, and how many ready
    /// items it counts for the workhorse.
    fn ready(&self, item: &ItemId) -> (bool, u32) {
        let (digest, _) = self.digest();
        let named = digest.ready.iter().any(|r| &r.item == item);
        let room = digest.roles.iter().find(|r| r.role == self.workhorse).expect("the workhorse's room");
        (named, room.ready)
    }

    fn claimer(&self, item: &ItemId) -> Option<ThreadId> {
        self.w.item(item).claim.map(|c| c.thread)
    }
}

fn approve() -> NewPart {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    serde_json::from_value(part).unwrap()
}

fn question() -> NewPart {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    part["required"] = true.into();
    serde_json::from_value(part).unwrap()
}

fn raising(thread: Option<&ThreadId>, item: &ItemId, blocking: bool, gate: Option<&str>, part: NewPart) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: thread.cloned(),
        to: None,
        title: "Ship the signed build?".into(),
        attachments: Vec::new(),
        blocking,
        gate: gate.map(str::to_owned),
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: Brief { context: "The release goes out once it is approved: a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn answer_no(w: &mut World, ask: &AskId) {
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::No,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert_eq!(w.ask(ask).state, AskState::Answered, "the premise: answered");
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) -> Applied {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(at_once),
            compact: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            speed: None,
            source: None,
        }),
    )
}

fn want_turn(w: &mut World, thread: &ThreadId) -> Output {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
}

fn end(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap()
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// Every check-in or scoped worker of `project` the hub opened and has not
/// archived run to its end, then every message waiting taken.
fn settle(w: &mut World, project: &ProjectId) {
    let open: Vec<ThreadId> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .map(|t| t.id)
        .collect();
    for id in open {
        if want_turn(w, &id) == Output::Started {
            end(w, &id);
        }
    }
    drain(w, project);
}

/// What the hub has told the project's threads and not yet been taken.
fn told(w: &World, project: &ProjectId) -> String {
    let mut text = String::new();
    for thread in w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)) {
        for message in thread.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)) {
            text.push_str(&message.text);
            text.push('\n');
        }
    }
    text
}

/// Whether a tick's periodic beat for `project` took it as active.
fn woken(events: &[Event], project: &ProjectId) -> bool {
    events_of(events, EventKind::ProjectHiveCheckedIn).iter().any(|e| e.row.id == project.as_str() && e.detail.get("thread").is_some())
}

fn stays_quiet(w: &mut World, project: &ProjectId, times: usize, what: &str) {
    for n in 0..times {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(!woken(&events, project), "{what} (interval {n}): woken as active: {events:?}");
    }
}


/// The newest check-in of a project not archived.
fn check_in_thread(w: &World, project: &ProjectId) -> Option<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN) && t.state != ThreadState::Archived)
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all.pop()
}

/// Every check-in of the project archived and every message taken, so
/// nothing earlier holds the next wake back; then an hour passes.
fn quiet_down(w: &mut World, project: &ProjectId) {
    while let Some(thread) = check_in_thread(w, project) {
        w.ok(w.member(), Command::ThreadArchive(OnThread { thread: thread.id }));
    }
    drain(w, project);
    w.pass(HOUR);
}

/// The told line that starts with `head`, if any was told.
fn told_line(w: &World, project: &ProjectId, head: &str) -> Option<String> {
    told(w, project).lines().find_map(|l| l.strip_prefix("- ").filter(|l| l.starts_with(head)).map(str::to_owned))
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 6 * HOUR }));
    assert_eq!(w.item(item).claim.map(|c| c.thread).as_ref(), Some(by), "the premise: claimed");
}

fn withdraw(w: &mut World, by: &ThreadId, ask: &AskId) {
    w.ok(World::agent(by), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed.".into() }));
    assert_eq!(w.ask(ask).state, AskState::Withdrawn, "the premise: withdrawn");
}

fn seal(w: &mut World, project: &ProjectId) {
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
}

fn move_to(w: &mut World, thread: &ThreadId, project: Option<&ProjectId>) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() }));
    assert_eq!(thread_row(w, thread).project.as_ref(), project, "the premise: moved");
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The iMessage line, with the owner's own conversation on it opened: his
/// assistant thread, outside every project.
fn imessage(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}
// ------------------------------------------------------------- the repro

/// The report: an ungated item held for a bounded role with room, one
/// waiting behind it and a hold on it in the ledger (renewed as Hive
/// does), with an open blocking ask for a gate about it. A claimed item
/// keeps the project active, so
/// check-ins open. Check-in after check-in it is not ready, its role counts
/// it nowhere and no idle capacity is said to wait on it, though each
/// check-in left slots free and placed nothing.
#[test]
fn a_blocking_ask_keeps_an_ungated_item_out_of_ready_and_friction() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 4);
    let ship = lab.file("Ship the build", false, &[]);
    let mut behind = item_under(&lab.outcome, "Announce it");
    behind.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    behind.auto_dispatch = Some(false);
    behind.waits_on = vec![waits_on_item(&ship)];
    lab.w.file(lab.w.member(), behind);
    assert_eq!(lab.w.item(&ship).behind, 1, "the premise: one waits behind it");
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    lab.w.pass(EVENT_COALESCE_MS);
    assert_eq!(lab.ready(&ship), (true, 1), "the premise: ready before the ask");
    // Claimed work keeps the project active: its check-ins open.
    let lights = lab.file("Keep the lights on", false, &[]);
    let worker = lab.w.thread_in(&project, &workhorse, "Worker");
    claim(&mut lab.w, &worker, &lights);

    let ask = lab.hive_asks(&ship, true, Some(DEPLOY));
    assert_eq!(lab.w.ask(&ask).gate.as_deref(), Some(DEPLOY));
    assert!(lab.w.item(&ship).gate.is_empty(), "the premise: ungated");

    let mut shown_as_ready = Vec::new();
    for n in 0..3 {
        // Held in the ledger, renewed in new words each check-in as Hive
        // renews a hold, so it never lapses.
        lab.w.ok(
            lab.w.member(),
            Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
                project: Some(project.clone()),
                upsert_holds: Some(vec![CheckInHoldInput { item: ship.clone(), reason: format!("waits on deploy window {n}"), recheck_condition: "once deploy is approved".into(), release_item: None, remaining_check_ins: (), updated_at: () }]),
                ..Default::default()
            }),
        );
        quiet_down(&mut lab.w, &project);
        lab.w.pass(10 * MINUTE);
        lab.w.tick();
        let check_in = check_in_thread(&lab.w, &project).unwrap_or_else(|| panic!("check-in {n}: none opened"));
        let started_at = lab.w.now;
        if want_turn(&mut lab.w, &check_in.id) == Output::Started {
            end(&mut lab.w, &check_in.id);
        }
        lab.w
            .hub(Command::HubCheckInScored(CheckInScored {
                project: project.clone(),
                thread: check_in.id.clone(),
                started_at,
                start_rev: 0,
                end_rev: None,
                tool_calls: 0,
                read_calls: 0,
                free_slots_before: 4,
                outcome: "completed".into(),
            }))
            .unwrap();
        if lab.w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_shown.contains(&ship) {
            shown_as_ready.push(n);
        }
    }
    // What friction reads: check-ins in a row that left at least two slots
    // free and placed nothing, and the ready items that wait on a hold.
    let cards = lab.w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_scorecards;
    assert!(cards.len() >= 2 && cards.iter().all(|c| c.free_slots_after >= 2 && c.dispatches == 0), "the premise: {cards:?}");
    let (digest, text) = lab.digest();
    assert!(!digest.friction.iter().any(|f| f.contains("idle capacity")), "idle capacity said to wait on it: {:?}", digest.friction);
    assert_eq!((digest.ready_count, digest.ready.len()), (0, 0), "ready: {text}");
    let room = digest.roles.iter().find(|r| r.role == workhorse).unwrap();
    assert_eq!(room.ready, 0, "the workhorse counts it: {text}");
    assert!(shown_as_ready.is_empty(), "shown as ready at check-ins {shown_as_ready:?}");
}

// ----------------------------------------------------------- wakes and focus

/// More room in a role wakes Hive with what is ready: the ready summary
/// names the ready item and never the one a blocking ask holds.
#[test]
fn the_ready_summary_leaves_out_an_item_a_blocking_ask_holds() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let ship = lab.file("Ship the build", false, &[]);
    let notes = lab.file("Write the notes", false, &[]);
    lab.hive_asks(&ship, true, None);
    quiet_down(&mut lab.w, &project);

    set_at_once(&mut lab.w, &workhorse, 3);
    let summary = told_line(&lab.w, &project, "Ready, unclaimed, with room:").unwrap_or_else(|| panic!("no ready summary: {}", told(&lab.w, &project)));
    assert!(summary.contains(notes.as_str()), "{summary}");
    assert!(!summary.contains(ship.as_str()), "named as ready: {summary}");
}

/// An outcome's worker, woken as it resumes, is told its ready items: never
/// the one a blocking ask holds, though it is counted open.
#[test]
fn an_outcomes_focus_leaves_out_an_item_a_blocking_ask_holds() {
    let mut lab = lab();
    let project = lab.project.clone();
    let outcome = lab.outcome.clone();
    let ship = lab.file("Ship the build", false, &[]);
    let notes = lab.file("Write the notes", false, &[]);
    lab.hive_asks(&ship, true, None);
    quiet_down(&mut lab.w, &project);

    lab.w.ok(lab.w.member(), Command::OutcomePark(OutcomePark { outcome: outcome.clone(), wake: None }));
    lab.w.ok(lab.w.member(), Command::OutcomeResume(OnOutcome { outcome }));
    let focus = told_line(&lab.w, &project, "Outcome: ").unwrap_or_else(|| panic!("no focus: {}", told(&lab.w, &project)));
    assert!(focus.contains("2 open, 0 stuck. Ready, unclaimed, with room: Write the notes ("), "{focus}");
    assert!(focus.contains(notes.as_str()) && !focus.contains(ship.as_str()), "{focus}");
}

/// An item whose wait resolves while a blocking ask about it is open
/// wakes no Hive to place it, and is not said ready.
#[test]
fn a_resolved_wait_does_not_wake_hive_for_an_item_a_blocking_ask_holds() {
    let mut lab = lab();
    let project = lab.project.clone();
    let prep = lab.file("Prepare the stand", false, &[]);
    let mut follow = item_under(&lab.outcome, "Set up the stand");
    follow.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
    follow.auto_dispatch = Some(false);
    follow.waits_on = vec![waits_on_item(&prep)];
    let follow = lab.w.file(lab.w.member(), follow).0;
    lab.hive_asks(&follow, true, None);
    // Prep is no longer ready either: it is placed by hand.
    lab.hive_asks(&prep, true, None);
    settle(&mut lab.w, &project);
    // Past the cooldown, so a wake would open a check-in, not fold into a mark.
    lab.w.pass(EVENT_COALESCE_MS);

    lab.w.close(&prep, "Done by hand.");
    assert!(lab.w.item(&follow).open_waits().next().is_none(), "the premise: its wait resolved");
    let told = told(&lab.w, &project);
    assert!(!told.contains(follow.as_str()), "Hive woken for it: {told}");
    assert!(!lab.w.store.find::<Project>(project.as_str()).unwrap().unwrap().dispatch_pending, "marked for it");
    assert_eq!(lab.ready(&follow), (false, 0));
}

/// An item let go of while a blocking ask about it is open wakes no Hive
/// to place it.
#[test]
fn a_released_item_a_blocking_ask_holds_wakes_nobody() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let item = lab.file("Fix the printer", false, &[]);
    let worker = lab.w.thread_in(&project, &workhorse, "Worker");
    claim(&mut lab.w, &worker, &item);
    lab.hive_asks(&item, true, None);
    quiet_down(&mut lab.w, &project);

    lab.w.ok(World::agent(&worker), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
    assert!(lab.w.item(&item).claim.is_none(), "the premise: let go of");
    let told = told(&lab.w, &project);
    assert!(!told.contains(item.as_str()), "Hive woken for it: {told}");
    assert_eq!(lab.ready(&item), (false, 0));
}

// -------------------------------------------------------- the hub's starts

/// A worker-held item the hub would start waits for room; an open blocking
/// ask about it keeps the hub from starting it as room frees (a worker's
/// turn ends, the role is given more) and no wake counts it. Answered "No",
/// it is ready again for Hive to place, and the hub never starts it on its
/// own: not on the answer, not on its next pass.
#[test]
fn a_declined_blocking_ask_leaves_the_item_to_hive() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    let worker = lab.claimer(&busy).expect("the premise: started by the hub");
    let release = lab.file("Release the kit", true, &[]);
    assert_eq!(lab.claimer(&release), None, "the premise: the workhorse is full");
    let ask = lab.hive_asks(&release, true, Some(DEPLOY));
    settle(&mut lab.w, &project);

    // The worker's turn ends: room frees, and nothing starts or is told.
    assert_eq!(want_turn(&mut lab.w, &worker), Output::Started);
    let ended = end(&mut lab.w, &worker);
    assert!(events_of(&ended.events, EventKind::ItemDispatched).iter().all(|e| e.row.id != release.as_str()), "started as a slot freed");
    assert_eq!(lab.claimer(&release), None);
    assert!(!told(&lab.w, &project).contains("ready, unclaimed item"), "a freed slot counted it: {}", told(&lab.w, &project));

    // More room in its role: nothing starts or is told.
    drain(&mut lab.w, &project);
    let raised = set_at_once(&mut lab.w, &workhorse, 3);
    assert!(events_of(&raised.events, EventKind::ItemDispatched).is_empty(), "started with more room");
    assert_eq!(lab.claimer(&release), None);
    assert!(!told(&lab.w, &project).contains("ready, unclaimed item"), "more room counted it: {}", told(&lab.w, &project));
    assert_eq!(lab.ready(&release), (false, 0));

    // Answered "No": Hive's to place, never the hub's to start.
    answer_no(&mut lab.w, &ask);
    assert_eq!(lab.claimer(&release), None, "started on a no");
    assert!(!lab.w.item(&release).auto_dispatch, "still the hub's to start after a no");
    // The Hive thread that asked hears the no first; what its turn leaves is
    // ready for any other.
    let hive = lab.hive.clone();
    assert_eq!(lab.w.item(&release).placing.as_ref(), Some(&hive), "its asker's to place first");
    assert_eq!(lab.ready(&release), (false, 1), "counted for its role, never offered to a check-in beside its asker's turn");
    assert_eq!(want_turn(&mut lab.w, &hive), Output::Started);
    let message = thread_row(&lab.w, &hive).queued[0].id.clone();
    lab.w.hub(Command::HubQueuedSent(QueuedOne { thread: hive.clone(), message })).unwrap();
    end(&mut lab.w, &hive);
    assert_eq!(lab.ready(&release), (true, 1), "ready for Hive once its asker's turn left it");
    set_at_once(&mut lab.w, &workhorse, 4);
    assert_eq!(lab.claimer(&release), None, "started on the hub's next pass after a no");
}

/// Approved, the item is the hub's to start as before.
#[test]
fn an_approved_blocking_ask_leaves_the_item_to_the_hub() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let release = lab.file("Release the kit", true, &[]);
    let ask = lab.hive_asks(&release, true, None);
    lab.w.ok(
        lab.w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert_eq!(lab.w.ask(&ask).state, AskState::Answered, "the premise: answered");
    assert!(lab.w.item(&release).auto_dispatch, "an approval keeps it the hub's");
    set_at_once(&mut lab.w, &workhorse, 2);
    assert!(lab.claimer(&release).is_some(), "started once approved and with room");
}

/// Withdrawn, the ask holds it back no more, and the hub never starts it on
/// its own: Hive places it.
#[test]
fn a_withdrawn_blocking_ask_leaves_the_item_to_hive() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let release = lab.file("Release the kit", true, &[]);
    let ask = lab.hive_asks(&release, true, None);
    let raised = set_at_once(&mut lab.w, &workhorse, 2);
    assert!(events_of(&raised.events, EventKind::ItemDispatched).is_empty(), "started with more room");
    assert_eq!(lab.ready(&release), (false, 0));

    let hive = lab.hive.clone();
    withdraw(&mut lab.w, &hive, &ask);
    assert_eq!(lab.claimer(&release), None, "started on a withdrawal");
    assert!(!lab.w.item(&release).auto_dispatch, "still the hub's to start after a withdrawal");
    assert_eq!(lab.ready(&release), (true, 1));
    set_at_once(&mut lab.w, &workhorse, 3);
    assert_eq!(lab.claimer(&release), None, "started on the hub's next pass after a withdrawal");
}

/// Hive's turn, running, cut short as by a crash where it ran: the turn
/// wanted again at once is what the output says.
fn cut(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn.expect("the premise: a turn runs");
    w.hub(Command::HubTurnCut(TurnCut { thread: thread.clone(), turn, reason: "the machine it ran on restarted".into() })).unwrap()
}

/// A blocking ask Hive raised about an item the hub would start, taken back
/// as Hive's turn was cut short (`HubTurnCut`), is no "no": the item stays
/// the hub's to start (`auto_dispatch` on), held for Hive's carry-on turn
/// meanwhile, so neither the cut turn's freed slot nor more room starts it
/// over the ask it lost. That turn ending without raising it again leaves
/// it to the hub, which starts it with room.
#[test]
fn a_blocking_ask_withdrawn_by_a_turn_cut_keeps_the_item_the_hubs() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let release = lab.file("Release the kit", true, &[]);
    assert_eq!(lab.claimer(&release), None, "the premise: the workhorse is full");
    assert_eq!(want_turn(&mut lab.w, &hive), Output::Started, "the premise: Hive's turn runs");
    let ask = lab.hive_asks(&release, true, None);
    assert!(lab.w.ask(&ask).turn.is_some(), "the premise: raised in Hive's turn");
    set_at_once(&mut lab.w, &workhorse, 2);
    assert_eq!(lab.claimer(&release), None, "the premise: the ask holds it back");

    let again = cut(&mut lab.w, &hive);
    assert_eq!(again.output, Output::Started, "Hive's carry-on starts at once");
    let row = lab.w.ask(&ask);
    assert_eq!(row.state, AskState::Withdrawn, "the premise: the cut withdraws it");
    let said = events_of(&again.events, EventKind::AskWithdrawn);
    assert!(said.iter().any(|e| e.row.id == ask.as_str() && e.detail["cut"] == true), "the withdrawal says it was a cut: {said:?}");
    assert!(events_of(&again.events, EventKind::ItemAutoDispatchOff).is_empty(), "a cut turned the hub's start off");
    let item = lab.w.item(&release);
    assert!(item.auto_dispatch, "a cut is no no: the item is still the hub's to start");
    assert_eq!(item.placing.as_ref(), Some(&hive), "held for Hive's carry-on");
    assert!(item.cut_hold, "marked a cut hold");
    assert_eq!(lab.claimer(&release), None, "started over the ask the cut took back");

    // More room while the carry-on runs: still held for it.
    set_at_once(&mut lab.w, &workhorse, 3);
    assert_eq!(lab.claimer(&release), None, "started while Hive's carry-on runs");

    // The carry-on ends without asking again: the hub's to start, with room.
    end(&mut lab.w, &hive);
    assert!(lab.w.item(&release).auto_dispatch);
    assert!(lab.claimer(&release).is_some(), "not started once Hive's carry-on let it go");
}

/// Hive's carry-on raises the blocking ask again: the item waits on that
/// one as on the first, and a "No" to it leaves it to Hive as any no does.
#[test]
fn a_blocking_ask_raised_again_after_a_turn_cut_holds_the_item_again() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive.clone();
    let (release, _) = {
        set_at_once(&mut lab.w, &workhorse, 1);
        let busy = lab.file("Pack the kit", true, &[]);
        assert!(lab.claimer(&busy).is_some(), "the premise: started");
        let release = lab.file("Release the kit", true, &[]);
        assert_eq!(want_turn(&mut lab.w, &hive), Output::Started, "the premise: Hive's turn runs");
        let ask = lab.hive_asks(&release, true, None);
        (release, ask)
    };
    cut(&mut lab.w, &hive);
    let again = lab.hive_asks(&release, true, None);
    end(&mut lab.w, &hive);
    set_at_once(&mut lab.w, &workhorse, 2);
    assert_eq!(lab.claimer(&release), None, "started over the ask raised again");
    assert!(lab.w.item(&release).auto_dispatch);
    answer_no(&mut lab.w, &again);
    assert!(!lab.w.item(&release).auto_dispatch, "still the hub's to start after a no");
    assert_eq!(lab.claimer(&release), None, "started on a no");
}

/// A blocking ask about the item raised by a thread that is not Hive, its
/// turn cut short: nothing holds the item for that thread's carry-on, so
/// the withdrawal leaves it to Hive as any other does.
#[test]
fn a_blocking_ask_withdrawn_by_a_cut_of_a_thread_not_hives_leaves_the_item_to_hive() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    let project = lab.project.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let release = lab.file("Release the kit", true, &[]);
    let desk = lab.w.thread(Some(&project), "The desk");
    assert_eq!(want_turn(&mut lab.w, &desk), Output::Started, "the premise: its turn runs");
    let ask = raised(&lab.w.ok(World::agent(&desk), raising(None, &release, true, None, approve())));
    assert_eq!((ask.blocking, ask.turn.is_some()), (true, true), "the premise");
    // Room for it before the cut: the cut's freed slot must not start it.
    set_at_once(&mut lab.w, &workhorse, 2);
    assert_eq!(lab.claimer(&release), None, "the premise: the ask holds it back");
    // The item's own Hive worker, opened as the ask was raised, may be
    // placing it already: the cut changes nothing of that.
    let before = lab.w.item(&release).placing;
    assert_ne!(before.as_ref(), Some(&desk), "the premise: not the asker's to place");
    let again = cut(&mut lab.w, &desk);
    assert_eq!(lab.w.ask(&ask.id).state, AskState::Withdrawn, "the premise: the cut withdraws it");
    assert!(events_of(&again.events, EventKind::AskWithdrawn).iter().all(|e| e.detail.get("cut").is_none()), "said as a cut with nothing held");
    let item = lab.w.item(&release);
    assert_eq!((item.placing, item.cut_hold), (before, false), "held for a thread that is not Hive");
    assert!(!item.auto_dispatch, "left to the hub with nothing holding it");
    set_at_once(&mut lab.w, &workhorse, 3);
    assert_eq!(lab.claimer(&release), None);
}

/// Hive's running turn ended `how`, with a reason when not completed.
fn end_how(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    let reason = (how != HowEnded::Completed).then(|| "the provider kept failing".to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap()
}

/// The workhorse full, an item the hub would start, Hive's blocking ask
/// about it raised in Hive's running turn, then room for the item: only
/// the ask holds it back. The item and the ask.
fn asked_in_hives_turn(lab: &mut Lab) -> (ItemId, AskId) {
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let release = lab.file("Release the kit", true, &[]);
    if thread_row(&lab.w, &hive).state != ThreadState::Running {
        assert_eq!(want_turn(&mut lab.w, &hive), Output::Started, "the premise: Hive's turn runs");
    }
    let ask = lab.hive_asks(&release, true, None);
    set_at_once(&mut lab.w, &workhorse, 2);
    assert_eq!(lab.claimer(&release), None, "the premise: the ask holds it back");
    (release, ask)
}

/// [`asked_in_hives_turn`], then Hive's turn cut short: the item held for
/// its carry-on, which runs. The item and the ask.
fn held_by_a_cut(lab: &mut Lab) -> (ItemId, AskId) {
    let hive = lab.hive.clone();
    let (release, ask) = asked_in_hives_turn(lab);
    assert_eq!(cut(&mut lab.w, &hive).output, Output::Started, "the premise: the carry-on runs");
    assert_cut_held(lab, &release);
    (release, ask)
}

fn assert_cut_held(lab: &Lab, item: &ItemId) {
    let row = lab.w.item(item);
    assert_eq!((row.placing.as_ref(), row.cut_hold, row.auto_dispatch), (Some(&lab.hive), true, true), "held for Hive's carry-on");
    assert_eq!(lab.claimer(item), None, "started with no yes");
}

/// The hold failed closed: nobody holds the item, the hub never starts it
/// on its own, and Hive places it, with room for it.
fn assert_failed_closed(lab: &mut Lab, item: &ItemId, how: &str) {
    let workhorse = lab.workhorse.clone();
    let row = lab.w.item(item);
    assert_eq!(lab.claimer(item), None, "{how}: started with no yes");
    assert!(!row.auto_dispatch, "{how}: still the hub's to start");
    assert!(!row.cut_hold && row.placing.as_ref() != Some(&lab.hive), "{how}: still held");
    set_at_once(&mut lab.w, &workhorse, 3);
    assert_eq!(lab.claimer(item), None, "{how}: started on the hub's next pass");
}

/// The carry-on fails (a provider outage outlasting its retries): no yes
/// came, so the hold fails closed.
#[test]
fn a_cut_hold_whose_carry_on_fails_leaves_the_item_to_hive() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    let ended = end_how(&mut lab.w, &hive, HowEnded::Failed);
    assert!(events_of(&ended.events, EventKind::ItemAutoDispatchOff).iter().any(|e| e.row.id == release.as_str()), "said as turned off");
    assert_failed_closed(&mut lab, &release, "a failed carry-on");
}

/// The member stops the carry-on, leaving Hive warm: the hold fails closed.
#[test]
fn a_cut_hold_whose_carry_on_is_stopped_leaves_the_item_to_hive() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    end_how(&mut lab.w, &hive, HowEnded::Interrupted);
    assert_ne!(thread_row(&lab.w, &hive).state, ThreadState::Running, "the premise: stopped");
    assert_failed_closed(&mut lab, &release, "a stopped carry-on");
}

/// Hive archived while its carry-on runs: the hold fails closed.
#[test]
fn a_cut_hold_whose_hive_thread_is_archived_leaves_the_item_to_hive() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    lab.w.ok(lab.w.member(), Command::ThreadArchive(OnThread { thread: hive.clone() }));
    assert_failed_closed(&mut lab, &release, "an archived Hive");
}

/// Hive's turn cut while it waits in the queue for a resource: no carry-on
/// runs until it has it, so nothing is held for one and the withdrawal is
/// a withdrawn blocking ask like any other.
#[test]
fn a_cut_while_hive_waits_for_a_resource_holds_nothing() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let project = lab.project.clone();
    let printer = lab.w.resource_for_every_wall("The printer", 1);
    let desk = lab.w.thread(Some(&project), "The desk");
    lab.w.ok(World::agent(&desk), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let (release, _) = asked_in_hives_turn(&mut lab);
    lab.w.ok(World::agent(&hive), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let again = cut(&mut lab.w, &hive);
    assert!(matches!(&again.output, Output::Queued { waits_for: Capacity::Resource { .. }, .. }), "the premise: waits for the printer: {:?}", again.output);
    assert!(events_of(&again.events, EventKind::AskWithdrawn).iter().all(|e| e.detail.get("cut").is_none()), "said as a cut with nothing held");
    assert_failed_closed(&mut lab, &release, "a resource-wait cut");
}

/// Hive's turn cut, and the turn wanted again kept out by a blocking ask
/// the member raised for Hive meanwhile: no carry-on runs or waits for
/// room, so what the cut held is Hive's within the cut itself.
#[test]
fn a_cut_whose_carry_on_is_blocked_leaves_the_item_to_hive() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = asked_in_hives_turn(&mut lab);
    let mut members = raising(Some(&hive), &release, true, None, question());
    if let Command::AskRaise(raise) = &mut members {
        raise.item = None;
        raise.title = "Hold on, which press list?".into();
    }
    let blocker = raised(&lab.w.ok(lab.w.member(), members));
    assert_eq!((blocker.blocking, blocker.turn.as_ref()), (true, None), "the premise: the member's, of no turn");
    let again = cut(&mut lab.w, &hive);
    assert!(matches!(again.output, Output::Blocked { .. }), "the premise: kept out: {:?}", again.output);
    assert_failed_closed(&mut lab, &release, "a blocked cut");
}

/// Hive's carry-on waits for room in its role: the item stays held while
/// it waits, and is the hub's once that carry-on runs and completes.
#[test]
fn a_cut_hold_lasts_while_the_carry_on_waits_for_room() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let project = lab.project.clone();
    let hive_role = lab.w.project_role(&project, ProjectRole::Hive);
    let (release, _) = asked_in_hives_turn(&mut lab);
    let other = lab.w.discussion(&project, "Press plan");
    assert_eq!(want_turn(&mut lab.w, &other), Output::Started, "the premise: another Hive turn runs");
    set_at_once(&mut lab.w, &hive_role, 1);
    let again = cut(&mut lab.w, &hive);
    assert!(matches!(again.output, Output::Queued { .. }), "the premise: waits for room: {:?}", again.output);
    assert_eq!(thread_row(&lab.w, &hive).state, ThreadState::Queued);
    assert_cut_held(&lab, &release);
    end(&mut lab.w, &other);
    assert_eq!(thread_row(&lab.w, &hive).state, ThreadState::Running, "the premise: the carry-on runs");
    assert_cut_held(&lab, &release);
    end(&mut lab.w, &hive);
    assert!(lab.w.item(&release).auto_dispatch);
    assert!(lab.claimer(&release).is_some(), "not started once the carry-on completed");
}

/// Hive's carry-on waiting for room is dropped from the queue: no turn end
/// says so, and the hold fails closed all the same.
#[test]
fn a_cut_hold_whose_queued_carry_on_is_dropped_leaves_the_item_to_hive() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let project = lab.project.clone();
    let hive_role = lab.w.project_role(&project, ProjectRole::Hive);
    let (release, _) = asked_in_hives_turn(&mut lab);
    let other = lab.w.discussion(&project, "Press plan");
    assert_eq!(want_turn(&mut lab.w, &other), Output::Started, "the premise: another Hive turn runs");
    set_at_once(&mut lab.w, &hive_role, 1);
    let who = match cut(&mut lab.w, &hive).output {
        Output::Queued { who, .. } => who,
        other => panic!("the premise: waits for room: {other:?}"),
    };
    assert_cut_held(&lab, &release);
    lab.w.ok(lab.w.member(), Command::QueueCancel(OnQueued { who }));
    assert_ne!(thread_row(&lab.w, &hive).state, ThreadState::Queued, "the premise: dropped");
    assert_failed_closed(&mut lab, &release, "a dropped carry-on");
}

/// The carry-on cut short again (the run-again chain): the hold goes on.
/// That carry-on completing leaves the item to the hub.
#[test]
fn a_cut_hold_lasts_across_another_cut_and_ends_with_a_completed_carry_on() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    assert_eq!(cut(&mut lab.w, &hive).output, Output::Started, "the premise: cut again, run again");
    assert_cut_held(&lab, &release);
    end(&mut lab.w, &hive);
    assert!(lab.w.item(&release).auto_dispatch);
    assert!(lab.claimer(&release).is_some(), "not started once the carry-on completed");
}

/// The carry-on cut short again, then failing: the hold fails closed.
#[test]
fn a_cut_hold_cut_again_then_failing_leaves_the_item_to_hive() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    cut(&mut lab.w, &hive);
    assert_cut_held(&lab, &release);
    end_how(&mut lab.w, &hive, HowEnded::Failed);
    assert_failed_closed(&mut lab, &release, "a failed carry-on after another cut");
}

/// The carry-on raises the ask again: the ask holds the item now, not the
/// cut. Cut once more, it is a cut hold again, and a completed carry-on
/// leaves the item to the hub.
#[test]
fn an_ask_raised_again_then_cut_again_is_held_again() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    let again = lab.hive_asks(&release, true, None);
    let row = lab.w.item(&release);
    assert_eq!((row.placing.as_ref(), row.cut_hold), (Some(&hive), false), "the ask holds it now, not the cut");
    cut(&mut lab.w, &hive);
    assert_eq!(lab.w.ask(&again).state, AskState::Withdrawn, "the premise: cut again");
    assert_cut_held(&lab, &release);
    end(&mut lab.w, &hive);
    assert!(lab.claimer(&release).is_some(), "not started once the carry-on completed");
}

/// The carry-on raises the ask again and then fails: the open ask holds the
/// item, which stays the hub's to start on a yes.
#[test]
fn an_ask_raised_again_then_failing_leaves_the_open_ask_in_charge() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    let again = lab.hive_asks(&release, true, None);
    end_how(&mut lab.w, &hive, HowEnded::Failed);
    assert_eq!(lab.w.ask(&again).state, AskState::Open);
    assert!(lab.w.item(&release).auto_dispatch, "the open ask decides, not the failure");
    assert_eq!(lab.claimer(&release), None, "started over the open ask");
    lab.w.ok(
        lab.w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: again.clone(),
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 3);
    assert!(lab.claimer(&release).is_some(), "not started on the hub's next pass after a yes");
}

/// The carry-on completes with the member's message waiting behind it: it
/// is a cut hold no more, so the later turn failing never turns the hub's
/// start off.
#[test]
fn a_completed_carry_on_ends_the_cut_hold_for_later_turns() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let (release, _) = held_by_a_cut(&mut lab);
    lab.w.ok(lab.w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "And the press list?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    end(&mut lab.w, &hive);
    assert!(!lab.w.item(&release).cut_hold, "still a cut hold after its carry-on completed");
    if thread_row(&lab.w, &hive).state == ThreadState::Running {
        end_how(&mut lab.w, &hive, HowEnded::Failed);
    }
    assert!(lab.w.item(&release).auto_dispatch, "a later turn's failure turned the hub's start off");
}

/// An item the hub would not start on its own (`auto_dispatch` off) is not
/// held by a cut: nothing to keep from the hub, and its withdrawal is said
/// as any other.
#[test]
fn a_cut_holds_no_item_the_hub_would_not_start() {
    let mut lab = lab();
    let hive = lab.hive.clone();
    let release = lab.file("Release the kit", false, &[]);
    assert_eq!(want_turn(&mut lab.w, &hive), Output::Started, "the premise: Hive's turn runs");
    lab.hive_asks(&release, true, None);
    let before = lab.w.item(&release).placing;
    let again = cut(&mut lab.w, &hive);
    assert!(events_of(&again.events, EventKind::AskWithdrawn).iter().all(|e| e.detail.get("cut").is_none()), "said as a cut with nothing held");
    let row = lab.w.item(&release);
    assert_eq!((row.placing, row.cut_hold), (before, false), "nothing held by the cut");
}

/// A role full, an item the hub would start held back by a blocking ask,
/// and the ask about it raised: the item, its ask and the hub's start.
fn held_for_the_hub(lab: &mut Lab, gate: Option<&str>) -> (ItemId, AskId) {
    held_for_the_hub_with(lab, gate, approve())
}

/// [`held_for_the_hub`], its ask with `part` in place of the approval.
fn held_for_the_hub_with(lab: &mut Lab, gate: Option<&str>, part: NewPart) -> (ItemId, AskId) {
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let release = lab.file("Release the kit", true, &[]);
    assert_eq!(lab.claimer(&release), None, "the premise: the workhorse is full");
    let ask = lab.hive_asks_with(&release, true, gate, part);
    (release, ask)
}

fn rule(lab: &Lab, text: &str, kind: RuleKind, answers: Vec<AskId>) -> Command {
    Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Project { project: lab.project.clone() },
        role: None,
        text: text.into(),
        origin: Some(Origin { member: lab.w.owner.clone(), words: format!("{text}."), at: lab.w.now, said_in: None, thread: None }),
        kind,
        private: false,
        answers,
        replaces: Vec::new(),
    })
}

/// A standing approval that covers the blocking ask withdraws it: that is
/// a yes, so the item stays the hub's and starts once there is room.
#[test]
fn a_standing_approval_withdrawing_a_blocking_ask_leaves_the_item_to_the_hub() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    let (release, ask) = held_for_the_hub(&mut lab, Some(DEPLOY));
    let standing = RuleKind::Standing { standing: Standing { gate: DEPLOY.into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } };
    let add = rule(&lab, "Deploys need no ask", standing, Vec::new());
    lab.w.ok(lab.w.member(), add);
    let row = lab.w.ask(&ask);
    assert_eq!(row.state, AskState::Withdrawn, "the premise: the rule answers it");
    assert!(row.withdrawn.as_ref().is_some_and(|w| w.rule.is_some()), "the premise: withdrawn by the rule");
    assert!(lab.w.item(&release).auto_dispatch, "a standing approval turned the hub's start off");
    set_at_once(&mut lab.w, &workhorse, 2);
    assert!(lab.claimer(&release).is_some(), "not started once approved by a standing approval and with room");
}

/// A rule in words that answers the blocking ask withdraws it with no yes:
/// Hive places the item, and the hub never starts it on its own.
#[test]
fn a_rule_in_words_withdrawing_a_blocking_ask_leaves_the_item_to_hive() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    let (release, ask) = held_for_the_hub(&mut lab, Some(DEPLOY));
    let add = rule(&lab, "Releases wait for the launch review", RuleKind::Way, vec![ask.clone()]);
    lab.w.ok(lab.w.member(), add);
    let row = lab.w.ask(&ask);
    assert_eq!(row.state, AskState::Withdrawn, "the premise: the rule answers it");
    assert!(row.withdrawn.as_ref().is_some_and(|w| w.rule.is_some()), "the premise: withdrawn by the rule");
    assert!(!lab.w.item(&release).auto_dispatch, "still the hub's to start after a rule in words");
    set_at_once(&mut lab.w, &workhorse, 2);
    assert_eq!(lab.claimer(&release), None, "started on the hub's next pass after a rule in words");
}

/// A blocking approval answered in words instead of a yes is no yes: Hive
/// places the item, and the hub never starts it on its own.
#[test]
fn a_blocking_approval_answered_in_words_leaves_the_item_to_hive() {
    let mut lab = lab();
    let workhorse = lab.workhorse.clone();
    let (release, ask) = held_for_the_hub(&mut lab, None);
    lab.w.ok(
        lab.w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "hold off until Monday".into() },
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert_eq!(lab.w.ask(&ask).state, AskState::Answered, "the premise: answered in words");
    assert!(!lab.w.item(&release).auto_dispatch, "still the hub's to start after words instead of a yes");
    assert_eq!(lab.ready(&release).1, 1, "ready for Hive once the ask is settled");
    set_at_once(&mut lab.w, &workhorse, 2);
    assert_eq!(lab.claimer(&release), None, "started on the hub's next pass after words instead of a yes");
}

/// Words given to a blocking page, sign-in, upload or choice are no yes
/// either ("I don't have it yet"): Hive places the item. Words where words
/// were asked are the answer, and leave it the hub's to start.
#[test]
fn a_blocking_part_that_asked_no_words_answered_in_words_leaves_the_item_to_hive() {
    let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap() };
    for (kind, the_hubs) in [(PartKind::Page, false), (PartKind::Connect, false), (PartKind::File, false), (PartKind::Choice, false), (PartKind::Text, true)] {
        let what = kind.as_str();
        let mut lab = lab();
        let (workhorse, hive) = (lab.workhorse.clone(), lab.hive.clone());
        let mut part = kind.example();
        part["id"] = "p1".into();
        part["required"] = true.into();
        match kind {
            PartKind::Page => {
                let page: PageId = made(&lab.w.ok(World::agent(&hive), command("page.create", serde_json::json!({ "thread": hive, "title": "kit.md", "kind": "markdown", "blob": format!("sha256:{}", "0".repeat(64)) }))));
                part["page"] = serde_json::json!(page);
            }
            PartKind::Connect => {
                let tool: ConnectionId = made(&lab.w.ok(lab.w.member(), command("connection.make", serde_json::json!({ "name": "Shared tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" } }))));
                part["connection"] = serde_json::json!(tool);
            }
            _ => {}
        }
        let (release, ask) = held_for_the_hub_with(&mut lab, None, serde_json::from_value(part).unwrap());
        assert!(lab.w.item(&release).auto_dispatch, "{what}: the premise: the hub's to start");
        lab.w.ok(lab.w.member(), command("ask.answer", serde_json::json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": "I don't have it yet" }, "through": "the app" })));
        assert_eq!(lab.w.ask(&ask).state, AskState::Answered, "{what}: the premise: answered in words");
        assert_eq!(lab.w.item(&release).auto_dispatch, the_hubs, "{what}: whose to start after words");
        set_at_once(&mut lab.w, &workhorse, 2);
        assert_eq!(lab.claimer(&release).is_some(), the_hubs, "{what}: started on the hub's next pass");
    }
}

// -------------------------------------------------- non-blocking and gated

/// A non-blocking ask about an ungated item holds nothing back.
#[test]
fn a_non_blocking_ask_leaves_an_ungated_item_ready() {
    let mut lab = lab();
    let item = lab.file("Write the notes", false, &[]);
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    lab.w.pass(EVENT_COALESCE_MS);
    lab.hive_asks(&item, false, None);
    assert_eq!(lab.ready(&item), (true, 1));
}

/// Any open ask about a gated item holds it back, blocking or not.
#[test]
fn any_open_ask_about_a_gated_item_holds_it_back() {
    let mut lab = lab();
    let item = lab.file("Ship to the Mac", false, &[DEPLOY]);
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    lab.w.pass(EVENT_COALESCE_MS);
    assert_eq!(lab.ready(&item), (true, 1), "the premise: gated, no ask, ready");
    lab.hive_asks(&item, false, Some(DEPLOY));
    assert_eq!(lab.ready(&item), (false, 0));
}

// ------------------------------------------------------------- inactivity

/// An unclaimed item, not stuck, that waits on the member's blocking ask is
/// no work of Hive's: a check-in skipped when inactive stays quiet. Stuck,
/// it is Hive's again.
#[test]
fn an_item_waiting_on_the_members_blocking_ask_keeps_the_check_in_quiet() {
    let mut lab = lab();
    let project = lab.project.clone();
    assert!(lab.w.store.find::<Project>(project.as_str()).unwrap().unwrap().settings.hive_check_in_skip_when_inactive, "the premise: skipped when inactive");
    let item = lab.file("Ship the build", false, &[]);
    lab.hive_asks(&item, true, Some(DEPLOY));
    settle(&mut lab.w, &project);
    stays_quiet(&mut lab.w, &project, 3, "waiting on the member");

    lab.w.ok(lab.w.member(), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The build server is down".into(), epoch: None }));
    lab.w.pass(10 * MINUTE);
    let events = lab.w.tick();
    assert!(woken(&events, &project), "stuck: not woken: {events:?}");
}

/// Claimed too, an item the member's blocking ask is about waits on the
/// member: the check-in stays quiet. Once that ask is settled, the claim is
/// Hive's to look after again.
#[test]
fn a_claimed_item_waiting_on_the_members_blocking_ask_keeps_the_check_in_quiet() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let item = lab.file("Ship the build", false, &[]);
    let ask = lab.hive_asks(&item, true, Some(DEPLOY));
    let worker = lab.w.thread_in(&project, &workhorse, "Worker");
    claim(&mut lab.w, &worker, &item);
    settle(&mut lab.w, &project);
    stays_quiet(&mut lab.w, &project, 3, "claimed, waiting on the member");

    let hive = lab.hive.clone();
    withdraw(&mut lab.w, &hive, &ask);
    settle(&mut lab.w, &project);
    lab.w.pass(10 * MINUTE);
    let events = lab.w.tick();
    assert!(woken(&events, &project), "claimed, waiting on nothing: not woken: {events:?}");
}

/// A non-blocking ask leaves the item Hive's to place: still open work.
#[test]
fn an_item_with_only_a_non_blocking_ask_is_still_open_work() {
    let mut lab = lab();
    let project = lab.project.clone();
    let item = lab.file("Write the notes", false, &[]);
    lab.hive_asks(&item, false, None);
    settle(&mut lab.w, &project);
    lab.w.pass(10 * MINUTE);
    let events = lab.w.tick();
    assert!(woken(&events, &project), "not woken: {events:?}");
}

/// A blocking ask raised to Hive (`for_hive`) is Hive's to answer: the
/// project stays active.
#[test]
fn a_blocking_ask_for_hive_is_still_work_of_hives() {
    let mut lab = lab();
    let project = lab.project.clone();
    let item = lab.file("Write the notes", false, &[]);
    let worker = lab.w.thread(Some(&project), "Draft the notes");
    let ask = raised(&lab.w.ok(World::agent(&worker), raising(Some(&worker), &item, true, None, question())));
    assert!(ask.for_hive.is_some(), "the premise: Hive's");
    assert_eq!(lab.ready(&item), (false, 0), "held back still");
    settle(&mut lab.w, &project);
    lab.w.pass(10 * MINUTE);
    let events = lab.w.tick();
    assert!(woken(&events, &project), "not woken: {events:?}");
}

/// A gated item the member's non-blocking gate ask is about waits on the
/// member, as the ready items leave it out: a check-in skipped when
/// inactive stays quiet. Stuck, it is Hive's again.
#[test]
fn a_gated_item_waiting_on_the_members_gate_ask_keeps_the_check_in_quiet() {
    let mut lab = lab();
    let project = lab.project.clone();
    let item = lab.file("Ship to the Mac", false, &[DEPLOY]);
    lab.hive_asks(&item, false, Some(DEPLOY));
    assert_eq!(lab.ready(&item), (false, 0), "the premise: held back");
    settle(&mut lab.w, &project);
    stays_quiet(&mut lab.w, &project, 3, "waiting on the member's gate ask");

    lab.w.ok(lab.w.member(), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The Mac is offline".into(), epoch: None }));
    lab.w.pass(10 * MINUTE);
    let events = lab.w.tick();
    assert!(woken(&events, &project), "stuck: not woken: {events:?}");
}

// --------------------------------------------------------- whose ask it is

/// A blocking ask a thread of another project raises about an item here is
/// this project's (`derive::ask_place`): it holds the item back, from the
/// ready items and from a wake as its wait resolves.
#[test]
fn a_blocking_ask_from_another_projects_thread_holds_the_item_back() {
    let mut lab = lab();
    let project = lab.project.clone();
    let autumn = lab.w.project("Autumn fair");
    let far = lab.w.discussion(&autumn, "Stalls");
    let prep = lab.file("Prepare the stand", false, &[]);
    let mut follow = item_under(&lab.outcome, "Set up the stand");
    follow.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
    follow.auto_dispatch = Some(false);
    follow.waits_on = vec![waits_on_item(&prep)];
    let follow = lab.w.file(lab.w.member(), follow).0;
    let ask = raised(&lab.w.ok(World::agent(&far), raising(Some(&far), &follow, true, None, approve())));
    assert_eq!(lab.w.ask(&ask.id).project.as_ref(), Some(&project), "the premise: the item's project's");
    assert_eq!(thread_row(&lab.w, &far).project.as_ref(), Some(&autumn), "the premise: asked from another project");
    lab.hive_asks(&prep, true, None);
    settle(&mut lab.w, &project);
    lab.w.pass(EVENT_COALESCE_MS);

    lab.w.close(&prep, "Done by hand.");
    assert!(lab.w.item(&follow).open_waits().next().is_none(), "the premise: its wait resolved");
    let told = told(&lab.w, &project);
    assert!(!told.contains(follow.as_str()), "Hive woken for it: {told}");
    assert_eq!(lab.ready(&follow), (false, 0));
}

/// A blocking ask raised in a discussion later moved behind a sealed wall
/// is not the project's work to see: it holds the project's item back no
/// more, and declining it changes nothing of the item.
#[test]
fn a_blocking_ask_across_a_sealed_wall_holds_nothing_back() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let item = lab.file("Ship the build", true, &[]);
    assert_eq!(lab.claimer(&item), None, "the premise: the workhorse is full");
    let talk = lab.w.discussion(&project, "The release");
    let ask = raised(&lab.w.ok(World::agent(&talk), raising(Some(&talk), &item, true, None, approve())));
    // The role is full (so the hub does not start it): its ready count,
    // room or not, is what tells.
    assert_eq!(lab.ready(&item).1, 0, "the premise: held back while seen");

    let vault = lab.w.project("Client A");
    seal(&mut lab.w, &vault);
    move_to(&mut lab.w, &talk, Some(&vault));
    let row = lab.w.ask(&ask.id);
    assert_eq!((row.state, row.blocking, row.item.as_ref()), (AskState::Open, true, Some(&item)), "the premise: still open about the item");
    assert_eq!(lab.ready(&item).1, 1, "held back by an ask across a sealed wall");

    answer_no(&mut lab.w, &ask.id);
    assert!(lab.w.item(&item).auto_dispatch, "a no across a sealed wall turned the hub's start off");
}

/// A blocking ask raised in a conversation of the owner's assistant held
/// from work (its helper, moved out to Home) holds the project's item back
/// no more, and withdrawing it changes nothing of the item.
#[test]
fn a_blocking_ask_held_from_work_holds_nothing_back() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let item = lab.file("Ship the build", true, &[]);
    let assistant = imessage(&mut lab.w);
    let mut create = new_thread(Some(&project), "Errand");
    create.parent = Some(ThreadParent { thread: assistant, parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&lab.w.ok(lab.w.member(), Command::ThreadCreate(create)));
    let ask = raised(&lab.w.ok(World::agent(&helper), raising(Some(&helper), &item, true, None, approve())));
    // The role is full (so the hub does not start it): its ready count,
    // room or not, is what tells.
    assert_eq!(lab.ready(&item).1, 0, "the premise: held back while the project's work sees it");

    move_to(&mut lab.w, &helper, None);
    assert_eq!(lab.w.ask(&ask.id).state, AskState::Open, "the premise: still open");
    assert_eq!(lab.ready(&item).1, 1, "held back by an ask held from work");

    withdraw(&mut lab.w, &helper, &ask.id);
    assert!(lab.w.item(&item).auto_dispatch, "a withdrawal held from work turned the hub's start off");
}

// ------------------------------------------------ the asking thread removed

/// The workhorse full, and an item the hub would start once it is not.
fn waiting_for_room(lab: &mut Lab) -> ItemId {
    let workhorse = lab.workhorse.clone();
    set_at_once(&mut lab.w, &workhorse, 1);
    let busy = lab.file("Pack the kit", true, &[]);
    assert!(lab.claimer(&busy).is_some(), "the premise: started");
    let item = lab.file("Ship the build", true, &[]);
    assert_eq!(lab.claimer(&item), None, "the premise: the workhorse is full");
    item
}

/// A helper of `lead` in `project`, in its Hive role.
fn helper_of(w: &mut World, project: &ProjectId, lead: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// `thread` removed for good, its helpers with it, `ask` withdrawn as it
/// went: what the removal said.
fn removed(w: &mut World, thread: &ThreadId, ask: &AskId) -> Vec<Event> {
    assert_eq!(w.ask(ask).state, AskState::Open, "the premise: open until then");
    let done = w.ok(w.member(), Command::ThreadRemove(OnThread { thread: thread.clone() }.into()));
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: gone");
    assert_eq!(w.ask(ask).state, AskState::Withdrawn, "the premise: withdrawn as its thread went");
    done.events
}

/// Whether the hub still starts `item` on its own after a removal that said
/// `events`: untouched when `hubs`, else turned off, once, saying why. Ready
/// either way (its role is full: the count tells).
fn assert_hubs(lab: &Lab, item: &ItemId, events: &[Event], hubs: bool, what: &str) {
    let off: Vec<(&str, &Value)> = events_of(events, EventKind::ItemAutoDispatchOff).iter().map(|e| (e.row.id.as_str(), &e.detail["why"])).collect();
    if hubs {
        assert!(off.is_empty(), "{what}: told of an ask the project's work never saw: {off:?}");
    } else {
        assert_eq!(off, [(item.as_str(), &json!("its blocking ask was withdrawn"))], "{what}");
    }
    assert_eq!(lab.w.item(item).auto_dispatch, hubs, "{what}: the hub's to start");
    assert_eq!((lab.claimer(item), lab.ready(item).1), (None, 1), "{what}: ready, unclaimed");
}

/// A thread removed with its blocking ask open, the member's or Hive's: the
/// withdrawal leaves the item to Hive when the project's work saw the ask.
/// Moved behind a sealed wall before, the thread takes that wall with it as
/// it goes, and the item stays the hub's all the same, nothing said. (Hive's
/// goes to the member as the wall comes up; one an earlier hub left with
/// Hive is written back here.)
#[test]
fn removing_an_asking_thread_leaves_the_item_to_hive_only_when_its_ask_was_seen() {
    for (of_hive, sealed) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("Hive's {of_hive}, sealed {sealed}");
        let dir = std::env::temp_dir().join(format!("pill-removed-asker-{of_hive}-{sealed}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut lab = lab_in(World::with(SqliteStore::open(dir.join("record.db")).unwrap()));
        let project = lab.project.clone();
        let item = waiting_for_room(&mut lab);
        let (asker, part) = if of_hive {
            // A workspace role's thread, which may move between projects.
            let planning = lab.w.role("planning", |_| {});
            (lab.w.thread_in(&project, &planning, "Draft the notes"), question())
        } else {
            (lab.w.discussion(&project, "The release"), approve())
        };
        let ask = raised(&lab.w.ok(World::agent(&asker), raising(Some(&asker), &item, true, None, part)));
        assert_eq!(ask.for_hive.is_some(), of_hive, "{what}: the premise: whose it is");
        assert_eq!(lab.ready(&item).1, 0, "{what}: the premise: held back while seen");
        if sealed {
            let vault = lab.w.project("Client A");
            seal(&mut lab.w, &vault);
            move_to(&mut lab.w, &asker, Some(&vault));
            if let Some(hive) = &ask.for_hive {
                assert_eq!(lab.w.ask(&ask.id).for_hive, None, "{what}: the premise: the member's from then");
                let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
                assert_eq!(raw.execute("UPDATE r_ask SET body = json_set(body, '$.for_hive', ?) WHERE id = ?", [hive.as_str(), ask.id.as_str()]).unwrap(), 1);
                drop(raw);
            }
            assert_eq!(lab.ready(&item).1, 1, "{what}: the premise: unseen, it holds nothing back");
        }
        assert_eq!(lab.w.ask(&ask.id).for_hive, ask.for_hive, "{what}: the premise: whose it is as its thread goes");

        let events = removed(&mut lab.w, &asker, &ask.id);
        assert_hubs(&lab, &item, &events, sealed, &what);
        drop(lab);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// So is one raised in a conversation of the owner's assistant held from
/// work (its helper, moved out to Home): removed with its ask open, it tells
/// the project nothing.
#[test]
fn removing_a_thread_held_from_work_leaves_the_item_its_ask_named_to_the_hub() {
    let mut lab = lab();
    let project = lab.project.clone();
    let item = waiting_for_room(&mut lab);
    let assistant = imessage(&mut lab.w);
    let helper = helper_of(&mut lab.w, &project, &assistant, "Errand");
    let ask = raised(&lab.w.ok(World::agent(&helper), raising(Some(&helper), &item, true, None, approve())));
    assert_eq!(lab.ready(&item).1, 0, "the premise: held back while the project's work sees it");
    move_to(&mut lab.w, &helper, None);
    assert_eq!(lab.ready(&item).1, 1, "the premise: held from work, it holds nothing back");

    let events = removed(&mut lab.w, &helper, &ask.id);
    assert_hubs(&lab, &item, &events, true, "held from work");
}

/// A lead's helpers go before it does. Its helper's own ask, one the helper
/// raised on the lead, and one on the lead with a draft that closes an item
/// the helper owes are each out of the project's sight once the helper is
/// behind a sealed wall, and are weighed so though the helper, and the wall
/// with it, is gone first. The helper never moved, each was seen, and its
/// withdrawal leaves the item to Hive.
#[test]
fn removing_a_lead_leaves_the_item_to_hive_only_when_its_helpers_ask_was_seen() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Named {
        Asked,
        RaisedOnLead,
        OwesWhatADraftCloses,
    }
    for named in [Named::Asked, Named::RaisedOnLead, Named::OwesWhatADraftCloses] {
        for sealed in [false, true] {
            let what = format!("{named:?}, sealed {sealed}");
            let mut lab = lab();
            let project = lab.project.clone();
            let item = waiting_for_room(&mut lab);
            let lead = lab.w.discussion(&project, "Lead");
            let helper = helper_of(&mut lab.w, &project, &lead, "Side helper");
            let (by, on, part) = match named {
                Named::Asked => (World::agent(&helper), &helper, approve()),
                Named::RaisedOnLead => (World::agent(&helper), &lead, approve()),
                Named::OwesWhatADraftCloses => {
                    let mut owed = item_under(&lab.outcome, "Thank the caterer");
                    (owed.outcome, owed.thread) = (None, Some(helper.clone()));
                    owed.holder = Some(Holder::Member { member: lab.w.owner.clone() });
                    let owed = lab.w.file(lab.w.member(), owed).0;
                    let row = lab.w.item(&owed);
                    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&project), Some(&helper)), "{what}: the premise: the helper owes it");
                    let mut part = PartKind::Draft.example();
                    part["id"] = "p1".into();
                    part["then"] = owed.to_string().into();
                    (lab.w.member(), &lead, serde_json::from_value(part).unwrap())
                }
            };
            let ask = raised(&lab.w.ok(by.clone(), raising(Some(on), &item, true, None, part)));
            assert!(ask.blocking && ask.for_hive.is_none(), "{what}: the premise: blocking, the member's: {ask:?}");
            assert_eq!((ask.thread.as_ref(), &ask.raised.by), (Some(on), &by), "{what}: the premise: who asked, and where");
            assert_eq!(lab.ready(&item).1, 0, "{what}: the premise: held back while seen");
            if sealed {
                let vault = lab.w.project("Client A");
                seal(&mut lab.w, &vault);
                move_to(&mut lab.w, &helper, Some(&vault));
                assert_eq!(lab.ready(&item).1, 1, "{what}: the premise: unseen, it holds nothing back");
            }

            let events = removed(&mut lab.w, &lead, &ask.id);
            assert!(lab.w.store.find::<Thread>(helper.as_str()).unwrap().is_none(), "{what}: the premise: its helper went too");
            assert_hubs(&lab, &item, &events, sealed, &what);
        }
    }
}

/// An item in no project, owed by a thread outside every project, is weighed
/// as work outside projects sees it: an ask about it that a helper raised on
/// its lead was seen from there, and as the lead is removed the item is no
/// more the hub's; the helper behind a sealed wall by then, it stays so.
#[test]
fn removing_an_asking_thread_weighs_an_item_outside_projects_as_work_there_does() {
    for sealed in [false, true] {
        let mut lab = lab();
        let project = lab.project.clone();
        let owes = lab.w.thread(None, "Errands");
        let mut file = item_under(&lab.outcome, "Fetch the keys");
        (file.outcome, file.thread) = (None, Some(owes));
        file.auto_dispatch = Some(true);
        let item = lab.w.file(lab.w.member(), file).0;
        let row = lab.w.item(&item);
        assert!(row.project.is_none() && row.auto_dispatch && row.claim.is_none(), "the premise: {row:?}");
        let lead = lab.w.discussion(&project, "The venue");
        let helper = helper_of(&mut lab.w, &project, &lead, "Side helper");
        let ask = raised(&lab.w.ok(World::agent(&helper), raising(Some(&lead), &item, true, None, approve())));
        if sealed {
            let vault = lab.w.project("Client A");
            seal(&mut lab.w, &vault);
            move_to(&mut lab.w, &helper, Some(&vault));
        }

        let events = removed(&mut lab.w, &lead, &ask.id);
        let off = events_of(&events, EventKind::ItemAutoDispatchOff);
        assert_eq!((off.len(), lab.w.item(&item).auto_dispatch), if sealed { (0, true) } else { (1, false) }, "sealed {sealed}: {off:?}");
    }
}

// ---------------------------------------------------------- stalled claims

/// Whether Hive was told, in `events`, that the stalled claim on `item`
/// was taken back (`hub::reclaimed_stalled`).
fn told_reclaimed(events: &[Event], item: &ItemId) -> bool {
    events_of(events, EventKind::HiveTold)
        .iter()
        .any(|e| e.row.id == item.as_str() && e.detail["why"].as_str().is_some_and(|why| why.starts_with("A stalled claim was taken back")))
}

/// A stalled claim the hub takes back is told to Hive to place, and the
/// digest names its item to recover; not one an open blocking ask holds
/// back, which is not Hive's to place till that ask is settled. That ask is
/// for Hive: one for the member keeps the claim from being taken back at all
/// (`check_in_ops::member_ask_holds`). The ask withdrawn, it needs recovery
/// like any other.
#[test]
fn a_reclaimed_item_a_blocking_ask_holds_is_not_offered_to_hive() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    // Only an hour idle takes a claim back here.
    lab.w.ok(
        lab.w.member(),
        Command::ProjectSetCheckInPolicy(ProjectSetCheckInPolicy {
            project: Some(project.clone()),
            nudge_idle_mins: Some(0),
            reclaim_idle_mins: Some(60),
            reclaim_after_check_ins: Some(0),
            ..Default::default()
        }),
    );
    let held = lab.file("Ship the build", false, &[]);
    let free = lab.file("Write the notes", false, &[]);
    for item in [&held, &free] {
        let worker = lab.w.thread_in(&project, &workhorse, "Worker");
        claim(&mut lab.w, &worker, item);
    }
    // Asked by a thread that claims nothing: one waiting on its own ask is
    // never idle.
    let asker = lab.w.thread_in(&project, &workhorse, "Asker");
    let ask = raised(&lab.w.ok(World::agent(&asker), raising(None, &held, true, None, question())));
    assert!(ask.for_hive.is_some() && ask.blocking, "the premise: Hive's, blocking: {ask:?}");
    settle(&mut lab.w, &project);
    lab.w.pass(HOUR + MINUTE);
    let ticked = lab.w.tick();
    let reclaimed: Vec<&str> = events_of(&ticked, EventKind::ItemClaimReclaimed).iter().map(|e| e.row.id.as_str()).collect();
    assert!(reclaimed.contains(&held.as_str()) && reclaimed.contains(&free.as_str()), "the premise: both taken back: {reclaimed:?}");
    assert!(told_reclaimed(&ticked, &free), "the free item: Hive not told: {ticked:?}");
    assert!(!told_reclaimed(&ticked, &held), "the held item: Hive told: {ticked:?}");

    let recover = |lab: &Lab| {
        let mut ids: Vec<ItemId> = lab.digest().0.needs_recovery.iter().map(|r| r.item.clone()).collect();
        ids.sort();
        ids
    };
    // Past the grace in which the worker Hive was opened with for the
    // reclaim places it (`Placers::being_placed`).
    lab.w.pass(EVENT_COALESCE_MS);
    assert_eq!(recover(&lab), vec![free.clone()], "only the free item needs recovery");
    withdraw(&mut lab.w, &asker, &ask.id);
    lab.w.pass(EVENT_COALESCE_MS);
    let mut both = vec![held, free];
    both.sort();
    assert_eq!(recover(&lab), both, "withdrawn: both need recovery");
}

/// A blocking ask for the member keeps no lease of another thread's claim on
/// its item: that claim lapses as any does. The item is still held back,
/// neither ready nor to recover, till the ask is settled.
#[test]
fn a_lapsed_item_a_members_blocking_ask_holds_is_not_offered_to_hive() {
    let mut lab = lab();
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let held = lab.file("Ship the build", false, &[]);
    let free = lab.file("Write the notes", false, &[]);
    for item in [&held, &free] {
        let worker = lab.w.thread_in(&project, &workhorse, "Worker");
        claim(&mut lab.w, &worker, item);
    }
    let ask = lab.hive_asks(&held, true, None);
    settle(&mut lab.w, &project);
    lab.w.pass(6 * HOUR + MINUTE);
    let ticked = lab.w.tick();
    let lapsed: Vec<&str> = events_of(&ticked, EventKind::ItemLeaseLapsed).iter().map(|e| e.row.id.as_str()).collect();
    assert!(lapsed.contains(&held.as_str()) && lapsed.contains(&free.as_str()), "the premise: both lapsed: {lapsed:?}");
    assert_eq!((lab.claimer(&held), lab.claimer(&free)), (None, None));

    let recover = |lab: &Lab| {
        let mut ids: Vec<ItemId> = lab.digest().0.needs_recovery.iter().map(|r| r.item.clone()).collect();
        ids.sort();
        ids
    };
    lab.w.pass(EVENT_COALESCE_MS);
    let ready = lab.ready(&held);
    assert!(!ready.0, "ready while the member's ask is open");
    assert_eq!(recover(&lab), vec![free.clone()], "only the free item needs recovery");

    let hive = lab.hive.clone();
    withdraw(&mut lab.w, &hive, &ask);
    lab.w.pass(EVENT_COALESCE_MS);
    assert_eq!(lab.ready(&held).1, ready.1 + 1, "withdrawn: one more is ready");
    let mut both = vec![held, free];
    both.sort();
    assert_eq!(recover(&lab), both, "withdrawn: both need recovery");
}
