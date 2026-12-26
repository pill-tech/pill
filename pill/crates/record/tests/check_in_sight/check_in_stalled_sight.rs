//! A project's check-in digest says nothing of a claim's thread unless the
//! project's check-in governs that claim (`AskSight::governed_claim_thread`):
//! the caller (if any) sees the thread, it is there, none of the
//! assistant's conversations, across no sealed wall from the project's
//! work, not another project's work, and it still sees the item. Any other
//! claim is named the same way whatever its thread does (running, waiting
//! for room, holding background work, idle, its last turn failed): no
//! thread, no role, no idle time, no failure, nothing counted from before
//! the item moved, sorted after every governed claim. A stuck item's role
//! is never read from such a thread, a micro digest never names it, and a
//! Hive's batch reclaim of such a claim is refused the same way before
//! anything of its thread is read.
//!
//! `itm_01M9SPWG9A59APZ7CP8N0AJGFR` (`waves/active #12367`, `#11883 P2`).
//!
//! Run with `cargo test -p pill-record --test check_in_sight check_in_stalled_sight::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, SqliteStore, MICRO_DIGEST_HEAD, TOLD};
use serde_json::{json, Value};
use std::path::PathBuf;

const LEASE: Millis = 6 * HOUR;
const SECRET_ROLE: &str = "Nightjar Cipher Desk";
const SECRET_THREAD: &str = "Nightjar ledger";
const SECRET_REASON: &str = "nightjar vault overloaded at the far side";
const UNGOVERNED: &str = "held from another project or across a wall";
const TITLE: &str = "Draft the brief";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const DANA_PHONE: &str = "+1 555 0123";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A world kept in a file, so a test may write a row as an older record
/// keeps it.
fn file_world(tag: &str) -> (World, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-stalled-sight-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(SqliteStore::open(&path).unwrap()), path)
}

/// `item`'s claim written over to `thread`, as a record from before the
/// assistant's conversations were kept from work may keep it (a contact's
/// conversation claims nothing now).
fn claim_over_to(w: &World, path: &PathBuf, item: &ItemId, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let written = raw
        .execute("UPDATE r_item SET claim_thread = ?1, body = json_set(body, '$.claim.thread', ?1) WHERE id = ?2", [thread.as_str(), item.as_str()])
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(thread.clone()), "the premise: the claim is the conversation's");
}

/// A thread that is gone, its claim left as an older record keeps it.
fn forget(w: &World, path: &PathBuf, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_thread WHERE id = ?", [thread.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: gone");
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// A project with an outcome, its workhorse and its Hive discussion.
fn project(w: &mut World, name: &str) -> (ProjectId, OutcomeId, RoleId, ThreadId) {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, outcome, workhorse, hive)
}

fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// A role of `project` named [`SECRET_ROLE`], as the member makes it.
fn secret_role(w: &mut World, project: &ProjectId) -> RoleId {
    let project = project.clone();
    w.role(SECRET_ROLE, |role| role.scope = Scope::Project { project })
}

/// Nudged after 30 minutes idle, taken back after two hours or five
/// stalled check-ins.
fn short_timers(w: &mut World, project: &ProjectId) {
    w.ok(
        w.member(),
        command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 30, "reclaim_idle_mins": 120, "reclaim_after_check_ins": 5 })),
    );
}

/// An item under `outcome` held by `holder`, never started by the hub.
fn filed(w: &mut World, outcome: &OutcomeId, title: &str, holder: Holder) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(holder);
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
}

fn held_for(role: &RoleId) -> Holder {
    Holder::Agent { role: Some(role.clone()) }
}

fn claim_for(w: &mut World, by: &ThreadId, item: &ItemId, lease: Millis) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease }));
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(by.clone()), "the premise: claimed");
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId) {
    claim_for(w, by, item, LEASE);
}

/// The member moves `item` under `outcome`, its claim kept.
fn move_to(w: &mut World, item: &ItemId, outcome: &OutcomeId) {
    let claimed = w.item(item).claim.map(|c| c.thread);
    w.ok(w.member(), command("item.move", json!({ "item": item, "outcome": outcome })));
    let moved = w.item(item);
    assert_eq!(moved.outcome.as_ref(), Some(outcome), "moved");
    assert_eq!(moved.claim.map(|c| c.thread), claimed, "the claim is kept");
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

fn want_turn(w: &mut World, thread: &ThreadId) -> Output {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
}

fn start(w: &mut World, thread: &ThreadId) {
    assert_eq!(want_turn(w, thread), Output::Started);
    assert_eq!(thread_row(w, thread).state, ThreadState::Running, "the premise: running");
}

/// A turn of `thread` that fails for [`SECRET_REASON`].
fn fail(w: &mut World, thread: &ThreadId) {
    start(w, thread);
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some(SECRET_REASON.into()) })).unwrap();
    assert!(!matches!(thread_row(w, thread).state, ThreadState::Running | ThreadState::Queued), "the premise: the turn ended");
}

fn holds_work(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    assert!(thread_row(w, thread).holds_work, "the premise: holds background work");
}

/// The iMessage line, with the owner's own conversation on it opened: his
/// assistant thread, outside every project.
fn assistant(w: &mut World) -> ThreadId {
    let at = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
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

/// A contact on the iMessage line ([`assistant`] first) and their own
/// conversation, opened by their first message.
fn contact(w: &mut World, name: &str, phone: &str, seq: Millis) -> ThreadId {
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses: vec![Address { channel: "iMessage".into(), address: phone.into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let at = ChannelAddress { kind: "phone".into(), address: phone.into() };
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, format!("Hi, it's {name}"), seq))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(thread_row(w, &conversation).contact_conversation(), "{name}'s own conversation");
    conversation
}

/// A helper a thread of `lead_project` started, claiming `item` (of that
/// project), then moved out to Home by the member: still that project's
/// work.
fn helper_of(w: &mut World, lead_project: &ProjectId, item: &ItemId) -> ThreadId {
    let helper_role = w.role("Helper", |_| {});
    let lead = w.thread_in(lead_project, &helper_role, "Lead");
    let mut create = new_thread(None, "Look it up");
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    let aide: ThreadId = made(&w.ok(World::agent(&lead), Command::ThreadCreate(create)));
    claim(w, &aide, item);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: aide.clone(), project: None }));
    assert_eq!(thread_row(w, &aide).project, None, "the premise: the helper is outside projects");
    aide
}

/// One whole turn of `thread`, taken and ended `how`: the events of both.
fn a_turn(w: &mut World, thread: &ThreadId, how: HowEnded, reason: Option<&str>) -> Vec<Event> {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let turn = thread_row(w, thread).turn;
    let ended = w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason: reason.map(str::to_owned) })).unwrap();
    started.events.into_iter().chain(ended.events).collect()
}

/// The events of `kind` about `item`.
fn about(events: &[Event], kind: EventKind, item: &ItemId) -> usize {
    events_of(events, kind).iter().filter(|e| e.row.id == item.as_str()).count()
}

// --------------------------------------------------------------- reading

/// The digest as `project.check_in_state` reads it now, for `caller`: the
/// row, its words, and the row as JSON.
fn read(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>) -> (CheckInDigest, String, Value) {
    let (digest, text) = w.store.check_in_digest(project, w.now, caller, Some(&pill_record::ReadGate::open())).unwrap();
    let json = serde_json::to_value(&digest).unwrap();
    (digest, text, json)
}

/// The digest's row of `item`'s stalled claim, as JSON.
fn row_of(json: &Value, item: &ItemId) -> Value {
    json["stalled"].as_array().unwrap().iter().find(|s| s["item"] == item.as_str()).cloned().unwrap_or_else(|| panic!("{item} not named among {}", json["stalled"]))
}

/// The digest's words for `item`, from its title to the entry's end.
fn words_of<'a>(text: &'a str, title: &str, item: &ItemId) -> &'a str {
    let head = format!("{title} `{item}`");
    let at = text.find(&head).unwrap_or_else(|| panic!("{item} not named in {text}"));
    let rest = &text[at..];
    // An entry's words close on its first parenthesis.
    let end = rest.find(')').map_or(rest.len(), |at| at + 1);
    &rest[..end]
}

/// How long `item`'s claim has left now.
fn lease_left(w: &World, item: &ItemId) -> Millis {
    w.item(item).claim.expect("claimed").lease_until - w.now
}

fn redacted(item: &ItemId, title: &str, lease_left_ms: Millis) -> Value {
    json!({
        "item": item,
        "title": title,
        "role": null,
        "thread": null,
        "ungoverned": true,
        "idle_ms": null,
        "lease_left_ms": lease_left_ms,
        "nudged": false,
        "idle_check_ins": 0,
        "failed": false,
        "failed_ms": null,
        "failure_reason": null,
    })
}

/// `item` is named as an ungoverned claim and nothing more, in the row and
/// in the words, and none of `secrets` is said anywhere in the digest.
/// Answers the row.
fn named_redacted(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>, item: &ItemId, title: &str, secrets: &[&str], what: &str) -> Value {
    let (_, text, json) = read(w, project, caller);
    let row = row_of(&json, item);
    assert_eq!(row, redacted(item, title, lease_left(w, item)), "{what}: {row}");
    let said = words_of(&text, title, item);
    assert!(said.starts_with(&format!("{title} `{item}` (not governed here; lease ")) && said.ends_with(" left)"), "{what}: {said}");
    for word in ["idle", "FAILED", "nudged", "running", "check-in(s)", "no role", "`thr_"] {
        assert!(!said.contains(word), "{what}: `{word}` said of an ungoverned claim: {said}");
    }
    let whole = json.to_string();
    for secret in secrets {
        assert!(!text.contains(secret), "{what}: `{secret}` leaked into the digest: {text}");
        assert!(!whole.contains(secret), "{what}: `{secret}` leaked into the digest's row: {whole}");
    }
    row
}

// ------------------------------------------------ (1) the sealed wall matrix

#[derive(Clone, Copy, Debug)]
enum Far {
    Running,
    Queued,
    HoldsWork,
    Idle,
    Failed,
}

/// An open project's thread in a role named [`SECRET_ROLE`] claims an
/// item, is nudged and counted stalled on its own side, then the item
/// moves behind a sealed wall and the thread does `state`.
fn far_side(state: Far) -> (World, ProjectId, ItemId, ThreadId) {
    let mut w = World::new();
    let (open, open_work, _, _) = project(&mut w, "Spring launch");
    let (sealed, sealed_work, _, _) = project(&mut w, "Client A");
    seal(&mut w, &sealed);
    let r1 = secret_role(&mut w, &open);
    short_timers(&mut w, &open);
    let item = filed(&mut w, &open_work, TITLE, held_for(&r1));
    let far = w.thread_in(&open, &r1, SECRET_THREAD);
    claim(&mut w, &far, &item);
    w.pass(31 * MINUTE);
    w.tick();
    for _ in 0..2 {
        drain(&mut w, &open);
        w.pass(10 * MINUTE);
        w.tick();
    }
    let before = w.item(&item).claim.unwrap();
    assert!(before.nudged_at.is_some() && before.idle_check_ins > 0, "the premise: nudged and counted stalled before the move: {before:?}");
    drain(&mut w, &open);
    move_to(&mut w, &item, &sealed_work);
    match state {
        Far::Running => start(&mut w, &far),
        Far::Queued => {
            w.ok(w.member(), command("role.update", json!({ "role": r1, "at_once": 1 })));
            let occupier = w.thread_in(&open, &r1, "Occupier");
            start(&mut w, &occupier);
            assert!(matches!(want_turn(&mut w, &far), Output::Queued { .. }));
            assert_eq!(thread_row(&w, &far).state, ThreadState::Queued, "the premise: waiting for room");
        }
        Far::HoldsWork => holds_work(&mut w, &far),
        Far::Idle => {}
        Far::Failed => fail(&mut w, &far),
    }
    (w, sealed, item, far)
}

/// Whatever the far side's thread does, the sealed project's digest names
/// its claim the same way: none of its thread, role, idle time, failure or
/// pre-move counts, and nothing that tells one state from another.
#[test]
fn a_claim_across_a_sealed_wall_is_named_the_same_whatever_its_thread_does() {
    let mut seen: Vec<(Far, Value)> = Vec::new();
    for state in [Far::Running, Far::Queued, Far::HoldsWork, Far::Idle, Far::Failed] {
        let (w, sealed, item, far) = far_side(state);
        let what = format!("{state:?}");
        let (digest, text, _) = read(&w, &sealed, None);
        assert_eq!((digest.stalled_count, digest.failed_count), (1, 0), "{what}: {text}");
        assert!(!text.contains("Failed claims"), "{what}: {text}");
        let mut row = named_redacted(&w, &sealed, None, &item, TITLE, &[far.as_str(), SECRET_ROLE, SECRET_THREAD, SECRET_REASON], &what);
        row.as_object_mut().unwrap().remove("item");
        seen.push((state, row));
    }
    let (first, same) = &seen[0];
    for (state, row) in &seen[1..] {
        assert_eq!(row, same, "{state:?} is told apart from {first:?}");
    }
}

// ------------------------------------- (2) other projects, Home, assistant, gone

/// Open to open, a Home thread whose item went behind a sealed wall, the
/// owner's assistant, a contact's conversation, a helper outside projects
/// under another project's thread and a thread that is gone: each claim is
/// named ungoverned, never its thread, and the project's Hive may not take
/// it back; the project's own claim beside them is named whole.
#[test]
fn other_projects_home_assistant_and_gone_claims_are_ungoverned() {
    let (mut w, path) = file_world("kinds");
    let (a, a_work, _, _) = project(&mut w, "Spring launch");
    let (b, b_work, r2, hive_b) = project(&mut w, "Autumn fair");
    let (s, s_work, _, _) = project(&mut w, "Client A");
    seal(&mut w, &s);
    let r1 = secret_role(&mut w, &a);

    // Open to open.
    let moved = filed(&mut w, &a_work, "Print the posters", held_for(&r1));
    let other = w.thread_in(&a, &r1, SECRET_THREAD);
    claim(&mut w, &other, &moved);
    move_to(&mut w, &moved, &b_work);
    // A Home thread on open work, its item moved behind a sealed wall.
    let sealed_away = filed(&mut w, &a_work, "Goes sealed", Holder::Agent { role: None });
    let home = w.thread(None, "Home, sealed work");
    claim(&mut w, &home, &sealed_away);
    move_to(&mut w, &sealed_away, &s_work);
    // The owner's assistant on open work.
    let theirs = filed(&mut w, &b_work, "Book the van", Holder::Agent { role: None });
    let owners = assistant(&mut w);
    claim(&mut w, &owners, &theirs);
    // A contact's conversation on open work.
    let dana_item = filed(&mut w, &b_work, "Call the caterer", Holder::Agent { role: None });
    let dana = contact(&mut w, "Dana", DANA_PHONE, 2);
    let placeholder = w.thread_in(&b, &r2, "Placeholder");
    claim(&mut w, &placeholder, &dana_item);
    claim_over_to(&w, &path, &dana_item, &dana);
    // A helper outside projects under a thread of the other project.
    let counted = filed(&mut w, &a_work, "Count the chairs", Holder::Agent { role: None });
    let aide = helper_of(&mut w, &a, &counted);
    move_to(&mut w, &counted, &b_work);
    // A thread that is gone, its claim left as an older record keeps it.
    let orphan = filed(&mut w, &b_work, "Hang the signs", held_for(&r2));
    let gone = w.thread_in(&b, &r2, "Signs");
    claim(&mut w, &gone, &orphan);
    forget(&w, &path, &gone);
    // The project's own idle claim.
    let own = filed(&mut w, &b_work, "Their own task", held_for(&r2));
    let worker = w.thread_in(&b, &r2, "Their own");
    claim(&mut w, &worker, &own);
    w.pass(HOUR);

    let secrets = [other.as_str(), owners.as_str(), dana.as_str(), aide.as_str(), gone.as_str(), SECRET_ROLE, SECRET_THREAD];
    named_redacted(&w, &b, None, &moved, "Print the posters", &secrets, "open to open");
    named_redacted(&w, &b, None, &theirs, "Book the van", &secrets, "the owner's assistant");
    named_redacted(&w, &b, None, &dana_item, "Call the caterer", &secrets, "a contact's conversation");
    named_redacted(&w, &b, None, &counted, "Count the chairs", &secrets, "a helper under another project");
    named_redacted(&w, &b, None, &orphan, "Hang the signs", &secrets, "a thread that is gone");
    named_redacted(&w, &s, None, &sealed_away, "Goes sealed", &[home.as_str()], "a Home thread across a sealed wall");

    // The project's Hive takes none of them back, and hears nothing of
    // their threads.
    let results = batch(&mut w, World::agent(&hive_b), &b, &[&moved, &theirs, &dana_item, &counted, &orphan]);
    for (item, what) in [(&moved, "open to open"), (&theirs, "the owner's assistant"), (&dana_item, "a contact's conversation"), (&counted, "a helper"), (&orphan, "gone")] {
        refused_ungoverned(&results, item, &secrets, what);
        assert!(w.item(item).claim.is_some(), "{what}: the claim is kept");
    }

    let (_, text, json) = read(&w, &b, None);
    let row = row_of(&json, &own);
    assert_eq!((row["thread"].as_str(), row["ungoverned"].is_null()), (Some(worker.as_str()), true), "the project's own claim is named whole: {row}");
    assert!(row["role"].is_string() && row["idle_ms"].is_number(), "{row}");
    assert!(words_of(&text, "Their own task", &own).contains(&format!("`{worker}`, idle ")), "{text}");
}

// ---------------------------------------------------- (3) a restricted caller

/// Read for a caller that does not see a thread of the project, that
/// thread's claim is named ungoverned, running or not; the caller's own
/// view of a thread it sees is whole.
#[test]
fn a_claim_on_a_thread_hidden_from_the_caller_is_ungoverned() {
    let mut w = World::new();
    let (b, b_work, r2, _) = project(&mut w, "Autumn fair");
    let secret = filed(&mut w, &b_work, "Secret task", held_for(&r2));
    let hidden = w.thread_in(&b, &r2, SECRET_THREAD);
    claim(&mut w, &hidden, &secret);
    let open = filed(&mut w, &b_work, "Open task", held_for(&r2));
    let shown = w.thread_in(&b, &r2, "Shown");
    claim(&mut w, &shown, &open);
    w.pass(HOUR);
    let h = hidden.clone();
    let sees: &dyn Fn(&ThreadId) -> bool = &move |t: &ThreadId| *t != h;

    named_redacted(&w, &b, Some(sees), &secret, "Secret task", &[hidden.as_str(), SECRET_THREAD], "hidden, idle");
    let (_, _, json) = read(&w, &b, Some(sees));
    assert_eq!(row_of(&json, &open)["thread"].as_str(), Some(shown.as_str()), "a thread the caller sees is named");

    start(&mut w, &hidden);
    named_redacted(&w, &b, Some(sees), &secret, "Secret task", &[hidden.as_str(), SECRET_THREAD], "hidden, running");
    // For no caller, a running thread of the project's own is moving: not named.
    let (_, _, json) = read(&w, &b, None);
    assert!(json["stalled"].as_array().unwrap().iter().all(|s| s["item"] != secret.as_str()), "{}", json["stalled"]);
}

// ------------------------------------------------- (4) order and the cap

/// A project with one failed claim of its own, `idle` idle ones, and three
/// claims moved in from another open project (leases 2h, 6h and 6h).
fn crowded(idle: usize) -> (World, ProjectId, ItemId, Vec<ItemId>, Vec<ItemId>) {
    let mut w = World::new();
    let (a, a_work, r1, _) = project(&mut w, "Spring launch");
    let (b, b_work, r2, _) = project(&mut w, "Autumn fair");
    let mut far = Vec::new();
    for (n, lease) in [(0, 6 * HOUR), (1, 2 * HOUR), (2, 6 * HOUR)] {
        let item = filed(&mut w, &a_work, &format!("Moved {n}"), held_for(&r1));
        let thread = w.thread_in(&a, &r1, &format!("Far {n}"));
        claim_for(&mut w, &thread, &item, lease);
        move_to(&mut w, &item, &b_work);
        far.push(item);
    }
    let failed = filed(&mut w, &b_work, "Failed task", held_for(&r2));
    let dead = w.thread_in(&b, &r2, "Dead");
    claim(&mut w, &dead, &failed);
    let mut own = Vec::new();
    for n in 0..idle {
        let item = filed(&mut w, &b_work, &format!("Own {n}"), held_for(&r2));
        let thread = w.thread_in(&b, &r2, &format!("Own {n}"));
        claim(&mut w, &thread, &item);
        own.push(item);
    }
    fail(&mut w, &dead);
    w.pass(MINUTE);
    // Nearest its lease's end first, then by id.
    let mut ungoverned = vec![far[1].clone()];
    let mut tied = vec![far[0].clone(), far[2].clone()];
    tied.sort();
    ungoverned.extend(tied);
    (w, b, failed, own, ungoverned)
}

/// Ungoverned claims sort after every governed one, failed or stalled,
/// nearest their lease's end first; past the cap they never crowd a
/// governed stalled claim out.
#[test]
fn ungoverned_claims_sort_last_and_never_crowd_governed_ones_out() {
    let (w, b, failed, own, ungoverned) = crowded(2);
    let (digest, text, json) = read(&w, &b, None);
    assert_eq!((digest.stalled_count, digest.failed_count), (6, 1), "{text}");
    let order: Vec<String> = json["stalled"].as_array().unwrap().iter().map(|s| s["item"].as_str().unwrap().to_owned()).collect();
    let mut want = vec![failed.to_string()];
    let mut idle: Vec<String> = own.iter().map(ToString::to_string).collect();
    idle.sort();
    want.extend(idle);
    want.extend(ungoverned.iter().map(ToString::to_string));
    assert_eq!(order, want, "{text}");
    let flags: Vec<bool> = json["stalled"].as_array().unwrap().iter().map(|s| s["ungoverned"] == true).collect();
    assert_eq!(flags, vec![false, false, false, true, true, true]);

    // Past the cap: every governed stalled claim the cap allows is named,
    // and no ungoverned one takes a place.
    let (w, b, failed, own, ungoverned) = crowded(11);
    let (digest, text, json) = read(&w, &b, None);
    assert_eq!((digest.stalled_count, digest.failed_count), (15, 1), "{text}");
    let rows = json["stalled"].as_array().unwrap();
    assert_eq!(rows.len(), 1 + 10, "the failed one, then the cap: {text}");
    assert_eq!(rows[0]["item"], failed.as_str());
    assert!(rows[1..].iter().all(|s| s.get("ungoverned").is_none() && s["thread"].is_string()), "{rows:?}");
    let named: Vec<&str> = rows[1..].iter().map(|s| s["item"].as_str().unwrap()).collect();
    assert!(named.iter().all(|n| own.iter().any(|o| o.as_str() == *n)), "{named:?}");
    for item in &ungoverned {
        assert!(rows.iter().all(|s| s["item"] != item.as_str()), "an ungoverned claim crowded a governed one out: {text}");
    }
    // The words say how many more there are: 11 governed and 3 ungoverned
    // stalled, 10 named.
    let line = text.lines().find(|l| l.starts_with("  Stalled or warm claims")).unwrap_or_else(|| panic!("{text}"));
    assert!(line.ends_with("; +4 more"), "{line}");
    assert_eq!(line.matches("; ").count(), 10, "ten named, then the rest counted: {line}");
    assert!(!line.contains("not governed here"), "{line}");
}

// ------------------------------------------------------------- (5) stuck

/// A stuck item whose claim moved in from another project is said held for
/// any role, never by its far thread's role; one the project governs says
/// its thread's role.
#[test]
fn a_stuck_item_never_says_a_far_claims_role() {
    let mut w = World::new();
    let (a, a_work, _, _) = project(&mut w, "Spring launch");
    let (b, b_work, r2, hive) = project(&mut w, "Autumn fair");
    let r1 = secret_role(&mut w, &a);
    let moved = filed(&mut w, &a_work, "Print the posters", held_for(&r1));
    let far = w.thread_in(&a, &r1, SECRET_THREAD);
    claim(&mut w, &far, &moved);
    move_to(&mut w, &moved, &b_work);
    assert_eq!(w.item(&moved).holder, Holder::Agent { role: None }, "the premise: held for any agent");
    let own = filed(&mut w, &b_work, "Their own task", Holder::Agent { role: None });
    let worker = w.thread_in(&b, &r2, "Their own");
    claim(&mut w, &worker, &own);
    for item in [&moved, &own] {
        w.ok(World::agent(&hive), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The venue has not answered".into(), epoch: None }));
    }
    w.pass(HOUR);

    let (digest, text, json) = read(&w, &b, None);
    let role_of = |item: &ItemId| digest.stuck.iter().find(|s| s.item == *item).unwrap_or_else(|| panic!("{item} not stuck: {text}")).role.clone();
    assert_eq!(role_of(&moved), None, "{text}");
    let workhorse = w.store.find::<Role>(r2.as_str()).unwrap().unwrap().name;
    assert_eq!(role_of(&own), Some(workhorse), "a governed claim's role is said");
    let line = text.lines().find(|l| l.starts_with("  Stuck")).unwrap_or_else(|| panic!("{text}"));
    assert!(line.contains(&format!("Print the posters `{moved}` (any role, stuck ")), "{line}");
    let whole = json.to_string();
    for secret in [SECRET_ROLE, far.as_str(), SECRET_THREAD] {
        assert!(!text.contains(secret) && !whole.contains(secret), "`{secret}` leaked: {text}");
    }
}

// ------------------------------------------------------- (6) micro digest

/// What the hub told a thread, all of it, waiting in its queue.
fn told(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// The micro digest a check-in was told, whole.
fn micro_digest(w: &World, thread: &ThreadId) -> String {
    let text = told(w, thread);
    let at = text.find(MICRO_DIGEST_HEAD).unwrap_or_else(|| panic!("no micro digest in {text}"));
    let digest = &text[at..];
    let end = digest.find("\n- ").unwrap_or(digest.len());
    digest[..end].to_owned()
}

/// A worker of project B asks Hive about an item of B claimed either by a
/// thread of project A it moved in from (`far`) or by the worker itself:
/// the micro digest told, and the threads it must not or must name.
fn micro_about(far: bool) -> (String, ThreadId, ThreadId, ItemId) {
    let mut w = World::new();
    let (a, a_work, _, _) = project(&mut w, "Spring launch");
    let (b, b_work, r2, _) = project(&mut w, "Autumn fair");
    let r1 = secret_role(&mut w, &a);
    let worker = w.thread_in(&b, &r2, "Worker");
    let other = w.thread_in(&a, &r1, SECRET_THREAD);
    let item = if far {
        let item = filed(&mut w, &a_work, "Print the posters", held_for(&r1));
        claim(&mut w, &other, &item);
        move_to(&mut w, &item, &b_work);
        item
    } else {
        let item = filed(&mut w, &b_work, "Print the posters", held_for(&r2));
        claim(&mut w, &worker, &item);
        item
    };
    drain(&mut w, &b);
    w.pass(HOUR);
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let raised = w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: Some(worker.clone()),
            to: None,
            title: "Which paper stock?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A worker asks Hive so its work can go on: a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let Output::Raised { ask } = &raised.output else { panic!("{:?}", raised.output) };
    let to = ask.for_hive.clone().expect("a worker's ask goes to Hive");
    let micro = events_of(&raised.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "{:?}", raised.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(micro[0].detail["trigger"], "ask_for_hive");
    (micro_digest(&w, &to), other, worker, item)
}

/// A new ask for Hive about an item whose claim another project's thread
/// holds says so, never that thread; one the project governs names it.
#[test]
fn a_micro_digest_never_names_a_far_claims_thread() {
    let (digest, far, _, item) = micro_about(true);
    assert!(digest.contains(&format!("`{item}` (open, {UNGOVERNED})")), "{digest}");
    for secret in [far.as_str(), SECRET_ROLE, SECRET_THREAD] {
        assert!(!digest.contains(secret), "`{secret}` leaked: {digest}");
    }
    assert!(!digest.contains("claimed by"), "{digest}");

    let (digest, _, worker, item) = micro_about(false);
    assert!(digest.contains(&format!("`{item}` (open, claimed by `{worker}`)")), "{digest}");
}

// ------------------------------------------------------- (7) batch reclaim

fn batch(w: &mut World, by: Actor, project: &ProjectId, items: &[&ItemId]) -> Vec<BatchResult> {
    match w.ok(by, command("item.batch", json!({ "project": project, "action": "reclaim", "items": items }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    }
}

fn result_of<'a>(results: &'a [BatchResult], item: &ItemId) -> &'a BatchResult {
    results.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}"))
}

fn refused_ungoverned(results: &[BatchResult], item: &ItemId, secrets: &[&str], what: &str) {
    let found = result_of(results, item);
    assert!(!found.ok && found.thread.is_none(), "{what}: {found:?}");
    assert_eq!(found.code.as_deref(), Some("ungoverned_claim"), "{what}: {found:?}");
    let said = serde_json::to_string(found).unwrap();
    for secret in secrets {
        assert!(!said.contains(secret), "{what}: `{secret}` leaked: {said}");
    }
    for word in ["thread_running", "thread_busy", "running", "background work"] {
        assert!(!said.contains(word), "{what}: `{word}` said: {said}");
    }
}

/// A Hive's batch reclaim of a claim its project does not govern (another
/// open project's, across a sealed wall, the owner's assistant's, one
/// whose thread is gone) is refused the same way whatever its thread does,
/// and the claim kept; the member's reclaim and a Hive's of its own
/// project's claim (a sealed project's too) go as before.
#[test]
fn a_hive_never_reclaims_or_reads_an_ungoverned_claim() {
    let (mut w, path) = file_world("batch");
    let (a, a_work, _, _) = project(&mut w, "Spring launch");
    let (b, b_work, r2, hive_b) = project(&mut w, "Autumn fair");
    let (s, s_work, r3, hive_s) = project(&mut w, "Client A");
    seal(&mut w, &s);
    let r1 = secret_role(&mut w, &a);

    let mut far = Vec::new();
    for name in ["Idle", "Running", "Busy"] {
        let item = filed(&mut w, &a_work, &format!("{name} far task"), held_for(&r1));
        let thread = w.thread_in(&a, &r1, &format!("{SECRET_THREAD} {name}"));
        claim(&mut w, &thread, &item);
        move_to(&mut w, &item, &b_work);
        far.push((item, thread));
    }
    start(&mut w, &far[1].1);
    holds_work(&mut w, &far[2].1);
    let walled = filed(&mut w, &a_work, "Walled task", held_for(&r1));
    let walled_by = w.thread_in(&a, &r1, &format!("{SECRET_THREAD} walled"));
    claim(&mut w, &walled_by, &walled);
    move_to(&mut w, &walled, &s_work);
    start(&mut w, &walled_by);
    let walled_idle = filed(&mut w, &a_work, "Walled task", held_for(&r1));
    let walled_idle_by = w.thread_in(&a, &r1, &format!("{SECRET_THREAD} walled idle"));
    claim(&mut w, &walled_idle_by, &walled_idle);
    move_to(&mut w, &walled_idle, &s_work);
    let sealed_own = filed(&mut w, &s_work, "Their sealed task", held_for(&r3));
    let sealed_worker = w.thread_in(&s, &r3, "Sealed own");
    claim(&mut w, &sealed_worker, &sealed_own);
    let orphan = filed(&mut w, &b_work, "Hang the signs", held_for(&r2));
    let gone = w.thread_in(&b, &r2, "Signs");
    claim(&mut w, &gone, &orphan);
    forget(&w, &path, &gone);
    let theirs = filed(&mut w, &b_work, "Book the van", Holder::Agent { role: None });
    let owners = assistant(&mut w);
    claim(&mut w, &owners, &theirs);
    let own = filed(&mut w, &b_work, "Their own task", held_for(&r2));
    let worker = w.thread_in(&b, &r2, "Their own");
    claim(&mut w, &worker, &own);
    w.pass(HOUR);

    let secrets: Vec<&str> =
        far.iter().map(|(_, t)| t.as_str()).chain([walled_by.as_str(), walled_idle_by.as_str(), owners.as_str(), gone.as_str(), SECRET_ROLE, SECRET_THREAD]).collect();
    let results = batch(&mut w, World::agent(&hive_b), &b, &[&far[0].0, &far[1].0, &far[2].0, &theirs, &orphan, &own]);
    for (item, _) in &far {
        refused_ungoverned(&results, item, &secrets, &format!("open to open {item}"));
    }
    refused_ungoverned(&results, &theirs, &secrets, "the owner's assistant");
    refused_ungoverned(&results, &orphan, &secrets, "a thread that is gone");
    assert!(w.item(&orphan).claim.is_some(), "gone: the claim is kept");
    assert!(result_of(&results, &own).ok, "the project's own idle claim is taken back: {results:?}");
    assert!(w.item(&own).claim.is_none());
    for ((item, thread), what) in far.iter().zip(["idle", "running", "busy"]) {
        assert_eq!(w.item(item).claim.map(|c| c.thread), Some(thread.clone()), "{what}: the claim is kept");
    }
    assert_eq!(w.item(&theirs).claim.map(|c| c.thread), Some(owners.clone()));

    // Across a sealed wall, running or idle: one answer for both. The
    // sealed project's own claim is its Hive's, named whole and taken back.
    let (_, _, json) = read(&w, &s, None);
    let row = row_of(&json, &sealed_own);
    assert!(row.get("ungoverned").is_none() && row["thread"] == sealed_worker.as_str() && row["role"].is_string() && row["idle_ms"].is_number(), "{row}");
    let results = batch(&mut w, World::agent(&hive_s), &s, &[&walled, &walled_idle, &sealed_own]);
    refused_ungoverned(&results, &walled, &secrets, "across a sealed wall, running");
    refused_ungoverned(&results, &walled_idle, &secrets, "across a sealed wall, idle");
    let (run, idle) = (result_of(&results, &walled), result_of(&results, &walled_idle));
    assert_eq!((&run.code, &run.error, &run.thread), (&idle.code, &idle.error, &idle.thread), "running is told apart from idle");
    assert_eq!(w.item(&walled).claim.map(|c| c.thread), Some(walled_by.clone()));
    assert_eq!(w.item(&walled_idle).claim.map(|c| c.thread), Some(walled_idle_by.clone()));
    assert!(result_of(&results, &sealed_own).ok, "a sealed project's own claim is its Hive's: {results:?}");
    assert!(w.item(&sealed_own).claim.is_none());

    // The member's reclaim goes as before, a gone thread's claim too.
    let member = w.member();
    let results = batch(&mut w, member, &b, &[&far[0].0, &orphan]);
    assert!(result_of(&results, &far[0].0).ok && result_of(&results, &orphan).ok, "{results:?}");
    assert!(w.item(&far[0].0).claim.is_none() && w.item(&orphan).claim.is_none());
}

// ------------------------------------------- (8) the assistant's own turns

/// The owner's assistant claiming an open project's item: its turns, a
/// failed one too, are no activity on it; the project's sweep never
/// nudges it, counts it stalled or takes it back (as idle or as dead), and
/// Hive is told nothing of it; it runs to its lease. The project's own
/// claim beside it is swept as ever.
#[test]
fn the_owners_assistant_claim_is_never_stamped_swept_or_told() {
    let mut w = World::new();
    let (b, b_work, r2, _) = project(&mut w, "Autumn fair");
    w.ok(
        w.member(),
        command(
            "project.set_check_in_policy",
            json!({ "project": b, "nudge_idle_mins": 30, "reclaim_idle_mins": 120, "reclaim_after_check_ins": 5, "failed_reclaim_mins": 15 }),
        ),
    );
    let theirs = filed(&mut w, &b_work, "Book the van", Holder::Agent { role: None });
    let owners = assistant(&mut w);
    claim(&mut w, &owners, &theirs);
    let own = filed(&mut w, &b_work, "Their own task", held_for(&r2));
    let worker = w.thread_in(&b, &r2, "Their own");
    claim(&mut w, &worker, &own);
    let before = w.item(&theirs).claim.unwrap();

    // Its turns, completed or failed, are no word on the item.
    let mut all = Vec::new();
    w.pass(10 * MINUTE);
    all.extend(a_turn(&mut w, &owners, HowEnded::Completed, None));
    let after = w.item(&theirs).claim.unwrap();
    assert_eq!((after.active_at, after.idle_check_ins), (before.active_at, 0), "a private turn stamped the claim: {after:?}");
    w.pass(MINUTE);
    all.extend(a_turn(&mut w, &owners, HowEnded::Failed, Some(SECRET_REASON)));
    assert_eq!(w.item(&theirs).claim.unwrap().active_at, before.active_at, "a failed private turn stamped the claim");

    // Three hours of sweeps and periodic check-ins.
    for _ in 0..18 {
        drain(&mut w, &b);
        w.pass(10 * MINUTE);
        all.extend(w.tick());
    }
    assert!(about(&all, EventKind::ItemClaimNudged, &own) > 0, "the premise: the project's own claim is swept");
    assert_eq!(about(&all, EventKind::ItemClaimNudged, &theirs), 0, "nudged");
    assert_eq!(about(&all, EventKind::ItemClaimReclaimed, &theirs), 0, "taken back");
    for told in events_of(&all, EventKind::HiveTold) {
        let said = serde_json::to_string(told).unwrap();
        for secret in [theirs.as_str(), owners.as_str(), SECRET_REASON, "Book the van"] {
            assert!(!said.contains(secret), "Hive was told `{secret}`: {said}");
        }
    }
    let kept = w.item(&theirs).claim.expect("the claim runs to its lease");
    assert_eq!((&kept.thread, kept.active_at, kept.idle_check_ins, kept.nudged_at), (&owners, before.active_at, 0, None), "{kept:?}");
    assert!(kept.lease_until > w.now);
}

// ------------------------------------------------ (8) blocked on an ask

/// An approval `by` raises that blocks it, on `item` when one is named.
fn blocking_ask(w: &mut World, by: &ThreadId, item: Option<&ItemId>, title: &str) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let args = json!({
        "item": item, "thread": by, "title": title, "blocking": true, "parts": [part],
        "context": "The launch's printer waits on this before the kit goes out.",
    });
    let ask: AskId = made(&w.ok(World::agent(by), command("ask.raise", args)));
    assert!(matches!(want_turn(w, by), Output::Blocked { .. }), "the premise: it takes no turn");
    ask
}

fn assert_never_named(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>, ask: &AskId, what: &str) {
    let (_, text, json) = read(w, project, caller);
    assert!(!text.contains(ask.as_str()), "{what}: {text}");
    assert!(!json.to_string().contains(ask.as_str()), "{what}: {json}");
}

/// A governed claim whose thread is blocked on an ask the digest sees says
/// which, in its row and its words, while it is open; 0 B once it settles.
#[test]
fn a_claim_blocked_on_a_seen_ask_names_it() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = project(&mut w, "Spring launch");
    let item = filed(&mut w, &outcome, TITLE, held_for(&workhorse));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    claim(&mut w, &worker, &item);
    let before = row_of(&read(&w, &launch, None).2, &item);
    assert!(before.get("blocked_by").is_none(), "0 B with none: {before}");

    let ask = blocking_ask(&mut w, &worker, Some(&item), "May we print?");
    let (digest, text, json) = read(&w, &launch, None);
    assert_eq!(digest.stalled[0].blocked_by.as_ref(), Some(&ask));
    assert_eq!(row_of(&json, &item)["blocked_by"], json!(ask));
    let said = words_of(&text, TITLE, &item);
    assert!(said.contains(&format!(" left, blocked on `{ask}`")), "{said}");

    w.ok(w.member(), command("ask.withdraw", json!({ "ask": ask, "note": "Not needed" })));
    let (_, text, json) = read(&w, &launch, None);
    assert!(row_of(&json, &item).get("blocked_by").is_none(), "{json}");
    assert!(!text.contains("blocked on"), "{text}");
}

/// The ask blocking a governed claim's thread is about an item now across a
/// sealed wall: the claim is named as with no ask, and the ask nowhere. A
/// second one the digest sees is named, and only that.
#[test]
fn a_claim_blocked_on_an_ask_across_a_sealed_wall_never_names_it() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = project(&mut w, "Spring launch");
    let (vault, vaults, ..) = project(&mut w, "Client A");
    seal(&mut w, &vault);
    let item = filed(&mut w, &outcome, TITLE, held_for(&workhorse));
    let secret = filed(&mut w, &outcome, "Nightjar brief", Holder::None);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    claim(&mut w, &worker, &item);
    let sealed = blocking_ask(&mut w, &worker, Some(&secret), "Nightjar terms");
    assert_eq!(read(&w, &launch, None).0.stalled[0].blocked_by.as_ref(), Some(&sealed), "the premise: named while it is seen");

    move_to(&mut w, &secret, &vaults);
    assert_eq!(w.ask(&sealed).state, AskState::Open, "the premise: still open");
    assert!(matches!(want_turn(&mut w, &worker), Output::Blocked { .. }), "the premise: still blocked");
    let (digest, text, json) = read(&w, &launch, None);
    assert_eq!(digest.stalled.iter().find(|s| s.item == item).expect("still governed").blocked_by, None);
    assert!(row_of(&json, &item).get("blocked_by").is_none(), "{json}");
    assert!(!text.contains("blocked on"), "no hint of it: {text}");
    assert_never_named(&w, &launch, None, &sealed, "across a sealed wall");

    w.pass(MINUTE);
    let open = blocking_ask(&mut w, &worker, Some(&item), "May we print?");
    let (_, text, json) = read(&w, &launch, None);
    assert_eq!(row_of(&json, &item)["blocked_by"], json!(open));
    assert!(words_of(&text, TITLE, &item).contains(&format!("blocked on `{open}`")), "{text}");
    assert_never_named(&w, &launch, None, &sealed, "beside a seen one");
}

/// Read for a caller, the caller sees the ask too: one about an item owed
/// by a thread hidden from it is never named to it. Nor is the ask of a
/// claim the caller's check-in does not govern.
#[test]
fn a_blocking_ask_hidden_from_the_caller_is_never_named_to_it() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = project(&mut w, "Spring launch");
    let item = filed(&mut w, &outcome, TITLE, held_for(&workhorse));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    claim(&mut w, &worker, &item);
    let owner = w.thread(Some(&launch), "Nightjar notes");
    let mut file = item_under(&outcome, "Nightjar brief");
    file.outcome = None;
    file.thread = Some(owner.clone());
    let (owed, _) = w.file(w.member(), file);
    let ask = blocking_ask(&mut w, &worker, Some(&owed), "Nightjar terms");
    assert_eq!(read(&w, &launch, None).0.stalled[0].blocked_by.as_ref(), Some(&ask), "the premise: the project's work sees it");

    let without_owner = |thread: &ThreadId| *thread != owner;
    let (digest, text, _) = read(&w, &launch, Some(&without_owner));
    assert_eq!(digest.stalled.iter().find(|s| s.item == item).expect("still governed").blocked_by, None);
    assert!(!text.contains("blocked on"), "{text}");
    assert_never_named(&w, &launch, Some(&without_owner), &ask, "its item's thread hidden");

    let without_worker = |thread: &ThreadId| *thread != worker;
    named_redacted(&w, &launch, Some(&without_worker), &item, TITLE, &[ask.as_str(), "blocked on"], "its own thread hidden");
}

/// A failed claim's line says the ask that blocks its thread too, where
/// resuming it would do nothing: only one the digest sees, as on the
/// stalled line, and 0 B with none.
#[test]
fn a_failed_claim_names_the_seen_ask_that_blocks_it_alone() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = project(&mut w, "Spring launch");
    let (vault, vaults, ..) = project(&mut w, "Client A");
    seal(&mut w, &vault);
    let item = filed(&mut w, &outcome, TITLE, held_for(&workhorse));
    let secret = filed(&mut w, &outcome, "Nightjar brief", Holder::None);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    claim(&mut w, &worker, &item);
    fail(&mut w, &worker);
    let line = |text: &str| text.lines().find(|l| l.contains("Failed claims")).unwrap_or_else(|| panic!("no failed claims: {text}")).to_owned();
    let none = line(&read(&w, &launch, None).1);
    assert!(words_of(&none, TITLE, &item).ends_with(" left)") && !none.contains("blocked on"), "{none}");

    let sealed = blocking_ask(&mut w, &worker, Some(&secret), "Nightjar terms");
    let (digest, text, json) = read(&w, &launch, None);
    assert!(digest.stalled[0].failed, "the premise: failed and blocked");
    assert_eq!(row_of(&json, &item)["blocked_by"], json!(sealed), "the premise: named while it is seen");
    assert!(words_of(&line(&text), TITLE, &item).ends_with(&format!(" left, blocked on `{sealed}`)")), "{text}");

    move_to(&mut w, &secret, &vaults);
    let (_, text, json) = read(&w, &launch, None);
    assert_eq!(line(&text), none, "named as with no ask");
    assert!(row_of(&json, &item).get("blocked_by").is_none(), "{json}");
    assert_never_named(&w, &launch, None, &sealed, "failed, across a sealed wall");

    let open = blocking_ask(&mut w, &worker, Some(&item), "May we print?");
    let (_, text, _) = read(&w, &launch, None);
    assert!(words_of(&line(&text), TITLE, &item).ends_with(&format!(" left, blocked on `{open}`)")), "{text}");
    assert_never_named(&w, &launch, None, &sealed, "failed, beside a seen one");
}
