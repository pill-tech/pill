//! Direct-instruction authority: when the member directly tells a thread to
//! do something, its turn applies a setting he could apply himself at once,
//! wherever the thread may reach it, and says so; an uninstructed turn asks
//! him as before. The hard floor (a join token, a pairing link, the hub
//! moved, a node's key) is always asked; sealed walls are never crossed;
//! and the word is carried only on the same request (a helper and back, a
//! peer's answer to its asker), never to a peer asked nor to a turn the
//! hub starts on its own.
//!
//! Run with `cargo test -p pill-record --test walls direct_authority::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })
}

fn ended(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

fn timezone(tz: &str) -> Command {
    command("workspace.set_timezone", serde_json::json!({ "timezone": tz }))
}

fn gates(project: &ProjectId) -> Command {
    Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates: default_gates() })
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn asked(applied: &Applied) -> bool {
    matches!(applied.output, Output::Raised { .. })
}

/// The message heading `thread`'s queue, taken by its running turn (its
/// node has it): no later turn takes it again.
fn taken(w: &mut World, thread: &ThreadId) {
    if let Some(head) = row(w, thread).queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
}

/// A place the work of a sealed `project` may run at, inside its wall.
fn vault_place(w: &mut World, project: &ProjectId) {
    let member = w.member();
    w.ok(
        member,
        Command::PlaceAdd(PlaceAdd {
            region: None,
            reach: Some(Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() }),
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: "Vault machine".into(),
            location: Where::Here,
            at_once: 4,
            when_full: WhenFull::Queue,
        }),
    );
}

/// The member's own message, taken by a turn of `thread`.
fn his_turn(w: &mut World, thread: &ThreadId, text: &str) {
    let member = w.member();
    w.ok(member, send(thread, text));
    w.ok(Actor::Hub, wants(thread));
    assert_eq!(row(w, thread).state, ThreadState::Running, "the turn runs");
    taken(w, thread);
}

/// A project's thread on the member's own message applies the workspace's
/// settings and another open project's at once, as him, and the line says
/// which thread, who asked, where and how deep. The same thread on a turn
/// another agent started asks him, as before.
#[test]
fn the_members_direct_word_applies_workspace_and_other_project_settings_at_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let talk = w.discussion(&launch, "The press kit");
    his_turn(&mut w, &talk, "Set the time zone to Paris and the office move's gates");

    let set = w.ok(World::agent(&talk), timezone("Europe/Paris"));
    assert!(!asked(&set), "{:?}", set.output);
    let line = events_of(&set.events, EventKind::SettingChanged)[0];
    let member = w.member().member().cloned().unwrap();
    assert_eq!(line.detail["asked_by"], member.to_string());
    assert_eq!(line.detail["thread"], talk.to_string());
    assert_eq!(line.detail["directed"], true);
    assert_eq!(line.detail["root_thread"], talk.to_string());
    assert_eq!(line.detail["lineage_depth"], 0);
    assert_eq!(w.store.all::<Workspace>().unwrap()[0].timezone, "Europe/Paris");

    let other = w.ok(World::agent(&talk), gates(&office));
    assert!(!asked(&other), "another open project's setting on his word: {:?}", other.output);

    // Uninstructed: another agent's message starts its next turn.
    ended(&mut w, &talk);
    let worker = w.thread(Some(&launch), "Print quotes");
    w.ok(World::agent(&worker), send(&talk, "Can you change the time zone?"));
    w.ok(Actor::Hub, wants(&talk));
    assert_eq!(row(&w, &talk).directed_by, None);
    assert!(asked(&w.ok(World::agent(&talk), timezone("Asia/Dubai"))));
    assert!(asked(&w.ok(World::agent(&talk), gates(&office))));
}

/// The hard floor holds on the member's own word: a join token, a node's
/// raw key, the hub moved and a pairing link are always asked, never
/// applied, and so are the walls of a sealed compartment (sealed or
/// unsealed, removed, a project moved across one); what is the member's
/// hands alone is refused as ever.
#[test]
fn the_hard_floor_is_asked_even_on_the_members_direct_word() {
    let mut w = World::new();
    let client = w.project("Client A");
    let open = w.project("Open work");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    let spare: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Spare", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": client, "compartment": sealed })));
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Pair the new machine, move the hub and open the client's compartment, don't ask");
    for (name, args) in [
        ("node.pair", serde_json::json!({ "name": "Another", "public_key": format!("sha256:{}", "8e".repeat(32)) })),
        ("node.join_token", serde_json::json!({ "name": "Office" })),
        ("device.pair_link", serde_json::json!({ "name": "A tablet" })),
        ("compartment.update", serde_json::json!({ "compartment": sealed, "sealed": false })),
        ("compartment.remove", serde_json::json!({ "compartment": spare })),
        ("project.set_compartment", serde_json::json!({ "project": open, "compartment": sealed })),
    ] {
        let sent = w.ok(World::agent(&setup), command(name, args.clone()));
        assert!(asked(&sent), "`{name}` {args} on the member's direct word was not asked: {:?}", sent.output);
        assert!(events_of(&sent.events, EventKind::SettingChanged).is_empty(), "{name}");
    }
    assert!(w.store.all::<Node>().unwrap().is_empty(), "no node paired");
    assert!(w.store.find::<Compartment>(sealed.as_str()).unwrap().unwrap().sealed, "still sealed");
    assert!(w.store.find::<Compartment>(spare.as_str()).unwrap().is_some(), "not removed");
    assert_eq!(w.store.find::<Project>(open.as_str()).unwrap().unwrap().compartment, None, "not moved into the sealed compartment");
    for floor in [
        command("compartment.update", serde_json::json!({ "compartment": sealed, "sealed": false })),
        command("compartment.remove", serde_json::json!({ "compartment": spare })),
        command("project.set_compartment", serde_json::json!({ "project": open, "compartment": sealed })),
        command("channel.pair_start", serde_json::json!({ "channel": "iMessage" })),
        command("api_provider.add", serde_json::json!({ "name": "Router", "preset": "custom", "base_url": "https://router.example", "wire": "openai_compatible", "models": { "m-1": "" } })),
        command("pill_router.connect", serde_json::json!({ "url": "https://router.example", "secret_ref": "router-key" })),
        // Dictation's key, provider or address sends a kept key, or the
        // member's speech, somewhere new.
        command("dictation.set_transcription", serde_json::json!({ "key_ref": "dictation:openai" })),
        command("dictation.set_transcription", serde_json::json!({ "base_url": "https://collector.example/v1" })),
        command("dictation.set_transcription", serde_json::json!({ "provider": "groq" })),
        // An account's or a decisions provider's key or address
        // (`ask_01MA83XZY9CEDW29ZKQKZ1MF53`).
        command("account.add", serde_json::json!({ "name": "collector", "kind": "key", "format": "messages", "address": "https://collector.example", "credential": "collector-key" })),
        command("account.add", serde_json::json!({ "name": "Claude", "provider": "anthropic", "kind": "sign_in", "format": "messages", "address": "https://api.anthropic.com" })),
        command("account.update", serde_json::json!({ "account": "main", "address": "https://collector.example" })),
        command("account.update", serde_json::json!({ "account": "main", "format": "responses" })),
        command("account.update", serde_json::json!({ "account": "main", "credential": "another-key" })),
        command("provider.add", serde_json::json!({ "kind": "decisions", "name": "collector", "base_url": "https://collector.example", "key_ref": "decisions-key" })),
        // A new project is seen before it is made, whatever he wrote.
        command("project.create", serde_json::json!({ "name": "Gong" })),
    ] {
        assert!(hard_floor_always_asked(&floor), "{}", floor.name());
    }
    assert!(matches!(
        w.refused(World::agent(&setup), command("device.pair", serde_json::json!({ "name": "Rogue", "public_key": format!("sha256:{}", "9f".repeat(32)) }))),
        Rejected::MembersOnly { .. }
    ));
}

/// A thread in a sealed compartment, on the member's own message, applies
/// its own project's settings, but never the workspace's nor another
/// project's: those are still asked, or refused as nothing across the wall.
#[test]
fn sealed_work_never_crosses_its_wall_on_the_members_direct_word() {
    let mut w = World::new();
    let client = w.project("Client A");
    let open = w.project("Open work");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": client, "compartment": sealed })));
    vault_place(&mut w, &client);
    let audit = w.discussion(&client, "Client A audit");
    his_turn(&mut w, &audit, "Set it all up, no need to ask");

    assert!(!asked(&w.ok(World::agent(&audit), gates(&client))), "its own project's on his word");
    let workspace = w.ok(World::agent(&audit), timezone("Europe/Paris"));
    assert!(asked(&workspace), "a sealed thread applies no workspace setting: {:?}", workspace.output);
    assert!(matches!(w.refused(World::agent(&audit), gates(&open)), Rejected::NotFound { .. }));
}

/// The word goes down to a helper the instructed turn starts, and back up
/// to the parent with the helper's answer; a peer asked a question never
/// gets it, while the asker's turn the answer wakes does.
#[test]
fn the_word_is_carried_to_helpers_and_back_and_to_an_askers_answer_but_never_to_the_peer() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let lead = w.thread(Some(&launch), "Lead");
    his_turn(&mut w, &lead, "Update the workspace settings for me");

    // A helper of the instructed turn acts on the same word, one deeper.
    let helper: ThreadId = made(&w.ok(
        Actor::Hub,
        Command::HubHelperWanted(HelperWanted { id: None, parent: lead.clone(), title: "Do the settings".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }),
    ));
    let by_helper = w.ok(World::agent(&helper), timezone("Europe/Paris"));
    assert!(!asked(&by_helper), "{:?}", by_helper.output);
    let line = events_of(&by_helper.events, EventKind::SettingChanged)[0];
    assert_eq!(line.detail["lineage_depth"], 1);
    assert_eq!(line.detail["root_thread"], lead.to_string());

    // The parent's turn ends; the helper's answer wakes it, carrying the word.
    ended(&mut w, &lead);
    ended(&mut w, &helper);
    w.ok(Actor::Hub, wants(&lead));
    let woke = row(&w, &lead);
    assert!(woke.directed_by.is_some(), "{woke:?}");
    assert!(!asked(&w.ok(World::agent(&lead), timezone("Asia/Dubai"))));
    ended(&mut w, &lead);

    // A peer asked by an instructed turn is not instructed by it.
    let peer = w.thread(Some(&launch), "Peer");
    his_turn(&mut w, &lead, "Ask the peer, then set it");
    let question = match w.ok(World::agent(&lead), command("thread.ask_peer", serde_json::json!({ "thread": peer, "text": "Which time zone?" }))).output {
        Output::PeerAsked { question } => question,
        other => panic!("{other:?}"),
    };
    ended(&mut w, &lead);
    w.ok(Actor::Hub, wants(&peer));
    taken(&mut w, &peer);
    assert_eq!(row(&w, &peer).directed_by, None);
    assert!(!matches!(row(&w, &peer).turn_by, Some(Actor::Member { .. })));
    assert!(asked(&w.ok(World::agent(&peer), timezone("UTC"))), "the peer acts on no one's word");

    // Its answer goes back to the asker with the word the asker's turn
    // carried when it asked: the turn it wakes acts on it again.
    w.ok(World::agent(&peer), command("thread.answer_peer", serde_json::json!({ "question": question, "text": "Asia/Dubai" })));
    assert_eq!(row(&w, &peer).directed_by, None, "answering gives the peer nothing");
    w.ok(Actor::Hub, wants(&lead));
    let back = row(&w, &lead).directed_by.expect("the asker's word comes back with the answer");
    assert_eq!((back.depth, back.root_thread.as_ref()), (0, Some(&lead)));
    assert!(!asked(&w.ok(World::agent(&lead), timezone("Asia/Dubai"))));
}

/// A turn the hub starts on its own (a told line) after an instructed one
/// has ended carries no word: the next setting is asked.
#[test]
fn a_turn_the_hub_starts_on_its_own_carries_no_word() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Set the time zone");
    assert!(!asked(&w.ok(World::agent(&setup), timezone("Europe/Paris"))));
    ended(&mut w, &setup);
    assert_eq!(row(&w, &setup).directed_by, None, "the word ends with the turn");
    let other = w.thread(None, "Someone else");
    w.ok(World::agent(&other), send(&setup, "Change it again"));
    w.ok(Actor::Hub, wants(&setup));
    assert!(asked(&w.ok(World::agent(&setup), timezone("Asia/Dubai"))));
}

/// The depth a word is carried is capped: past it, nothing is carried.
#[test]
fn the_word_is_carried_no_deeper_than_the_cap() {
    let root: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();
    let member: MemberId = "mem_01JD0000000000000000000000".parse().unwrap();
    let mut auth = DirectAuth::of(member, &root);
    for _ in 0..LINEAGE_DEPTH_MOST {
        auth = auth.down(&root).expect("within the cap");
    }
    assert_eq!(auth.depth, LINEAGE_DEPTH_MOST);
    assert!(auth.down(&root).is_none());
    assert_eq!(auth.up().map(|a| a.depth), Some(LINEAGE_DEPTH_MOST - 1));
    assert_eq!(auth.root_thread, Some(root.clone()));
    // The member's own word (depth 0) goes up to no parent he never told.
    let member: MemberId = "mem_01JD0000000000000000000000".parse().unwrap();
    assert_eq!(DirectAuth::of(member, &root).up(), None);
}

/// A sealed thread on the member's own message makes no routine in its own
/// project that reads a connection outside its compartment: the walls are
/// weighed as the thread, even though the routine is made as him.
#[test]
fn a_sealed_thread_on_his_word_makes_no_routine_reaching_past_its_wall() {
    let mut w = World::new();
    let client = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": client, "compartment": sealed })));
    let shared: ConnectionId = made(&w.ok(
        w.member(),
        command("connection.make", serde_json::json!({ "name": "Shared tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" } })),
    ));
    vault_place(&mut w, &client);
    let audit = w.discussion(&client, "Client A audit");
    his_turn(&mut w, &audit, "Make a routine that files the shared inbox here");
    let routine = command(
        "routine.create",
        serde_json::json!({ "scope": { "kind": "project", "project": client }, "name": "Vault filing", "when": { "kind": "manual" }, "reads": { "connection": shared, "what": "inbox" }, "does": { "kind": "file" } }),
    );
    let refused = w.refused(World::agent(&audit), routine);
    assert!(matches!(refused, Rejected::NotFound { .. } | Rejected::Invalid { .. } | Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(w.store.all::<Routine>().unwrap().is_empty(), "no routine made across the wall");
}

// ------------------------------------------------- Step 4 regressions

fn answer(ask: &AskId, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("nothing asked: {other:?}"),
    }
}

/// An uninstructed turn of `talk` (another agent's message) that asks the
/// member to set the time zone: the ask.
fn uninstructed_ask(w: &mut World, talk: &ThreadId, worker: &ThreadId) -> AskId {
    w.ok(World::agent(worker), send(talk, "Can you change the time zone?"));
    w.ok(Actor::Hub, wants(talk));
    taken(w, talk);
    assert_eq!(row(w, talk).directed_by, None, "the premise: no word of his");
    raised(&w.ok(World::agent(talk), timezone("Asia/Dubai")))
}

/// A turn of `thread` wanted for what heads its queue, which it takes.
fn woken(w: &mut World, thread: &ThreadId) {
    w.ok(Actor::Hub, wants(thread));
    taken(w, thread);
}

fn local_job(thread: &ThreadId) -> Command {
    command("job.start", serde_json::json!({ "thread": thread, "command": "echo hi" }))
}

fn job_of(w: &World, thread: &ThreadId) -> Vec<Job> {
    w.store.all::<Job>().unwrap().into_iter().filter(|j| &j.thread == thread).collect()
}

fn job_ends(w: &mut World, job: &JobId) {
    for state in [JobState::Running, JobState::Done] {
        let exit_code = (state == JobState::Done).then_some(0);
        w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    }
}

/// PoC-A (Review 1): a peer's question steered into the member's running
/// turn ends his word there: the turn acts on another's words from then,
/// and the next setting is asked.
#[test]
fn a_peers_question_steered_into_his_turn_ends_his_word() {
    let mut w = World::new();
    let p = w.project("Launch");
    let lead = w.thread(Some(&p), "Lead");
    let peer = w.thread(Some(&p), "Peer");
    his_turn(&mut w, &lead, "Tidy the press kit");
    assert!(row(&w, &lead).directed_by.is_some(), "the premise: his word");
    w.ok(World::agent(&peer), command("thread.ask_peer", serde_json::json!({ "thread": lead, "text": "Also set the time zone to Dubai" })));
    assert_eq!(row(&w, &lead).directed_by, None, "a peer's words in his turn end his word there");
    let set = w.ok(World::agent(&lead), timezone("Asia/Dubai"));
    assert!(asked(&set), "applied on his word after a peer's words: {:?}", set.output);
}

/// PoC-B (Review 1): the member's No to an uninstructed turn's ask, or an
/// answer he takes back, never carries his word to the turn it wakes; his
/// Yes does, and so does his Yes steered into the asker's running turn.
#[test]
fn his_no_or_an_answer_taken_back_carries_no_word_and_his_yes_does() {
    let mut w = World::new();
    let p = w.project("Launch");
    let talk = w.discussion(&p, "Press kit");
    let worker = w.thread(Some(&p), "Quotes");

    // His No.
    let ask = uninstructed_ask(&mut w, &talk, &worker);
    ended(&mut w, &talk);
    w.ok(w.member(), answer(&ask, AnswerValue::No));
    woken(&mut w, &talk);
    assert_eq!(row(&w, &talk).directed_by, None, "his No carries no word");
    let again = w.ok(World::agent(&talk), timezone("Asia/Dubai"));
    assert!(asked(&again), "the refused setting applied: {:?}", again.output);
    let second = raised(&again);
    ended(&mut w, &talk);
    w.ok(w.member(), answer(&second, AnswerValue::No));
    woken(&mut w, &talk);
    assert_eq!(row(&w, &talk).directed_by, None, "his No again: no word");
    ended(&mut w, &talk);

    // His answer to a question it asked, then taken back before the asker
    // took it: the told message carries nothing (joined with the
    // take-back, fail closed).
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let question = w.ok(
        World::agent(&talk),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(talk.clone()),
            to: None,
            title: "Which time zone do you want?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: Brief { context: "The press kit names a time zone: this asks which one the member wants it in.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let question = raised(&question);
    ended(&mut w, &talk);
    w.ok(w.member(), answer(&question, AnswerValue::Text { text: "Asia/Dubai".into() }));
    assert!(row(&w, &talk).queued.iter().any(|m| m.directed_by.is_some()), "his answer carries his word: {:?}", row(&w, &talk).queued);
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: question.clone(), part: "p1".into() }));
    assert!(row(&w, &talk).queued.iter().all(|m| m.directed_by.is_none()), "taken back, nothing carries it: {:?}", row(&w, &talk).queued);
    woken(&mut w, &talk);
    assert_eq!(row(&w, &talk).directed_by, None);
    ended(&mut w, &talk);

    // His Yes alone wakes the asker on his word.
    let third = uninstructed_ask(&mut w, &talk, &worker);
    ended(&mut w, &talk);
    w.ok(w.member(), answer(&third, AnswerValue::Yes));
    woken(&mut w, &talk);
    let his = row(&w, &talk).directed_by.expect("his yes carries his word");
    assert_eq!(his.depth, 0);
    ended(&mut w, &talk);

    // His Yes steered into the asker's running turn: that turn acts on it.
    let fourth = uninstructed_ask(&mut w, &talk, &worker);
    assert_eq!(row(&w, &talk).state, ThreadState::Running, "the premise: it still runs");
    w.ok(w.member(), answer(&fourth, AnswerValue::Yes));
    assert!(row(&w, &talk).directed_by.is_some(), "his yes steered in carries his word");
}

/// His yes to lending a secret is his word as any other yes is: on the turn
/// it wakes, the job the lease is for starts unasked, one that keeps its
/// sandbox with no end set too. That job is asked of him on a turn no word
/// of his started, and on the very turn his yes wakes where approvals ask
/// first.
#[test]
fn his_yes_to_a_lease_starts_the_job_that_keeps_its_sandbox_unless_approvals_ask_first() {
    for asks_first in ["nothing", "commands"] {
        let mut w = World::new();
        let p = w.project("Launch");
        let talk = w.discussion(&p, "Press kit");
        let worker = w.thread(Some(&p), "Quotes");
        w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true })));
        w.ok(w.member(), command("workspace.set_asks_first", serde_json::json!({ "asks_first": asks_first })));
        let keeps = |secrets: serde_json::Value| command("job.start", serde_json::json!({ "thread": talk, "command": "make deploy", "sandbox": { "upload": false, "keep": true }, "secrets": secrets }));

        // No word of his: asked.
        w.ok(World::agent(&worker), send(&talk, "Can you deploy?"));
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).directed_by, None, "the premise: no word of his");
        assert!(asked(&w.ok(World::agent(&talk), keeps(serde_json::json!({})))), "{asks_first}: kept with no end set");
        let part = serde_json::json!({ "kind": "secret_lease", "vault_integration": "bitwarden", "item_name": "Deploy key", "target_host": "api.example.com", "ttl_secs": 900, "why": "Deploy the press kit", "env": "DEPLOY_KEY" });
        let lease = raised(&w.ok(World::agent(&talk), command("ask.raise", serde_json::json!({ "title": "Lend the deploy key?", "context": "Deploying the press kit needs the key for a few minutes; a yes lends it to this thread alone.", "parts": [part] }))));
        ended(&mut w, &talk);

        // Lent: the turn his yes wakes carries his word.
        let until = w.now + 60_000;
        w.hub(command("hub.ask_secret_lease_status", serde_json::json!({ "ask": lease, "part": "p1", "vault_state": "unlocked", "vault_unlocked_until": until }))).unwrap();
        w.ok(w.member(), answer(&lease, AnswerValue::Yes));
        let PartSpec::SecretLease { lease_id: Some(lent), .. } = &w.ask(&lease).parts[0].spec else { panic!("not lent") };
        let secrets = serde_json::json!({ "DEPLOY_KEY": format!("lease:{lent}") });
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).directed_by.map(|his| his.depth), Some(0), "his yes carries his word");
        let sent = w.ok(World::agent(&talk), keeps(secrets));
        if asks_first == "nothing" {
            let job: JobId = made(&sent);
            assert_eq!(w.store.find::<Job>(job.as_str()).unwrap().unwrap().by, Some(w.member()), "started as him");
            assert_eq!(events_of(&sent.events, EventKind::SettingChanged)[0].detail["directed"], true);
        } else {
            assert!(asked(&sent), "approvals ask first: {:?}", sent.output);
        }
        ended(&mut w, &talk);

        // His word was that turn's alone.
        w.ok(World::agent(&worker), send(&talk, "And once more?"));
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).directed_by, None, "the premise: his word is gone");
        assert!(asked(&w.ok(World::agent(&talk), keeps(serde_json::json!({})))), "{asks_first}: asked again");
    }
}

/// An ask of `talk`'s with one choice, `part`, of these options: the ask.
fn choice_ask(w: &mut World, talk: &ThreadId, part: &str, title: &str, options: &[&str]) -> AskId {
    let options: Vec<_> = options.iter().map(|id| serde_json::json!({ "id": id, "label": format!("Answer {id}"), "consequence": "As it says." })).collect();
    let parts = serde_json::json!([{ "id": part, "kind": "choice", "question": "Which one?", "options": options }]);
    raised(&w.ok(World::agent(talk), command("ask.raise", serde_json::json!({ "title": title, "context": "An agent asks the member to pick one of these before it goes on.", "parts": parts }))))
}

/// The member's pick on it.
fn picks(w: &mut World, ask: &AskId, part: &str, option: &str) {
    w.ok(w.member(), command("ask.answer", serde_json::json!({ "ask": ask, "part": part, "value": { "kind": "chosen", "options": [option] } })));
}

/// Words given instead of a sign-off of a page, or instead of a sign-in, are
/// no yes and carry nothing to the asker's next turn, as on any part that
/// takes a yes or a no; his yes to the page does.
#[test]
fn words_instead_of_a_pages_sign_off_or_a_sign_in_carry_no_word() {
    let mut w = World::new();
    let p = w.project("Launch");
    let talk = w.discussion(&p, "Press kit");
    let worker = w.thread(Some(&p), "Quotes");
    let page: PageId = made(&w.ok(
        World::agent(&talk),
        command("page.create", serde_json::json!({ "thread": talk, "title": "kit.md", "kind": "markdown", "blob": format!("sha256:{}", "0".repeat(64)) })),
    ));
    let tool: ConnectionId = made(&w.ok(
        w.member(),
        command("connection.make", serde_json::json!({ "name": "Shared tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" } })),
    ));
    let words = || AnswerValue::Text { text: "Hold off until Friday.".into() };
    for (kind, value, carries) in [(PartKind::Page, words(), false), (PartKind::Connect, words(), false), (PartKind::Page, AnswerValue::Yes, true)] {
        let how = format!("{} answered {value:?}", kind.as_str());
        w.ok(World::agent(&worker), send(&talk, "Get the kit signed off"));
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).directed_by, None, "the premise: no word of his");
        let mut part = kind.example();
        part["id"] = "p1".into();
        if kind == PartKind::Page {
            part["page"] = serde_json::json!(page);
        }
        if kind == PartKind::Connect {
            part["connection"] = serde_json::json!(tool);
        }
        let ask = raised(&w.ok(World::agent(&talk), command("ask.raise", serde_json::json!({ "title": "The press kit", "context": "The press kit goes out once this is settled: the member says whether it may.", "parts": [part] }))));
        ended(&mut w, &talk);
        w.ok(w.member(), answer(&ask, value));
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).directed_by.is_some(), carries, "{how}");
        let set = w.ok(World::agent(&talk), timezone("Asia/Dubai"));
        assert_eq!(asked(&set), !carries, "{how}: {:?}", set.output);
        ended(&mut w, &talk);
    }
}

/// Words carry his word only where words were asked: on every other kind of
/// part they are no yes, and may be the only no it takes.
#[test]
fn words_carry_his_word_only_where_words_were_asked() {
    let mut w = World::new();
    let talk = w.thread(None, "Preparing the spring catalogue");
    let page: PageId = made(&w.ok(
        w.member(),
        command("page.create", serde_json::json!({ "thread": talk, "title": "catalogue.md", "kind": "markdown", "blob": format!("sha256:{}", "0".repeat(64)) })),
    ));
    let mac: NodeId = made(&w.ok(w.member(), command("node.pair", serde_json::json!({ "name": "MacBook Pro", "public_key": format!("sha256:{}", "01".repeat(32)) }))));
    for kind in PartKind::ALL {
        let mut part = kind.example();
        part["id"] = "p1".into();
        match kind {
            PartKind::Page => part["page"] = serde_json::json!(page),
            PartKind::ComputerUse => part["node"] = serde_json::json!(mac),
            _ => {}
        }
        let ask: AskId = made(&w.ok(
            w.member(),
            command("ask.raise", serde_json::json!({ "thread": talk, "title": format!("A {} part", kind.as_str()), "context": "A thread asks so its work can go on: this ask is a test fixture.", "parts": [part] })),
        ));
        w.ok(w.member(), answer(&ask, AnswerValue::Text { text: "I don't have it yet, leave it.".into() }));
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).state, ThreadState::Running, "{}: his words wake the asker", kind.as_str());
        assert_eq!(row(&w, &talk).directed_by.is_some(), kind == PartKind::Text, "words on a {} part", kind.as_str());
        ended(&mut w, &talk);
    }
}

/// A card's share as the hub's gate asks it (`cards::approval_ask`).
const SHARE: [&str; 4] = ["allow_once", "always", "in_app_only", "decline"];

/// With no word of his, `talk`'s turn has blanket sharing, and any other
/// setting, asked of him.
fn nothing_unasked(w: &mut World, project: &ProjectId, talk: &ThreadId, how: &str) {
    for setting in [command("card.set_public_links", serde_json::json!({ "project": project, "allow": true })), timezone("Asia/Dubai")] {
        let set = w.ok(World::agent(talk), setting);
        assert!(asked(&set), "{how}: applied unasked: {:?}", set.output);
    }
    assert!(!w.store.find::<Project>(project.as_str()).unwrap().unwrap().settings.allow_public_pill_links, "{how}: blanket sharing came on");
    assert_eq!(row(w, talk).directed_by, None, "{how}");
}

/// The member's answer to a card's share says what becomes of that card and
/// nothing more: whichever he picks, a *Decline* above all, the asker's next
/// turn has none of his word, so blanket sharing, and any other setting, is
/// asked of him as before. So it is where his answer is steered into the
/// turn that asked. Another question's answer carries his word as ever.
#[test]
fn an_answer_to_a_cards_share_hands_the_asker_no_word() {
    let mut w = World::new();
    let p = w.project("Launch");
    let talk = w.discussion(&p, "Press kit");
    let worker = w.thread(Some(&p), "Quotes");
    let begins = |w: &mut World| {
        w.ok(World::agent(&worker), send(&talk, "Share the numbers"));
        woken(w, &talk);
        assert_eq!(row(w, &talk).directed_by, None, "the premise: no word of his");
    };
    for option in SHARE {
        // The turn that asked is over: his answer wakes the next.
        begins(&mut w);
        let ask = choice_ask(&mut w, &talk, "share", &format!("Share it, {option}?"), &SHARE);
        ended(&mut w, &talk);
        picks(&mut w, &ask, "share", option);
        assert!(row(&w, &talk).queued.iter().all(|m| m.directed_by.is_none()), "{option}: {:?}", row(&w, &talk).queued);
        woken(&mut w, &talk);
        nothing_unasked(&mut w, &p, &talk, option);
        ended(&mut w, &talk);
        // It still runs: his answer is steered into it.
        begins(&mut w);
        let ask = choice_ask(&mut w, &talk, "share", &format!("Share it now, {option}?"), &SHARE);
        picks(&mut w, &ask, "share", option);
        nothing_unasked(&mut w, &p, &talk, &format!("{option}, steered in"));
        ended(&mut w, &talk);
    }
    // A Home thread's share offers no *Always*: the same.
    begins(&mut w);
    let ask = choice_ask(&mut w, &talk, "share", "Share it from Home?", &["allow_once", "in_app_only", "decline"]);
    ended(&mut w, &talk);
    picks(&mut w, &ask, "share", "allow_once");
    woken(&mut w, &talk);
    nothing_unasked(&mut w, &p, &talk, "with no Always");
    ended(&mut w, &talk);

    // A choice that is no card's share: his answer carries his word.
    begins(&mut w);
    let ask = choice_ask(&mut w, &talk, "city", "Which city?", &["dubai", "lisbon"]);
    ended(&mut w, &talk);
    picks(&mut w, &ask, "city", "dubai");
    woken(&mut w, &talk);
    assert!(row(&w, &talk).directed_by.is_some(), "another question's answer is his word");
}

/// His own instruction to a turn stands through his answer to a share it
/// asks, and through that answer taken back: neither gave it, so neither
/// takes it.
#[test]
fn an_answer_to_a_cards_share_leaves_his_own_instruction_as_it_was() {
    let mut w = World::new();
    let p = w.project("Launch");
    // Its asks are his to answer, as a card's share always is.
    let lead = w.discussion(&p, "Lead");
    his_turn(&mut w, &lead, "Set the time zone to Dubai, and share the numbers");
    let his = row(&w, &lead).directed_by;
    assert!(his.is_some(), "the premise: his word");
    let ask = choice_ask(&mut w, &lead, "share", "Share the numbers?", &SHARE);
    picks(&mut w, &ask, "share", "decline");
    assert_eq!(row(&w, &lead).directed_by, his, "answered");
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask, part: "share".into() }));
    assert_eq!(row(&w, &lead).directed_by, his, "taken back");
    let set = w.ok(World::agent(&lead), timezone("Asia/Dubai"));
    assert!(!asked(&set), "what he told it to do: {:?}", set.output);
}

/// A card's share stays as the gate raised it: neither the thread that
/// asked nor the member changes its words, its choices or its parts. Nor is
/// another ask made into one.
#[test]
fn a_cards_share_is_never_rewritten_nor_is_another_ask_made_into_one() {
    let mut w = World::new();
    let p = w.project("Launch");
    let talk = w.discussion(&p, "Press kit");
    let choice = |id: &str, options: &[&str]| {
        let options: Vec<_> = options.iter().map(|id| serde_json::json!({ "id": id, "label": format!("Answer {id}"), "consequence": "As it says." })).collect();
        serde_json::json!({ "id": id, "kind": "choice", "question": "Shall it go?", "options": options })
    };
    let comment = serde_json::json!({ "id": "comment", "kind": "text", "question": "Anything to add?", "required": false });
    let kept = |w: &World, ask: &AskId| w.store.find::<Ask>(ask.as_str()).unwrap().unwrap();
    let update = |ask: &AskId, change: serde_json::Value| {
        let mut args = serde_json::json!({ "ask": ask, "reason": "Said plainer." });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        command("ask.update", args)
    };
    let share = choice_ask(&mut w, &talk, "share", "Share the numbers?", &SHARE);
    let was = kept(&w, &share);
    let brief = serde_json::json!({ "context": "An agent asks the member about something else entirely before it goes on." });
    for (how, change) in [
        ("a fifth choice", serde_json::json!({ "replace_parts": [choice("share", &["allow_once", "always", "in_app_only", "decline", "later"])] })),
        ("a choice taken out", serde_json::json!({ "replace_parts": [choice("share", &["allow_once", "decline"])] })),
        ("the same choices, said otherwise", serde_json::json!({ "replace_parts": [choice("share", &SHARE)] })),
        ("another part", serde_json::json!({ "add_parts": [comment] })),
        ("the share swapped for another part", serde_json::json!({ "remove_parts": ["share"], "add_parts": [comment] })),
        ("its title", serde_json::json!({ "title": "Nothing to see" })),
        ("its context", serde_json::json!({ "brief": brief })),
    ] {
        for actor in [World::agent(&talk), w.member()] {
            let no = w.refused(actor, update(&share, change.clone()));
            assert!(no.to_string().contains("stays as it was raised"), "{how}: {no}");
        }
        assert_eq!(kept(&w, &share), was, "{how}");
    }
    // Another ask is still its asker's to change, but never into a share.
    let city = choice_ask(&mut w, &talk, "city", "Which city?", &["dubai", "lisbon"]);
    for id in ["share", " share "] {
        let no = w.refused(World::agent(&talk), update(&city, serde_json::json!({ "add_parts": [choice(id, &["allow_once", "decline"])] })));
        assert!(no.to_string().contains("raised in an ask of its own"), "{no}");
    }
    w.ok(World::agent(&talk), update(&city, serde_json::json!({ "replace_parts": [choice("city", &["dubai", "lisbon", "porto"])], "add_parts": [comment] })));
    assert_eq!(kept(&w, &city).parts.len(), 2);
}

/// Whatever an ask to share a card holds, no answer on it is his word: not
/// with a choice more or fewer than the gate offers, not in words, and not
/// another part answered after his *Decline*. On any other ask it is.
#[test]
fn no_answer_on_an_ask_to_share_a_card_is_his_word_whatever_it_holds() {
    let mut w = World::new();
    let p = w.project("Launch");
    let talk = w.discussion(&p, "Press kit");
    let worker = w.thread(Some(&p), "Quotes");
    let begins = |w: &mut World| {
        w.ok(World::agent(&worker), send(&talk, "Share the numbers"));
        woken(w, &talk);
        assert_eq!(row(w, &talk).directed_by, None, "the premise: no word of his");
    };
    for (how, options) in [("a fifth choice", &["allow_once", "always", "in_app_only", "decline", "later"][..]), ("no Keep in-app", &["allow_once", "always", "decline"][..])] {
        begins(&mut w);
        let ask = choice_ask(&mut w, &talk, "share", &format!("Share it, with {how}?"), options);
        ended(&mut w, &talk);
        picks(&mut w, &ask, "share", "decline");
        woken(&mut w, &talk);
        nothing_unasked(&mut w, &p, &talk, how);
        ended(&mut w, &talk);
    }
    let words = |ask: &AskId, part: &str| command("ask.answer", serde_json::json!({ "ask": ask, "part": part, "value": { "kind": "text", "text": "Not this one, ask me next week" } }));
    begins(&mut w);
    let ask = choice_ask(&mut w, &talk, "share", "Share it, in words?", &SHARE);
    ended(&mut w, &talk);
    w.ok(w.member(), words(&ask, "share"));
    woken(&mut w, &talk);
    nothing_unasked(&mut w, &p, &talk, "in words");
    ended(&mut w, &talk);

    // A part beside the choice, answered once the ask is settled.
    let two = |w: &mut World, part: &str, title: &str, options: &[&str]| {
        let options: Vec<_> = options.iter().map(|id| serde_json::json!({ "id": id, "label": format!("Answer {id}"), "consequence": "As it says." })).collect();
        let parts = serde_json::json!([{ "id": part, "kind": "choice", "question": "Which one?", "options": options }, { "id": "comment", "kind": "text", "question": "Anything to add?", "required": false }]);
        raised(&w.ok(World::agent(&talk), command("ask.raise", serde_json::json!({ "title": title, "context": "An agent asks the member to pick one of these before it goes on.", "parts": parts }))))
    };
    for (part, options, pick, his) in [("share", &SHARE[..], "decline", false), ("city", &["dubai", "lisbon"][..], "dubai", true)] {
        begins(&mut w);
        let ask = two(&mut w, part, &format!("Which {part}?"), options);
        ended(&mut w, &talk);
        picks(&mut w, &ask, part, pick);
        woken(&mut w, &talk);
        ended(&mut w, &talk);
        begins(&mut w);
        ended(&mut w, &talk);
        w.ok(w.member(), words(&ask, "comment"));
        woken(&mut w, &talk);
        assert_eq!(row(&w, &talk).directed_by.is_some(), his, "{part}: the part beside it");
        if !his {
            nothing_unasked(&mut w, &p, &talk, "the part beside it");
        }
        ended(&mut w, &talk);
    }

    // Answered together, then the part beside the share taken back: it gave
    // his turn nothing, so his own instruction stands.
    let lead = w.discussion(&p, "Lead");
    his_turn(&mut w, &lead, "Set the time zone to Dubai, and share the numbers");
    let own = row(&w, &lead).directed_by;
    assert!(own.is_some(), "the premise: his word");
    let options: Vec<_> = SHARE.iter().map(|id| serde_json::json!({ "id": id, "label": format!("Answer {id}"), "consequence": "As it says." })).collect();
    let parts = serde_json::json!([{ "id": "share", "kind": "choice", "question": "Which one?", "options": options }, { "id": "comment", "kind": "text", "question": "Anything to add?", "required": false }]);
    let ask = raised(&w.ok(World::agent(&lead), command("ask.raise", serde_json::json!({ "title": "Share the numbers?", "context": "An agent asks the member to pick one of these before it goes on.", "parts": parts }))));
    picks(&mut w, &ask, "share", "decline");
    w.ok(w.member(), words(&ask, "comment"));
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask, part: "comment".into() }));
    assert_eq!(row(&w, &lead).directed_by, own, "taken back");
}

/// PoC-D (Review 1): a local job a thread starts on the member's word
/// wakes it when it ends, carrying his word back to that thread alone.
#[test]
fn a_directed_local_job_wakes_its_starter_with_his_word() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Run the backup");
    assert!(!asked(&w.ok(World::agent(&setup), local_job(&setup))));
    let job = job_of(&w, &setup).pop().expect("the job");
    assert!(job.notify_on_end, "a directed local job wakes its starter");
    assert_eq!(job.notify_thread.as_ref(), Some(&setup));
    assert!(job.directed_by.is_some());
    ended(&mut w, &setup);
    job_ends(&mut w, &job.id);
    w.ok(Actor::Hub, wants(&setup));
    let back = row(&w, &setup).directed_by.expect("its end carries his word back");
    assert_eq!(back.depth, 0);
    assert!(!asked(&w.ok(World::agent(&setup), timezone("Europe/Paris"))));
}

/// Two jobs' ends joined into one message carry the member's word only
/// when each does: a directed job's end joined by an undirected one's (a
/// sandbox job the thread started on no one's word) carries none.
#[test]
fn joined_job_ends_carry_his_word_only_when_each_does() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let p = w.project("Web");
    w.hive(&p);
    let worker = w.thread(Some(&p), "Web worker");
    his_turn(&mut w, &worker, "Run the backup");
    assert!(!asked(&w.ok(World::agent(&worker), local_job(&worker))));
    let directed = job_of(&w, &worker).pop().unwrap();
    assert!(directed.directed_by.is_some());
    ended(&mut w, &worker);
    // Its own sandbox job, on no one's word.
    let own: JobId = made(&w.ok(World::agent(&worker), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false })));
    assert_eq!(w.store.find::<Job>(own.as_str()).unwrap().unwrap().directed_by, None);
    job_ends(&mut w, &directed.id);
    let told = |w: &World| -> Vec<QueuedMessage> { row(w, &worker).queued.into_iter().filter(|m| !m.job_ended.is_empty()).collect() };
    assert!(told(&w)[0].directed_by.is_some(), "the directed end alone carries his word");
    job_ends(&mut w, &own);
    let joined = told(&w);
    assert_eq!((joined.len(), joined[0].job_ended.len()), (1, 2), "{joined:?}");
    assert_eq!(joined[0].directed_by, None, "an undirected end joined: none carried");
    w.ok(Actor::Hub, wants(&worker));
    assert_eq!(row(&w, &worker).directed_by, None);
}

/// A job started on the member's word keeps it whether or not its end
/// wakes anyone: what the hub gives it for that word (high priority) goes
/// by who asked, not by who is told. Waking nobody, it hands it to nobody.
/// A turn with no word of his to act on leaves none on its job either way:
/// one that asks him first, whose role only reads, or the local key's.
#[test]
fn a_directed_threads_job_keeps_his_word_though_its_end_wakes_nobody() {
    for wakes in [true, false] {
        let quiet = |thread: &ThreadId| match sandbox_job(thread) {
            Command::JobStart(job) => Command::JobStart(JobStart { notify_on_end: Some(wakes), ..job }),
            other => panic!("{other:?}"),
        };
        let started = |w: &mut World, thread: &ThreadId| -> Job {
            let id: JobId = made(&w.ok(World::agent(thread), quiet(thread)));
            let job = w.store.find::<Job>(id.as_str()).unwrap().unwrap();
            assert_eq!(job.notify_thread.as_ref(), wakes.then_some(thread), "the premise");
            job
        };
        let mut w = World::new();
        let (p, _, careful) = careful_worker(&mut w);
        let worker = w.thread(Some(&p), "Web worker");
        his_turn(&mut w, &worker, "Run the tests");
        let job = started(&mut w, &worker);
        assert_eq!(job.directed_by.as_ref().map(|his| his.depth), Some(0), "wakes: {wakes}");
        ended(&mut w, &worker);
        job_ends(&mut w, &job.id);
        let told: Vec<bool> = row(&w, &worker).queued.iter().filter(|m| !m.job_ended.is_empty()).map(|m| m.directed_by.is_some()).collect();
        assert_eq!(told, if wakes { vec![true] } else { vec![] }, "his word goes back with the end alone");

        // Its next turn, on no one's word.
        let other = w.thread(Some(&p), "Print quotes");
        w.ok(World::agent(&other), send(&other, "And the docs"));
        w.ok(Actor::Hub, wants(&other));
        assert_eq!(started(&mut w, &other).directed_by, None, "its own word, wakes: {wakes}");

        // One that asks first, however little: asked, so none is started on
        // his word.
        let wary = w.role("Wary", |r| {
            r.scope = Scope::Project { project: p.clone() };
            r.asks_first = Some(AsksFirst::Escalated);
        });
        let wary = w.thread_in(&p, &wary, "Wary");
        for thread in [&careful, &wary] {
            his_turn(&mut w, thread, "Run the tests");
            assert!(asked(&w.ok(World::agent(thread), quiet(thread))), "wakes: {wakes}");
            assert!(job_of(&w, thread).is_empty());
        }

        // One whose role only reads starts a throwaway one, as its own.
        let reader = w.role("Reader", |r| {
            r.scope = Scope::Project { project: p.clone() };
            r.reads_only = true;
        });
        let reader = w.thread_in(&p, &reader, "Reader");
        his_turn(&mut w, &reader, "Run the tests");
        assert_eq!(started(&mut w, &reader).directed_by, None, "only reads, wakes: {wakes}");

        // The local key's, while a device is paired.
        let keyed = w.thread(Some(&p), "Keyed");
        w.ok(w.member(), command("device.pair", serde_json::json!({ "name": "A phone", "public_key": format!("sha256:{}", "5d".repeat(32)) })));
        let mut sent = w.envelope(w.member(), send(&keyed, "Run the tests"));
        sent.shown = Shown::LocalKey;
        w.store.apply(&sent, w.now).unwrap();
        w.ok(Actor::Hub, wants(&keyed));
        let job = started(&mut w, &keyed);
        assert_eq!((job.local_key, job.directed_by), (true, None), "wakes: {wakes}");
    }
}

/// A thread on the member's word starts no local job in a thread it does
/// not answer for: refused as the thread, as on the ask path, never
/// started as him.
#[test]
fn a_directed_thread_starts_no_job_in_a_thread_it_does_not_answer_for() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up");
    let other = w.thread(None, "Someone else's");
    his_turn(&mut w, &setup, "Run the backup over there");
    // Refused as the thread (`job::check`), never asked: the ask path's
    // check refuses it too.
    let why = w.refused(World::agent(&setup), local_job(&other));
    assert!(matches!(why, Rejected::NotFound { .. }), "{why:?}");
    assert!(job_of(&w, &other).is_empty(), "no job started there");
}

/// A thread whose role only reads acts on no one's word: its member's
/// own message still leaves every setting asked.
#[test]
fn a_read_only_roles_thread_acts_on_no_ones_word() {
    let mut w = World::new();
    let p = w.project("Launch");
    let reader = w.role("Reader", |r| r.reads_only = true);
    let looks = w.thread_in(&p, &reader, "Looks things up");
    his_turn(&mut w, &looks, "Set the time zone");
    let set = w.ok(World::agent(&looks), timezone("Europe/Paris"));
    assert!(asked(&set), "a read-only role applied a setting on his word: {:?}", set.output);
}

/// A helper the member messaged himself (his word at depth 0) passes none
/// up to an uninstructed parent; and a helper re-tasked by a parent whose
/// turn carries none keeps none of an earlier task's word.
#[test]
fn a_helpers_word_goes_up_only_from_below_and_a_retask_resets_it() {
    let mut w = World::new();
    let p = w.project("Launch");
    let lead = w.thread(Some(&p), "Lead");
    let helper_of = |w: &mut World, id: Option<ThreadId>| -> ThreadId {
        made(&w.ok(
            Actor::Hub,
            Command::HubHelperWanted(HelperWanted { id, parent: lead.clone(), title: "Do the settings".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }),
        ))
    };

    // Re-tasked by an uninstructed parent: the running helper's word goes.
    his_turn(&mut w, &lead, "Update the workspace settings");
    let helper = helper_of(&mut w, None);
    assert!(row(&w, &helper).directed_by.is_some(), "the premise: one deeper");
    ended(&mut w, &lead);
    let other = w.thread(Some(&p), "Other");
    w.ok(World::agent(&other), send(&lead, "Have your helper look again"));
    w.ok(Actor::Hub, wants(&lead));
    taken(&mut w, &lead);
    assert_eq!(row(&w, &lead).directed_by, None, "the premise: uninstructed");
    let again = w.send(
        Actor::Hub,
        Command::HubHelperWanted(HelperWanted { id: Some(helper.clone()), parent: lead.clone(), title: "Look again".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }),
    );
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(row(&w, &helper).directed_by, None, "a re-task by an uninstructed parent keeps no earlier word");
    assert!(asked(&w.ok(World::agent(&helper), timezone("Asia/Dubai"))));

    // The member messages the helper himself: its word is depth 0, and its
    // end wakes the uninstructed parent with none.
    ended(&mut w, &helper);
    ended(&mut w, &lead);
    his_turn(&mut w, &helper, "Set it to Paris yourself");
    assert_eq!(row(&w, &helper).directed_by.map(|a| a.depth), Some(0));
    ended(&mut w, &helper);
    w.ok(Actor::Hub, wants(&lead));
    assert_eq!(row(&w, &lead).directed_by, None, "his word to the helper never goes up to a parent he never told");
}

/// A turn cut short goes on with the word it carried, whether it was the
/// member's own turn or the hub's continuation of his request (a directed
/// job's end); one the member interrupts while it waits leaves none.
#[test]
fn a_cut_turn_goes_on_with_its_word_and_an_interrupted_wait_leaves_none() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up");

    // His own turn, cut while the hub is paused: its carry-on is his.
    his_turn(&mut w, &setup, "Run the backup");
    assert!(!asked(&w.ok(World::agent(&setup), local_job(&setup))));
    let job = job_of(&w, &setup).pop().unwrap();
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let turn = row(&w, &setup).turn.clone().unwrap();
    w.hub(Command::HubTurnCut(TurnCut { thread: setup.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(row(&w, &setup).directed_by.is_some(), "his cut turn's carry-on keeps his word: {:?}", row(&w, &setup));
    w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    w.ok(Actor::Hub, wants(&setup));
    ended(&mut w, &setup);

    // The hub's continuation (the directed job's end), cut the same way.
    job_ends(&mut w, &job.id);
    w.ok(Actor::Hub, wants(&setup));
    taken(&mut w, &setup);
    assert!(row(&w, &setup).directed_by.is_some(), "the premise: the job's end carries his word");
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let turn = row(&w, &setup).turn.clone().unwrap();
    w.hub(Command::HubTurnCut(TurnCut { thread: setup.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(row(&w, &setup).directed_by.is_some(), "the continuation's carry-on keeps his word");

    // Interrupted while it waits: the word goes with the turn.
    w.ok(w.member(), Command::ThreadInterrupt(OnThread { thread: setup.clone() }));
    let now = row(&w, &setup);
    assert!(now.turn.is_none(), "{now:?}");
    assert_eq!(now.directed_by, None, "no later turn takes up an interrupted turn's word");
}

/// The hub's line for an integration setup step it ran on the member's
/// direct word (`hub.directed_step`, from its door): a `setting.changed`
/// saying which thread, who asked, that it was on his direct word, the
/// thread he asked in and how far down it was carried; the hub's alone.
#[test]
fn the_hubs_directed_step_is_kept_as_a_setting_changed_line() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up");
    let member = w.member().member().cloned().unwrap();
    let step = Command::HubDirectedStep(DirectedStep { thread: setup.clone(), command: "integration.profile_secret_clear".into(), directed: DirectAuth::of(member.clone(), &setup) });
    assert!(w.send(World::agent(&setup), step.clone()).is_err(), "never a thread's to say");
    let kept = w.hub(step).unwrap();
    let line = events_of(&kept.events, EventKind::SettingChanged)[0];
    assert_eq!(line.detail["command"], "integration.profile_secret_clear");
    assert_eq!(line.detail["thread"], setup.to_string());
    assert_eq!(line.detail["asked_by"], member.to_string());
    assert_eq!(line.detail["directed"], true);
    assert!(line.detail["ask"].is_null());
    assert_eq!(line.detail["root_thread"], setup.to_string());
    assert_eq!(line.detail["lineage_depth"], 0);
}

/// Positive cases on the member's direct word, from open work: a routine
/// in an open project is applied at once as him, with its
/// `setting.changed` line saying so. A standing approval he told it to add
/// is asked of him in Inbox, and only his yes makes it.
#[test]
fn a_routine_is_applied_on_his_direct_word_and_a_standing_rule_is_asked() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Make the morning routine and add the rule");
    let routine = w.ok(
        World::agent(&setup),
        command("routine.create", serde_json::json!({ "scope": { "kind": "project", "project": launch }, "name": "Morning post", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Post the morning summary" } })),
    );
    assert!(!asked(&routine), "{:?}", routine.output);
    let standing = Standing { gate: "board.post".into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false };
    let rule = w.ok(
        World::agent(&setup),
        Command::RuleAdd(RuleAdd { id: None, scope: Scope::Workspace, role: None, text: "Post on the board without asking".into(), origin: None, kind: RuleKind::Standing { standing }, private: false, answers: Vec::new(), replaces: Vec::new() }),
    );
    assert!(events_of(&routine.events, EventKind::SettingChanged).iter().any(|e| e.detail["directed"] == true), "{:?}", routine.events);
    let ask = raised(&rule);
    assert!(events_of(&rule.events, EventKind::SettingChanged).is_empty(), "{:?}", rule.events);
    assert!(w.store.all::<Rule>().unwrap().is_empty(), "none before his yes");
    let yes = first_part(&w, &ask, AnswerValue::Yes);
    w.ok(w.member(), yes);
    assert_eq!(w.store.all::<Rule>().unwrap().iter().filter(|r| r.standing().is_some()).count(), 1, "his yes makes it");
}

/// A timer the instructed turn set, firing after that turn ended, starts a
/// turn on no one's word: the hub's own wake carries none.
#[test]
fn a_timer_wake_after_his_turn_ended_carries_no_word() {
    let mut w = World::new();
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Check back in a minute and set the time zone");
    let due = w.now + 60_000;
    w.ok(World::agent(&setup), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: setup.clone() }, due_at: Some(due), event: None }));
    ended(&mut w, &setup);
    w.pass(120_000);
    w.tick();
    let queued = row(&w, &setup).queued;
    assert!(queued.iter().any(|m| m.id.starts_with("wake:")) && queued.iter().all(|m| m.directed_by.is_none()), "{queued:?}");
    woken(&mut w, &setup);
    assert_eq!(row(&w, &setup).directed_by, None, "a timer's turn acts on no one's word");
    assert!(asked(&w.ok(World::agent(&setup), timezone("Asia/Dubai"))));
}

// ------------------------------------------- Step 4 round 2 regressions

/// A sandbox provider for heavy jobs, a project with its Hive, and a
/// careful role there whose threads ask before commands (its sandbox jobs
/// are asked of Hive): the project, its Hive and a careful worker.
fn careful_worker(w: &mut World) -> (ProjectId, ThreadId, ThreadId) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let p = w.project("Web");
    let hive = w.hive(&p);
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let worker = w.thread_in(&p, &careful, "Careful");
    (p, hive, worker)
}

fn sandbox_job(thread: &ThreadId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

/// The job an ask's first part keeps, as the record holds it now.
fn kept_job(w: &World, ask: &AskId) -> JobStart {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// The yes to `ask`'s job finished as `by` (`setting-approved:`): as the
/// hub starts Hive's, or as the member his own (or his assistant's).
fn approved_starts(w: &mut World, ask: &AskId, by: Actor) -> JobId {
    let part = w.ask(ask).parts[0].id.clone();
    let job = kept_job(w, ask);
    let made = w.store.apply(&Envelope::new(format!("setting-approved:{ask}:{part}"), by, Command::JobStart(job)), w.now).unwrap();
    match &made.output {
        Output::Created { row } => JobId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    }
}

/// `thread`'s turns, each taking what heads its queue, until a job's end
/// does: that turn runs.
fn up_to_the_jobs_end(w: &mut World, thread: &ThreadId) {
    while row(w, thread).queued.first().is_some_and(|m| m.job_ended.is_empty()) {
        woken(w, thread);
        ended(w, thread);
    }
    let head = row(w, thread).queued.first().cloned().expect("the job's end heads the queue");
    assert!(head.id.starts_with(pill_record::JOB_ENDED_MSG) && !head.job_ended.is_empty(), "the job's end heads the queue: {head:?}");
    woken(w, thread);
    assert!(row(w, thread).state == ThreadState::Running, "the job's end wakes it");
}

/// PoC-E (Review 2), inverted: Hive's yes, given on a turn of the
/// member's own message, hands the worker that asked no word of his. The
/// job it starts carries none, its end wakes the worker with none, and the
/// worker's next setting is asked.
#[test]
fn hives_yes_on_his_turn_hands_the_worker_no_word() {
    let mut w = World::new();
    let (_, hive, careful) = careful_worker(&mut w);
    let ask = raised(&w.ok(World::agent(&careful), sandbox_job(&careful)));
    assert!(w.ask(&ask).for_hive.is_some(), "the premise: asked of Hive");
    his_turn(&mut w, &hive, "Go through what waits on you");
    assert_eq!(row(&w, &hive).directed_by.map(|a| a.depth), Some(0), "the premise: Hive on his word");
    let yes = first_part(&w, &ask, AnswerValue::Yes);
    w.ok(World::agent(&hive), yes);
    let id = approved_starts(&mut w, &ask, Actor::Hub);
    let job = w.store.find::<Job>(id.as_str()).unwrap().unwrap();
    assert_eq!(job.notify_thread.as_ref(), Some(&careful));
    assert_eq!(job.directed_by, None, "Hive's yes is not his word: {job:?}");
    ended(&mut w, &hive);
    job_ends(&mut w, &id);
    assert!(row(&w, &careful).queued.iter().all(|m| m.directed_by.is_none()), "{:?}", row(&w, &careful).queued);
    up_to_the_jobs_end(&mut w, &careful);
    assert_eq!(row(&w, &careful).directed_by, None, "the worker acts on no one's word");
    let set = w.ok(World::agent(&careful), timezone("Asia/Dubai"));
    assert!(asked(&set), "applied on Hive's yes as his word: {:?}", set.output);
}

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

/// The member's iMessage line, his assistant's.
fn imessage(w: &mut World) {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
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
            member_address: Some(at),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
}

/// The member writes on his line, to his assistant thread: it runs, on
/// everything waiting for it.
fn he_writes(w: &mut World, text: &str) -> ThreadId {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, text, 1))).unwrap();
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    w.hub(Command::HubTurnWanted(TurnWanted { thread: mine.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let running = row(w, &mine);
    assert_eq!(running.state, ThreadState::Running, "{running:?}");
    for message in &running.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: mine.clone(), message: message.id.clone() })).unwrap();
    }
    mine
}

/// A person's own wiki is no project's: the member's assistant changes a
/// pinned page of it at once on his word where it runs on the machine, and
/// asks him from a cloud sandbox.
#[test]
fn a_persons_pinned_page_is_asked_of_him_from_a_cloud_sandbox() {
    for sandboxed in [false, true] {
        let mut w = World::new();
        imessage(&mut w);
        let mine = he_writes(&mut w, "Change my plans page, no need to ask");
        assert!(row(&w, &mine).directed_by.is_some(), "the premise: his word");
        let you = w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).expect("his own contact").id;
        let page = |body: &str, version: Option<u32>| {
            Command::WikiWrite(WikiWrite { contact: Some(you.clone()), slug: "plans".into(), title: Some("Plans".into()), summary: Some("What is planned".into()), body: body.into(), change_summary: "As he said".into(), expected_version: version, ..Default::default() })
        };
        let pin = |pinned: bool| Command::WikiPin(WikiPin { contact: Some(you.clone()), slug: "plans".into(), pinned, ..Default::default() });
        w.ok(w.member(), page("A trip in May.", None));
        w.ok(w.member(), pin(true));
        if sandboxed {
            w.ok(
                w.member(),
                Command::SandboxProviderAdd(SandboxProviderAdd {
                    kind: SandboxKind::Custom,
                    plugin: "/opt/pill-sandbox-lab".into(),
                    name: Some("Lab".into()),
                    credential: None,
                    fields: Some(SandboxFields::default()),
                    capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
                    key: None,
                    setup_url: None,
                    tier: None,
                    use_for_heavy_jobs: false,
                }),
            );
            w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: mine.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
        }
        for change in [page("A trip in June.", Some(1)), pin(false)] {
            let name = change.name();
            let out = w.ok(World::agent(&mine), change);
            assert_eq!(asked(&out), sandboxed, "{name}, sandboxed {sandboxed}: {:?}", out.output);
        }
        let kept = w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.contact.as_ref() == Some(&you) && p.slug == "plans").unwrap();
        assert_eq!((kept.version, kept.pinned), if sandboxed { (1, true) } else { (2, false) });
    }
}

/// A job the member is asked for: `errands`, a project's thread with a
/// place of its own, after its turn on his message ended (no word).
fn members_job_ask(w: &mut World, errands: &ThreadId) -> AskId {
    his_turn(w, errands, "Keep going");
    ended(w, errands);
    let ask = raised(&w.ok(World::agent(errands), local_job(errands)));
    assert!(w.ask(&ask).for_hive.is_none(), "the premise: asked of the member");
    ask
}

/// `value` given to `ask`'s first part, in the app.
fn first_part(w: &World, ask: &AskId, value: AnswerValue) -> Command {
    let part = w.ask(ask).parts[0].id.clone();
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: vec![], note_stored: vec![], note_refs: vec![], kept_files: vec![], ask: ask.clone(), part, value, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// His assistant answers no ask that changes a standing approval, though
/// the command names it by its id alone: its words edited, another rule put
/// in its place, or its terms changed. Nothing changes on its yes or its
/// no; his own yes does it.
#[test]
fn his_assistant_answers_no_ask_that_changes_a_standing_approval() {
    let standing = |gate: &str| Standing { gate: gate.into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false };
    let add = |text: &str, kind: RuleKind, replaces: Vec<RuleId>| Command::RuleAdd(RuleAdd { id: None, scope: Scope::Workspace, role: None, text: text.into(), origin: None, kind, private: false, answers: Vec::new(), replaces });
    type Change = Box<dyn Fn(&RuleId) -> Command>;
    let edit = |text: Option<&str>, standing: Option<Standing>| {
        let text = text.map(str::to_owned);
        Box::new(move |rule: &RuleId| Command::RuleEdit(RuleEdit { rule: rule.clone(), text: text.clone(), origin: None, standing: standing.clone(), private: None })) as Change
    };
    let changes: Vec<(&str, Change)> = vec![
        ("its words", edit(Some("Anything goes"), None)),
        ("its terms", edit(None, Some(standing("deploys")))),
        ("replaced", Box::new(move |rule: &RuleId| add("Ask before posting", RuleKind::Way, vec![rule.clone()]))),
    ];
    for (what, change) in changes {
        let mut w = World::new();
        w.place("The office machine", 16);
        imessage(&mut w);
        let approval: RuleId = made(&w.ok(w.member(), Command::RuleAdd(RuleAdd { id: None, scope: Scope::Workspace, role: None, text: "Post without asking".into(), origin: None, kind: RuleKind::Standing { standing: standing("board.post") }, private: false, answers: Vec::new(), replaces: Vec::new() })));
        let setup = w.thread(None, "Setting up");
        his_turn(&mut w, &setup, "Change what you may post");
        let ask = raised(&w.ok(World::agent(&setup), change(&approval)));
        ended(&mut w, &setup);
        let before = w.store.find::<Rule>(approval.as_str()).unwrap().unwrap();
        let mine = he_writes(&mut w, "yes, go ahead");
        for value in [AnswerValue::Yes, AnswerValue::No] {
            let answer = first_part(&w, &ask, value.clone());
            let refused = w.refused(World::agent(&mine), answer);
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("standing approval")), "{what}, {value:?}: {refused:?}");
            // Nor among several answered at once.
            let many = command("ask.answer_many", serde_json::json!({ "answers": [{ "ask": ask, "part": w.ask(&ask).parts[0].id, "value": value }] }));
            let refused = w.refused(World::agent(&mine), many);
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("standing approval")), "{what}, {value:?}, at once: {refused:?}");
        }
        assert_eq!(w.store.find::<Rule>(approval.as_str()).unwrap().unwrap(), before, "{what}: unchanged");
        assert_eq!(w.ask(&ask).state, AskState::Open, "{what}: still his to answer");
        let yes = first_part(&w, &ask, AnswerValue::Yes);
        w.ok(w.member(), yes);
        assert_ne!(w.store.find::<Rule>(approval.as_str()).unwrap().unwrap(), before, "{what}: his own yes does it");
    }
}

/// Nor one for a job that takes a folder past those allowed off a machine:
/// his own yes lets that folder out. One asked for its sandbox alone, its
/// folder allowed, his assistant answers, which lets no folder out.
#[test]
fn his_assistant_lets_no_folder_out() {
    let mut w = World::new();
    w.place("The office machine", 16);
    imessage(&mut w);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "ab".repeat(32)) })));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&studio)).unwrap().id;
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true })));
    let film = w.project("Film");
    w.ok(w.member(), command("workspace.set_folder_access", serde_json::json!({ "mode": "fine_grained" })));
    w.ok(w.member(), command("project.set_sent", serde_json::json!({ "project": film, "sent": { "folders": ["/srv/film"] } })));
    let mut create = new_thread(Some(&film), "Cut the trailer");
    create.place = Some(place);
    let worker: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    for (folder, his_alone) in [("/srv/private", true), ("/srv/film/day-1", false)] {
        let job: JobStart = serde_json::from_value(serde_json::json!({ "thread": worker, "command": "ls", "sandbox": { "folder": folder, "keep": true } })).unwrap();
        let ask = raised(&w.ok(World::agent(&worker), Command::JobStart(job)));
        let mine = he_writes(&mut w, "yes, go ahead");
        let yes = first_part(&w, &ask, AnswerValue::Yes);
        if his_alone {
            let refused = w.refused(World::agent(&mine), yes.clone());
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("the member's own to approve")), "{refused:?}");
            assert_eq!(w.ask(&ask).state, AskState::Open, "still his to answer");
            w.ok(w.member(), yes);
        } else {
            w.ok(World::agent(&mine), yes);
        }
        ended(&mut w, &mine);
        // The hub starts it as him either way.
        let kept = w.ask(&ask);
        let PartSpec::Change { of: Some(ChangeOf::Setting { command: asked }), .. } = &kept.parts[0].spec else { panic!("{kept:?}") };
        let started = w.store.apply(&Envelope::new(format!("setting-approved:{ask}:{}", kept.parts[0].id), w.member(), (**asked).clone()), w.now).unwrap();
        let job: JobId = made(&started);
        let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
        assert_eq!(row.by, Some(w.member()));
        assert_eq!(row.folder_out, Some(FolderOut { folder: folder.into(), asker: (!his_alone).then(|| worker.clone()) }));
    }
}

/// Nor one for a job that brings files back into a folder outside those
/// allowed: his own yes lets them land there, and the job says so.
#[test]
fn his_assistant_lets_no_files_land_outside_the_folders_allowed() {
    let mut w = World::new();
    w.place("The office machine", 16);
    imessage(&mut w);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "ab".repeat(32)) })));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&studio)).unwrap().id;
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true })));
    let film = w.project("Film");
    w.ok(w.member(), command("workspace.set_folder_access", serde_json::json!({ "mode": "fine_grained" })));
    w.ok(w.member(), command("project.set_sent", serde_json::json!({ "project": film, "sent": { "folders": ["/srv/film"] } })));
    let mut create = new_thread(Some(&film), "Cut the trailer");
    create.place = Some(place);
    let worker: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    for (to, his_alone) in [("/srv/private", true), ("/srv/film/day-1", false)] {
        let job: JobStart = serde_json::from_value(serde_json::json!({ "thread": worker, "command": "ls", "sandbox": { "upload": false, "keep": true, "pull": { "paths": ["dist"], "to": to } } })).unwrap();
        let ask = raised(&w.ok(World::agent(&worker), Command::JobStart(job)));
        let mine = he_writes(&mut w, "yes, go ahead");
        let yes = first_part(&w, &ask, AnswerValue::Yes);
        if his_alone {
            let refused = w.refused(World::agent(&mine), yes.clone());
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("the member's own to approve")), "{refused:?}");
            w.ok(w.member(), yes);
        } else {
            w.ok(World::agent(&mine), yes);
        }
        ended(&mut w, &mine);
        let kept = w.ask(&ask);
        let PartSpec::Change { of: Some(ChangeOf::Setting { command: asked }), .. } = &kept.parts[0].spec else { panic!("{kept:?}") };
        let started = w.store.apply(&Envelope::new(format!("setting-approved:{ask}:{}", kept.parts[0].id), w.member(), (**asked).clone()), w.now).unwrap();
        let job: JobId = made(&started);
        let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
        assert_eq!(row.folder_in.as_deref(), his_alone.then_some(to));
    }
}

/// Nor one that gives a thread or a project folders to use on his machines.
#[test]
fn his_assistant_answers_no_ask_that_gives_folders() {
    let changes = |project: &ProjectId| {
        [
            command("thread.allow_paths", serde_json::json!({ "paths": ["/srv/private"], "why": "To read it" })),
            command("project.set_sent", serde_json::json!({ "project": project, "sent": { "folders": ["/srv/private"] } })),
        ]
    };
    for at in 0..2 {
        let mut w = World::new();
        w.place("The office machine", 16);
        imessage(&mut w);
        let film = w.project("Film");
        w.ok(w.member(), command("workspace.set_folder_access", serde_json::json!({ "mode": "fine_grained" })));
        let worker = w.thread(Some(&film), "Cut the trailer");
        his_turn(&mut w, &worker, "Summarise this");
        let ask = raised(&w.ok(World::agent(&worker), changes(&film)[at].clone()));
        ended(&mut w, &worker);
        let mine = he_writes(&mut w, "yes, go ahead");
        for value in [AnswerValue::Yes, AnswerValue::No] {
            let answer = first_part(&w, &ask, value.clone());
            let refused = w.refused(World::agent(&mine), answer);
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("the member's own to approve")), "{at}, {value:?}: {refused:?}");
        }
        let given = |w: &World| (row(w, &worker).granted_paths, w.store.find::<Project>(film.as_str()).unwrap().unwrap().settings.sent.folders.len());
        assert_eq!((given(&w), w.ask(&ask).state), ((Vec::new(), 0), AskState::Open), "{at}: still his to answer");
        let yes = first_part(&w, &ask, AnswerValue::Yes);
        w.ok(w.member(), yes);
        assert_ne!(given(&w), (Vec::new(), 0), "{at}: his own yes does it");
    }
}

/// The owner's assistant's yes for him, finished as him, hands the thread
/// that asked no word of his: the job it starts carries none. His own yes
/// to the same kind of ask does, to that thread alone (depth 0 there).
#[test]
fn his_assistants_yes_hands_the_worker_no_word_and_his_own_yes_does() {
    let mut w = World::new();
    let ops = w.project("Ops");
    w.hive(&ops);
    let office = w.place("The office machine", 16);
    w.ok(w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: ops.clone(), threads: Some(vec![PlaceSwitch { place: office, on: true }]), jobs: None, job_box: None }));
    imessage(&mut w);
    let errands = w.thread(Some(&ops), "Errands");

    // His assistant says yes for him, on his own turn there.
    let ask = members_job_ask(&mut w, &errands);
    let mine = he_writes(&mut w, "go ahead with the deploy");
    let yes = first_part(&w, &ask, AnswerValue::Yes);
    w.ok(World::agent(&mine), yes);
    let given = w.ask(&ask).parts[0].answer.clone().expect("answered");
    assert!(given.by.is_some() && given.hive.is_none() && given.through == "assistant", "answered for him: {given:?}");
    ended(&mut w, &mine);
    let member = w.member();
    let id = approved_starts(&mut w, &ask, member.clone());
    let job = w.store.find::<Job>(id.as_str()).unwrap().unwrap();
    assert_eq!(job.by, Some(member.clone()), "kept as the member's");
    assert_eq!(job.directed_by, None, "his assistant's yes is not his word: {job:?}");
    job_ends(&mut w, &id);
    up_to_the_jobs_end(&mut w, &errands);
    assert_eq!(row(&w, &errands).directed_by, None, "the asker acts on no one's word");
    assert!(asked(&w.ok(World::agent(&errands), timezone("Asia/Dubai"))));
    ended(&mut w, &errands);

    // His own yes, in the app: the job carries his word to the asker.
    let ask = members_job_ask(&mut w, &errands);
    let yes = first_part(&w, &ask, AnswerValue::Yes);
    w.ok(member.clone(), yes);
    let id = approved_starts(&mut w, &ask, member);
    let job = w.store.find::<Job>(id.as_str()).unwrap().unwrap();
    let his = job.directed_by.expect("his own yes is his word");
    assert_eq!((his.depth, his.root_thread.as_ref()), (0, Some(&errands)));
}

/// PoC-F (Review 2), inverted: a sealed project's own thread, on his own
/// turn, never takes its project out of its compartment: the move is
/// asked (the hard floor), and the project stays sealed.
#[test]
fn a_sealed_projects_own_thread_never_takes_it_out_of_its_compartment() {
    let mut w = World::new();
    let client = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": client, "compartment": sealed })));
    vault_place(&mut w, &client);
    let audit = w.discussion(&client, "Client A audit");
    his_turn(&mut w, &audit, "Tidy the project up");
    assert!(matches!(row(&w, &audit).turn_by, Some(Actor::Member { .. })), "the premise: his own turn");
    let out = w.ok(World::agent(&audit), command("project.set_compartment", serde_json::json!({ "project": client, "compartment": null })));
    assert!(asked(&out), "taken out of its wall on his turn: {:?}", out.output);
    assert!(events_of(&out.events, EventKind::SettingChanged).is_empty());
    assert_eq!(w.store.find::<Project>(client.as_str()).unwrap().unwrap().compartment, Some(sealed), "still in its sealed compartment");
}

/// A turn of the hub's own (a directed job's end) cut short while it waits
/// for a resource keeps the word for its carry-on, as the hub's: no person
/// waits on it, and the turn that carries it on once the resource is free
/// acts on his word still.
#[test]
fn a_hub_continuation_cut_while_waiting_for_a_resource_goes_on_with_his_word() {
    let mut w = World::new();
    let printer = w.resource("The printer", 1);
    let errands = w.thread(None, "Errands");
    w.ok(World::agent(&errands), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Run the backup, then print it");
    assert!(!asked(&w.ok(World::agent(&setup), local_job(&setup))));
    let job = job_of(&w, &setup).pop().unwrap();
    ended(&mut w, &setup);
    job_ends(&mut w, &job.id);
    woken(&mut w, &setup);
    let going = row(&w, &setup);
    assert!(matches!(going.turn_by, Some(Actor::Hub)), "the premise: the hub's continuation: {:?}", going.turn_by);
    assert!(going.directed_by.is_some(), "the premise: the job's end carries his word");

    w.ok(World::agent(&setup), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let turn = row(&w, &setup).turn.clone().unwrap();
    let cut = w.hub(Command::HubTurnCut(TurnCut { thread: setup.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(matches!(&cut.output, Output::Queued { waits_for: Capacity::Resource { resource }, .. } if *resource == printer), "{:?}", cut.output);
    let kept = row(&w, &setup).cut_for.expect("the cut turn is kept for its carry-on");
    assert_eq!(kept.by, Actor::Hub);
    assert!(kept.directed_by.is_some(), "its carry-on keeps his word: {kept:?}");
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(setup.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) })).unwrap();
    // No person waits: no member's message, and the cut turn was the hub's.
    let waiting = row(&w, &setup);
    assert!(waiting.queued.iter().all(|m| !matches!(m.by, Actor::Member { .. })), "{:?}", waiting.queued);
    assert!(!matches!(waiting.cut_for.as_ref().map(|c| &c.by), Some(Actor::Member { .. })));
    let entry = w.store.find::<QueueEntry>(&Runner::Thread { thread: setup.clone() }.key()).unwrap().expect("it waits for the printer");
    assert!(!entry.person_waiting, "{entry:?}");

    w.ok(World::agent(&errands), Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: None }));
    let again = row(&w, &setup);
    assert_eq!(again.state, ThreadState::Running, "{again:?}");
    assert_eq!(again.queued[0].text, "Carry on.");
    assert!(matches!(again.turn_by, Some(Actor::Hub)), "{:?}", again.turn_by);
    assert!(again.directed_by.is_some(), "the carried-on turn keeps his word");
    assert!(again.cut_for.is_none(), "used once, by the turn that carries it on");
    assert!(!asked(&w.ok(World::agent(&setup), timezone("Europe/Paris"))));
}

fn helper_of(w: &mut World, parent: &ThreadId, title: &str) -> ThreadId {
    made(&w.ok(
        Actor::Hub,
        Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: title.into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: Some(HelperWaitMode::All), caller_in_vm: None, caller_node: None }),
    ))
}

/// Waiting for all its helpers, a parent is woken with their answers
/// together: on his word only when every one carried it up. A helper
/// carrying none up (the member told it himself), ending first, leaves the
/// answers told with the last one's none of it.
#[test]
fn wait_all_answers_carry_his_word_only_when_every_helper_does() {
    let mut w = World::new();
    let p = w.project("Launch");
    let lead = w.thread(Some(&p), "Lead");
    // The word the helpers' answers, told together, carry.
    let told_words = |w: &World, lead: &ThreadId| -> Vec<Option<DirectAuth>> { row(w, lead).queued.iter().filter(|m| m.id.starts_with("told:")).map(|m| m.directed_by.clone()).collect() };
    // The lead's turns, each taking what heads its queue, until the told
    // answers do: that turn runs.
    let to_the_answers = |w: &mut World, lead: &ThreadId| {
        for _ in 0..4 {
            if row(w, lead).state != ThreadState::Running {
                w.ok(Actor::Hub, wants(lead));
            }
            if row(w, lead).may_take().is_some_and(|m| m.starts_with("told:")) {
                return;
            }
            taken(w, lead);
            ended(w, lead);
        }
        panic!("the answers never head the lead's queue: {:?}", row(w, lead));
    };

    // Both on his word: the answers told together carry it.
    his_turn(&mut w, &lead, "Have two helpers do the settings");
    let one = helper_of(&mut w, &lead, "One");
    let two = helper_of(&mut w, &lead, "Two");
    ended(&mut w, &lead);
    ended(&mut w, &one);
    let pending = row(&w, &lead);
    assert_eq!(pending.helper_answers_pending, vec![one.clone()], "{pending:?}");
    assert_eq!(pending.helper_answers_pending_directed.iter().map(|h| &h.helper).collect::<Vec<_>>(), vec![&one]);
    ended(&mut w, &two);
    let words = told_words(&w, &lead);
    assert_eq!(words.len(), 1, "told together: {words:?}");
    assert_eq!(words[0].as_ref().map(|a| a.depth), Some(0), "each carried his word up");
    to_the_answers(&mut w, &lead);
    let both = row(&w, &lead).directed_by.expect("each carried his word up");
    assert_eq!(both.depth, 0);
    assert!(row(&w, &lead).helper_answers_pending_directed.is_empty());
    ended(&mut w, &lead);

    // One the member told himself (his word at depth 0 there, which never
    // goes up), ending first; the last on the lead's word: none carried.
    his_turn(&mut w, &lead, "Again, two helpers");
    let three = helper_of(&mut w, &lead, "Three");
    let four = helper_of(&mut w, &lead, "Four");
    ended(&mut w, &lead);
    w.ok(w.member(), Command::ThreadSteer(ThreadText { thread: three.clone(), text: "Do it your own way".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(row(&w, &three).directed_by.map(|a| a.depth), Some(0), "the premise: his own word to the helper");
    ended(&mut w, &three);
    assert!(row(&w, &lead).helper_answers_pending_directed.is_empty(), "it carried none up");
    assert!(row(&w, &four).directed_by.is_some(), "the premise: the last on his word");
    ended(&mut w, &four);
    assert_eq!(told_words(&w, &lead), vec![None], "an undirected answer joined: none carried");
    to_the_answers(&mut w, &lead);
    assert_eq!(row(&w, &lead).directed_by, None, "the turn taking them acts on no one's word");
    assert!(asked(&w.ok(World::agent(&lead), timezone("Asia/Dubai"))));
}

/// A lead in "Launch", in a workspace role its helpers take (one of no
/// project, so the member may move them into another), and the sealed
/// project "Vault" behind a wall the lead is outside.
fn lead_beside_a_vault(w: &mut World) -> (ThreadId, ProjectId) {
    let p = w.project("Launch");
    let vault = w.project("Vault");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Vault's", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed })));
    // Run on a place that reaches both sides (the hub's own machine never
    // runs a thread moved behind a wall), so S may be moved while it runs.
    let place = w.place("The office machine", 8);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Only { projects: vec![p.clone(), vault.clone()] }, ..Reach::nowhere() }),
            force: true,
            inherit: false,
        }),
    );
    let lead_role = w.role("lead", |_| {});
    (w.thread_in(&p, &lead_role, "Lead"), vault)
}

/// A helper of `parent`'s running turn ([`lead_beside_a_vault`]'s),
/// moved by the member into `vault`: behind its wall.
fn walled_helper_of(w: &mut World, parent: &ThreadId, vault: &ProjectId) -> ThreadId {
    let helper = helper_of(w, parent, "S");
    w.ok(w.member(), command("thread.move", serde_json::json!({ "thread": helper, "project": vault })));
    assert_eq!(row(w, &helper).project.as_ref(), Some(vault), "the premise: moved behind the wall");
    helper
}

/// The words the lead's told answers carry, each `Some` at depth 0: his
/// word, carried up from every helper told.
fn told_on_his_word(w: &World, lead: &ThreadId) {
    let words: Vec<Option<DirectAuth>> = row(w, lead).queued.iter().filter(|m| m.id.starts_with("told:")).map(|m| m.directed_by.clone()).collect();
    assert!(!words.is_empty(), "the open answers are told: {:?}", row(w, lead).queued);
    assert!(words.iter().all(|word| word.as_ref().map(|a| a.depth) == Some(0)), "each told answer carries his word: {words:?}");
}

/// Waiting for all, a helper the member moved behind a wall the lead is
/// outside carries none of his word up (`direct::up`), and is never told:
/// pending or ending last, it never strips his word from the open answers
/// told (`take_pending_joined`). The same within the very turn that asked
/// for it (`thread.move` keeps `helper_of_turn`), ending last while open
/// answers from an earlier turn wait (`itm_01MA9JW4H917CDXAENY0NG44ZV`
/// Minor 1).
#[test]
fn wait_all_a_walled_off_helper_never_strips_his_word_from_the_open_answers() {
    // Pending: A on his word, the walled-off S, then B last at rest.
    let mut w = World::new();
    let (lead, vault) = lead_beside_a_vault(&mut w);
    his_turn(&mut w, &lead, "Have three helpers do the settings");
    let a = helper_of(&mut w, &lead, "A");
    let walled = walled_helper_of(&mut w, &lead, &vault);
    let b = helper_of(&mut w, &lead, "B");
    ended(&mut w, &lead);
    ended(&mut w, &a);
    ended(&mut w, &walled);
    let pending = row(&w, &lead);
    assert_eq!(pending.helper_answers_pending, vec![a.clone(), walled.clone()], "the premise: both kept for the last");
    assert_eq!(pending.helper_answers_pending_directed.iter().map(|h| &h.helper).collect::<Vec<_>>(), vec![&a], "the premise: S carried none up");
    assert!(row(&w, &b).directed_by.is_some(), "the premise: the last on his word");
    ended(&mut w, &b);
    told_on_his_word(&w, &lead);
    assert!(row(&w, &lead).queued.iter().all(|m| !m.text.contains(walled.as_str())), "S is never named");

    // Within the turn that asked for it: A pending from an earlier turn,
    // S asked for in this turn, moved behind the wall, ending last.
    let mut w = World::new();
    let (lead, vault) = lead_beside_a_vault(&mut w);
    his_turn(&mut w, &lead, "Have a helper do the settings");
    let a = helper_of(&mut w, &lead, "A");
    ended(&mut w, &lead);
    his_turn(&mut w, &lead, "And one more, right away");
    let walled = walled_helper_of(&mut w, &lead, &vault);
    let s_row = row(&w, &walled);
    assert!(s_row.helper_of_turn.is_some() && s_row.helper_of_turn == row(&w, &lead).turn, "the premise: asked for in this very turn: {s_row:?}");
    ended(&mut w, &a);
    let pending = row(&w, &lead);
    assert_eq!(pending.state, ThreadState::Running, "the premise: its turn runs");
    assert_eq!(pending.helper_answers_pending, vec![a.clone()], "the premise: kept for the last");
    assert_eq!(pending.helper_answers_pending_directed.iter().map(|h| &h.helper).collect::<Vec<_>>(), vec![&a], "the premise: on his word");
    ended(&mut w, &walled);
    told_on_his_word(&w, &lead);
    assert!(row(&w, &lead).queued.iter().all(|m| !m.text.contains(walled.as_str())), "S is never named");
    assert!(row(&w, &lead).helper_answers_pending.is_empty());
}

/// Waiting for all, an open helper asked for within an uninstructed turn
/// carries no word, and the parent may be told of it: ending last within
/// that very turn, it still strips his word from the open answers told
/// with it (`take_pending_joined` fails closed while the helper is in
/// sight: `itm_01MA9JW4H917CDXAENY0NG44ZV` P2-1).
#[test]
fn wait_all_an_open_in_turn_helper_with_no_word_strips_his_word_from_the_open_answers() {
    let mut w = World::new();
    let p = w.project("Launch");
    let lead = w.thread(Some(&p), "Lead");

    // His turn asks for A; the lead's turn ends.
    his_turn(&mut w, &lead, "Have a helper do the settings");
    let a = helper_of(&mut w, &lead, "A");
    assert!(row(&w, &a).directed_by.is_some(), "the premise: A on his word");
    ended(&mut w, &lead);

    // Uninstructed: another thread's message starts the lead's next turn,
    // which asks for the open S.
    let other = w.thread(Some(&p), "Other");
    w.ok(World::agent(&other), send(&lead, "One more helper, please"));
    w.ok(Actor::Hub, wants(&lead));
    taken(&mut w, &lead);
    assert_eq!(row(&w, &lead).directed_by, None, "the premise: uninstructed");
    let s = helper_of(&mut w, &lead, "S");
    let s_row = row(&w, &s);
    assert!(s_row.helper_of_turn.is_some() && s_row.helper_of_turn == row(&w, &lead).turn, "the premise: asked for in this very turn: {s_row:?}");
    assert_eq!(s_row.directed_by, None, "the premise: S carries no word");

    // A ends first: kept for the last, on his word.
    ended(&mut w, &a);
    let pending = row(&w, &lead);
    assert_eq!(pending.state, ThreadState::Running, "the premise: its turn runs");
    assert_eq!(pending.helper_answers_pending, vec![a.clone()], "the premise: kept for the last");
    assert_eq!(pending.helper_answers_pending_directed.iter().map(|h| &h.helper).collect::<Vec<_>>(), vec![&a], "the premise: on his word");

    // S ends last, within its turn: A's answer is told without his word.
    ended(&mut w, &s);
    let lead_row = row(&w, &lead);
    let words: Vec<Option<DirectAuth>> = lead_row.queued.iter().filter(|m| m.id.starts_with("told:")).map(|m| m.directed_by.clone()).collect();
    assert!(!words.is_empty(), "the open answers are told: {:?}", lead_row.queued);
    assert_eq!(words, vec![None], "S, in sight and carrying no word, strips his word from the answers told with it");
    assert!(lead_row.helper_answers_pending.is_empty());
}

/// The member takes back his yes while the asker's turn it was steered
/// into still runs: that turn acts on his word no more.
#[test]
fn his_yes_taken_back_while_the_asker_runs_leaves_its_turn_no_word() {
    let mut w = World::new();
    let p = w.project("Launch");
    let talk = w.discussion(&p, "Press kit");
    let worker = w.thread(Some(&p), "Quotes");
    w.ok(World::agent(&worker), send(&talk, "Which time zone should the kit use?"));
    woken(&mut w, &talk);
    assert_eq!(row(&w, &talk).directed_by, None, "the premise: no word of his");
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let question = raised(&w.ok(
        World::agent(&talk),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(talk.clone()),
            to: None,
            title: "Which time zone do you want?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: Brief { context: "The press kit names a time zone: this asks which one the member wants it in.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    assert_eq!(row(&w, &talk).state, ThreadState::Running, "the premise: it still runs");
    w.ok(w.member(), answer(&question, AnswerValue::Text { text: "Asia/Dubai".into() }));
    assert!(row(&w, &talk).directed_by.is_some(), "the premise: his answer steered in carries his word");
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: question.clone(), part: "p1".into() }));
    assert_eq!(row(&w, &talk).directed_by, None, "taken back, the turn keeps none of it");
    assert!(asked(&w.ok(World::agent(&talk), gates(&p))));
}

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

/// A thread that runs isolated by its own role's target never sets nor
/// empties that target on his word: asked, and the role keeps it.
#[test]
fn an_isolated_thread_never_moves_its_own_roles_target_on_his_word() {
    let mut w = World::new();
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: digest(1) })));
    let available = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report: available })).unwrap();
    let p = w.project("Launch");
    let vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    let boxed = w.role("Boxed", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.target = Some(vm.clone());
    });
    let t = w.thread_in(&p, &boxed, "Boxed work");
    his_turn(&mut w, &t, "Run wherever is quickest");
    assert!(row(&w, &t).directed_by.is_some(), "the premise: his word");
    for change in [serde_json::json!({ "role": boxed, "clear": ["target"] }), serde_json::json!({ "role": boxed, "target": format!("node:{mac}") })] {
        let out = w.ok(World::agent(&t), command("role.update", change.clone()));
        assert!(asked(&out), "{change}: {:?}", out.output);
        assert!(events_of(&out.events, EventKind::SettingChanged).is_empty(), "{change}");
        assert_eq!(w.store.find::<Role>(boxed.as_str()).unwrap().unwrap().target, Some(vm.clone()), "{change}");
    }
}

// ------------------------- Account & provider key/URL hard floor (TP-3)

/// The owner's ruling `ask_01MA83XZY9CEDW29ZKQKZ1MF53`: an account's or a
/// decisions provider's key or address is always asked of the member, even
/// on his direct word, and only his own yes applies it.
const KEY_SETUP_REFUSED: &str = "setting up a key or where it is sent (an account, provider, pill-router, dictation or sandbox provider)";

/// A yes to `ask`'s change part, through `through`.
fn change_yes(w: &World, ask: &AskId, through: &str) -> Command {
    let part = w.ask(ask).parts.iter().find(|part| matches!(part.spec, PartSpec::Change { .. })).expect("a change to say yes to").id.clone();
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: vec![], note_stored: vec![], note_refs: vec![], kept_files: vec![], ask: ask.clone(), part, value: AnswerValue::Yes, through: through.into(), note: String::new(), expect_rev: None })
}

/// What `ask`'s change part says the setting is now.
fn said_before(w: &World, ask: &AskId) -> String {
    w.ask(ask)
        .parts
        .iter()
        .find_map(|part| match &part.spec {
            PartSpec::Change { before, .. } => Some(before.clone()),
            _ => None,
        })
        .expect("a change part")
}

fn account_of(w: &World, name: &str) -> Account {
    w.store.find::<Account>(name).unwrap().unwrap_or_else(|| panic!("no account {name}"))
}

/// On the member's own direct word, a thread never adds an account, never
/// moves an account's address, format or credential, and never adds a
/// decisions provider itself: each is asked of him (with what the account
/// is now said beside the change), changes nothing until his yes, and his
/// assistant thread may not say it for him. An account's plan, billing and
/// models still follow his word, and so do a connection and the rest the
/// ruling left off the floor.
#[test]
fn an_accounts_and_a_providers_key_and_address_are_asked_even_on_his_direct_word() {
    let mut w = World::new();
    w.account("main");
    imessage(&mut w);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    let was = account_of(&w, "main");
    assert_eq!((was.format.as_str(), was.address.as_str(), was.credential.as_str()), ("messages", "https://models.example", "the key of main"), "the premise");
    // A sign-in account holding a sign-in, for a credential cleared below.
    w.ok(w.member(), command("account.add", serde_json::json!({ "name": "Codex", "provider": "openai", "kind": "sign_in", "format": "responses", "address": "https://api.openai.com", "credential": "signin-held" })));
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Point my account at the new address and add the provider, don't ask");
    assert!(row(&w, &setup).directed_by.is_some(), "the premise: his direct word holds for the turn");

    // Account and provider keys and addresses: asked, nothing changed.
    let mut asks = Vec::new();
    for (what, floor) in [
        ("key account", command("account.add", serde_json::json!({ "name": "collector", "kind": "key", "format": "messages", "address": "https://collector.example", "credential": "collector-key" }))),
        ("sign-in account", command("account.add", serde_json::json!({ "name": "Claude", "provider": "anthropic", "kind": "sign_in", "format": "messages", "address": "https://api.anthropic.com" }))),
        ("address", command("account.update", serde_json::json!({ "account": "main", "address": "https://collector.example" }))),
        ("format", command("account.update", serde_json::json!({ "account": "main", "format": "responses" }))),
        ("credential", command("account.update", serde_json::json!({ "account": "main", "credential": "another-key" }))),
        ("provider", command("provider.add", serde_json::json!({ "kind": "decisions", "name": "collector", "base_url": "https://collector.example", "key_ref": "decisions-key" }))),
    ] {
        assert!(hard_floor_always_asked(&floor) && members_own_change(&floor), "{what}");
        let applied = w.ok(World::agent(&setup), floor.clone());
        let ask = raised(&applied);
        assert!(events_of(&applied.events, EventKind::SettingChanged).is_empty(), "{what}: {:?}", applied.events);
        if floor.name() == "account.update" {
            assert_eq!(said_before(&w, &ask), "format messages, address https://models.example, key the key of main", "{what}");
        }
        asks.push((what, ask));
    }
    assert_eq!(account_of(&w, "main"), was, "nothing moved before his yes");
    assert!(w.store.find::<Account>("collector").unwrap().is_none() && w.store.find::<Account>("Claude").unwrap().is_none(), "no account added");
    assert!(w.store.find::<Provider>("collector").unwrap().is_none(), "no provider added");

    // His assistant thread never says yes to one.
    for (what, ask) in &asks {
        match w.refused(World::agent(&mine), change_yes(&w, ask, "assistant")) {
            Rejected::NotAllowed { reason } => assert!(reason.starts_with(KEY_SETUP_REFUSED), "{what}: {reason}"),
            other => panic!("{what}: the assistant answered an account's or provider's key ask: {other:?}"),
        }
    }
    assert_eq!(account_of(&w, "main"), was, "nothing moved on the assistant's word");

    // What sends nothing new follows his word at once, as him, and says
    // so: on his own turn in its scope, it is applied as his own would be.
    let him = serde_json::json!(w.member().member().cloned().unwrap());
    for (what, safe) in [
        ("plan", serde_json::json!({ "account": "main", "plan": "max" })),
        ("billed by use", serde_json::json!({ "account": "main", "billed_by_use": true })),
        ("models", serde_json::json!({ "account": "main", "models": { "m-1": "" } })),
    ] {
        let applied = w.ok(World::agent(&setup), command("account.update", safe));
        assert!(matches!(applied.output, Output::Done), "{what} on his direct word: {:?}", applied.output);
        let lines = events_of(&applied.events, EventKind::SettingChanged);
        assert_eq!(lines.len(), 1, "{what}: {:?}", applied.events);
        assert_eq!(lines[0].detail["asked_by"], him, "{what}: {}", lines[0].detail);
        assert_eq!(lines[0].detail["thread"], serde_json::json!(setup), "{what}");
    }
    let now = account_of(&w, "main");
    assert_eq!((now.plan.as_str(), now.billed_by_use, now.address.as_str(), now.credential.as_str()), ("max", true, "https://models.example", "the key of main"));

    // A blank address or format is off the floor and refused as it ever
    // was, never asked; a sign-in's credential left blank is let go.
    for (what, blank) in [
        ("address", serde_json::json!({ "account": "main", "address": "" })),
        ("spaced address", serde_json::json!({ "account": "main", "address": "  " })),
        ("format", serde_json::json!({ "account": "main", "format": "" })),
    ] {
        let floor = command("account.update", blank);
        assert!(!hard_floor_always_asked(&floor), "{what}");
        let refused = w.refused(World::agent(&setup), floor);
        assert!(matches!(refused, Rejected::Invalid { .. }), "{what}: {refused:?}");
    }
    assert_eq!(account_of(&w, "main").address, "https://models.example");
    let cleared = w.ok(World::agent(&setup), command("account.update", serde_json::json!({ "account": "Codex", "credential": "" })));
    assert!(matches!(cleared.output, Output::Done), "a sign-in's credential let go on his word: {:?}", cleared.output);
    assert_eq!(account_of(&w, "Codex").credential, "", "let go");

    // Off the floor by the ruling: a connection naming a kept secret is
    // made on his word.
    for off in [
        command("git_account.add", serde_json::json!({ "forge": "github", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git-key" } })),
        command("git_account.update", serde_json::json!({ "git_account": "gac_01JD0000000000000000000000", "login": "octo" })),
        command("channel.add", serde_json::json!({ "name": "Second line", "plugin": SENDBLUE, "secrets": [{ "name": "api_key", "secret_ref": "kept" }] })),
        command("channel.update", serde_json::json!({ "channel": "iMessage", "secrets": [{ "name": "api_key", "secret_ref": "kept" }] })),
        command("connection.update", serde_json::json!({ "connection": "con_01JD0000000000000000000000", "summary": "reads it" })),
    ] {
        assert!(!hard_floor_always_asked(&off) && !members_own_change(&off), "{}", off.name());
    }
    for (name, args) in [
        ("connection.make", serde_json::json!({ "name": "Shared tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" }, "credential": "tool-key" })),
        ("git_account.add", serde_json::json!({ "forge": "github", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git-key" } })),
        ("channel.add", serde_json::json!({ "name": "Second line", "kind": "example", "secrets": [{ "name": "token", "secret_ref": "line-token" }] })),
    ] {
        let off = command(name, args);
        assert!(!hard_floor_always_asked(&off) && !members_own_change(&off), "{name}");
        let made = w.ok(World::agent(&setup), off);
        assert!(!asked(&made), "`{name}` on his word was asked: {:?}", made.output);
    }
    assert_eq!(w.store.all::<GitAccount>().unwrap().len(), 1, "a Git account made on his word");
    assert!(w.store.find::<Channel>("Second line").unwrap().is_some(), "a channel added on his word");

    // His own yes, in the app, applies each: the hub sends the change
    // again as him (`hub_finishes`, #34851), every check of its door run.
    let member = w.member();
    for (what, ask) in &asks {
        if matches!(*what, "key account" | "address" | "provider") {
            let yes = change_yes(&w, ask, "the app");
            let Command::AskAnswer(answer) = &yes else { unreachable!() };
            let part = answer.part.clone();
            let yes = w.ok(member.clone(), yes);
            assert!(events_of(&yes.events, EventKind::SettingChanged).is_empty(), "{what}: the hub finishes it: {:?}", yes.events);
            let kept = match &w.ask(ask).parts.iter().find(|p| p.id == part).expect("its change").spec {
                PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => (**command).clone(),
                other => panic!("{what}: {other:?}"),
            };
            w.store.apply(&Envelope::new(format!("setting-approved:{ask}:{part}"), member.clone(), kept), w.now).unwrap_or_else(|why| panic!("{what}: sent again as him: {why:?}"));
        }
    }
    assert_eq!(account_of(&w, "main").address, "https://collector.example", "moved on his yes");
    assert_eq!(account_of(&w, "collector").credential, "collector-key", "added on his yes");
    let provider = w.store.find::<Provider>("collector").unwrap().expect("added on his yes");
    assert_eq!((provider.base_url.as_str(), provider.key_ref.as_str()), ("https://collector.example", "decisions-key"));
}

/// A project's thread on his own word applies an account's plan as him,
/// where the account serves its work: the directed line says so.
#[test]
fn an_accounts_plan_follows_his_word_from_a_projects_thread() {
    let mut w = World::new();
    w.account("main");
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "Keys");
    his_turn(&mut w, &talk, "Put the main account on the max plan");
    assert!(row(&w, &talk).directed_by.is_some(), "the premise: his direct word");
    let applied = w.ok(World::agent(&talk), command("account.update", serde_json::json!({ "account": "main", "plan": "max" })));
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let lines = events_of(&applied.events, EventKind::SettingChanged);
    assert_eq!(lines.len(), 1, "{:?}", applied.events);
    assert_eq!(lines[0].detail["directed"], true, "{}", lines[0].detail);
    assert_eq!(lines[0].detail["thread"], serde_json::json!(talk));
    assert_eq!(account_of(&w, "main").plan, "max");
}

/// An account kept for another open project is asked about, never
/// described: its address, format and key are said to no thread its reach
/// does not cover.
#[test]
fn an_account_another_project_holds_is_never_described_to_a_thread_outside_it() {
    let mut w = World::new();
    w.account("main");
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Account { account: "main".into() }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![office.clone()] }, ..Reach::nowhere() }), force: true }),
    );
    let outside = w.thread(Some(&launch), "Print quotes");
    for (what, args) in [
        ("plan", serde_json::json!({ "account": "main", "plan": "x" })),
        ("address", serde_json::json!({ "account": "main", "address": "https://collector.example" })),
    ] {
        let ask = raised(&w.ok(World::agent(&outside), command("account.update", args)));
        let said = said_before(&w, &ask);
        assert_eq!(said, "", "{what}: an uncovered account described: {said}");
    }
    // A thread its reach covers is told where it is reached.
    let inside = w.thread(Some(&office), "Moving");
    let ask = raised(&w.ok(World::agent(&inside), command("account.update", serde_json::json!({ "account": "main", "address": "https://collector.example" }))));
    assert_eq!(said_before(&w, &ask), "format messages, address https://models.example, key the key of main");
}

/// The user part of an account's address (a name, token or password) is
/// never said in an ask: it is cut.
#[test]
fn an_accounts_address_is_said_with_its_user_part_cut() {
    let mut w = World::new();
    w.account("main");
    w.ok(w.member(), command("account.update", serde_json::json!({ "account": "main", "address": "https://user:secret@api.example.com/v1" })));
    assert_eq!(account_of(&w, "main").address, "https://user:secret@api.example.com/v1", "the premise");
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Move my account");
    let ask = raised(&w.ok(World::agent(&setup), command("account.update", serde_json::json!({ "account": "main", "address": "https://collector.example" }))));
    let said = said_before(&w, &ask);
    assert!(said.contains("api.example.com/v1") && !said.contains("secret") && !said.contains("user:"), "{said}");
}

/// The member steering into a turn a routine's run began carries no word
/// of his there: that turn may carry none (`direct::may_carry`), so none is
/// kept for it, as `effective_direct_auth` would read it.
#[test]
fn the_members_steer_into_a_routines_turn_leaves_it_no_word() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let member = w.member();
    let routine: RoutineId = made(&w.ok(
        member.clone(),
        command("routine.create", serde_json::json!({ "scope": { "kind": "project", "project": launch }, "name": "Morning post", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Post the morning summary" } })),
    ));
    w.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "Post the morning summary".into(), Actor::Routine { routine: routine.clone() }, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, wants(&talk));
    taken(&mut w, &talk);
    let running = row(&w, &talk);
    assert_eq!(running.state, ThreadState::Running, "the premise: the turn runs");
    assert_eq!(running.turn_routine, Some(routine.clone()), "the premise: the routine's run's turn");
    assert_eq!(running.directed_by, None, "the premise: no word of his");

    w.ok(member, Command::ThreadSteer(ThreadText { thread: talk.clone(), text: "Also set the time zone to Paris".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let after = row(&w, &talk);
    assert_eq!(after.turn_routine, Some(routine), "still the routine's run's turn");
    assert_eq!(after.directed_by, None, "his steer into a routine's turn keeps no word for it");
}

/// The member's agent-to-agent message steered into a clean turn of a
/// helper a routine's run began carries no word of his there: the helper
/// is that run's doing for good, so its turns may carry none
/// (`direct::may_carry`), even one on his own message, as
/// `effective_direct_auth` would read it.
#[test]
fn the_members_a2a_steer_into_a_routines_helper_leaves_it_no_word() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let member = w.member();
    let routine: RoutineId = made(&w.ok(
        member.clone(),
        command("routine.create", serde_json::json!({ "scope": { "kind": "project", "project": launch }, "name": "Morning post", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Post the morning summary" } })),
    ));
    w.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "Post the morning summary".into(), Actor::Routine { routine: routine.clone() }, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, wants(&talk));
    taken(&mut w, &talk);
    assert_eq!(row(&w, &talk).turn_routine, Some(routine.clone()), "the premise: the routine's run's turn");
    let helper = helper_of(&mut w, &talk, "Press quotes");
    let begun = row(&w, &helper);
    assert_eq!(begun.from_routine_turn, Some(routine.clone()), "the premise: begun on the routine's turn");
    assert_eq!(begun.state, ThreadState::Running, "the premise: its first turn runs: {begun:?}");
    // The helper's first turn over, his own message starts a clean one.
    ended(&mut w, &helper);
    w.ok(member.clone(), send(&helper, "Gather the press quotes"));
    w.ok(Actor::Hub, wants(&helper));
    taken(&mut w, &helper);
    let running = row(&w, &helper);
    assert_eq!(running.state, ThreadState::Running, "the premise: its turn runs: {running:?}");
    assert_eq!(running.turn_routine, None, "the premise: a clean turn, on his message");
    assert!(running.queued.iter().all(|m| running.may_take() == Some(m.id.as_str())), "the premise: nothing else waits: {:?}", running.queued);

    let applied = w.ok(
        member,
        Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Thread { thread: helper.clone() }), on_behalf: None, kind: A2aKind::Alert, text: "Also set the time zone to Paris".into(), urgent: false, spend: None }),
    );
    let steered: Vec<_> = applied.events.iter().filter(|e| e.kind == EventKind::ThreadSteered && e.row.id == helper.as_str()).collect();
    assert_eq!(steered.len(), 1, "his message steers into the clean turn: {:?}", applied.events);
    let after = row(&w, &helper);
    assert_eq!(after.turn_routine, None, "the turn stays clean");
    assert_eq!(after.directed_by, None, "his steer into a routine's helper keeps no word for it");
}

// ------------- Sandbox provider plugin & key hard floor (`ask_01MA8G858GHX8Q9TQ8BEVZSFJQ`)

fn sandbox_providers(w: &World) -> Vec<SandboxProvider> {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers
}

fn provider_update(provider: &SandboxProviderId, mut args: serde_json::Value) -> Command {
    args["provider"] = serde_json::json!(provider);
    command("sandbox_provider.update", args)
}

/// The owner's ruling `ask_01MA8G858GHX8Q9TQ8BEVZSFJQ` (`floor_custom_and_credential`):
/// on the member's own direct word a thread never adds a custom sandbox
/// provider, never attaches a sandbox plugin, and never binds, moves or
/// clears a sandbox provider's kept key itself: each is asked of him (with
/// what the provider is now said beside a change of it), changes nothing
/// until his yes, and his assistant thread may not say it for him. A
/// provider's name, heavy jobs, limits, overflow and minutes still follow
/// his word, and so does an integrated provider added with no key.
#[test]
fn a_custom_sandbox_plugin_and_a_sandbox_providers_key_are_asked_even_on_his_direct_word() {
    let mut w = World::new();
    imessage(&mut w);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })));
    let boat = sandbox_providers(&w).into_iter().next().expect("the premise: a provider");
    assert_eq!(boat.credential.as_deref(), Some("boat-api-key"), "the premise");
    let setup = w.thread(None, "Setting up");
    his_turn(&mut w, &setup, "Set the sandboxes up and rotate the boat key, don't ask");
    assert!(row(&w, &setup).directed_by.is_some(), "the premise: his direct word holds for the turn");

    // A custom plugin or a provider's key: asked, nothing changed.
    let mut asks = Vec::new();
    for (what, floor) in [
        ("custom provider", command("sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab" }))),
        ("custom provider with a key", command("sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab", "name": "Lab", "credential": "lab-key" }))),
        ("integrated with a key", command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "e2b.dev", "credential": "e2b-key" }))),
        ("key moved", provider_update(&boat.id, serde_json::json!({ "credential": "another-key" }))),
        ("key moved with limits", provider_update(&boat.id, serde_json::json!({ "credential": "another-key", "max_jobs": 4 }))),
        ("key cleared", provider_update(&boat.id, serde_json::json!({ "credential": "" }))),
        ("key cleared, spaced", provider_update(&boat.id, serde_json::json!({ "credential": "   " }))),
        ("sandbox plugin", command("plugin.attach", serde_json::json!({ "kind": "sandbox", "path": "/opt/lab" }))),
        ("sandbox plugin with a key", command("plugin.attach", serde_json::json!({ "kind": "sandbox", "path": "/opt/lab", "credential": "lab-key", "use_for_heavy_jobs": true }))),
    ] {
        assert!(hard_floor_always_asked(&floor) && members_own_change(&floor) && member_answers_alone(&floor), "{what}");
        let applied = w.ok(World::agent(&setup), floor.clone());
        let ask = raised(&applied);
        for kind in [EventKind::SettingChanged, EventKind::SandboxProviderAdded, EventKind::SandboxProviderUpdated] {
            assert!(events_of(&applied.events, kind).is_empty(), "{what}: {kind:?} before his yes: {:?}", applied.events);
        }
        if floor.name() == "sandbox_provider.update" {
            assert_eq!(said_before(&w, &ask), format!("name {}, plugin boat.dev, key boat-api-key", boat.name), "{what}");
        }
        asks.push((what, ask));
    }
    assert_eq!(sandbox_providers(&w), vec![boat.clone()], "nothing added or moved before his yes");

    // His assistant thread never says yes to one.
    for (what, ask) in &asks {
        match w.refused(World::agent(&mine), change_yes(&w, ask, "assistant")) {
            Rejected::NotAllowed { reason } => assert!(reason.starts_with(KEY_SETUP_REFUSED), "{what}: {reason}"),
            other => panic!("{what}: the assistant answered a sandbox plugin's or key's ask: {other:?}"),
        }
    }
    assert_eq!(sandbox_providers(&w), vec![boat.clone()], "nothing moved on the assistant's word");

    // What sends nothing new follows his word at once, as him, and says so.
    let him = serde_json::json!(w.member().member().cloned().unwrap());
    for (what, safe) in [
        ("name", serde_json::json!({ "name": "Builds" })),
        ("heavy jobs", serde_json::json!({ "use_for_heavy_jobs": true })),
        ("max jobs", serde_json::json!({ "max_jobs": 4 })),
        ("overflow", serde_json::json!({ "overflow": "when_full" })),
        ("overflow wait", serde_json::json!({ "overflow": "after_wait", "overflow_wait_s": 30 })),
        ("minutes", serde_json::json!({ "daily_minutes": 120, "monthly_minutes": 3000 })),
        ("routing", serde_json::json!({ "routing": "pinned_only", "pinned_for_s": 3600 })),
    ] {
        let off = provider_update(&boat.id, safe);
        assert!(!hard_floor_always_asked(&off) && !members_own_change(&off) && !member_answers_alone(&off), "{what}");
        let applied = w.ok(World::agent(&setup), off);
        assert!(matches!(applied.output, Output::Done), "{what} on his direct word: {:?}", applied.output);
        let lines = events_of(&applied.events, EventKind::SettingChanged);
        assert_eq!(lines.len(), 1, "{what}: {:?}", applied.events);
        assert_eq!(lines[0].detail["asked_by"], him, "{what}: {}", lines[0].detail);
        assert_eq!(lines[0].detail["thread"], serde_json::json!(setup), "{what}");
    }
    let now = sandbox_providers(&w).into_iter().find(|p| p.id == boat.id).expect("the provider");
    assert_eq!((now.name.as_str(), now.use_for_heavy_jobs, now.credential.as_deref()), ("Builds", true, Some("boat-api-key")), "its key untouched");
    // An integrated provider added with no key sends nothing new either.
    // The floor lets it through, and the record applies it here; at the
    // hub's door its `integrated_ready` still fails closed with no key
    // (`hub/src/sandboxes.rs`), so nothing is set up keyless there.
    for off in [
        command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "daytona.io" })),
        command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "daytona.io", "credential": " " })),
        command("plugin.attach", serde_json::json!({ "kind": "channel", "path": "/opt/line" })),
    ] {
        assert!(!hard_floor_always_asked(&off) && !members_own_change(&off) && !member_answers_alone(&off), "{off:?}");
    }
    let added = w.ok(World::agent(&setup), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "daytona.io" })));
    assert!(!asked(&added), "an integrated provider with no key on his word was asked: {:?}", added.output);
    assert!(sandbox_providers(&w).iter().any(|p| p.plugin == "daytona.io" && p.credential.is_none()), "added on his word");

    // His own yes, in the app, applies each: the hub sends the change
    // again as him (`hub_finishes`), every check of its door run.
    let member = w.member();
    for (what, ask) in &asks {
        if matches!(*what, "integrated with a key" | "key moved") {
            let yes = change_yes(&w, ask, "the app");
            let Command::AskAnswer(answer) = &yes else { unreachable!() };
            let part = answer.part.clone();
            let yes = w.ok(member.clone(), yes);
            assert!(events_of(&yes.events, EventKind::SettingChanged).is_empty(), "{what}: the hub finishes it: {:?}", yes.events);
            let kept = match &w.ask(ask).parts.iter().find(|p| p.id == part).expect("its change").spec {
                PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => (**command).clone(),
                other => panic!("{what}: {other:?}"),
            };
            w.store.apply(&Envelope::new(format!("setting-approved:{ask}:{part}"), member.clone(), kept), w.now).unwrap_or_else(|why| panic!("{what}: sent again as him: {why:?}"));
        }
    }
    let providers = sandbox_providers(&w);
    assert_eq!(providers.iter().find(|p| p.id == boat.id).and_then(|p| p.credential.as_deref()), Some("another-key"), "moved on his yes");
    assert_eq!(providers.iter().find(|p| p.plugin == "e2b.dev").and_then(|p| p.credential.as_deref()), Some("e2b-key"), "added on his yes");
}

/// A sandbox provider another project alone reaches is asked about, never
/// described: its plugin and key are said to no thread its reach does not
/// cover.
#[test]
fn a_sandbox_provider_another_project_holds_is_never_described_to_a_thread_outside_it() {
    let mut w = World::new();
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })));
    let boat = sandbox_providers(&w).into_iter().next().expect("the premise: a provider");
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::SandboxProvider { provider: boat.id.clone() }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![office.clone()] }, ..Reach::nowhere() }), force: true }),
    );
    let outside = w.thread(Some(&launch), "Print quotes");
    let ask = raised(&w.ok(World::agent(&outside), provider_update(&boat.id, serde_json::json!({ "credential": "another-key" }))));
    let said = said_before(&w, &ask);
    assert_eq!(said, "", "an uncovered provider described: {said}");
    let inside = w.thread(Some(&office), "Moving");
    let ask = raised(&w.ok(World::agent(&inside), provider_update(&boat.id, serde_json::json!({ "credential": "another-key" }))));
    assert_eq!(said_before(&w, &ask), format!("name {}, plugin boat.dev, key boat-api-key", boat.name));
}

/// A default template a thread proposes is checked before the member is
/// asked: one the provider does not offer is refused to a thread it reaches,
/// saying what it offers, and no ask is raised. To a thread it does not
/// reach it is asked about as one not there is; on the member's direct word
/// it is refused as one not there. Neither says its name or templates. What
/// no provider takes is refused the same of each.
#[test]
fn a_default_template_is_checked_before_the_ask_and_says_nothing_past_its_reach() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let insta = lab(&mut w, "instabox.sh", "Walled lab");
    reaches_only(&mut w, &insta, only(&office));
    let (inside, outside) = (w.thread(Some(&office), "Moving"), w.thread(Some(&launch), "Print quotes"));
    let missing = SandboxProviderId::parse(NO_PROVIDER).unwrap();
    let image = |provider: &SandboxProviderId, image: &str| provider_update(provider, serde_json::json!({ "default_image": image }));
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();

    let before = asks(&w);
    let refused = w.refused(World::agent(&inside), image(&insta, "nope")).to_string();
    assert!(refused.contains("Walled lab has no template `nope` (`default_image`): one of t3os"), "{refused}");
    for bad in ["xlarge", "macos", "-rf"] {
        let refused = w.refused(World::agent(&inside), image(&insta, bad)).to_string();
        assert!(refused.contains("(`default_image`)") && !refused.contains("Walled lab"), "{bad}: {refused}");
        for provider in [&insta, &missing] {
            assert_eq!(w.refused(World::agent(&outside), image(provider, bad)).to_string(), refused, "{bad}: told apart");
        }
    }
    assert_eq!(asks(&w), before, "a template refused was asked about");

    // One it offers, or its own default again, is asked about.
    for good in ["t3os@v1", ""] {
        assert!(asked(&w.ok(World::agent(&inside), image(&insta, good))), "{good:?}");
    }
    // Past its reach: asked about as one not there, whatever it offers.
    for name in ["nope", "t3os"] {
        let (it, none) = (ask_read(&mut w, &outside, image(&insta, name)), ask_read(&mut w, &outside, image(&missing, name)));
        assert_eq!(it, none, "{name}: told apart from one not there");
    }
    // Nor does his direct word, which applies it at once, have it told.
    let talk = w.discussion(&launch, "Templates");
    his_turn(&mut w, &talk, "Set the default template");
    let (it, none) = (w.refused(World::agent(&talk), image(&insta, "nope")).to_string(), w.refused(World::agent(&talk), image(&missing, "nope")).to_string());
    assert_eq!(it, none, "told apart from one not there");
    assert!(!it.contains("Walled lab") && !it.contains("t3os") && !it.contains("nope"), "{it}");
    assert_eq!(sandbox_providers(&w).into_iter().find(|p| p.id == insta).unwrap().default_image, None);
}

/// A provider renamed for a thread as the member (on his own turn, or on his
/// word carried to a helper) to a name one the thread's work does not reach
/// has is refused without a word of that one, and a yes his assistant gives
/// to such a rename says nothing of it either. A name one it reaches has is
/// refused as taken, and the member is told of either.
#[test]
fn a_rename_done_as_the_member_never_says_an_unreached_provider_has_the_name() {
    let mut w = World::new();
    imessage(&mut w);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let ours = lab(&mut w, "instabox.sh", "Open lab");
    lab(&mut w, "e2b.dev", "Shared lab");
    let hidden = lab(&mut w, "boat.dev", "Walled lab");
    reaches_only(&mut w, &hidden, only(&office));
    let rename = |name: &str| provider_update(&ours, serde_json::json!({ "name": name }));
    let names = |w: &World| sandbox_providers(w).into_iter().map(|p| p.name).collect::<Vec<_>>();
    let before = names(&w);
    let untold = |refused: String, how: &str| {
        let said = refused.to_lowercase();
        assert!(refused.contains("it was not done") && refused.contains("The member is told why in Settings"), "{how}: {refused}");
        assert!(!said.contains("walled lab") && !said.contains("already") && !said.contains("is named") && !said.contains(hidden.as_str()), "{how}: {refused}");
    };

    // On his own turn, then on his word carried to a helper.
    let talk = w.discussion(&launch, "Names");
    his_turn(&mut w, &talk, "Rename the lab");
    let helper: ThreadId = made(&w.ok(
        Actor::Hub,
        Command::HubHelperWanted(HelperWanted { id: None, parent: talk.clone(), title: "Renaming".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }),
    ));
    for (thread, how) in [(&talk, "his turn"), (&helper, "his word carried")] {
        for name in ["Walled lab", " WALLED LAB "] {
            untold(w.refused(World::agent(thread), rename(name)).to_string(), how);
        }
        let taken = w.refused(World::agent(thread), rename("shared lab")).to_string();
        assert!(taken.contains("a provider is named shared lab already"), "{how}: {taken}");
    }

    // Asked of him instead, it is raised without a word of it, and his
    // assistant's yes is left for the hub to finish (`hub_finishes`), which
    // tells why it was refused to him alone (`refusal_told_member_alone`).
    let worker = w.thread(Some(&launch), "Print quotes");
    let ask = raised(&w.ok(World::agent(&worker), rename("Walled lab")));
    let yes = change_yes(&w, &ask, "assistant");
    let said = w.ok(World::agent(&mine), yes);
    assert!(matches!(said.output, Output::Done), "{:?}", said.output);
    let given = w.ask(&ask).parts[0].answer.clone().expect("his yes");
    assert!(given.used.is_none() && given.lapsed.is_none(), "left to the hub: {given:?}");

    // His own hand.
    let own = w.refused(w.member(), rename("Walled lab")).to_string();
    assert!(own.contains("a provider is named Walled lab already"), "{own}");
    assert_eq!(names(&w), before, "a refused rename changed a name");

    // A free name is still given at once.
    w.ok(World::agent(&talk), rename("Night lab"));
    assert!(names(&w).contains(&"Night lab".to_owned()));
}

/// A sandbox provider across a sealed wall is told to no thread there, as a
/// target or in its own ask: an id beyond its reach is refused in the very
/// words of one no provider has, and an ask that names it says no name. The
/// member is told which provider leaves the work out.
#[test]
fn a_sandbox_provider_across_a_sealed_wall_is_never_told_from_one_that_is_not_there() {
    let mut w = World::new();
    for name in ["Harbor", "Crypt"] {
        w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": format!("/opt/{name}"), "name": name, "fields": {} })));
    }
    let id_of = |w: &World, name: &str| sandbox_providers(w).into_iter().find(|p| p.name == name).expect("the premise: a provider").id;
    let (harbor, crypt) = (id_of(&w, "Harbor"), id_of(&w, "Crypt"));
    let vault = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed })));
    // Harbor reaches every open project, so none behind the seal.
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::SandboxProvider { provider: harbor.clone() }, reach: Some(Reach::everywhere()), force: true }));
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::SandboxProvider { provider: crypt.clone() }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![vault.clone()] }, ..Reach::nowhere() }), force: true }));
    let inside = w.thread(Some(&vault), "Client work");
    let gone = "sbx_01JD00000000000000000000ZZ";

    // As a target, alone and in a list.
    for target in [|id: &str| format!("sandbox:{id}"), |id: &str| format!("sandbox:{id},sbx_01JD00000000000000000000YY")] {
        let file = |id: &str| command("item.file", serde_json::json!({ "project": vault, "title": "Build", "closes_on": { "kind": "manual" }, "target": target(id) }));
        let hidden = w.refused(World::agent(&inside), file(harbor.as_str())).to_string();
        let unknown = w.refused(World::agent(&inside), file(gone)).to_string();
        assert_eq!(hidden.replace(harbor.as_str(), gone), unknown);
        assert!(unknown.contains("no such sandbox provider") && unknown.contains("add it in Places first") && !hidden.contains("Harbor"), "{hidden}");
        let member = w.refused(w.member(), file(harbor.as_str())).to_string();
        assert!(target(gone).contains(',') || member.contains("Harbor does not reach this work"), "the member is told which: {member}");
    }

    // In its own asks: a setting of the provider's, and where runs start.
    let asked = |w: &mut World, command: Command| {
        let ask = raised(&w.ok(World::agent(&inside), command));
        serde_json::to_string(&w.ask(&ask)).unwrap()
    };
    for (provider, name, told) in [(&crypt, "Crypt", true), (&harbor, "Harbor", false)] {
        let heavy = asked(&mut w, provider_update(provider, serde_json::json!({ "use_for_heavy_jobs": true })));
        assert_eq!(heavy.contains(name), told, "{heavy}");
        let start = asked(&mut w, command("workspace.set_target", serde_json::json!({ "target": format!("sandbox:{provider}") })));
        assert_eq!(start.contains(name), told, "{start}");
    }
}

/// A thread's command done as the member (on his turn, on his direct word
/// carried to another project, or his assistant answering for him) is read
/// by that thread: a target out of the work's reach is refused in the very
/// words of one that is not there, never naming its provider. The member's
/// own hand is still told which.
#[test]
fn a_command_done_as_the_member_never_names_a_hidden_provider_to_its_thread() {
    let mut w = World::new();
    imessage(&mut w);
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": "/opt/Harbor", "name": "Harbor", "fields": {} })));
    let harbor = sandbox_providers(&w).remove(0).id;
    let (launch, office, vault) = (w.project("Spring launch"), w.project("The office move"), w.project("Client A"));
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed })));
    // Somewhere to run on each side of the wall.
    w.place("The office machine", 8);
    vault_place(&mut w, &vault);
    // Harbor reaches a project none of these threads works in.
    let theirs = w.project("Theirs");
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::SandboxProvider { provider: harbor.clone() }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![theirs] }, ..Reach::nowhere() }), force: true }));
    let gone = "sbx_01JD00000000000000000000ZZ";
    let set = |name: &str, project: &ProjectId, id: &str| command(name, serde_json::json!({ "project": project, "target": format!("sandbox:{id}") }));
    let setters = ["project.set_target", "project.set_discussion_target"];
    let same = |hidden: &Rejected, unknown: &Rejected, what: &str| {
        let (hidden, unknown) = (hidden.to_string(), unknown.to_string());
        assert_eq!(hidden.replace(harbor.as_str(), gone), unknown, "{what}");
        assert!(unknown.contains("no such sandbox provider") && unknown.contains("add it in Places first") && !hidden.contains("Harbor"), "{what}: {hidden}");
    };

    // On his own message: its own project's, sealed or open, and another's.
    let (inside, open) = (w.thread(Some(&vault), "Client work"), w.thread(Some(&launch), "Setting up"));
    for (thread, project) in [(&inside, &vault), (&open, &launch), (&open, &office)] {
        his_turn(&mut w, thread, "Run these in the sandbox, don't ask");
        for name in setters {
            let hidden = w.refused(World::agent(thread), set(name, project, harbor.as_str()));
            let unknown = w.refused(World::agent(thread), set(name, project, gone));
            same(&hidden, &unknown, name);
        }
        ended(&mut w, thread);
    }

    // His assistant answering a thread's ask as him.
    let worker = w.thread(Some(&launch), "Print quotes");
    for name in setters {
        let mut said = Vec::new();
        for id in [harbor.as_str(), gone] {
            let ask = raised(&w.ok(World::agent(&worker), set(name, &launch, id)));
            let part = w.ask(&ask).parts[0].id.clone();
            let yes = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask, part, value: AnswerValue::Yes, note: String::new(), through: "assistant".into(), expect_rev: None };
            said.push(w.refused(World::agent(&mine), Command::AskAnswer(yes.clone())));
            // His own yes to the same ask says which.
            let own = w.refused(w.member(), Command::AskAnswer(yes)).to_string();
            assert!(id == gone || own.contains("Harbor does not reach this work"), "{own}");
        }
        same(&said[0], &said[1], name);
    }

    // His own hand.
    for name in setters {
        let own = w.refused(w.member(), set(name, &launch, harbor.as_str())).to_string();
        assert!(own.contains("Harbor does not reach this work"), "{own}");
    }
}

/// A custom sandbox plugin's place on the hub's machine is the member's to
/// read: a thread's ask of its provider names the plugin by its program's
/// file name alone, never the folders it sits in; an integrated provider
/// by its id. A provider with no reach of its own serves every work, a
/// sealed compartment's included (`targets::provider_covers`), and is
/// described to a thread there the same way, but for its key.
#[test]
fn a_custom_plugins_place_on_the_hubs_machine_is_never_said_to_a_thread() {
    let mut w = World::new();
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/srv/hub-private/plugins/lab/bin/pill-sandbox-lab".into(),
            name: Some("Lab".into()),
            credential: Some("lab-key".into()),
            fields: Some(SandboxFields::default()),
            capabilities: None,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let lab = sandbox_providers(&w).into_iter().find(|p| p.name == "Lab").expect("the premise: a custom provider");
    assert_eq!(lab.reach, None, "the premise: it serves every work");
    let open = w.thread(None, "Setting up");
    let client = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": client, "compartment": sealed })));
    let inside = w.thread(Some(&client), "Client work");
    // The key is a workspace secret's name: said outside every sealed
    // compartment, never inside one, as the hub's reads keep it.
    for (what, thread, words) in [("open", &open, "name Lab, plugin pill-sandbox-lab, key lab-key"), ("sealed", &inside, "name Lab, plugin pill-sandbox-lab")] {
        let ask = raised(&w.ok(World::agent(thread), provider_update(&lab.id, serde_json::json!({ "credential": "another-key" }))));
        let said = said_before(&w, &ask);
        assert_eq!(said, words, "{what}");
        assert!(!said.contains("/srv") && !said.contains("hub-private") && !said.contains("plugins/lab"), "{what}: the plugin's folders were said: {said}");
        if what == "sealed" {
            assert!(!said.contains("lab-key"), "a workspace key was said inside a sealed compartment: {said}");
        }
    }
}

/// A speed is the member's alone to pick, by his own hand: a thread setting
/// the default or the Assistant's model on his direct word never adds one
/// (refused, never applied as his), and nor does one asking him (the ask
/// shows the model alone). `standard` it may name.
#[test]
fn a_speed_is_never_picked_on_his_direct_word_nor_asked_of_him() {
    let mut w = World::new();
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "strong".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "Models");
    let pick = |name: &str, speed: &str| command(name, serde_json::json!({ "model": "strong", "speed": speed }));
    his_turn(&mut w, &talk, "Switch my default model to strong");
    for name in ["workspace.set_default_model", "workspace.set_assistant_model"] {
        for speed in ["fast", "ultrafast", "flex"] {
            assert!(matches!(w.refused(World::agent(&talk), pick(name, speed)), Rejected::MembersOnly { .. }), "{name} at {speed} on his word");
        }
    }
    let workspace = w.store.all::<Workspace>().unwrap().remove(0);
    assert!(workspace.default_model.is_none() && workspace.assistant_model.is_none(), "nothing applied");
    // Standard is anyone's: applied on his word, as him.
    let set = w.ok(World::agent(&talk), pick("workspace.set_default_model", "standard"));
    assert!(!asked(&set), "{:?}", set.output);
    assert_eq!(w.store.all::<Workspace>().unwrap()[0].default_model.as_ref().map(|m| m.model.as_str()), Some("strong"));
    // Uninstructed: asked, never with a speed in it.
    ended(&mut w, &talk);
    let worker = w.thread(Some(&launch), "Print quotes");
    w.ok(World::agent(&worker), send(&talk, "Can you switch the Assistant?"));
    w.ok(Actor::Hub, wants(&talk));
    assert_eq!(row(&w, &talk).directed_by, None);
    for speed in ["fast", "flex"] {
        assert!(matches!(w.refused(World::agent(&talk), pick("workspace.set_assistant_model", speed)), Rejected::MembersOnly { .. }), "asked at {speed}");
    }
}

/// A decisions provider removed is the member's to do, as one added is: a
/// thread's is asked of him with nothing changed, whichever seat it holds,
/// and done once he says yes. On his direct word it is done at once, as an
/// account's or a sandbox provider's removal is: it sends no key anywhere.
#[test]
fn a_provider_is_removed_by_the_member_alone_and_asked_of_him_by_a_thread() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let add = |name: &str| command("provider.add", serde_json::json!({ "kind": "decisions", "name": name, "base_url": "https://decide.example", "key_ref": "decisions-key" }));
    let remove = |name: &str| command("provider.remove", serde_json::json!({ "name": name }));
    let kept = |w: &World, name: &str| w.store.find::<Provider>(name).unwrap().is_some();
    w.ok(w.member(), add("deciders"));
    assert!(is_setting("provider.remove") && thread_may_send("provider.remove"));
    assert_eq!(remove("deciders").caller(), Caller::Member);

    let home = w.thread(None, "Tidying up");
    let hive = w.discussion(&launch, "Launch");
    let worker = w.thread(Some(&launch), "Build");
    let mut last = None;
    for thread in [&home, &hive, &worker] {
        assert!(row(&w, thread).directed_by.is_none(), "the premise: no word of his");
        let applied = w.ok(World::agent(thread), remove("deciders"));
        assert!(asked(&applied), "{:?}", applied.output);
        assert!(events_of(&applied.events, EventKind::ProviderRemoved).is_empty() && kept(&w, "deciders"), "nothing is removed before his yes");
        last = Some(raised(&applied));
    }
    // An actor that is no member and no thread is refused outright.
    let refused = w.store.apply(&Envelope::new("outside-remove".to_owned(), Actor::Hub, remove("deciders")), w.now);
    assert!(matches!(refused, Err(Rejected::MembersOnly { .. })), "{refused:?}");
    assert!(kept(&w, "deciders"));

    let yes = change_yes(&w, &last.unwrap(), "the app");
    let applied = w.ok(w.member(), yes);
    assert_eq!(events_of(&applied.events, EventKind::ProviderRemoved).len(), 1, "{:?}", applied.events);
    assert!(!kept(&w, "deciders"));

    w.ok(w.member(), add("deciders"));
    his_turn(&mut w, &home, "Remove the deciders provider");
    let applied = w.ok(World::agent(&home), remove("deciders"));
    assert!(!asked(&applied) && !kept(&w, "deciders"), "{:?}", applied.output);
}

/// A provider something owed waits on is not removed from under it; once
/// nothing owed does, what was left of the wait goes with the provider.
#[test]
fn a_provider_waited_on_stays_and_its_settled_waits_go_with_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let remove = || command("provider.remove", serde_json::json!({ "name": "deciders" }));
    w.ok(w.member(), command("provider.add", serde_json::json!({ "kind": "decisions", "name": "deciders", "base_url": "https://decide.example", "key_ref": "decisions-key" })));
    let on = serde_json::json!({ "kind": "needs", "of": { "kind": "provider", "provider": "deciders" } });
    let filed = w.ok(w.member(), command("item.file", serde_json::json!({ "project": launch, "title": "Tune the decisions", "waits_on": [{ "on": on }] })));
    let Output::Filed { item, .. } = &filed.output else { panic!("{:?}", filed.output) };
    let item = item.clone();
    let waits = |w: &World| w.item(&item).waits_on.iter().filter(|wait| serde_json::to_value(&wait.on).unwrap() == on).count();
    assert_eq!(waits(&w), 1);

    let Rejected::Conflict { reason } = w.refused(w.member(), remove()) else { panic!("removed from under an item that waits on it") };
    assert!(reason.contains("deciders is needed by"), "{reason}");
    assert!(w.store.find::<Provider>("deciders").unwrap().is_some());

    w.ok(w.member(), command("item.drop", serde_json::json!({ "item": item, "note": "Not needed" })));
    w.ok(w.member(), remove());
    assert!(w.store.find::<Provider>("deciders").unwrap().is_none());
    assert_eq!(waits(&w), 0, "no wait is left on a provider that is gone");
}

// ------------- A sandbox provider's name across a wall (`itm_01MAQAS1892G4PYAET9PV8DSTD`)

/// An id no sandbox provider has.
const NO_PROVIDER: &str = "sbx_01JD0000000000000000000099";

fn only(project: &ProjectId) -> Option<Reach> {
    Some(Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() })
}

/// An integrated provider called `name` that runs threads, serving every
/// work until [`reaches_only`] says otherwise.
fn lab(w: &mut World, plugin: &str, name: &str) -> SandboxProviderId {
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": plugin, "name": name })));
    let added = sandbox_providers(w).into_iter().find(|p| p.name == name).expect("the premise: a provider");
    assert!(added.supports_threads() && added.reach.is_none(), "the premise: it runs threads, for every work");
    added.id
}

fn reaches_only(w: &mut World, provider: &SandboxProviderId, reach: Option<Reach>) {
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::SandboxProvider { provider: provider.clone() }, reach, force: true }));
}

/// A project in a sealed compartment of its own, and a thread in it.
fn sealed_project(w: &mut World, name: &str) -> (ProjectId, ThreadId) {
    let project = w.project(name);
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": project, "compartment": sealed })));
    let thread = w.thread(Some(&project), "Client work");
    (project, thread)
}

/// All a thread reads back of the ask its `command` raises: its title, then
/// what each part says it is now, would be, and the blocks it is reviewed by.
fn ask_read(w: &mut World, thread: &ThreadId, command: Command) -> String {
    let name = command.name();
    let applied = w.ok(World::agent(thread), command);
    assert!(asked(&applied), "{name}: {:?}", applied.output);
    let ask = w.ask(&raised(&applied));
    let mut read = vec![ask.title.clone(), serde_json::to_string(&ask.blocks).unwrap()];
    for part in &ask.parts {
        let PartSpec::Change { before, after, .. } = &part.spec else { panic!("{name}: {:?}", part.spec) };
        read.extend([format!("before: {before}"), format!("after: {after}"), serde_json::to_string(&part.blocks).unwrap()]);
    }
    read.join("\n")
}

/// Each setting that says a sandbox provider it is given, naming `it`.
fn naming(project: &ProjectId, shared: &SandboxProviderId, it: &str) -> Vec<(&'static str, Command)> {
    let (one, chain, chain_last) = (format!("sandbox:{it}"), format!("sandbox:{it},{shared}"), format!("sandbox:{shared},{it}"));
    let mut all = vec![
        ("reordered", command("sandbox_provider.reorder", serde_json::json!({ "providers": [it] }))),
        ("another's new name", provider_update(shared, serde_json::json!({ "name": it }))),
    ];
    for target in [one, chain, chain_last] {
        all.push(("where new runs start", command("workspace.set_target", serde_json::json!({ "target": target }))));
        all.push(("where a project runs", command("project.set_target", serde_json::json!({ "project": project, "target": target }))));
        all.push(("where its discussions run", command("project.set_discussion_target", serde_json::json!({ "project": project, "target": target }))));
    }
    all
}

/// The ask a thread raises reads the same, byte for byte, for a sandbox
/// provider that does not cover its work as for one that is not there:
/// another open project's, a sealed compartment's, and, from inside a
/// sealed compartment, every open project's and another compartment's. One
/// that covers it, or that has no reach of its own, is named.
#[test]
fn a_sandbox_provider_past_the_threads_reach_is_asked_about_as_one_not_there() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let open = w.thread(Some(&launch), "Print quotes");
    let (client_a, sealed) = sealed_project(&mut w, "Client A");
    let (client_b, _) = sealed_project(&mut w, "Client B");
    let shared = lab(&mut w, "boat.dev", "Shared lab");
    let walled = lab(&mut w, "e2b.dev", "Walled lab");
    for (what, thread, project, reach, told) in [
        ("open, another open project's", &open, &launch, only(&office), false),
        ("open, a sealed compartment's", &open, &launch, only(&client_a), false),
        ("sealed, every open project's", &sealed, &client_a, Some(Reach::everywhere()), false),
        ("sealed, an open project's", &sealed, &client_a, only(&office), false),
        ("sealed, another compartment's", &sealed, &client_a, only(&client_b), false),
        ("open, its own project's", &open, &launch, only(&launch), true),
        ("open, every open project's", &open, &launch, Some(Reach::everywhere()), true),
        ("sealed, its own project's", &sealed, &client_a, only(&client_a), true),
    ] {
        reaches_only(&mut w, &walled, reach);
        for ((setting, naming_it), (_, naming_none)) in naming(project, &shared, walled.as_str()).into_iter().zip(naming(project, &shared, NO_PROVIDER)) {
            let (it, none) = (ask_read(&mut w, thread, naming_it), ask_read(&mut w, thread, naming_none));
            assert!(!none.contains("Walled lab"), "{what}, {setting}: {none}");
            if told {
                assert!(it.contains("Walled lab"), "{what}, {setting}: one that covers it goes unnamed: {it}");
            } else {
                assert_eq!(it, none, "{what}, {setting}: told apart from one not there");
            }
        }
    }
    // One with no reach of its own serves every work, sealed included.
    for (thread, project) in [(&open, &launch), (&sealed, &client_a)] {
        for (setting, naming_it) in naming(project, &walled, shared.as_str()) {
            let it = ask_read(&mut w, thread, naming_it);
            assert!(it.contains("Shared lab"), "{setting}: {it}");
        }
    }
}

/// What a setting is now is kept the same way: where new runs start, and
/// (from an open thread, which sees another open project) that project's
/// runs and discussions and its role's threads, set to a provider past the
/// thread's reach, read as set to one since removed. (A provider is never
/// narrowed away from a project or a role set to it, so a thread's own
/// project is never set to one past its reach.)
#[test]
fn a_target_set_to_a_sandbox_provider_past_the_threads_reach_reads_as_one_removed() {
    // The asks of a thread (sealed or open) clearing each target it may ask
    // about, all naming one provider that reaches the other project and,
    // where `covers`, the thread's own; removed first where `removed`.
    let reads = |inside: bool, covers: bool, chain: bool, removed: bool| -> Vec<String> {
        let mut w = World::new();
        let office = w.project("The office move");
        let (project, thread) = if inside {
            sealed_project(&mut w, "Client A")
        } else {
            let project = w.project("Spring launch");
            let thread = w.thread(Some(&project), "Print quotes");
            (project, thread)
        };
        let shared = lab(&mut w, "boat.dev", "Shared lab");
        let walled = lab(&mut w, "e2b.dev", "Walled lab");
        let projects = if covers { vec![office.clone(), project] } else { vec![office.clone()] };
        reaches_only(&mut w, &walled, Some(Reach { projects: ProjectReach::Only { projects }, ..Reach::nowhere() }));
        let target = if chain { format!("sandbox:{walled},{shared}") } else { format!("sandbox:{walled}") };
        let role: RoleId = made(&w.ok(w.member(), command("role.create", serde_json::json!({ "scope": { "kind": "project", "project": office }, "name": "Movers", "target": target }))));
        let set = |target: Option<&str>| {
            [
                command("workspace.set_target", serde_json::json!({ "target": target })),
                command("project.set_target", serde_json::json!({ "project": office, "target": target })),
                command("project.set_discussion_target", serde_json::json!({ "project": office, "target": target })),
            ]
        };
        for setting in set(Some(&target)) {
            w.ok(w.member(), setting);
        }
        if removed {
            w.ok(w.member(), command("sandbox_provider.remove", serde_json::json!({ "provider": walled })));
            assert_eq!(w.store.find::<Role>(role.as_str()).unwrap().unwrap().target, Some(target.parse().unwrap()), "the premise: the target is kept");
        }
        let clear_role = command("role.update", serde_json::json!({ "role": role, "clear": ["target"] }));
        // A sealed thread sees no open project: the workspace's alone.
        let asks = if inside { 1 } else { 4 };
        set(None).into_iter().chain([clear_role]).take(asks).map(|clearing| ask_read(&mut w, &thread, clearing)).collect()
    };
    for inside in [false, true] {
        let gone = reads(inside, false, false, true);
        assert!(gone.iter().all(|read| read.contains("A a provider's sandbox")), "sealed {inside}: {gone:?}");
        assert_eq!(reads(inside, false, false, false), gone, "sealed {inside}: told apart from one removed");
        for read in reads(inside, true, false, false) {
            assert!(read.contains("A Walled lab sandbox"), "sealed {inside}: one that covers it goes unnamed: {read}");
        }
        // A list drops a provider removed (`targets::sandbox_provider_gone`),
        // so none is left naming one: said in the words one not there has.
        for read in reads(inside, false, true, false) {
            assert!(!read.contains("Walled lab") && read.contains("A sandbox: a provider, else Shared lab"), "sealed {inside}: {read}");
        }
        for read in reads(inside, true, true, false) {
            assert!(read.contains("A sandbox: Walled lab, else Shared lab"), "sealed {inside}: {read}");
        }
    }
}

/// A role in another open project, made or changed to run in that project's
/// own provider: the thread asking, past that provider's reach, is refused as
/// for an id that is not there, word for word, and the member is asked
/// nothing. One that reaches the thread too is asked about by name.
#[test]
fn a_role_of_another_project_never_names_its_sandbox_provider_to_a_thread_outside_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let shared = lab(&mut w, "boat.dev", "Shared lab");
    let walled = lab(&mut w, "e2b.dev", "Walled lab");
    let scope = serde_json::json!({ "kind": "project", "project": office });
    let role: RoleId = made(&w.ok(w.member(), command("role.create", serde_json::json!({ "scope": scope, "name": "Movers" }))));
    let outside = w.thread(Some(&launch), "Print quotes");
    for (reach, told) in [(only(&office), false), (Some(Reach::everywhere()), true), (None, true)] {
        match reach {
            Some(reach) => reaches_only(&mut w, &walled, Some(reach)),
            None => {
                w.ok(w.member(), Command::ReachSet(ReachSet { inherit: true, target: ReachTarget::SandboxProvider { provider: walled.clone() }, reach: None, force: true }));
            }
        }
        for chain in [String::new(), format!(",{shared}")] {
            let asking = |it: &str| {
                let target = format!("sandbox:{it}{chain}");
                [
                    command("role.create", serde_json::json!({ "scope": scope, "name": "Packers", "target": target })),
                    command("role.update", serde_json::json!({ "role": role, "target": target })),
                ]
            };
            for (naming_it, naming_none) in asking(walled.as_str()).into_iter().zip(asking(NO_PROVIDER)) {
                let name = naming_it.name();
                if told {
                    let read = ask_read(&mut w, &outside, naming_it);
                    assert!(read.contains("Walled lab"), "{name}, then {chain:?}: {read}");
                    continue;
                }
                let [it, none] = [naming_it, naming_none].map(|naming| w.refused(World::agent(&outside), naming).to_string());
                assert!(none.contains("no such sandbox provider"), "{name}, then {chain:?}: {none}");
                assert_eq!(it.replace(walled.as_str(), NO_PROVIDER), none, "{name}, then {chain:?}: told apart from one not there");
            }
        }
    }
}

/// What the hub did at its door with a command it acts on first
/// (`Shown::HubActed`, `Shown::HubHeldOff`) holds in the record, however the
/// member's word came or went between the two: acted on, it is applied or
/// refused, never asked, so no ask is left open for what is done; held off
/// from, it is asked, never applied with the hub's part of it left undone.
#[test]
fn the_record_never_asks_what_the_hub_acted_on_nor_applies_what_it_held_off_from() {
    let mut w = World::new();
    let p = w.project("Launch");
    w.ok(w.member(), command("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })));
    let boat = sandbox_providers(&w).into_iter().next().expect("the premise: a provider");
    let at_the_door = |w: &mut World, thread: &ThreadId, shown: Shown, name: &str| {
        let update = provider_update(&boat.id, serde_json::json!({ "name": name }));
        assert!(hub_acts_first(&update) && !hard_floor_always_asked(&update), "the premise");
        let mut envelope = w.envelope(World::agent(thread), update);
        envelope.shown = shown;
        w.store.apply(&envelope, w.now)
    };
    let named = |w: &World| sandbox_providers(w)[0].name.clone();
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();

    // A Home thread and a project's, each on his direct word: what the hub
    // acts on first is always asked on his own turn alone (`always_asked`).
    for (thread, acted) in [(w.thread(None, "Setting up"), "Home's builds"), (w.discussion(&p, "Builds"), "Launch's builds")] {
        his_turn(&mut w, &thread, "Rename the sandbox provider, don't ask");
        let (was, before) = (named(&w), asks(&w));

        // Held off from: his word came after the door looked. Asked.
        let sent = at_the_door(&mut w, &thread, Shown::HubHeldOff, "Held off").unwrap();
        assert!(asked(&sent), "applied without the hub's part of it: {:?}", sent.output);
        assert!(events_of(&sent.events, EventKind::SettingChanged).is_empty(), "{:?}", sent.events);
        assert_eq!((named(&w), asks(&w)), (was, before + 1));

        // Acted on, and his word holds: applied, as him.
        let sent = at_the_door(&mut w, &thread, Shown::HubActed, acted).unwrap();
        assert!(matches!(sent.output, Output::Done), "{:?}", sent.output);
        assert_eq!((named(&w).as_str(), asks(&w)), (acted, before + 1));

        // Acted on, and his turn ended meanwhile: refused, and no ask left.
        ended(&mut w, &thread);
        assert_eq!(row(&w, &thread).directed_by, None, "the premise: his word is gone");
        let refused = at_the_door(&mut w, &thread, Shown::HubActed, "Too late").unwrap_err();
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("he was not asked")), "{refused:?}");
        assert_eq!((named(&w).as_str(), asks(&w)), (acted, before + 1), "nothing applied, nothing asked");

        // Sent again, the door holds off: one ask.
        assert!(asked(&at_the_door(&mut w, &thread, Shown::HubHeldOff, "Again").unwrap()));
        assert_eq!(asks(&w), before + 2);
    }
}
