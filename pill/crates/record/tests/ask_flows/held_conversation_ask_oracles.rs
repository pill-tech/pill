//! An ask a thread does not see is refused as no ask at all, word for word
//! as one that is not there, by every command that names it by its id
//! (`setting::guard`'s `asks_named`, by `Viewer::ask_seen`), before any
//! check of the ask's own (its state, who may act on it): one raised,
//! merged or on an item in a conversation the assistant holds from the
//! thread (the owner's assistant's, a helper of it outside projects, a
//! contact's), and one across a sealed wall either way. Nothing changes.
//!
//! Drafts to one person are merged into one `To send` ask only within one
//! conversation (`ask::merge_target`, each side seeing the other's ask by
//! `Viewer::sees_ask`, and a thread raising it for another seeing the ask
//! it joins): never a Home thread's with the owner's assistant's, a
//! contact's with anyone else's, nor one tied to a thread that is gone. An ask a project's Hive would
//! find no ask there is never handed to, nor left with, that Hive
//! (`ask::hand_on` by `setting::hive_sees_ask`, `ask::reroute_unseen`).
//!
//! `itm_01M9JSF2VWYV7MJ549SHQ0Z67R` (`#7465` L2/m3).
//!
//! Run with `cargo test -p pill-record --test ask_flows held_conversation_ask_oracles::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::json;

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const DANA_PHONE: &str = "+1 555 0123";
const EVE_PHONE: &str = "+1 555 0177";
const CONTEXT: &str = "Client A's contract review needs the clause numbered before it is sent back.";

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn seal(w: &mut World, projects: &[&ProjectId], name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
}

/// The refusal reads as no ask, naming the id it was given, and word for
/// word (`Display` and `Debug`) as the one for a ghost id.
fn read_alike(kept: &Rejected, kept_id: &str, missing: &Rejected, what: &str) {
    for (refused, id) in [(kept, kept_id), (missing, GHOST_ASK)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, RowKind::Ask, "{what}: {refused:?}");
                assert_eq!(row.id, id, "{what}: the refusal names another row than the one given");
            }
            other => panic!("{what}: refused as {other:?}, not as no ask"),
        }
    }
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST_ASK, "<id>"),
        "{what}: a kept ask and a missing one read apart"
    );
}

/// Not refused as a missing row: the thread sees what it named.
fn reaches(w: &mut World, by: &ThreadId, command: Command, what: &str) {
    let sent = w.send(World::agent(by), command);
    assert!(!matches!(sent, Err(Rejected::NotFound { .. })), "{what}: {sent:?}");
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The iMessage line, with the owner's own conversation on it opened.
pub(crate) fn imessage(w: &mut World) -> ThreadId {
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

/// A contact on the iMessage line and their own conversation, opened by
/// their first message.
pub(crate) fn contact(w: &mut World, name: &str, phone: &str, seq: Millis) -> (ContactId, ThreadId) {
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses: vec![Address { channel: "iMessage".into(), address: phone.into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    ));
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", phone), format!("Hi, it's {name}"), seq))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(conversation.as_str()).unwrap().unwrap().contact_conversation(), "{name}'s own conversation");
    (contact, conversation)
}

/// A helper of `root`, started by the member, outside any project.
pub(crate) fn helper_of(w: &mut World, root: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn question(text: &str) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Text { question: text.into(), multiline: false, initial: String::new(), placeholder: String::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn draft(recipient: &str, text: &str) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: recipient.into(), text: text.into(), quoted: String::new(), then: None, messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn raise(thread: Option<&ThreadId>, item: Option<&ItemId>, title: &str, part: NewPart) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: item.cloned(),
        thread: thread.cloned(),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: pill_proto::ask::Brief { context: CONTEXT.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("{other:?}"),
    }
}

/// A question `by` raises itself, on no item.
fn ask_of(w: &mut World, by: &ThreadId, title: &str) -> AskId {
    raised(&w.ok(World::agent(by), raise(None, None, title, question("Which one?")))).id
}

/// A question the member raises for `thread` (a contact's conversation
/// raises none itself).
fn members_ask_for(w: &mut World, thread: &ThreadId, title: &str) -> AskId {
    raised(&w.ok(w.member(), raise(Some(thread), None, title, question("Which one?")))).id
}

/// A draft the member raises for `thread`, on `item`.
fn draft_for(w: &mut World, thread: Option<&ThreadId>, item: Option<&ItemId>, recipient: &str, text: &str) -> Ask {
    raised(&w.ok(w.member(), raise(thread, item, "To send", draft(recipient, text))))
}

fn part_of(w: &World, ask: &AskId) -> String {
    w.ask(ask).parts[0].id.clone()
}

fn open_asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.state == AskState::Open).count()
}

/// Every ask command a thread of work sends, naming `ask` (`part` its
/// first part's id).
fn probes(ask: &str, part: &str) -> Vec<(&'static str, Command)> {
    vec![
        ("ask.withdraw", command("ask.withdraw", json!({ "ask": ask, "note": "Not needed." }))),
        ("ask.update", command("ask.update", json!({ "ask": ask, "reason": "Clearer words.", "title": "A clearer title" }))),
        ("ask.combine", command("ask.combine", json!({ "ask": ask, "text": "All in one message." }))),
        ("ask.answer", command("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "text", "text": "This one." } }))),
        ("ask.escalate", command("ask.escalate", json!({ "ask": ask, "note": "For the owner." }))),
    ]
}

/// The member's own commands on an ask, the owner's assistant sends for him.
fn owners_probes(ask: &str, part: &str) -> Vec<(&'static str, Command)> {
    let mut out = probes(ask, part);
    out.extend([
        ("ask.answer_many", command("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": part, "value": { "kind": "text", "text": "This one." } }] }))),
        ("ask.take_back", command("ask.take_back", json!({ "ask": ask, "part": part }))),
        ("ask.edit", command("ask.edit", json!({ "ask": ask, "part": part, "messages": ["Hello there."] }))),
        ("ask.split", command("ask.split", json!({ "ask": ask }))),
    ]);
    out
}

/// Each of `commands` by `by` on `kept` reads word for word as on a ghost
/// ask, and `kept` (and the count of open asks) is left as it was.
fn all_read_alike(w: &mut World, by: &ThreadId, who: &str, kept: &[(&str, &AskId)], commands: fn(&str, &str) -> Vec<(&'static str, Command)>) {
    for (whose, ask) in kept {
        let before = w.ask(ask);
        let open = open_asks(w);
        let part = part_of(w, ask);
        let kept_cmds = commands(ask.as_str(), &part);
        let gone_cmds = commands(GHOST_ASK, &part);
        for ((what, kept_cmd), (_, gone_cmd)) in kept_cmds.into_iter().zip(gone_cmds) {
            let label = format!("{who} → {whose}: {what}");
            let refused = match w.send(World::agent(by), kept_cmd) {
                Ok(applied) => panic!("{label}: accepted ({:?})", applied.output),
                Err(refused) => refused,
            };
            let missing = w.refused(World::agent(by), gone_cmd);
            read_alike(&refused, ask.as_str(), &missing, &label);
        }
        assert_eq!(w.ask(ask), before, "{who} → {whose}: the ask is as it was");
        assert_eq!(open_asks(w), open, "{who} → {whose}: no ask was raised or settled");
    }
}

struct Desk {
    w: World,
    assistant: ThreadId,
    helper: ThreadId,
    dana: ThreadId,
    launch: ProjectId,
    worker: ThreadId,
    hive: ThreadId,
    home: ThreadId,
    sealed: ThreadId,
    sealed_hive: ThreadId,
}

/// The owner's assistant and its helper outside projects, Dana's
/// conversation, Client A (sealed) and Spring launch (open) with a worker
/// and a Hive each, and a Home thread.
fn desk() -> Desk {
    let mut w = World::new();
    let assistant = imessage(&mut w);
    let helper = helper_of(&mut w, &assistant, "Look up hours");
    let (_, dana) = contact(&mut w, "Dana", DANA_PHONE, 2);
    let client_a = w.project("Client A");
    seal(&mut w, &[&client_a], "Clients");
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print run");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Setting up");
    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_hive = w.hive(&client_a);
    Desk { w, assistant, helper, dana, launch, worker, hive, home, sealed, sealed_hive }
}

/// Every thread of work (an open project's worker and Hive, a Home thread,
/// a sealed project's worker) gets the same answer for an ask the owner's
/// assistant raised (open, answered, a draft for him), one its helper
/// outside projects raised and one raised for a contact's conversation as
/// for a ghost ask, from `ask.withdraw`, `ask.update`, `ask.combine`,
/// `ask.answer` and `ask.escalate` alike: no ask, before the ask's own
/// state or who may act on it is read. A sealed thread gets the same for
/// an open project's ask, and an open one for a sealed project's.
#[test]
fn every_ask_command_reads_a_held_ask_as_a_missing_one() {
    let Desk { mut w, assistant, helper, dana, launch, worker, hive, home, sealed, .. } = desk();
    let open = ask_of(&mut w, &assistant, "Which dentist?");
    let answered = ask_of(&mut w, &assistant, "Which clinic?");
    let part = part_of(&w, &answered);
    w.ok(w.member(), command("ask.answer", json!({ "ask": answered, "part": part, "value": { "kind": "text", "text": "The one nearby." } })));
    assert_eq!(w.ask(&answered).state, AskState::Answered);
    let his_draft = draft_for(&mut w, Some(&assistant), None, "Robin", "See you at six.").id;
    assert!(w.ask(&his_draft).to_send(), "a `To send` ask");
    let helpers = ask_of(&mut w, &helper, "Which hours?");
    let danas = members_ask_for(&mut w, &dana, "Which table?");
    let launch_ask = ask_of(&mut w, &worker, "Which printer?");
    let sealed_ask = ask_of(&mut w, &sealed, "Which clause?");
    assert_eq!(w.ask(&launch_ask).project.as_ref(), Some(&launch));

    let held: Vec<(&str, &AskId)> = vec![
        ("the assistant's open ask", &open),
        ("the assistant's answered ask", &answered),
        ("the assistant's draft", &his_draft),
        ("the assistant's helper's ask", &helpers),
        ("Dana's conversation's ask", &danas),
    ];
    for (who, by) in [("worker", &worker), ("hive", &hive), ("home", &home)] {
        let mut kept = held.clone();
        kept.push(("a sealed project's ask", &sealed_ask));
        all_read_alike(&mut w, by, who, &kept, probes);
    }
    let mut kept = held.clone();
    kept.push(("an open project's ask", &launch_ask));
    all_read_alike(&mut w, &sealed, "sealed worker", &kept, probes);
}

/// The owner's assistant still names its own ask, its helper's, an open
/// project's and a Home thread's, by every command of his it sends; a
/// sealed project's ask it gets the same answer for as for a ghost one,
/// `ask.answer_many`, `ask.take_back`, `ask.edit` and `ask.split` too.
#[test]
fn the_owners_assistant_still_names_what_it_sees_and_nothing_sealed() {
    let Desk { mut w, assistant, helper, worker, home, sealed, .. } = desk();
    let sealed_ask = ask_of(&mut w, &sealed, "Which clause?");
    let sealed_draft = raised(&w.ok(w.member(), raise(Some(&sealed), None, "To send", draft("Robin", "The clause is fine.")))).id;
    all_read_alike(&mut w, &assistant, "assistant", &[("a sealed project's ask", &sealed_ask), ("a sealed project's draft", &sealed_draft)], owners_probes);

    let own = ask_of(&mut w, &assistant, "Which dentist?");
    let helpers = ask_of(&mut w, &helper, "Which hours?");
    let launch_ask = ask_of(&mut w, &worker, "Which printer?");
    let homes = ask_of(&mut w, &home, "Which folder?");
    let own_draft = draft_for(&mut w, Some(&assistant), None, "Kai", "On my way.").id;
    for (whose, ask) in [("its own ask", &own), ("its helper's ask", &helpers), ("an open project's ask", &launch_ask), ("a Home ask", &homes), ("its own draft", &own_draft)] {
        let part = part_of(&w, ask);
        for (what, cmd) in owners_probes(ask.as_str(), &part) {
            reaches(&mut w, &assistant, cmd, &format!("assistant → {whose}: {what}"));
        }
    }
    // And it acts on them: its own ask answered, a Home ask withdrawn.
    let mine = ask_of(&mut w, &assistant, "Which time?");
    let part = part_of(&w, &mine);
    w.ok(World::agent(&assistant), command("ask.answer", json!({ "ask": mine, "part": part, "value": { "kind": "text", "text": "Six." } })));
    assert_eq!(w.ask(&mine).state, AskState::Answered);
    let theirs = ask_of(&mut w, &home, "Which drive?");
    w.ok(World::agent(&assistant), command("ask.withdraw", json!({ "ask": theirs, "note": "Done already." })));
    assert_eq!(w.ask(&theirs).state, AskState::Withdrawn);
}

/// A project's Hive, open or sealed, still answers, passes on, changes and
/// withdraws its own workers' asks; a Home thread still changes and
/// withdraws its own.
#[test]
fn hives_and_home_threads_still_act_on_their_own_asks() {
    let Desk { mut w, worker, hive, home, sealed, sealed_hive, .. } = desk();
    for (who, by, raiser) in [("open hive", &hive, &worker), ("sealed hive", &sealed_hive, &sealed)] {
        let asked = ask_of(&mut w, raiser, "Which printer?");
        assert!(w.ask(&asked).for_hive.is_some(), "{who}: raised to its Hive");
        let part = part_of(&w, &asked);
        reaches(&mut w, by, command("ask.update", json!({ "ask": asked, "reason": "Clearer words.", "title": "Which printer, now?" })), &format!("{who} updates"));
        reaches(&mut w, by, command("ask.answer", json!({ "ask": asked, "part": part, "value": { "kind": "text", "text": "The big one." } })), &format!("{who} answers"));
        let passed = ask_of(&mut w, raiser, "Which paper?");
        w.ok(World::agent(by), command("ask.escalate", json!({ "ask": passed, "note": "The owner picks." })));
        assert!(w.ask(&passed).for_hive.is_none(), "{who}: passed on to the member");
        let dropped = ask_of(&mut w, raiser, "Which ink?");
        w.ok(World::agent(by), command("ask.withdraw", json!({ "ask": dropped, "note": "Not needed." })));
        assert_eq!(w.ask(&dropped).state, AskState::Withdrawn, "{who}: withdrawn");
    }
    let homes = ask_of(&mut w, &home, "Which folder?");
    w.ok(World::agent(&home), command("ask.update", json!({ "ask": homes, "reason": "Clearer words.", "title": "Which folder, now?" })));
    assert_eq!(w.ask(&homes).title, "Which folder, now?");
    w.ok(World::agent(&home), command("ask.withdraw", json!({ "ask": homes, "note": "Found it." })));
    assert_eq!(w.ask(&homes).state, AskState::Withdrawn);
}

/// Two drafts to one person close together, from threads the assistant
/// holds apart, stay two asks, whichever came first: Home and the owner's
/// assistant, Home and its helper outside projects, an open project's
/// worker and the assistant on that project's item, a contact and Home, a
/// contact and the assistant, two contacts. Each thread still withdraws,
/// changes and closes on its own.
#[test]
fn drafts_are_never_merged_across_a_held_conversation() {
    let Desk { mut w, assistant, helper, dana, launch, home, .. } = desk();
    let (_, eve) = contact(&mut w, "Eve", EVE_PHONE, 3);
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Tell Robin the date"));

    let pairs: Vec<(&str, Option<&ThreadId>, Option<&ThreadId>, &str)> = vec![
        ("home, then the assistant", Some(&home), Some(&assistant), "Robin"),
        ("the assistant, then home", Some(&assistant), Some(&home), "Kai"),
        ("home, then the assistant's helper", Some(&home), Some(&helper), "Sam"),
        ("the assistant's helper, then home", Some(&helper), Some(&home), "Lee"),
        ("Dana, then home", Some(&dana), Some(&home), "Ana"),
        ("home, then Dana", Some(&home), Some(&dana), "Bo"),
        ("Dana, then the assistant", Some(&dana), Some(&assistant), "Cy"),
        ("the assistant, then Dana", Some(&assistant), Some(&dana), "Di"),
        ("Dana, then Eve", Some(&dana), Some(&eve), "Ed"),
        ("Eve, then Dana", Some(&eve), Some(&dana), "Fay"),
    ];
    for (what, first, second, to) in pairs {
        let a = draft_for(&mut w, first, None, to, "See you at six.");
        w.pass(MINUTE);
        let b = draft_for(&mut w, second, None, to, "Bring the keys.");
        assert_ne!(a.id, b.id, "{what}: two asks");
        assert!(w.ask(&a.id).merged.is_empty() && w.ask(&b.id).merged.is_empty(), "{what}: neither took the other");
        assert_eq!(w.ask(&a.id).parts.len(), 1, "{what}");
    }

    // An open project's worker and the assistant, on that project's item.
    for (what, assistant_first, to) in [("worker, then the assistant", false, "Gus"), ("the assistant, then worker", true, "Hal")] {
        let by_worker = |w: &mut World| raised(&w.ok(World::agent(&writer), raise(None, Some(&item), "To send", draft(to, "The date is set."))));
        let (a, b) = if assistant_first {
            let a = draft_for(&mut w, Some(&assistant), Some(&item), to, "Hold the date.");
            w.pass(MINUTE);
            (a, by_worker(&mut w))
        } else {
            let a = by_worker(&mut w);
            w.pass(MINUTE);
            (a, draft_for(&mut w, Some(&assistant), Some(&item), to, "Hold the date."))
        };
        assert_eq!(a.project.as_ref(), Some(&launch), "{what}");
        assert_eq!(b.project.as_ref(), Some(&launch), "{what}");
        assert_ne!(a.id, b.id, "{what}: two asks");
    }

    // Each still names its own: Home withdraws, changes and closes on its
    // draft; the assistant answers and withdraws its own.
    let homes = draft_for(&mut w, Some(&home), None, "Ivy", "See you at six.").id;
    w.pass(MINUTE);
    let his = draft_for(&mut w, Some(&assistant), None, "Ivy", "Bring the keys.").id;
    assert_ne!(homes, his);
    reaches(&mut w, &home, command("ask.update", json!({ "ask": homes, "reason": "Clearer words.", "title": "To send, now" })), "home updates its draft");
    reaches(&mut w, &home, command("item.file", json!({ "thread": home, "title": "Send it", "closes_on": { "kind": "answer", "ask": homes } })), "home closes on its draft");
    w.ok(World::agent(&home), command("ask.withdraw", json!({ "ask": homes, "note": "Sent it myself." })));
    assert_eq!(w.ask(&homes).state, AskState::Withdrawn);
    let part = part_of(&w, &his);
    reaches(&mut w, &assistant, command("ask.answer", json!({ "ask": his, "part": part, "value": { "kind": "yes" } })), "the assistant answers its draft");
    let his_too = draft_for(&mut w, Some(&assistant), None, "Jo", "Bring the keys.").id;
    w.ok(World::agent(&assistant), command("ask.withdraw", json!({ "ask": his_too, "note": "Not now." })));
    assert_eq!(w.ask(&his_too).state, AskState::Withdrawn);
}

/// Drafts within one conversation still merge: two Home threads', the
/// owner's assistant's and its helper's outside projects, two of one open
/// project's workers'.
#[test]
fn drafts_within_one_conversation_still_merge() {
    let Desk { mut w, assistant, helper, launch, home, .. } = desk();
    let other_home = w.thread(None, "Tidying");
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let billing = w.thread_in(&launch, &press, "The invoice");
    for (what, first, second, to) in [("two Home threads", &home, &other_home, "Robin"), ("the assistant and its helper", &assistant, &helper, "Kai")] {
        let a = draft_for(&mut w, Some(first), None, to, "See you at six.");
        w.pass(MINUTE);
        let b = draft_for(&mut w, Some(second), None, to, "Bring the keys.");
        assert_eq!(a.id, b.id, "{what}: one ask");
        assert_eq!(w.ask(&a.id).parts.len(), 2, "{what}");
    }
    let a = raised(&w.ok(World::agent(&writer), raise(None, None, "To send", draft("Sam", "The date is set."))));
    w.pass(MINUTE);
    let b = raised(&w.ok(World::agent(&billing), raise(None, None, "To send", draft("Sam", "The invoice is attached."))));
    assert_eq!(a.id, b.id, "two of one project's workers: one ask");
}

/// Drafts to one contact merge however each spells their name, as it is kept
/// or as a thread is told it; a name two contacts have says whose neither
/// draft is, so they stay two asks.
#[test]
fn drafts_to_one_contact_merge_by_either_spelling_and_never_to_two() {
    let Desk { mut w, home, .. } = desk();
    contact(&mut w, "Omar O\u{2019}Neil [work]", "+1 555 0161", 3);
    contact(&mut w, "Lee [home]", "+1 555 0162", 4);
    contact(&mut w, "Lee (home)", "+1 555 0163", 5);
    for (first, second, one) in [("Omar O\u{2019}Neil [work]", "Omar O'Neil (work)", true), ("Ira [gym]", "Ira (gym)", true), ("Lee [home]", "Lee (home)", false), ("Lee (home)", "Lee (home)", false), ("+1 555 0162", "+15550162", true)] {
        let a = draft_for(&mut w, Some(&home), None, first, "See you at six.");
        w.pass(MINUTE);
        let b = draft_for(&mut w, Some(&home), None, second, "Bring the keys.");
        assert_eq!(a.id == b.id, one, "{first:?}, then {second:?}");
        w.pass(MINUTE);
    }
}

/// A draft tied to a thread that is gone (a merged draft's thread removed)
/// is never merged into, nor merged into another: whose it was is no
/// longer known. A fresh Home draft to the same person is its own ask.
#[test]
fn a_draft_tied_to_a_gone_thread_is_never_merged() {
    let Desk { mut w, home, .. } = desk();
    let other_home = w.thread(None, "Tidying");
    let third = w.thread(None, "Errands");
    let a = draft_for(&mut w, Some(&home), None, "Robin", "See you at six.");
    w.pass(MINUTE);
    let b = draft_for(&mut w, Some(&other_home), None, "Robin", "Bring the keys.");
    assert_eq!(a.id, b.id, "one ask");
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: other_home.clone() }.into()));
    let merged = w.ask(&a.id);
    assert_eq!(merged.state, AskState::Open, "the first draft's thread is still there: the ask stays");
    assert!(merged.merged.iter().any(|m| m.thread.as_ref() == Some(&other_home)), "it still lists the gone thread's draft");
    w.pass(MINUTE);
    let c = draft_for(&mut w, Some(&third), None, "Robin", "Running late.");
    assert_ne!(c.id, a.id, "not merged into an ask tied to a gone thread");
    assert_eq!(w.ask(&a.id).parts.len(), merged.parts.len(), "the old ask took nothing");
}

/// The owner's assistant asking about an open project's item: that
/// project's Hive is never told of it, as it would find no ask there; it is
/// the member's, and the Hive gets the same answer for it as for a ghost.
#[test]
fn an_ask_from_a_held_conversation_is_never_raised_to_a_hive_that_cannot_see_it() {
    let Desk { mut w, assistant, launch, hive, .. } = desk();
    let outcome = w.outcome(&launch, "Print");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print quotes"));
    let asked = raised(&w.ok(World::agent(&assistant), raise(None, Some(&item), "Which printer?", question("Which one?"))));
    assert_eq!(asked.project.as_ref(), Some(&launch));
    assert_eq!(asked.for_hive, None, "the member's, never the Hive's");
    all_read_alike(&mut w, &hive, "hive", &[("the assistant's ask on its item", &asked.id)], probes);
}

/// An open ask raised to a project's Hive that the Hive does not see goes
/// to the member. First, a fixture of `hand_on` alone: the hub raises a
/// worker's question on an item the owner's assistant owes (the hub itself
/// never raises one with an item), so it starts with a Hive thread that
/// finds no ask there; when that thread is removed, the ask is never
/// handed on to another Hive thread. Then the live path: the ask's item is
/// owed by a thread under the assistant that the member moves out of the
/// project, and the move (`reroute_unseen`) leaves it with no Hive.
#[test]
fn an_ask_a_hive_cannot_see_is_handed_to_the_member() {
    let Desk { mut w, assistant, launch, worker, hive, .. } = desk();
    let outcome = w.outcome(&launch, "Print");

    // Its item is the assistant's (owed by it, outside projects): the Hive
    // thread it went to is removed, and it goes to the member, not another
    // Hive thread.
    let mut file = item_under(&outcome, "Book the printer");
    file.outcome = None;
    file.thread = Some(assistant.clone());
    let (his_item, _) = w.file(w.member(), file);
    assert_eq!(w.item(&his_item).thread.as_ref(), Some(&assistant), "owed by the assistant");
    let asked = raised(&w.hub(raise(Some(&worker), Some(&his_item), "Which printer?", question("Which one?"))).unwrap());
    let first = asked.for_hive.clone().expect("raised to the project's Hive");
    all_read_alike(&mut w, &hive, "hive", &[("an ask on the assistant's item", &asked.id)], probes);
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: first.clone() }.into()));
    let after = w.ask(&asked.id);
    assert_eq!(after.state, AskState::Open, "still open");
    assert_eq!(after.for_hive, None, "the member's now, not another Hive thread's");

    // Its item is owed by a discussion in the project under the assistant
    // (work while in the project), which the member then moves out of it:
    // the assistant's then, held from the Hive, so the ask is the member's.
    let mut create = new_thread(Some(&launch), "Errands");
    create.parent = Some(ThreadParent { thread: assistant.clone(), parent_as: ParentAs::Helper });
    let errands: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let mut file = item_under(&outcome, "Buy paper");
    file.outcome = None;
    file.thread = Some(errands.clone());
    let (errands_item, _) = w.file(w.member(), file);
    assert_eq!(w.item(&errands_item).thread.as_ref(), Some(&errands), "owed by the discussion");
    let moved = raised(&w.ok(World::agent(&worker), raise(None, Some(&errands_item), "Which shop?", question("Which one?")))).id;
    assert!(w.ask(&moved).for_hive.is_some(), "raised to the project's Hive");
    reaches(&mut w, &hive, command("ask.update", json!({ "ask": moved, "reason": "Clearer words.", "title": "Which shop, now?" })), "the Hive sees it while its item is work's");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: errands.clone(), project: None }));
    let after = w.ask(&moved);
    assert_eq!(after.state, AskState::Open, "still open");
    assert_eq!(after.for_hive, None, "the member's now");
    all_read_alike(&mut w, &hive, "hive", &[("an ask on a moved discussion's item", &moved)], probes);
}

/// A scratch folder, removed when dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("pill-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The owner's tag, as a conversation of his on the line carries it.
const OWNER_TAG: &str = r#"{"session_context":"message_assistant","contact_id":"ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1","contact_name":"The owner","contact_tier":"owner","line":"iMessage"}"#;

/// Tags `thread` the owner's in the record at `path`, as a re-adopted or
/// newly tagged conversation of his is, with no change of reach.
fn tag_owners(path: &std::path::Path, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?)) WHERE id = ?", [OWNER_TAG, thread.as_str()]).unwrap();
}

/// An open ask an earlier build left with a Hive that no longer sees it
/// (its asker became the owner's with no change of reach, so nothing
/// rerouted it) goes to the member on the first tick of a store opened on
/// the record: still open, with no Hive, and no open ask is left with the
/// hidden check-in (which never ran a turn, so the hub's sweep of idle
/// check-ins lets it go). A second tick changes nothing of it.
#[test]
fn an_ask_stranded_with_a_hive_goes_to_the_member_on_the_first_tick() {
    let scratch = Scratch::new("held-conv-reroute");
    let path = scratch.0.join("record.db");
    let (asked, check_in, now) = {
        let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        let launch = w.project("Spring launch");
        let worker = w.thread(Some(&launch), "Print run");
        let asked = ask_of(&mut w, &worker, "Which printer?");
        let check_in = w.ask(&asked).for_hive.clone().expect("raised to the project's Hive");
        tag_owners(&path, &worker);
        assert_eq!(w.ask(&asked).for_hive.as_ref(), Some(&check_in), "left with the Hive");
        all_read_alike(&mut w, &check_in, "check-in", &[("an ask of a thread now his", &asked)], probes);
        (asked, check_in, w.now)
    };

    let mut store = pill_record::SqliteStore::open(&path).unwrap();
    let first = store.tick(now).unwrap();
    let after = store.find::<Ask>(asked.as_str()).unwrap().unwrap();
    assert_eq!(after.state, AskState::Open, "still open");
    assert_eq!(after.for_hive, None, "the member's now");
    assert!(first.iter().any(|e| e.kind == EventKind::AskUpdated && e.row.id == asked.as_str()), "{first:?}");
    // A check-in that never ran a turn is not archived on the spot
    // (`run::archive_done_check_in` lets go only one whose turn ended
    // cleanly): it is left for the hub's sweep of idle check-ins, with no
    // ask holding it.
    let kept = store.find::<Thread>(check_in.as_str()).unwrap().unwrap();
    assert_ne!(kept.state, ThreadState::Archived, "left for the sweep");
    assert!(!store.all::<Ask>().unwrap().iter().any(|a| a.state == AskState::Open && a.for_hive.as_ref() == Some(&check_in)), "no open ask is left with it");
    let second = store.tick(now + MINUTE).unwrap();
    assert!(!second.iter().any(|e| e.row.id == asked.as_str()), "{second:?}");
    assert_eq!(store.find::<Ask>(asked.as_str()).unwrap().unwrap(), after, "the second tick leaves it");
}

/// A thread of the owner's (tagged his) that keeps a workspace role, moved
/// into an open project, is not a thread of work there: its question and
/// its draft are neither raised to nor passed through that project's Hive,
/// which gets the same answer for them as for a ghost ask.
#[test]
fn an_owners_thread_moved_into_a_project_never_asks_through_its_hive() {
    let scratch = Scratch::new("held-conv-moved-in");
    let path = scratch.0.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    imessage(&mut w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let errands_role = w.role("errands", |role| role.drafts_outward = true);
    let mut create = new_thread(None, "His errands");
    create.role = Some(errands_role);
    // A member names no role; the hub starts it with one, for him.
    create.origin = Some(ThreadOrigin::Member { member: w.owner.clone() });
    let his: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    tag_owners(&path, &his);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: his.clone(), project: Some(launch.clone()) }));
    let row = w.store.find::<Thread>(his.as_str()).unwrap().unwrap();
    assert_eq!(row.project.as_ref(), Some(&launch), "in the project");
    assert!(row.assistant.is_some(), "still his");

    let asked = raised(&w.ok(World::agent(&his), raise(None, None, "Which shop?", question("Which one?"))));
    let drafted = raised(&w.ok(World::agent(&his), raise(None, None, "To send", draft("Robin", "See you at six."))));
    for (what, ask) in [("its question", &asked), ("its draft", &drafted)] {
        assert_eq!(ask.project.as_ref(), Some(&launch), "{what}");
        assert_eq!(ask.for_hive, None, "{what}: never raised to the Hive");
        assert_eq!(ask.via, None, "{what}: never passed through the Hive");
    }
    all_read_alike(&mut w, &hive, "hive", &[("its question", &asked.id), ("its draft", &drafted.id)], probes);
}

/// A thread raising a draft for another thread it answers for is handed
/// the merged ask back, so it is a party of the merge too
/// (`ask::merge_target`, `#9052` L5 P2-1): a project's Hive raising for an
/// owner's thread moved into its project never joins that thread's own
/// draft, which it finds no ask, and is given back none of it. Raising for
/// a worker next to another worker's draft, the two still merge.
#[test]
fn a_hive_raising_for_an_owners_thread_is_never_handed_its_draft() {
    let scratch = Scratch::new("held-conv-raise-for");
    let path = scratch.0.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    imessage(&mut w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let errands_role = w.role("errands", |role| role.drafts_outward = true);
    let mut create = new_thread(None, "His errands");
    create.role = Some(errands_role);
    create.origin = Some(ThreadOrigin::Member { member: w.owner.clone() });
    let his: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    tag_owners(&path, &his);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: his.clone(), project: Some(launch.clone()) }));
    // The project's Hive writes outward.
    let hive_role = w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().role.expect("the Hive has its role");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE r_role SET body = json_set(body, '$.drafts_outward', json('true')) WHERE id = ?", [hive_role.as_str()])
        .unwrap();

    let drafted = raised(&w.ok(World::agent(&his), raise(None, None, "To send", draft("Robin", "See you at six."))));
    assert_eq!(drafted.project.as_ref(), Some(&launch), "the premise: in the project");
    all_read_alike(&mut w, &hive, "hive", &[("his draft", &drafted.id)], probes);
    let applied = w.ok(World::agent(&hive), raise(Some(&his), None, "To send", draft("Robin", "Bring the banner.")));
    let handed = raised(&applied);
    assert_ne!(handed.id, drafted.id, "never one ask with his draft");
    assert_eq!(handed.parts.len(), 1, "its own draft alone");
    assert!(!format!("{:?}", applied.output).contains("See you at six."), "the Hive is handed none of his draft: {:?}", applied.output);
    assert_eq!(w.ask(&drafted.id).parts.len(), 1, "his draft is left alone");

    // The control: for a worker, next to another worker's draft, one ask.
    let first = w.thread(Some(&launch), "Print run");
    let second = w.thread(Some(&launch), "Venue");
    let theirs = raised(&w.hub(raise(Some(&first), None, "To send", draft("Dana", "The proofs are ready."))).unwrap());
    let joined = raised(&w.ok(World::agent(&hive), raise(Some(&second), None, "To send", draft("Dana", "The hall is booked."))));
    assert_eq!(joined.id, theirs.id, "work's drafts still merge");
    assert_eq!(joined.parts.len(), 2);
}

/// An ask whose merged draft's thread is held from work (a Home draft and
/// one of a discussion under the owner's assistant merged on a project's
/// item, the discussion then moved out of the project): every ask command
/// of an open worker, that project's Hive and the Home thread that raised
/// it reads it as a missing ask, and it is left as it was.
#[test]
fn every_ask_command_reads_an_ask_with_a_held_merged_draft_as_a_missing_one() {
    let Desk { mut w, assistant, launch, worker, hive, home, .. } = desk();
    let outcome = w.outcome(&launch, "Announcements");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Tell Dana the dates"));
    let mut create = new_thread(Some(&launch), "Dentist and launch");
    create.parent = Some(ThreadParent { thread: assistant.clone(), parent_as: ParentAs::Helper });
    let his: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let first = draft_for(&mut w, Some(&home), Some(&item), "Dana", "The launch is on the 4th.");
    w.pass(MINUTE);
    let joined = draft_for(&mut w, Some(&his), Some(&item), "Dana", "The dentist moved to Tuesday.");
    assert_eq!(joined.id, first.id, "two drafts of work's merge");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: his.clone(), project: None }));
    let merged = w.ask(&first.id);
    assert_eq!(merged.state, AskState::Open);
    assert_eq!(merged.thread.as_ref(), Some(&home), "Home raised it");
    assert!(merged.merged.iter().any(|m| m.thread.as_ref() == Some(&his)), "{:?}", merged.merged);
    for (who, by) in [("worker", &worker), ("hive", &hive), ("home", &home)] {
        all_read_alike(&mut w, by, who, &[("an ask with a held merged draft", &first.id)], probes);
    }
}

/// The owner's assistant answering several asks at once, one it sees and
/// one sealed from it, gets the same answer as with a ghost in that place,
/// and the ask it sees is left open. It still changes and answers an ask
/// raised in a contact's conversation.
#[test]
fn the_owners_assistant_answers_many_only_where_it_sees_and_still_a_contacts_ask() {
    let Desk { mut w, assistant, dana, home, sealed, .. } = desk();
    let seen = ask_of(&mut w, &home, "Which folder?");
    let sealed_ask = ask_of(&mut w, &sealed, "Which clause?");
    let seen_part = part_of(&w, &seen);
    let sealed_part = part_of(&w, &sealed_ask);
    let many = |second: &str| command("ask.answer_many", json!({ "answers": [
        { "ask": seen, "part": seen_part, "value": { "kind": "text", "text": "The shared one." } },
        { "ask": second, "part": sealed_part, "value": { "kind": "text", "text": "Clause 9." } },
    ] }));
    let before = (w.ask(&seen), w.ask(&sealed_ask));
    let refused = w.refused(World::agent(&assistant), many(sealed_ask.as_str()));
    let missing = w.refused(World::agent(&assistant), many(GHOST_ASK));
    read_alike(&refused, sealed_ask.as_str(), &missing, "assistant answers a seen ask and a sealed one");
    assert_eq!((w.ask(&seen), w.ask(&sealed_ask)), before, "both left as they were");
    assert_eq!(w.ask(&seen).state, AskState::Open, "the seen ask stays open");

    let danas = members_ask_for(&mut w, &dana, "Which table?");
    reaches(&mut w, &assistant, command("ask.update", json!({ "ask": danas, "reason": "Clearer words.", "title": "Which table, now?" })), "assistant updates Dana's ask");
    let part = part_of(&w, &danas);
    w.ok(World::agent(&assistant), command("ask.answer", json!({ "ask": danas, "part": part, "value": { "kind": "text", "text": "By the window." } })));
    assert_eq!(w.ask(&danas).state, AskState::Answered, "answered by the assistant");
}
