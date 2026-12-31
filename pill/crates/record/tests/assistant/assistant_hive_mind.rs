//! Assistant Hive Mind S2: the owner's assistant and the conversations
//! that share its hive mind recall, find and ask one another within their
//! circle alone, read at each read from every contact as it is now. The
//! isolation matrix: a read-only, blocked, private, sealed or work thread
//! (or a contact whose hive mind is off) is never recalled, listed, found
//! in the curated tier or asked by another contact's conversation, and is
//! refused in the words of one that is not there.
//!
//! Run with `cargo test -p pill-record --test assistant assistant_hive_mind::`.

use crate::common;

use std::collections::HashSet;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::ThreadsIndexArgs;
use pill_proto::*;
use pill_record::{CircleReach, CuratedReach};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const LINE_PHONE: &str = "+15550999";
const TARA: &str = "+15550111";
const RORY: &str = "+15550122";
const RAE: &str = "+15550133";
const BO: &str = "+15550144";
const WREN: &str = "+15550155";
const UMA: &str = "+15550166";

fn at(address: &str) -> ChannelAddress {
    ChannelAddress { kind: "phone".into(), address: address.into() }
}

/// Tara, Rae and Wren trusted; Uma fine-tuned to share with the owner
/// alone; Rory read only; Bo blocked; a trusted group of Tara, the owner
/// and Rae.
struct S {
    w: World,
    you: ContactId,
    tara: ContactId,
    rory: ContactId,
    rae: ContactId,
    bo: ContactId,
    wren: ContactId,
    uma: ContactId,
    trusted_group: ContactId,
    place: PlaceId,
}

fn approve(w: &mut World, place: &PlaceId, request: &RequestId, tier: Tier, name: Option<&str>) -> ContactId {
    let runs_at = w.runs_at_for(tier, place);
    let applied = w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request: request.clone(),
            access: AccessChoice::preset(tier),
            runs_at: Some(runs_at),
            name: name.map(str::to_owned),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    made(&applied)
}

fn person(w: &mut World, place: &PlaceId, name: &str, phone: &str, tier: Tier) -> ContactId {
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at(phone), "hi", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == phone && r.group_key().is_none() && r.state == RequestState::Waiting).unwrap().id;
    approve(w, place, &request, tier, Some(name))
}

fn group(w: &mut World, place: &PlaceId, key: &str, people: &[&str], tier: Tier) -> ContactId {
    let mut r = ChannelReceived::text("imessage", at(people[0]), "hello", 1);
    r.conversation = Conversation::Group { key: key.into(), name: Some(key.into()), participants: people.iter().map(|p| at(p)).collect() };
    w.ok(Actor::Hub, Command::HubChannelReceived(r));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.group_key() == Some(key)).unwrap().id;
    approve(w, place, &request, tier, Some(key))
}

fn fine_tune(w: &mut World, id: &ContactId, hive_mind: AssistantHiveMindMode, private: bool) {
    let caps = Capabilities { hive_mind: Some(hive_mind), private_from_contacts: private, ..Capabilities::preset(Tier::Trusted).unwrap() };
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: id.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } }));
}

fn set_tier(w: &mut World, id: &ContactId, tier: Tier) {
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: id.clone(), access: AccessChoice::preset(tier) }));
}

fn setup() -> S {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at(OWNER_PHONE)),
            own_address: Some(at(LINE_PHONE)),
            ..ChannelAdd::default()
        }),
    );
    if !w.store.all::<Contact>().unwrap().iter().any(|c| c.tier() == Tier::Owner) {
        w.ok(w.member(), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: OWNER_PHONE.into() }));
    }
    let you = w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).unwrap().id;
    let place = w.place("Guests", 8);
    let tara = person(&mut w, &place, "Tara", TARA, Tier::Trusted);
    let rory = person(&mut w, &place, "Rory", RORY, Tier::ReadOnly);
    let rae = person(&mut w, &place, "Rae", RAE, Tier::Trusted);
    let bo = person(&mut w, &place, "Bo", BO, Tier::Trusted);
    let wren = person(&mut w, &place, "Wren", WREN, Tier::Trusted);
    let uma = person(&mut w, &place, "Uma", UMA, Tier::Trusted);
    fine_tune(&mut w, &uma, AssistantHiveMindMode::WithOwner, false);
    w.ok(w.member(), Command::AssistantContactBlock(ContactBlock { contact: Some(bo.clone()), request: None }));
    let trusted_group = group(&mut w, &place, "grp-trusted", &[TARA, OWNER_PHONE, RAE], Tier::Trusted);
    S { w, you, tara, rory, rae, bo, wren, uma, trusted_group, place }
}

/// A contact's conversation: the thread its line opened for it.
fn talk(w: &World, contact: &ContactId) -> ThreadId {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Channel { contact: c, .. } if c == contact) || t.assistant.as_ref().is_some_and(|tag| tag.contact_id == *contact))
        .expect("their conversation")
        .id
}

fn owners_assistant(w: &World) -> ThreadId {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap()
}

/// The contacts a conversation's Memory is held to, by id.
fn recalls(w: &World, thread: &ThreadId) -> Option<HashSet<String>> {
    let held = w.store.recall_held(&World::agent(thread), &RecallFilter::default()).ok()?;
    Some(held.contact.map(|c| c.list().into_iter().collect()).unwrap_or_default())
}

fn ids(list: &[&ContactId]) -> HashSet<String> {
    list.iter().map(|c| c.to_string()).collect()
}

/// The threads a conversation may not read (Memory, the index, a peer's
/// question): every thread there is but those it sees.
fn held(w: &World, reader: &ThreadId) -> HashSet<ThreadId> {
    let all: Vec<ThreadId> = w.store.all::<Thread>().unwrap().into_iter().map(|t| t.id).collect();
    let seen = w.store.sees_thread_ids(&World::agent(reader), &all).unwrap();
    all.into_iter().filter(|id| !seen.contains(id)).collect()
}

/// What it touches stays its own contact's alone: every other thread of
/// the assistant's is held from its writes, its circle's too.
fn held_from_writes(w: &World, reader: &ThreadId) -> HashSet<ThreadId> {
    w.store.assistant_held_from(reader).unwrap()
}

fn ask(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadAskPeer(ThreadAskPeer { thread: thread.clone(), text: text.into(), blocking: false, wait: None })
}

fn note(scope: AssistantNoteScope, contact: Option<&ContactId>, title: &str, body: &str) -> Command {
    Command::AssistantNoteWrite(AssistantNoteWrite { scope, contact_id: contact.cloned(), title: title.into(), body: body.into(), ..Default::default() })
}

fn note_of(applied: &Applied) -> AssistantNoteId {
    match &applied.output {
        Output::AssistantNote { id, .. } => id.clone(),
        other => panic!("not a note: {other:?}"),
    }
}

fn register(thread: &ThreadId, title: &str) -> Command {
    Command::ThreadRegister(ThreadRegister {
        thread: Some(thread.clone()),
        title: title.into(),
        short_desc: format!("{title}, as it goes"),
        focus_paths: Some(Vec::new()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    })
}

/// What a conversation finds in the curated tier for `words`, by row id,
/// reaching what its circle lets it (`SqliteStore::assistant_circle_reach`).
fn found(w: &World, thread: &ThreadId, words: &str) -> HashSet<String> {
    let actor = World::agent(thread);
    let Some(circle) = w.store.assistant_circle_reach(&actor).unwrap() else { return HashSet::new() };
    let reach = CuratedReach { circle: Some(circle), viewer_thread: Some(thread.clone()), thread_role: Some(None), ..CuratedReach::default() };
    w.store.curated_search(&reach, words, &["wiki", "assistant_note"], None, None, 50).unwrap().into_iter().map(|h| h.row_id).collect()
}

// ------------------------------------------------------------- recall

#[test]
fn each_conversation_recalls_its_circle_as_its_hive_mind_says() {
    let s = setup();
    let w = &s.w;
    // The Trusted circle: the owner, itself, every trusted contact and
    // group sharing the circle; never read only, blocked, nor one sharing
    // with the owner alone.
    let circle = ids(&[&s.you, &s.tara, &s.rae, &s.wren, &s.trusted_group]);
    assert_eq!(recalls(w, &talk(w, &s.tara)), Some(circle.clone()));
    assert_eq!(recalls(w, &talk(w, &s.trusted_group)), Some(circle.clone()), "a trusted group shares the circle too");
    // With the owner alone: itself and the owner.
    assert_eq!(recalls(w, &talk(w, &s.uma)), Some(ids(&[&s.uma, &s.you])));
    // Read only reads no memory at all; blocked neither.
    assert_eq!(recalls(w, &talk(w, &s.rory)), None);
    assert_eq!(recalls(w, &talk(w, &s.bo)), None);
    // The owner's own reads everything, held to nothing.
    let mine = w.store.recall_held(&World::agent(&owners_assistant(w)), &RecallFilter::default()).unwrap();
    assert!(mine.contact.is_none() && mine.circle_of.is_none(), "{mine:?}");
    // Asking for one it may not read finds nothing, in the same answer as
    // one that is not there; asking for one of its circle, that one.
    let tara = World::agent(&talk(w, &s.tara));
    for other in [s.rory.as_str(), s.bo.as_str(), s.uma.as_str(), "Rory", "Nobody at all"] {
        let asked = RecallFilter { contact: Some(OneOrMany::One(other.into())), ..RecallFilter::default() };
        assert_eq!(w.store.recall_held(&tara, &asked).unwrap().contact, Some(OneOrMany::Many(Vec::new())), "{other}");
    }
    let asked = RecallFilter { contact: Some(OneOrMany::One("rae".into())), ..RecallFilter::default() };
    assert_eq!(w.store.recall_held(&tara, &asked).unwrap().contact, Some(OneOrMany::One(s.rae.to_string())));
}

#[test]
fn a_contact_walled_off_since_leaves_every_other_conversations_reads_at_once() {
    let mut s = setup();
    let tara = talk(&s.w, &s.tara);
    let rae = talk(&s.w, &s.rae);
    assert!(recalls(&s.w, &tara).unwrap().contains(s.rae.as_str()), "the premise");
    assert!(!held(&s.w, &tara).contains(&rae), "the premise");
    // Private, its hive mind off, read only, blocked: gone from the next
    // read on, no index rebuilt; the owner's side reads her whole.
    type Wall = fn(&mut World, &ContactId);
    let walls: [(&str, Wall); 4] = [
        ("private", |w, id| fine_tune(w, id, AssistantHiveMindMode::TrustedCircle, true)),
        ("hive mind off", |w, id| fine_tune(w, id, AssistantHiveMindMode::Off, false)),
        ("with the owner alone", |w, id| fine_tune(w, id, AssistantHiveMindMode::WithOwner, false)),
        ("read only", |w, id| set_tier(w, id, Tier::ReadOnly)),
    ];
    for (wall, put) in walls {
        put(&mut s.w, &s.rae);
        assert!(!recalls(&s.w, &tara).unwrap().contains(s.rae.as_str()), "{wall}: still recalled");
        assert!(held(&s.w, &tara).contains(&rae), "{wall}: still seen");
        assert!(!held(&s.w, &owners_assistant(&s.w)).contains(&rae), "{wall}: the owner reads her");
        set_tier(&mut s.w, &s.rae, Tier::Trusted);
        assert!(recalls(&s.w, &tara).unwrap().contains(s.rae.as_str()), "{wall}: back once trusted again");
    }
    s.w.ok(s.w.member(), Command::AssistantContactBlock(ContactBlock { contact: Some(s.rae.clone()), request: None }));
    assert!(!recalls(&s.w, &tara).unwrap().contains(s.rae.as_str()), "blocked");
    assert!(held(&s.w, &tara).contains(&rae), "blocked");
    // A private contact still reads its circle: its privacy walls others
    // off from it, not it from them.
    fine_tune(&mut s.w, &s.tara, AssistantHiveMindMode::TrustedCircle, true);
    assert!(recalls(&s.w, &tara).unwrap().contains(s.wren.as_str()));
    assert!(!recalls(&s.w, &talk(&s.w, &s.wren)).unwrap().contains(s.tara.as_str()));
}

#[test]
fn a_conversation_sees_its_circles_threads_and_never_work_or_the_walled() {
    let mut s = setup();
    let p = s.w.project("Apollo");
    let worker = s.w.thread(Some(&p), "Ship the release");
    let home = s.w.thread(None, "Home plans");
    let (tara, rae, rory, bo, uma, group, mine) = (talk(&s.w, &s.tara), talk(&s.w, &s.rae), talk(&s.w, &s.rory), talk(&s.w, &s.bo), talk(&s.w, &s.uma), talk(&s.w, &s.trusted_group), owners_assistant(&s.w));
    let hers = held(&s.w, &tara);
    for seen in [&rae, &group, &mine] {
        assert!(!hers.contains(seen), "Tara is held from {seen}");
    }
    for apart in [&rory, &bo, &uma, &worker, &home] {
        assert!(hers.contains(apart), "Tara was given {apart}");
    }
    // Her writes (a wake, a steer, a send, an item) keep to her own.
    let touched = held_from_writes(&s.w, &tara);
    for theirs in [&rae, &group, &mine] {
        assert!(touched.contains(theirs), "Tara may touch {theirs}");
    }
    assert!(matches!(s.w.refused(World::agent(&tara), Command::ThreadSteer(ThreadText { thread: rae.clone(), text: "x".into(), mentions: Vec::new(), execution_target: None, draft: None })), Rejected::NotFound { .. } | Rejected::NotAllowed { .. }));
    // With the owner alone: the owner's, never the circle's.
    let umas = held(&s.w, &uma);
    assert!(!umas.contains(&mine));
    for apart in [&tara, &rae, &group, &worker, &home] {
        assert!(umas.contains(apart), "Uma was given {apart}");
    }
    // A trusted contact whose conversation a line's rule routed into a
    // project: in Tara's circle, but that conversation is work, held from
    // her; to itself it reads its own alone.
    const NIA: &str = "+15550177";
    s.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at(NIA), "hello", 1)));
    s.w.ok(s.w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "imessage".into(), matches: NIA.into(), project: Some(p.clone()), place: None, on: true, reply: String::new() }));
    let apollo_place = s.w.place("Apollo guests", 2);
    s.w.ok(s.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: apollo_place.clone() }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![p.clone()] }, ..Reach::nowhere() }), force: true }));
    let request = s.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == NIA && r.state == RequestState::Waiting).unwrap().id;
    let nia = approve(&mut s.w, &apollo_place, &request, Tier::Trusted, Some("Nia"));
    let routed = talk(&s.w, &nia);
    assert_eq!(s.w.store.find::<Thread>(routed.as_str()).unwrap().unwrap().project.as_ref(), Some(&p), "the premise: routed into the project");
    assert!(recalls(&s.w, &tara).unwrap().contains(nia.as_str()), "the premise: Nia is in Tara's circle");
    assert!(held(&s.w, &tara).contains(&routed), "Nia's conversation in a project is work to Tara");
    assert_eq!(recalls(&s.w, &routed), Some(ids(&[&nia])), "a conversation in a project reads its own alone");
    assert!(matches!(s.w.refused(World::agent(&tara), ask(&routed, "x")), Rejected::NotFound { .. }));
}

#[test]
fn the_threads_index_lists_the_circle_and_asks_only_mutual_peers() {
    let mut s = setup();
    let (tara, rae, rory, mine) = (talk(&s.w, &s.tara), talk(&s.w, &s.rae), talk(&s.w, &s.rory), owners_assistant(&s.w));
    for (thread, title) in [(&tara, "Tara"), (&rae, "Rae"), (&rory, "Rory"), (&mine, "Mine")] {
        s.w.ok(s.w.member(), register(thread, title));
    }
    let index = |w: &World, reader: &ThreadId| -> Vec<(ThreadId, bool, Option<String>)> {
        let args = ThreadsIndexArgs { all_projects: true, limit: 200, ..ThreadsIndexArgs::default() };
        w.store.threads_index(&World::agent(reader), &args, w.now).unwrap().threads.into_iter().map(|e| (e.thread, e.can_ask_peer, e.source.contact.map(|c| c.name))).collect()
    };
    let listed = index(&s.w, &tara);
    assert!(listed.iter().any(|(t, ask, who)| t == &rae && *ask && who.as_deref() == Some("Rae")), "{listed:?}");
    assert!(listed.iter().any(|(t, ask, _)| t == &mine && *ask), "{listed:?}");
    assert!(!listed.iter().any(|(t, _, _)| t == &rory), "Rory is read only: never listed");
    // Tara kept private: she still sees Rae, but Rae no longer sees her,
    // so neither may ask the other.
    fine_tune(&mut s.w, &s.tara, AssistantHiveMindMode::TrustedCircle, true);
    let listed = index(&s.w, &tara);
    assert!(listed.iter().any(|(t, ask, _)| t == &rae && !*ask), "{listed:?}");
    assert!(listed.iter().any(|(t, ask, _)| t == &mine && *ask), "the owner still sees her: {listed:?}");
    assert!(!index(&s.w, &rae).iter().any(|(t, _, _)| t == &tara));
    // The owner sees Rory, but may not ask a read-only conversation.
    let his = index(&s.w, &mine);
    assert!(his.iter().any(|(t, ask, _)| t == &rory && !*ask), "{his:?}");
    assert!(his.iter().any(|(t, ask, _)| t == &rae && *ask), "{his:?}");
}

#[test]
fn circle_peers_ask_and_answer_one_another_and_nothing_else() {
    let mut s = setup();
    let p = s.w.project("Apollo");
    let worker = s.w.thread(Some(&p), "Ship the release");
    let home = s.w.thread(None, "Home plans");
    let (tara, rae, rory, uma, mine) = (talk(&s.w, &s.tara), talk(&s.w, &s.rae), talk(&s.w, &s.rory), talk(&s.w, &s.uma), owners_assistant(&s.w));
    // Tara asks Rae; Rae answers.
    s.w.ok(World::agent(&tara), ask(&rae, "Is Friday still on?"));
    let question = s.w.store.find::<Thread>(rae.as_str()).unwrap().unwrap().peer_questions[0].id.clone();
    assert!(s.w.store.find::<Thread>(rae.as_str()).unwrap().unwrap().peer_questions[0].asker_directed_by.is_none(), "a contact carries no direct word");
    s.w.ok(World::agent(&rae), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Yes, 8pm.".into() }));
    // The owner's assistant and Tara ask each other.
    s.w.ok(World::agent(&mine), ask(&tara, "Did Tara confirm?"));
    s.w.ok(World::agent(&tara), ask(&mine, "Can you book the table?"));
    // Uma shares with the owner alone: the owner, never Tara.
    s.w.ok(World::agent(&uma), ask(&mine, "Running late."));
    // Never work, a Home thread, a read-only, blocked or another
    // circle's conversation: as no thread at all.
    let missing = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    let none = s.w.refused(World::agent(&tara), ask(&missing, "x"));
    for apart in [&worker, &home, &rory, &uma] {
        let theirs = s.w.refused(World::agent(&tara), ask(apart, "x"));
        assert_eq!(theirs.to_string().replace(apart.as_str(), "<id>"), none.to_string().replace(missing.as_str(), "<id>"), "an oracle: {theirs}");
    }
    assert!(matches!(s.w.refused(World::agent(&uma), ask(&tara, "x")), Rejected::NotFound { .. }));
    // The owner's assistant never asks a read-only conversation.
    assert!(matches!(s.w.refused(World::agent(&mine), ask(&rory, "x")), Rejected::NotAllowed { .. }));
    // Work never asks a contact's conversation.
    assert!(matches!(s.w.refused(World::agent(&worker), ask(&tara, "x")), Rejected::NotFound { .. }));
    // Read only asks nothing (its access never reaches it).
    assert!(matches!(s.w.refused(World::agent(&rory), ask(&mine, "x")), Rejected::NotAllowed { .. }));
    // Kept private, Tara no longer asks Rae, nor answers her.
    s.w.ok(World::agent(&rae), ask(&tara, "Bringing anything?"));
    fine_tune(&mut s.w, &s.tara, AssistantHiveMindMode::TrustedCircle, true);
    assert!(matches!(s.w.refused(World::agent(&tara), ask(&rae, "x")), Rejected::NotAllowed { .. }));
    let open = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap().peer_questions.iter().find(|q| q.from == rae).unwrap().id.clone();
    assert!(matches!(s.w.refused(World::agent(&tara), Command::ThreadAnswerPeer(ThreadAnswerPeer { question: open, text: "Wine".into() })), Rejected::NotAllowed { .. }));
}

// --------------------------------------------- curated reach and notes

#[test]
fn a_conversation_finds_its_circles_notes_and_wikis_alone() {
    let mut s = setup();
    let me = s.w.member();
    let (tara, rae, rory, uma, wren) = (talk(&s.w, &s.tara), talk(&s.w, &s.rae), talk(&s.w, &s.rory), talk(&s.w, &s.uma), talk(&s.w, &s.wren));
    let owner_only = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::OwnerOnly, None, "Quokka gift", "A quokka plush.")));
    let circle = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, None, "Quokka outing", "Rottnest on Sunday.")));
    let with_tara = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Quokka tickets", "Tara holds them.")));
    let with_rae = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.rae), "Quokka ferry", "Rae drives.")));
    let about_rory = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, Some(&s.rory), "Quokka Rory", "Rory comes too.")));
    let raes = note_of(&s.w.ok(World::agent(&rae), note(AssistantNoteScope::TrustedCircle, None, "Quokka snacks", "Rae brings snacks.")));
    let wiki = |contact: &ContactId, slug: &str, body: &str| Command::WikiWrite(WikiWrite { contact: Some(contact.clone()), slug: slug.into(), title: Some(slug.into()), summary: Some(format!("About {slug}")), body: body.into(), ..Default::default() });
    s.w.ok(me.clone(), wiki(&s.rae, "quokka-rae", "Rae loves quokkas."));
    s.w.ok(me.clone(), wiki(&s.rory, "quokka-rory", "Rory fears quokkas."));
    let page = |w: &World, slug: &str| w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == slug).unwrap().id.to_string();
    let (rae_page, rory_page) = (page(&s.w, "quokka-rae"), page(&s.w, "quokka-rory"));
    let taras = found(&s.w, &tara, "quokka");
    for id in [circle.as_str(), with_tara.as_str(), raes.as_str(), rae_page.as_str()] {
        assert!(taras.contains(id), "Tara does not find {id}: {taras:?}");
    }
    for id in [owner_only.as_str(), with_rae.as_str(), about_rory.as_str(), rory_page.as_str()] {
        assert!(!taras.contains(id), "Tara finds {id}");
    }
    // With the owner alone: its own notes, never the circle's.
    let umas = found(&s.w, &uma, "quokka");
    assert!(!umas.contains(circle.as_str()) && !umas.contains(raes.as_str()) && !umas.contains(rae_page.as_str()), "{umas:?}");
    // Read only finds nothing at all; nor does a work thread.
    assert!(s.w.store.assistant_circle_reach(&World::agent(&rory)).unwrap().is_none());
    assert!(found(&s.w, &rory, "quokka").is_empty());
    let p = s.w.project("Apollo");
    let worker = s.w.thread(Some(&p), "Work");
    assert!(s.w.store.assistant_circle_reach(&World::agent(&worker)).unwrap().is_none());
    // Rae kept private: her note and wiki leave Wren's reach at once.
    assert!(found(&s.w, &wren, "quokka").contains(raes.as_str()));
    fine_tune(&mut s.w, &s.rae, AssistantHiveMindMode::TrustedCircle, true);
    let wrens = found(&s.w, &wren, "quokka");
    assert!(!wrens.contains(raes.as_str()) && !wrens.contains(rae_page.as_str()), "{wrens:?}");
    assert!(wrens.contains(circle.as_str()));
    // A reach named with nobody in it reaches nothing.
    let empty = CuratedReach { circle: Some(CircleReach::default()), viewer_thread: Some(wren.clone()), thread_role: Some(None), ..CuratedReach::default() };
    assert!(s.w.store.curated_search(&empty, "quokka", &["wiki", "assistant_note"], None, None, 50).unwrap().is_empty());
}

/// S1 review M5: the owner's own thread finds nothing of a contact kept
/// for a sealed project in the curated tier (the member, all of it).
#[test]
fn the_owners_thread_finds_nothing_of_a_sealed_contact() {
    let mut s = setup();
    let me = s.w.member();
    let vault = s.w.project("Vault");
    let sealed: CompartmentId = made(&s.w.ok(me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault wall".into(), sealed: true })));
    s.w.ok(me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    let hal: ContactId = made(&s.w.ok(
        me.clone(),
        Command::ContactAdd(ContactAdd { id: None, name: "Hal".into(), addresses: vec![Address { channel: "imessage".into(), address: "+15550188".into(), kind: Some("phone".into()) }], place: None, projects: vec![vault.clone()] }),
    ));
    let about_hal = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&hal), "Vault keys", "Hal keeps the vault keys.")));
    let about_tara = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Vault tour", "Tara tours the vault.")));
    s.w.ok(me.clone(), Command::WikiWrite(WikiWrite { contact: Some(hal.clone()), slug: "vault-hal".into(), title: Some("vault hal".into()), summary: Some("Hal".into()), body: "Hal and the vault.".into(), ..Default::default() }));
    let hal_page = s.w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == "vault-hal").unwrap().id.to_string();
    let walled = s.w.store.assistant_walled_from_owner().unwrap();
    assert_eq!(walled, vec![hal.clone()]);
    let mine = owners_assistant(&s.w);
    let his = CuratedReach { owner: true, walled_contacts: walled, viewer_thread: Some(mine), thread_role: Some(None), ..CuratedReach::default() };
    let hits: HashSet<String> = s.w.store.curated_search(&his, "vault", &["wiki", "assistant_note"], None, None, 50).unwrap().into_iter().map(|h| h.row_id).collect();
    assert!(hits.contains(about_tara.as_str()), "{hits:?}");
    assert!(!hits.contains(about_hal.as_str()) && !hits.contains(&hal_page), "{hits:?}");
    let member = CuratedReach { owner: true, ..CuratedReach::default() };
    let all: HashSet<String> = s.w.store.curated_search(&member, "vault", &["wiki", "assistant_note"], None, None, 50).unwrap().into_iter().map(|h| h.row_id).collect();
    assert!(all.contains(about_hal.as_str()) && all.contains(&hal_page), "the member finds it all: {all:?}");
    let _ = (&s.bo, &s.trusted_group);
}

/// S1 review N1: a note that takes the place of the other side's is held
/// to its own side's cap.
#[test]
fn superseding_across_authors_is_held_to_the_new_authors_cap() {
    let mut s = setup();
    let me = s.w.member();
    let tara = World::agent(&talk(&s.w, &s.tara));
    let owners = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Your table", "By the window.")));
    for n in 0..ASSISTANT_NOTES_PER_CONTACT_ACTIVE_MOST {
        s.w.ok(tara.clone(), note(AssistantNoteScope::WithOwner, None, &format!("Note {n}"), "x"));
    }
    let over = s.w.refused(
        tara.clone(),
        Command::AssistantNoteWrite(AssistantNoteWrite { scope: AssistantNoteScope::WithOwner, contact_id: None, title: "Mine now".into(), body: "x".into(), supersedes: Some(owners.clone()), ..Default::default() }),
    );
    assert!(matches!(&over, Rejected::Invalid { reason } if reason.contains("50")), "{over:?}");
    assert_eq!(s.w.store.find::<AssistantNoteRow>(owners.as_str()).unwrap().unwrap().status, AssistantNoteStatus::Active, "nothing settled");
    // Its own, superseded within its side: no room needed.
    let first = s.w.store.all::<AssistantNoteRow>().unwrap().into_iter().find(|n| n.author_contact_id.as_ref() == Some(&s.tara)).unwrap().id;
    s.w.ok(tara, Command::AssistantNoteWrite(AssistantNoteWrite { scope: AssistantNoteScope::WithOwner, contact_id: None, title: "Again".into(), body: "x".into(), supersedes: Some(first), ..Default::default() }));
}

// ------------------------------------------------- Step 4 (Review 1)

fn fine_tune_caps(w: &mut World, id: &ContactId, caps: Capabilities) {
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: id.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } }));
}

fn text_to(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

/// The member writes in `thread` and its turn starts.
fn running(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), text_to(thread, "look into the bill"));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
}

fn listed_notes(w: &World, thread: &ThreadId) -> HashSet<String> {
    w.store.assistant_notes_list(&World::agent(thread), &AssistantNoteListArgs::default()).map(|notes| notes.into_iter().map(|n| n.id.to_string()).collect()).unwrap_or_default()
}

fn routine_run(w: &mut World, routine: &RoutineId, title: &str) -> ThreadId {
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    made(&w.ok(Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, title))))
}

/// P1-3: of the owner's, a contact's conversation shares his assistant
/// thread alone: never a helper under it, a run of his routine, nor a run
/// of a routine proposed in his thread, across what it reads (rows, the
/// index, Memory by name) and whom it asks.
#[test]
fn the_owners_side_of_the_circle_is_his_assistant_thread_alone() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    running(&mut s.w, &mine);
    let helper: ThreadId = made(&s.w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: mine.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap());
    let his: RoutineId = made(&s.w.ok(
        s.w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert { routine: None, name: "Bill reminder".into(), owner: None, line: "imessage".into(), when: RoutineWhen::Manual, text: "Remind me to pay the bill".into(), on: true, model: None, harness: None, effort: None, target: None, to: None, speed: None }),
    ));
    let run = routine_run(&mut s.w, &his, "Bill reminder");
    let proposal = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Pelican check".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Check the pelican gate".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let applied = s.w.ok(World::agent(&mine), Command::RoutinePropose(proposal));
    let Output::Raised { ask: raised } = &applied.output else { panic!("a proposal is asked: {:?}", applied.output) };
    s.w.ok(s.w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: raised.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
    let proposed = s.w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Pelican check").unwrap().id;
    let proposed_run = routine_run(&mut s.w, &proposed, "Pelican check");
    for (thread, title) in [(&mine, "Mine"), (&helper, "His helper"), (&run, "His routine"), (&proposed_run, "Proposed routine")] {
        s.w.ok(s.w.member(), register(thread, title));
    }
    let hers = held(&s.w, &tara);
    assert!(!hers.contains(&mine), "his assistant thread is the circle's");
    let args = ThreadsIndexArgs { all_projects: true, limit: 200, ..ThreadsIndexArgs::default() };
    let listed: Vec<ThreadId> = s.w.store.threads_index(&World::agent(&tara), &args, s.w.now).unwrap().threads.into_iter().map(|e| e.thread).collect();
    let missing = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    let none = s.w.refused(World::agent(&tara), ask(&missing, "x"));
    for theirs in [&helper, &run, &proposed_run] {
        assert!(hers.contains(theirs), "Tara reads {theirs}");
        assert!(!listed.contains(theirs), "the index lists {theirs} to Tara");
        assert!(!s.w.store.recall_passes(&World::agent(&tara), theirs, &RecallFilter::default()).unwrap(), "Memory reads {theirs} to Tara");
        let refused = s.w.refused(World::agent(&tara), ask(theirs, "x"));
        assert_eq!(refused.to_string().replace(theirs.as_str(), "<id>"), none.to_string().replace(missing.as_str(), "<id>"), "an oracle: {refused}");
    }
    assert!(listed.contains(&mine) && s.w.store.recall_passes(&World::agent(&tara), &mine, &RecallFilter::default()).unwrap());
}

/// P1-1: a contact's conversation asks the owner's side only where its
/// agent-to-agent is on; its question waits in the queue, never put into a
/// turn the owner directed, which keeps his word.
#[test]
fn a_contacts_question_to_the_owner_needs_agent_to_agent_and_never_steers() {
    let mut s = setup();
    let (tara, rae, mine) = (talk(&s.w, &s.tara), talk(&s.w, &s.rae), owners_assistant(&s.w));
    let no_a2a = Capabilities { a2a_enabled: false, ..Capabilities::preset(Tier::Trusted).unwrap() };
    fine_tune_caps(&mut s.w, &s.tara, no_a2a);
    assert!(matches!(s.w.refused(World::agent(&tara), ask(&mine, "What did Rae say?")), Rejected::NotAllowed { .. }));
    s.w.ok(World::agent(&tara), ask(&rae, "Still on for Friday?"));
    // The owner may still ask her.
    s.w.ok(World::agent(&mine), ask(&tara, "Did you book?"));
    set_tier(&mut s.w, &s.tara, Tier::Trusted);
    running(&mut s.w, &mine);
    let before = s.w.store.find::<Thread>(mine.as_str()).unwrap().unwrap();
    assert_eq!(before.state, ThreadState::Running, "the premise: his turn runs");
    s.w.ok(World::agent(&tara), ask(&mine, "Can you book the table?"));
    let after = s.w.store.find::<Thread>(mine.as_str()).unwrap().unwrap();
    let question = after.peer_questions.iter().find(|q| q.from == tara).expect("asked").id.clone();
    assert!(after.queued.iter().any(|m| m.id == question), "queued, not steered");
    assert_eq!((after.directed_by.clone(), after.turn.clone()), (before.directed_by.clone(), before.turn.clone()), "his turn keeps his word");
    // Tara walled off before he answers: his answer does not go back.
    set_tier(&mut s.w, &s.tara, Tier::ReadOnly);
    assert!(matches!(s.w.refused(World::agent(&mine), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Booked.".into() })), Rejected::NotAllowed { .. }));
}

/// P1-2: a contact whose hive mind is turned off, or to the owner alone,
/// leaves every other conversation's notes (written by them or about
/// them) at once, in the list and the curated tier alike.
#[test]
fn a_contacts_notes_leave_the_circle_once_its_hive_mind_narrows() {
    let mut s = setup();
    let me = s.w.member();
    let (rae, wren) = (talk(&s.w, &s.rae), talk(&s.w, &s.wren));
    let by_rae = note_of(&s.w.ok(World::agent(&rae), note(AssistantNoteScope::TrustedCircle, None, "Quokka surprise", "Planning Tara's quokka surprise.")));
    let about_rae = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, Some(&s.rae), "Quokka gift", "Rae's quokka gift budget.")));
    for narrowed in [AssistantHiveMindMode::Off, AssistantHiveMindMode::WithOwner] {
        set_tier(&mut s.w, &s.rae, Tier::Trusted);
        let (list, found_now) = (listed_notes(&s.w, &wren), found(&s.w, &wren, "quokka"));
        for id in [&by_rae, &about_rae] {
            assert!(list.contains(id.as_str()) && found_now.contains(id.as_str()), "the premise, {narrowed:?}: {id}");
        }
        fine_tune(&mut s.w, &s.rae, narrowed, false);
        let (list, found_now) = (listed_notes(&s.w, &wren), found(&s.w, &wren, "quokka"));
        for id in [&by_rae, &about_rae] {
            assert!(!list.contains(id.as_str()), "{narrowed:?}: Wren's list keeps {id}");
            assert!(!found_now.contains(id.as_str()), "{narrowed:?}: Wren finds {id}");
        }
        assert!(listed_notes(&s.w, &owners_assistant(&s.w)).contains(by_rae.as_str()), "the owner reads it whole");
    }
}

/// P2-1: a group with anyone walled among its people (read only, kept
/// private, no contact at all) is out of the circle both ways: no one
/// reads it, and it reads its own conversations alone.
#[test]
fn a_group_with_a_walled_person_is_out_of_the_circle_both_ways() {
    let mut s = setup();
    let place = s.place.clone();
    let tara = talk(&s.w, &s.tara);
    let with_rory = group(&mut s.w, &place, "grp-rory", &[TARA, RORY], Tier::Trusted);
    let with_stranger = group(&mut s.w, &place, "grp-stranger", &[TARA, "+15550199"], Tier::Trusted);
    let with_rae = group(&mut s.w, &place, "grp-rae", &[TARA, RAE], Tier::Trusted);
    let hers = recalls(&s.w, &tara).unwrap();
    assert!(hers.contains(with_rae.as_str()), "the premise: a group of trusted people is the circle's");
    for walled in [&with_rory, &with_stranger] {
        assert!(!hers.contains(walled.as_str()), "{walled} is in Tara's circle");
        assert_eq!(recalls(&s.w, &talk(&s.w, walled)), Some(ids(&[walled])), "{walled} reads beyond its own");
    }
    fine_tune(&mut s.w, &s.rae, AssistantHiveMindMode::TrustedCircle, true);
    assert!(!recalls(&s.w, &tara).unwrap().contains(with_rae.as_str()), "a group with a private person leaves the circle");
    assert_eq!(recalls(&s.w, &talk(&s.w, &with_rae)), Some(ids(&[&with_rae])));
}

/// P2-3: a turn a peer's question started on a contact's conversation
/// answers the thread that asked, and sends nothing on the contact's line.
#[test]
fn a_peer_asked_turn_sends_nothing_on_the_contacts_line() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    // What waited from her before (her first words) is let go, so the
    // question heads her queue.
    for waiting in s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap().queued {
        s.w.ok(s.w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: tara.clone(), message: waiting.id }));
    }
    s.w.ok(World::agent(&mine), ask(&tara, "Did Tara confirm dinner?"));
    s.w.hub(Command::HubTurnWanted(TurnWanted { thread: tara.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert_eq!((row.state, row.turn_by.clone()), (ThreadState::Running, Some(World::agent(&mine))), "the premise: the question's turn");
    assert!(row.turn_reply_on.is_none(), "bound to no line: {:?}", row.turn_reply_on);
    let send = Command::ChannelSend(ChannelSend { channel: None, to: None, messages: vec!["Hi Tara".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() });
    assert!(matches!(s.w.refused(World::agent(&tara), send), Rejected::NotAllowed { .. }));
    let question = row.peer_questions[0].id.clone();
    s.w.ok(World::agent(&tara), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "She confirmed.".into() }));
}

/// M2 and M6: a contact kept for a sealed project shares no circle from an
/// open conversation; a contact's helper asks no peer.
#[test]
fn a_sealed_contact_shares_nothing_and_a_helper_asks_no_peer() {
    let mut s = setup();
    let me = s.w.member();
    let (tara, rae) = (talk(&s.w, &s.tara), talk(&s.w, &s.rae));
    let helper: ThreadId = made(&s.w.ok(World::agent(&tara), Command::ThreadCreate(ThreadCreate { first_message: Some("Look up the ferry times".into()), ..new_thread(None, "Look it up") })));
    assert!(s.w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().parent.is_some(), "the premise: her helper");
    assert!(matches!(s.w.refused(World::agent(&helper), ask(&rae, "x")), Rejected::NotAllowed { .. } | Rejected::NotFound { .. }));
    let vault = s.w.project("Vault");
    let sealed: CompartmentId = made(&s.w.ok(me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault wall".into(), sealed: true })));
    s.w.ok(me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    s.w.ok(me.clone(), Command::ContactUpdate(ContactUpdate { contact: s.tara.clone(), name: None, addresses: None, place: None, projects: Some(vec![vault]), cards_public_links: None }));
    assert_eq!(recalls(&s.w, &tara), Some(ids(&[&s.tara])), "kept for a sealed project: her own alone");
    assert!(s.w.store.assistant_circle_reach(&World::agent(&tara)).unwrap().is_none());
    assert!(!recalls(&s.w, &rae).unwrap().contains(s.tara.as_str()), "nor in anyone's circle");
}

// ------------------------------------------------ Step 4b (Review 2)

/// P2-R2-2 and M-R2-1: a group with a walled person (read only, a
/// stranger, private, or kept for a sealed project) reads none of the
/// owner's circle notes, by list, curated search (and so HM-6) or the note
/// tools; a group whose person is there under two handles is not walled.
#[test]
fn a_walled_group_reads_no_circle_note_and_a_second_handle_walls_nothing() {
    let mut s = setup();
    let me = s.w.member();
    let place = s.place.clone();
    let circle = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, None, "Quokka circle plan", "The quokka trip is on Sunday.")));
    let with_rory = group(&mut s.w, &place, "grp-rory", &[TARA, RORY], Tier::Trusted);
    let with_stranger = group(&mut s.w, &place, "grp-stranger", &[TARA, "+15550199"], Tier::Trusted);
    const TARA2: &str = "+15550112";
    let addresses = vec![Address { channel: "imessage".into(), address: TARA.into(), kind: Some("phone".into()) }, Address { channel: "imessage".into(), address: TARA2.into(), kind: Some("phone".into()) }];
    s.w.ok(me.clone(), Command::ContactUpdate(ContactUpdate { contact: s.tara.clone(), name: None, addresses: Some(addresses), place: None, projects: None, cards_public_links: None }));
    let twice = group(&mut s.w, &place, "grp-twice", &[TARA, TARA2, RAE], Tier::Trusted);
    let twices = talk(&s.w, &twice);
    assert!(listed_notes(&s.w, &twices).contains(circle.as_str()), "one person under two handles walls nothing");
    assert!(found(&s.w, &twices, "quokka").contains(circle.as_str()));
    for walled in [&with_rory, &with_stranger] {
        let theirs = talk(&s.w, walled);
        assert!(listed_notes(&s.w, &theirs).is_empty(), "{walled} lists circle notes");
        assert!(s.w.store.assistant_circle_reach(&World::agent(&theirs)).unwrap().is_none(), "{walled} reaches the curated circle (and HM-6)");
        assert!(s.w.send(World::agent(&theirs), note(AssistantNoteScope::TrustedCircle, None, "x", "x")).is_err(), "{walled} writes a circle note");
    }
    // Rae kept for a sealed project walls the group she is in.
    let vault = s.w.project("Vault");
    let sealed: CompartmentId = made(&s.w.ok(me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault wall".into(), sealed: true })));
    s.w.ok(me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    s.w.ok(me, Command::ContactUpdate(ContactUpdate { contact: s.rae.clone(), name: None, addresses: None, place: None, projects: Some(vec![vault]), cards_public_links: None }));
    assert!(listed_notes(&s.w, &twices).is_empty(), "a person kept for a sealed project walls the group");
    assert!(!recalls(&s.w, &talk(&s.w, &s.tara)).unwrap().contains(twice.as_str()));
}

fn a2a_message(applied: &Applied) -> A2aId {
    made(applied)
}

/// A turn of a contact's conversation the owner's agent-to-agent started
/// (its reply, or a message to their agent) tells them on their line.
fn a_turn_of_it_sends(w: &mut World, tara: &ThreadId, mine: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: tara.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert_eq!((row.state, row.turn_by.clone()), (ThreadState::Running, Some(World::agent(mine))), "the premise: the owner's message's turn");
    assert!(row.turn_reply_on.is_some(), "bound to her line");
    w.ok(World::agent(tara), Command::ChannelSend(ChannelSend { channel: None, to: None, messages: vec!["Yes, 8pm is booked.".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() }));
}

fn let_go_of_what_waits(w: &mut World, thread: &ThreadId) {
    for waiting in w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued {
        w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: waiting.id }));
    }
}

/// P1-R2-1: the owner's agent-to-agent reply (`replied`) reaching a
/// contact's idle conversation, and a message to their agent, start a turn
/// that tells them on their line; only a peer's question's turn sends
/// nothing (`a_peer_asked_turn_sends_nothing_on_the_contacts_line`).
#[test]
fn the_owners_agent_to_agent_reply_and_message_are_told_on_the_contacts_line() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    let asked = s.w.ok(World::agent(&tara), Command::AssistantA2aSend(A2aSend { id: None, to: None, on_behalf: None, kind: A2aKind::Request, text: "Can I book 8pm?".into(), urgent: false, spend: None }));
    let message = a2a_message(&asked);
    let_go_of_what_waits(&mut s.w, &tara);
    s.w.ok(World::agent(&mine), Command::AssistantA2aReply(A2aReply { message, decision: A2aState::Replied, text: "Yes, book 8pm.".into() }));
    a_turn_of_it_sends(&mut s.w, &tara, &mine);

    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    let_go_of_what_waits(&mut s.w, &tara);
    s.w.ok(World::agent(&mine), Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Contact { contact: s.tara.clone() }), on_behalf: None, kind: A2aKind::Request, text: "Ask Tara about Friday.".into(), urgent: false, spend: None }));
    a_turn_of_it_sends(&mut s.w, &tara, &mine);
}

// ----------------------------------------------- Step 4c (Review 2b)

/// A peer-asked turn on Tara's conversation, running: the owner's
/// assistant asked, and nothing else waits.
fn peer_asked_turn(w: &mut World, tara: &ThreadId, mine: &ThreadId) -> Thread {
    let_go_of_what_waits(w, tara);
    w.ok(World::agent(mine), ask(tara, "Did Tara confirm dinner?"));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: tara.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert!(row.state == ThreadState::Running && row.peer_turn && row.turn_reply_on.is_none(), "the premise: a peer-asked turn: {row:?}");
    row
}

fn hi_tara() -> Command {
    Command::ChannelSend(ChannelSend { channel: None, to: None, messages: vec!["Got it, 8pm.".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() })
}

/// A peer-asked turn changes nothing on her line either: a message her
/// conversation sent before is neither edited nor taken back in it, and is
/// once a turn of her own runs.
#[test]
fn a_peer_asked_turn_edits_and_takes_back_nothing_on_the_line() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    s.w.hub(Command::HubChannelDelivered(ChannelDelivered { channel: "imessage".into(), thread: Some(tara.clone()), send: "t-send".into(), sent: 1, to: Some(at(TARA)), ids: vec!["out-1".into()], previews: Vec::new() })).unwrap();
    let changes = || [Command::ChannelEdit(ChannelEdit { message_id: "out-1".into(), text: "Friday is off".into(), choices: Vec::new() }), Command::ChannelUnsend(ChannelUnsend { message_id: "out-1".into() })];
    let walled = |refused: &Rejected| matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("answers another thread's question");
    for change in changes() {
        let refused = s.w.refused(World::agent(&tara), change);
        assert!(!walled(&refused), "the premise: no wall outside that turn: {refused:?}");
    }
    peer_asked_turn(&mut s.w, &tara, &mine);
    for change in changes() {
        let refused = s.w.refused(World::agent(&tara), change);
        assert!(walled(&refused), "{refused:?}");
    }
}

/// P2-R2b-1 (a): Tara writing on her line while a peer's question runs on
/// her conversation is never put into that turn: her words wait for a turn
/// of their own, bound to her line, which answers her there.
#[test]
fn a_contacts_words_during_a_peer_asked_turn_get_their_own_turn_on_the_line() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    let row = peer_asked_turn(&mut s.w, &tara, &mine);
    s.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at(TARA), "Yes, 8pm works", 9)));
    let now = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert!(now.queued.iter().any(|m| m.text.contains("8pm works")), "her words wait in the queue: {:?}", now.queued);
    assert!(now.peer_turn && now.turn == row.turn, "the peer-asked turn goes on, nothing put into it");
    assert!(matches!(s.w.refused(World::agent(&tara), hi_tara()), Rejected::NotAllowed { .. }));
    let question = now.peer_questions[0].id.clone();
    s.w.ok(World::agent(&tara), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "She confirmed.".into() }));
    s.w.hub(Command::HubTurnEnd(TurnEnd { thread: tara.clone(), turn: row.turn.clone(), how: HowEnded::Completed, reason: None })).unwrap();
    if s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap().state != ThreadState::Running {
        s.w.hub(Command::HubTurnWanted(TurnWanted { thread: tara.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    }
    let hers = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert!(hers.state == ThreadState::Running && !hers.peer_turn && hers.turn_reply_on.is_some(), "her own turn, on her line: {hers:?}");
    s.w.ok(World::agent(&tara), hi_tara());
}

/// P2-R2b-1 (b): a peer-asked turn cut short is carried on as one still:
/// bound to no line, sending on none.
#[test]
fn a_peer_asked_turn_carried_on_still_sends_nothing_on_the_line() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    let row = peer_asked_turn(&mut s.w, &tara, &mine);
    let took = row.queued[0].id.clone();
    s.w.hub(Command::HubQueuedSent(QueuedOne { thread: tara.clone(), message: took })).unwrap();
    s.w.hub(Command::HubTurnCut(TurnCut { thread: tara.clone(), turn: row.turn.clone().unwrap(), reason: "its node went down".into() })).unwrap();
    s.w.hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(tara.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) })).unwrap();
    if s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap().state != ThreadState::Running {
        s.w.hub(Command::HubTurnWanted(TurnWanted { thread: tara.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    }
    let carried = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert_eq!(carried.state, ThreadState::Running, "the premise: carried on: {carried:?}");
    assert!(carried.peer_turn && carried.turn_reply_on.is_none(), "a carried peer-asked turn binds no line: {carried:?}");
    assert!(matches!(s.w.refused(World::agent(&tara), hi_tara()), Rejected::NotAllowed { .. }));
}

/// P2-R2c-1: the owner's agent-to-agent reply reaching a contact's
/// conversation while a peer's question runs there is queued, never put
/// into that turn; once it ends, the reply runs a turn of its own bound to
/// the contact's line, and tells them there.
#[test]
fn an_agent_to_agent_reply_during_a_peer_asked_turn_waits_for_its_own_turn() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    let asked = s.w.ok(World::agent(&tara), Command::AssistantA2aSend(A2aSend { id: None, to: None, on_behalf: None, kind: A2aKind::Request, text: "Can I book 8pm?".into(), urgent: false, spend: None }));
    let message = a2a_message(&asked);
    let row = peer_asked_turn(&mut s.w, &tara, &mine);
    s.w.ok(World::agent(&mine), Command::AssistantA2aReply(A2aReply { message, decision: A2aState::Replied, text: "Yes, book 8pm.".into() }));
    let now = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert!(now.queued.iter().any(|m| m.text.contains("book 8pm")), "the reply waits in the queue: {:?}", now.queued);
    assert!(now.peer_turn && now.turn == row.turn, "the peer-asked turn goes on, nothing put into it");
    let question = now.peer_questions[0].id.clone();
    s.w.ok(World::agent(&tara), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Not yet.".into() }));
    s.w.hub(Command::HubTurnEnd(TurnEnd { thread: tara.clone(), turn: row.turn.clone(), how: HowEnded::Completed, reason: None })).unwrap();
    a_turn_of_it_sends(&mut s.w, &tara, &mine);
    assert!(!s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap().peer_turn);
}

/// P2-R2d-1: a wake Tara's conversation set, firing while a peer's question
/// runs there, is queued (never steered, never lost); once that turn
/// ends, it runs a turn of its own, bound to her line, which tells her.
#[test]
fn a_wake_firing_during_a_peer_asked_turn_waits_for_its_own_turn() {
    let mut s = setup();
    let (tara, mine) = (talk(&s.w, &s.tara), owners_assistant(&s.w));
    let due = s.w.now + 60_000;
    s.w.ok(World::agent(&tara), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: tara.clone() }, due_at: Some(due), event: None }));
    let row = peer_asked_turn(&mut s.w, &tara, &mine);
    s.w.pass(120_000);
    let _ = s.w.tick();
    let now = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert!(now.queued.iter().any(|m| matches!(m.by, Actor::Hub)), "the wake waits in the queue: {:?}", now.queued);
    assert!(now.peer_turn && now.turn == row.turn, "the peer-asked turn goes on, nothing put into it");
    let question = now.peer_questions[0].id.clone();
    s.w.ok(World::agent(&tara), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Not yet.".into() }));
    s.w.hub(Command::HubTurnEnd(TurnEnd { thread: tara.clone(), turn: row.turn.clone(), how: HowEnded::Completed, reason: None })).unwrap();
    if s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap().state != ThreadState::Running {
        s.w.hub(Command::HubTurnWanted(TurnWanted { thread: tara.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    }
    let woke = s.w.store.find::<Thread>(tara.as_str()).unwrap().unwrap();
    assert!(woke.state == ThreadState::Running && !woke.peer_turn && woke.turn_reply_on.is_some(), "the wake's own turn, on her line: {woke:?}");
    s.w.ok(World::agent(&tara), hi_tara());
}
