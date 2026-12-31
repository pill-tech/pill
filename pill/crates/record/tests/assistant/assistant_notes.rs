//! Shared assistant notes (Assistant Hive Mind S1, schema 16): what the
//! owner's assistant and the conversations that share its hive mind keep
//! for one another. Who keeps, reads, supersedes and settles which follows
//! the access matrix: the owner's side every note; a Trusted circle
//! conversation the circle's and those kept with it; a `with_owner` one
//! those kept with it alone; a read-only, blocked or work thread none.
//! Every refusal of a note or contact the caller may not reach is given in
//! the words of one that is not there.
//!
//! Run with `cargo test -p pill-record --test assistant assistant_notes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CuratedReach, SqliteStore, StoreError};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const LINE_PHONE: &str = "+15550999";
const TARA: &str = "+15550111";
const RORY: &str = "+15550122";
const RAE: &str = "+15550133";
const BO: &str = "+15550144";
/// A contact id no row has.
const NOBODY: &str = "ctc_01JD0000000000000000000099";
/// A note id no row has.
const NO_NOTE: &str = "ano_01JD0000000000000000000099";
const GWS: &str = "dev.pill.google-workspace";

fn at(address: &str) -> ChannelAddress {
    ChannelAddress { kind: "phone".into(), address: address.into() }
}

struct S {
    w: World,
    place: PlaceId,
    you: ContactId,
    tara: ContactId,
    rory: ContactId,
    rae: ContactId,
    bo: ContactId,
    trusted_group: ContactId,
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

fn setup() -> S {
    setup_in(World::new())
}

fn setup_in(mut w: World) -> S {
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
    w.ok(w.member(), Command::AssistantContactBlock(ContactBlock { contact: Some(bo.clone()), request: None }));
    let trusted_group = group(&mut w, &place, "grp-trusted", &[TARA, OWNER_PHONE, RAE], Tier::Trusted);
    S { w, place, you, tara, rory, rae, bo, trusted_group }
}

/// A contact's conversation: the thread its line opened for it.
fn conversation(w: &World, contact: &ContactId) -> Actor {
    let row = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Channel { contact: c, .. } if c == contact) || t.assistant.as_ref().is_some_and(|tag| tag.contact_id == *contact))
        .expect("their conversation");
    World::agent(&row.id)
}

fn owners_assistant(w: &World) -> Actor {
    World::agent(&w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap())
}

fn nobody() -> ContactId {
    ContactId::parse(NOBODY).unwrap()
}

fn no_note() -> AssistantNoteId {
    AssistantNoteId::parse(NO_NOTE).unwrap()
}

fn fine_tune(w: &mut World, id: &ContactId, hive_mind: AssistantHiveMindMode, private: bool) {
    let caps = Capabilities { hive_mind: Some(hive_mind), private_from_contacts: private, ..Capabilities::preset(Tier::Trusted).unwrap() };
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: id.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } }));
}

fn note(scope: AssistantNoteScope, contact: Option<&ContactId>, title: &str, body: &str) -> Command {
    Command::AssistantNoteWrite(AssistantNoteWrite { scope, contact_id: contact.cloned(), title: title.into(), body: body.into(), ..Default::default() })
}

fn superseding(scope: AssistantNoteScope, contact: Option<&ContactId>, old: &AssistantNoteId, title: &str) -> Command {
    Command::AssistantNoteWrite(AssistantNoteWrite { scope, contact_id: contact.cloned(), title: title.into(), body: format!("{title}, in its place."), supersedes: Some(old.clone()), ..Default::default() })
}

fn settle(id: &AssistantNoteId) -> Command {
    Command::AssistantNoteResolve(AssistantNoteResolve { id: id.clone() })
}

fn note_of(applied: &Applied) -> AssistantNoteId {
    match &applied.output {
        Output::AssistantNote { id, .. } => id.clone(),
        other => panic!("not a note: {other:?}"),
    }
}

fn row(w: &World, id: &AssistantNoteId) -> AssistantNoteRow {
    w.store.find::<AssistantNoteRow>(id.as_str()).unwrap().unwrap_or_else(|| panic!("no note {id}"))
}

fn listed(w: &World, actor: &Actor, args: AssistantNoteListArgs) -> Result<Vec<AssistantNoteId>, StoreError> {
    w.store.assistant_notes_list(actor, &args).map(|notes| notes.into_iter().map(|n| n.id).collect())
}

fn active(w: &World, actor: &Actor) -> Vec<AssistantNoteId> {
    let mut ids = listed(w, actor, AssistantNoteListArgs::default()).unwrap();
    ids.sort();
    ids
}

fn sorted(mut ids: Vec<AssistantNoteId>) -> Vec<AssistantNoteId> {
    ids.sort();
    ids
}

fn refused(err: StoreError) -> Rejected {
    match err {
        StoreError::Refused(rejected) => *rejected,
        other => panic!("not refused: {other:?}"),
    }
}

/// A refusal's words with one id read as another: the same words for a
/// row there and one not, so nothing says which.
fn same_words(a: &Rejected, a_id: &str, b: &Rejected, b_id: &str) {
    assert_eq!(a.to_string().replace(a_id, "<id>"), b.to_string().replace(b_id, "<id>"), "an oracle: {a} / {b}");
}

// ------------------------------------------------------------- the owner

#[test]
fn the_owners_side_keeps_notes_of_every_scope_and_names_whom_a_with_owner_note_is_with() {
    let mut s = setup();
    let me = s.w.member();
    let mine = owners_assistant(&s.w);
    let private = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::OwnerOnly, None, "Gift for Tara", "A watch, keep it quiet.")));
    let circle = note_of(&s.w.ok(mine.clone(), note(AssistantNoteScope::TrustedCircle, None, "Dinner Friday", "Table for four at 8.\n\nTara books it.")));
    let with_tara = note_of(&s.w.ok(mine.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Tara's flight", "Lands at 6.")));
    let kept = row(&s.w, &circle);
    assert_eq!((kept.scope, kept.status, kept.body.as_str()), (AssistantNoteScope::TrustedCircle, AssistantNoteStatus::Active, "Table for four at 8.\n\nTara books it."));
    let Actor::Thread { thread } = &mine else { unreachable!() };
    assert_eq!((kept.author_thread.as_ref(), kept.author_contact_id.as_ref()), (Some(thread), None), "the owner's side writes as no contact");
    assert_eq!(row(&s.w, &private).author_thread, None, "the member writes from no thread");
    assert_eq!(row(&s.w, &with_tara).contact_id.as_ref(), Some(&s.tara));
    // The owner's side reads every one.
    assert_eq!(active(&s.w, &me), sorted(vec![private.clone(), circle.clone(), with_tara.clone()]));
    assert_eq!(active(&s.w, &mine), sorted(vec![private, circle, with_tara]));
    // `with_owner` names whom: never left out, never the owner alone, never
    // one blocked; one not there is not found.
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::WithOwner, None, "x", "x")), Rejected::Invalid { .. }));
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.you), "x", "x")), Rejected::Invalid { .. }));
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.bo), "x", "x")), Rejected::NotAllowed { .. }));
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::WithOwner, Some(&nobody()), "x", "x")), Rejected::NotFound { .. }));
    // Words held to clean lines and their limits.
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::OwnerOnly, None, &"t".repeat(121), "x")), Rejected::Invalid { .. }));
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::OwnerOnly, None, "t", &"b".repeat(1_201))), Rejected::Invalid { .. }));
    assert!(matches!(s.w.refused(me.clone(), note(AssistantNoteScope::OwnerOnly, None, " \u{200B} ", "x")), Rejected::Invalid { .. }));
}

// ------------------------------------------------------------- contacts

#[test]
fn a_trusted_conversation_keeps_circle_notes_and_its_own_never_the_owners_alone() {
    let mut s = setup();
    let tara = conversation(&s.w, &s.tara);
    let circle = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "Bringing dessert", "Tiramisu for Friday.")));
    let kept = row(&s.w, &circle);
    let Actor::Thread { thread } = &tara else { unreachable!() };
    assert_eq!((kept.author_contact_id.as_ref(), kept.author_thread.as_ref(), kept.author_channel.as_deref()), (Some(&s.tara), Some(thread), Some("imessage")), "who wrote it and from which line");
    // A `with_owner` note is kept with its own contact, named or not.
    let own = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::WithOwner, None, "Pick me up", "At the airport, 6pm.")));
    assert_eq!(row(&s.w, &own).contact_id.as_ref(), Some(&s.tara));
    s.w.ok(tara.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Named my own", "x"));
    // Never the owner's alone; never about another contact, there or not,
    // refused alike before either is looked for.
    assert!(matches!(s.w.refused(tara.clone(), note(AssistantNoteScope::OwnerOnly, None, "x", "x")), Rejected::NotAllowed { .. }));
    let other = s.w.refused(tara.clone(), note(AssistantNoteScope::WithOwner, Some(&s.rae), "x", "x"));
    let none = s.w.refused(tara.clone(), note(AssistantNoteScope::WithOwner, Some(&nobody()), "x", "x"));
    same_words(&other, s.rae.as_str(), &none, NOBODY);
    let other = s.w.refused(tara.clone(), note(AssistantNoteScope::TrustedCircle, Some(&s.rae), "x", "x"));
    let none = s.w.refused(tara.clone(), note(AssistantNoteScope::TrustedCircle, Some(&nobody()), "x", "x"));
    same_words(&other, s.rae.as_str(), &none, NOBODY);
    // A trusted group keeps circle notes too.
    let group = conversation(&s.w, &s.trusted_group);
    let from_group = note_of(&s.w.ok(group, note(AssistantNoteScope::TrustedCircle, None, "Group plan", "Meet at the pier.")));
    assert_eq!(row(&s.w, &from_group).author_contact_id.as_ref(), Some(&s.trusted_group));
}

#[test]
fn a_read_only_blocked_or_work_thread_keeps_and_reads_no_note() {
    let mut s = setup();
    let me = s.w.member();
    s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, None, "Dinner Friday", "Table for four."));
    // Read only: the record refuses it the command, and the read.
    let rory = conversation(&s.w, &s.rory);
    assert!(matches!(s.w.refused(rory.clone(), note(AssistantNoteScope::WithOwner, None, "x", "x")), Rejected::NotAllowed { .. }));
    assert!(matches!(refused(listed(&s.w, &rory, AssistantNoteListArgs::default()).unwrap_err()), Rejected::NotAllowed { .. }));
    // Fine-tuned off: nothing either.
    fine_tune(&mut s.w, &s.rae, AssistantHiveMindMode::Off, false);
    let rae = conversation(&s.w, &s.rae);
    assert!(matches!(s.w.refused(rae.clone(), note(AssistantNoteScope::WithOwner, None, "x", "x")), Rejected::NotAllowed { .. }));
    assert!(matches!(refused(listed(&s.w, &rae, AssistantNoteListArgs::default()).unwrap_err()), Rejected::NotAllowed { .. }));
    // A thread of work, in a project or outside every one.
    let p = s.w.project("Apollo");
    for title in ["Worker", "Home"] {
        let project = if title == "Worker" { Some(&p) } else { None };
        let work = World::agent(&s.w.thread(project, title));
        assert!(matches!(s.w.refused(work.clone(), note(AssistantNoteScope::OwnerOnly, None, "x", "x")), Rejected::NotAllowed { .. }), "{title}");
        assert!(matches!(refused(listed(&s.w, &work, AssistantNoteListArgs::default()).unwrap_err()), Rejected::NotAllowed { .. }), "{title}");
    }
}

#[test]
fn a_conversation_reads_the_notes_its_hive_mind_shares_alone() {
    let mut s = setup();
    let me = s.w.member();
    let private = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::OwnerOnly, None, "Gift", "A watch.")));
    let circle = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, None, "Dinner Friday", "Table for four.")));
    let with_tara = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Tara's flight", "Lands at 6.")));
    let with_rae = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.rae), "Rae's keys", "Under the mat.")));
    // About a read-only person: walled off from every other contact.
    let about_rory = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, Some(&s.rory), "Rory's visit", "Sunday.")));
    let tara = conversation(&s.w, &s.tara);
    assert_eq!(active(&s.w, &tara), sorted(vec![circle.clone(), with_tara.clone()]));
    let rae = conversation(&s.w, &s.rae);
    assert_eq!(active(&s.w, &rae), sorted(vec![circle.clone(), with_rae.clone()]));
    // The owner reads every one.
    assert_eq!(active(&s.w, &me), sorted(vec![private.clone(), circle.clone(), with_tara.clone(), with_rae.clone(), about_rory.clone()]));
    // Filtered by scope and contact.
    assert_eq!(listed(&s.w, &me, AssistantNoteListArgs { scope: Some(AssistantNoteScope::WithOwner), ..Default::default() }).map(sorted).unwrap(), sorted(vec![with_tara.clone(), with_rae.clone()]));
    assert_eq!(listed(&s.w, &me, AssistantNoteListArgs { contact_id: Some(s.rory.clone()), ..Default::default() }).unwrap(), vec![about_rory.clone()]);
    // Tara fine-tuned to share with the owner alone: her own notes alone.
    fine_tune(&mut s.w, &s.tara, AssistantHiveMindMode::WithOwner, false);
    assert_eq!(active(&s.w, &tara), vec![with_tara.clone()]);
    assert!(matches!(s.w.refused(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "x", "x")), Rejected::NotAllowed { .. }));
    // A note it may not read is settled and superseded as one not there.
    for id in [&private, &with_rae, &about_rory, &circle] {
        let theirs = s.w.refused(tara.clone(), settle(id));
        let none = s.w.refused(tara.clone(), settle(&no_note()));
        assert!(matches!(theirs, Rejected::NotFound { .. }), "{theirs:?}");
        same_words(&theirs, id.as_str(), &none, NO_NOTE);
    }
    let _ = (&s.place, &s.you);
}

/// A contact kept private from other contacts shares nothing outward: it
/// keeps no circle note, and what it (or the owner about it) wrote before
/// goes from every other contact's reads; the owner's side reads it whole.
#[test]
fn a_private_contacts_notes_are_the_owners_and_their_own_alone() {
    let mut s = setup();
    let me = s.w.member();
    let rae = conversation(&s.w, &s.rae);
    let before = note_of(&s.w.ok(rae.clone(), note(AssistantNoteScope::TrustedCircle, None, "Rae's party", "Saturday at hers.")));
    let about = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, Some(&s.rae), "Rae's birthday", "The 14th.")));
    let tara = conversation(&s.w, &s.tara);
    assert_eq!(active(&s.w, &tara), sorted(vec![before.clone(), about.clone()]), "the premise: trusted, hers are the circle's");
    fine_tune(&mut s.w, &s.rae, AssistantHiveMindMode::TrustedCircle, true);
    assert!(active(&s.w, &tara).is_empty(), "walled off once private");
    let theirs = s.w.refused(tara.clone(), settle(&before));
    let none = s.w.refused(tara.clone(), settle(&no_note()));
    same_words(&theirs, before.as_str(), &none, NO_NOTE);
    // Rae keeps no circle note now; one with the owner, yes; and still
    // reads the circle's.
    assert!(matches!(s.w.refused(rae.clone(), note(AssistantNoteScope::TrustedCircle, None, "x", "x")), Rejected::NotAllowed { .. }));
    let own = note_of(&s.w.ok(rae.clone(), note(AssistantNoteScope::WithOwner, None, "Just us", "Don't tell Tara.")));
    let from_tara = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "Tara's note", "Hello all.")));
    assert_eq!(active(&s.w, &rae), sorted(vec![before.clone(), about.clone(), own.clone(), from_tara.clone()]));
    assert_eq!(active(&s.w, &me), sorted(vec![before, about, own, from_tara]));
}

// ------------------------------------------------- supersede and settle

#[test]
fn a_note_supersedes_an_active_one_of_its_scope_and_is_settled_once() {
    let mut s = setup();
    let me = s.w.member();
    let tara = conversation(&s.w, &s.tara);
    let first = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "Dinner Friday", "At 8.")));
    let applied = s.w.ok(me.clone(), superseding(AssistantNoteScope::TrustedCircle, None, &first, "Dinner moved"));
    let Output::AssistantNote { id: second, superseded, status, .. } = applied.output.clone() else { panic!("{:?}", applied.output) };
    assert_eq!((superseded.as_ref(), status), (Some(&first), AssistantNoteStatus::Active));
    let old = row(&s.w, &first);
    assert_eq!((old.status, old.superseded_by.as_ref()), (AssistantNoteStatus::Settled, Some(&second)));
    assert_eq!(row(&s.w, &second).supersedes.as_ref(), Some(&first));
    assert_eq!(active(&s.w, &tara), vec![second.clone()], "a settled note is told no more");
    assert_eq!(listed(&s.w, &tara, AssistantNoteListArgs { status: Some(AssistantNoteStatus::Settled), ..Default::default() }).unwrap(), vec![first.clone()]);
    // Never a settled one, nor one of another scope or contact.
    assert!(matches!(s.w.refused(me.clone(), superseding(AssistantNoteScope::TrustedCircle, None, &first, "Again")), Rejected::Invalid { .. }));
    assert!(matches!(s.w.refused(me.clone(), superseding(AssistantNoteScope::OwnerOnly, None, &second, "Moved scope")), Rejected::Invalid { .. }));
    let with_tara = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Flight", "Lands at 6.")));
    assert!(matches!(s.w.refused(me.clone(), superseding(AssistantNoteScope::WithOwner, Some(&s.rae), &with_tara, "Other contact")), Rejected::Invalid { .. }));
    // A contact supersedes no note it may not read: as one not there.
    let private = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::OwnerOnly, None, "Gift", "A watch.")));
    let theirs = s.w.refused(tara.clone(), superseding(AssistantNoteScope::WithOwner, None, &private, "Mine"));
    let none = s.w.refused(tara.clone(), superseding(AssistantNoteScope::WithOwner, None, &no_note(), "Mine"));
    same_words(&theirs, private.as_str(), &none, NO_NOTE);
    // Settled once: the owner's note by the owner (P2-2: a conversation
    // reads it, but calls none of his words done); its own by Tara.
    assert!(matches!(s.w.refused(tara.clone(), settle(&second)), Rejected::NotAllowed { .. }));
    let applied = s.w.ok(me.clone(), settle(&second));
    assert!(matches!(applied.output, Output::AssistantNote { status: AssistantNoteStatus::Settled, .. }));
    assert!(matches!(s.w.refused(me.clone(), settle(&second)), Rejected::Invalid { .. }));
    assert!(active(&s.w, &tara).iter().all(|id| *id != second));
    let mine = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "Bringing dessert", "Tiramisu.")));
    s.w.ok(tara.clone(), settle(&mine));
}

// ------------------------------------------------- memory and retention

#[test]
fn a_note_is_recalled_by_the_owner_alone_with_its_scope_and_successor() {
    let mut s = setup();
    let me = s.w.member();
    let tara = conversation(&s.w, &s.tara);
    let first = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "Quokka outing", "Rottnest island on Sunday.")));
    let owner = CuratedReach { workspace: true, member: true, owner: true, ..CuratedReach::default() };
    let hits = s.w.store.curated_search(&owner, "quokka", &["assistant_note"], None, None, 10).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].kind.as_str(), hits[0].audience.as_str(), hits[0].path.as_deref(), hits[0].row_id.as_str()), ("assistant_note", "owner", Some("trusted_circle"), first.as_str()));
    // Superseded: still found, naming what took its place.
    let second = note_of(&s.w.ok(me.clone(), superseding(AssistantNoteScope::TrustedCircle, None, &first, "Quokka outing moved")));
    let hits = s.w.store.curated_search(&owner, "quokka", &["assistant_note"], None, None, 10).unwrap();
    let old = hits.iter().find(|h| h.row_id == first.as_str()).expect("the superseded note is still found");
    assert_eq!(old.superseded_by.as_deref(), Some(format!("assistant_note:{second}").as_str()));
    // Never a project's reach, nor the member's alone (outside the
    // assistant's conversations).
    let p = s.w.project("Apollo");
    let project = CuratedReach { workspace: true, projects: vec![(p, 0)], thread_role: Some(None), ..CuratedReach::default() };
    assert!(s.w.store.curated_search(&project, "quokka", &["assistant_note"], None, None, 10).unwrap().is_empty());
    let member_only = CuratedReach { workspace: true, member: true, ..CuratedReach::default() };
    assert!(s.w.store.curated_search(&member_only, "quokka", &["assistant_note"], None, None, 10).unwrap().is_empty());
}

#[test]
fn a_notes_words_from_a_retention_bound_integration_go_with_it() {
    let mut s = setup();
    let me = s.w.member();
    let tagged = Command::AssistantNoteWrite(AssistantNoteWrite {
        scope: AssistantNoteScope::TrustedCircle,
        title: "Wombat itinerary".into(),
        body: "From the shared calendar: wombat tour at 10.".into(),
        retention_sources: vec![RetentionSource { integration_id: GWS.into(), profile_id: None, at: 1 }],
        ..Default::default()
    });
    assert!(!s.w.store.retention_tagged().unwrap(), "nothing tagged yet");
    let gone = note_of(&s.w.ok(Actor::Hub, tagged));
    assert!(s.w.store.retention_tagged().unwrap(), "tagged, however young and whoever wrote it");
    let kept = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, None, "Wombat facts", "They sleep a lot.")));
    let owner = CuratedReach { workspace: true, member: true, owner: true, ..CuratedReach::default() };
    assert_eq!(s.w.store.curated_search(&owner, "wombat", &["assistant_note"], None, None, 10).unwrap().len(), 2);
    let done = s.w.ok(Actor::Hub, Command::HubRetentionPurge(RetentionPurge { integration_id: GWS.into(), profile_id: None, before: None, threads: Vec::new(), integration_name: None }));
    let purged = done.events.iter().find(|e| e.kind == EventKind::RetentionPurged).expect("its event");
    assert_eq!(purged.detail["assistant_notes"].as_u64(), Some(1), "{}", purged.detail);
    // Gone from every list and search; its row's words scrubbed in place.
    assert_eq!(active(&s.w, &me), vec![kept.clone()]);
    assert!(s.w.store.find::<AssistantNoteRow>(gone.as_str()).unwrap().is_none());
    let hits = s.w.store.curated_search(&owner, "wombat", &["assistant_note"], None, None, 10).unwrap();
    assert_eq!(hits.iter().map(|h| h.row_id.as_str()).collect::<Vec<_>>(), [kept.as_str()]);
    // Nothing left to purge a second time.
    assert!(!s.w.store.retention_tagged().unwrap(), "its tag went with it");
    let again = s.w.ok(Actor::Hub, Command::HubRetentionPurge(RetentionPurge { integration_id: GWS.into(), profile_id: None, before: None, threads: Vec::new(), integration_name: None }));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
}

// ------------------------------------------------ Step 4 (Review 1) fixes

fn caps_of(w: &World, id: &ContactId) -> (AssistantHiveMindMode, bool) {
    let row = w.store.find::<Contact>(id.as_str()).unwrap().unwrap();
    (row.hive_mind_mode(), row.is_private_from_contacts())
}

/// A Fine-tune choice with privacy on and no `hive_mind` sent.
fn private_without_mode() -> AccessChoice {
    AccessChoice { tier: Tier::Custom, caps: Some(Capabilities { hive_mind: None, private_from_contacts: true, ..Capabilities::preset(Tier::Trusted).unwrap() }), seed: None }
}

/// P1-1 / M7(a): a sent `private_from_contacts: true` is never dropped when
/// `hive_mind` is left out, at each of the three places a Fine-tune choice
/// is taken (a contact's tier, approving into a known contact, a
/// pre-approval); the mode the contact reads with is kept.
#[test]
fn a_sent_privacy_is_kept_when_no_hive_mind_is_sent_wherever_access_is_set() {
    let mut s = setup();
    let me = s.w.member();
    // 1. `assistant.contact.set_tier`.
    let applied = s.w.ok(me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: s.rae.clone(), access: private_without_mode() }));
    assert_eq!(caps_of(&s.w, &s.rae), (AssistantHiveMindMode::TrustedCircle, true));
    assert!(!matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
    let audits = s.w.store.all::<AuditEntry>().unwrap();
    assert!(audits.iter().any(|a| a.summary.contains("Rae") && a.summary.contains("private from other contacts")), "{:?}", audits.iter().map(|a| &a.summary).collect::<Vec<_>>());
    // Left out again, a stored `true` is kept.
    let older = AccessChoice { tier: Tier::Custom, caps: Some(Capabilities { hive_mind: None, private_from_contacts: false, auto_reply: false, ..Capabilities::preset(Tier::Trusted).unwrap() }), seed: None };
    s.w.ok(me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: s.rae.clone(), access: older }));
    assert_eq!(caps_of(&s.w, &s.rae), (AssistantHiveMindMode::TrustedCircle, true));
    // 2. `assistant.contact.approve` into a known contact, its access changed.
    s.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", ChannelAddress { kind: "email".into(), address: "tara@example.test".into() }, "hi", 1)));
    let request = s.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == "tara@example.test").unwrap().id;
    let vm = s.w.isolated_vm();
    s.w.ok(
        me.clone(),
        Command::AssistantContactApprove(ContactApprove { request, access: private_without_mode(), runs_at: Some(vm), name: None, contact: Some(s.tara.clone()), confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: true }),
    );
    assert_eq!(caps_of(&s.w, &s.tara), (AssistantHiveMindMode::TrustedCircle, true));
    // 3. `assistant.contact.update_preapproval`.
    let pre: PreapprovalId = made(&s.w.ok(
        me.clone(),
        Command::AssistantContactPreapprove(PreapprovalCreate { id: None, line: "imessage".into(), handle: Some("+15550177".into()), name_hint: None, note: None, expires_at: None, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(s.place.clone())) }),
    ));
    s.w.ok(me.clone(), Command::AssistantContactUpdatePreapproval(PreapprovalUpdate { preapproval: pre.clone(), handle: None, name_hint: None, note: None, expires_at: None, access: Some(private_without_mode()), runs_at: None }));
    let row = s.w.store.find::<Preapproval>(pre.as_str()).unwrap().unwrap();
    assert_eq!((row.tier, row.caps.hive_mind, row.caps.private_from_contacts), (Tier::Custom, Some(AssistantHiveMindMode::TrustedCircle), true));
}

/// P1-1 / M7(a): a trusted contact kept before the hive mind (no
/// `hive_mind` stored) moved to Fine-tune by a choice that sends none
/// stays in the Trusted circle, never dropped to Fine-tune's `off`.
#[test]
fn a_trusted_contact_from_before_the_hive_mind_keeps_its_circle_when_fine_tuned() {
    let dir = std::env::temp_dir().join(format!("pill-ahm-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut s = setup_in(World::with(SqliteStore::open(&path).unwrap()));
    // Tara as a build before the hive mind kept her: no `hive_mind`.
    drop(std::mem::replace(&mut s.w.store, SqliteStore::in_memory().unwrap()));
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let changed = conn.execute("UPDATE r_contact SET body = json_remove(body, '$.access.caps.hive_mind') WHERE id = ?1", [s.tara.as_str()]).unwrap();
        assert_eq!(changed, 1);
    }
    s.w.store = SqliteStore::open(&path).unwrap();
    let row = s.w.store.find::<Contact>(s.tara.as_str()).unwrap().unwrap();
    assert_eq!((row.caps().hive_mind, row.hive_mind_mode()), (None, AssistantHiveMindMode::TrustedCircle), "the premise: kept before the hive mind");
    let older = AccessChoice { tier: Tier::Custom, caps: Some(Capabilities { hive_mind: None, auto_reply: false, ..Capabilities::preset(Tier::Trusted).unwrap() }), seed: None };
    s.w.ok(s.w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: s.tara.clone(), access: older }));
    let row = s.w.store.find::<Contact>(s.tara.as_str()).unwrap().unwrap();
    assert_eq!((row.tier(), row.caps().hive_mind, row.hive_mind_mode()), (Tier::Custom, Some(AssistantHiveMindMode::TrustedCircle), AssistantHiveMindMode::TrustedCircle));
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// P2-1 / M7(b): a contact's conversations keep at most 50 active notes,
/// counted apart from the owner's and every other contact's: one filled
/// up crowds out no one else, and settling one frees room.
#[test]
fn one_contacts_full_notes_crowd_out_neither_the_owner_nor_another_contact() {
    let mut s = setup();
    let tara = conversation(&s.w, &s.tara);
    let mut first = None;
    for n in 0..ASSISTANT_NOTES_PER_CONTACT_ACTIVE_MOST {
        let id = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::WithOwner, None, &format!("Note {n}"), "x")));
        first.get_or_insert(id);
    }
    let over = s.w.refused(tara.clone(), note(AssistantNoteScope::WithOwner, None, "One more", "x"));
    assert!(matches!(&over, Rejected::Invalid { reason } if reason.contains("50")), "{over:?}");
    // Rae's conversation, the owner's assistant and the member: room each.
    s.w.ok(conversation(&s.w, &s.rae), note(AssistantNoteScope::TrustedCircle, None, "Rae's", "x"));
    s.w.ok(owners_assistant(&s.w), note(AssistantNoteScope::TrustedCircle, None, "The owner's", "x"));
    s.w.ok(s.w.member(), note(AssistantNoteScope::OwnerOnly, None, "The member's", "x"));
    // A superseding note takes its place, and a settled one frees room.
    let first = first.unwrap();
    let next = note_of(&s.w.ok(tara.clone(), superseding(AssistantNoteScope::WithOwner, None, &first, "Note 0, again")));
    s.w.ok(tara.clone(), settle(&next));
    s.w.ok(tara, note(AssistantNoteScope::WithOwner, None, "One more", "x"));
}

/// P2-2 / M7(c): a contact's conversation settles and supersedes only the
/// notes it wrote, or a `with_owner` note kept with it; another's (the
/// owner's, another contact's) it reads but may not call done. A circle
/// note whose author is later made read only or blocked leaves every
/// other contact's reads.
#[test]
fn a_conversation_settles_only_its_own_notes_and_a_walled_authors_leave_the_circle() {
    let mut s = setup();
    let me = s.w.member();
    let tara = conversation(&s.w, &s.tara);
    let rae = conversation(&s.w, &s.rae);
    let owners = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::TrustedCircle, None, "Dinner moved", "To 9pm.")));
    let raes = note_of(&s.w.ok(rae.clone(), note(AssistantNoteScope::TrustedCircle, None, "Rae brings wine", "Two bottles.")));
    let with_tara = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&s.tara), "Your table", "By the window.")));
    let taras = note_of(&s.w.ok(tara.clone(), note(AssistantNoteScope::TrustedCircle, None, "Tara brings bread", "Sourdough.")));
    assert_eq!(active(&s.w, &tara), sorted(vec![owners.clone(), raes.clone(), with_tara.clone(), taras.clone()]));
    for (theirs, whose) in [(&owners, "the owner's"), (&raes, "Rae's")] {
        assert!(matches!(s.w.refused(tara.clone(), settle(theirs)), Rejected::NotAllowed { .. }), "{whose}");
        assert!(matches!(s.w.refused(tara.clone(), superseding(AssistantNoteScope::TrustedCircle, None, theirs, "Mine now")), Rejected::NotAllowed { .. }), "{whose}");
    }
    assert_eq!(row(&s.w, &owners).status, AssistantNoteStatus::Active, "nothing settled");
    s.w.ok(tara.clone(), superseding(AssistantNoteScope::TrustedCircle, None, &taras, "Tara brings rolls"));
    s.w.ok(tara.clone(), settle(&with_tara));
    // Rae made read only, then blocked: her circle note leaves Tara's reads.
    for tier in [Tier::ReadOnly, Tier::Blocked] {
        s.w.ok(me.clone(), Command::AssistantContactSetTier(ContactSetTier { contact: s.rae.clone(), access: AccessChoice::preset(tier) }));
        assert!(!active(&s.w, &tara).contains(&raes), "{tier:?}");
        let theirs = s.w.refused(tara.clone(), settle(&raes));
        let none = s.w.refused(tara.clone(), settle(&no_note()));
        same_words(&theirs, raes.as_str(), &none, NO_NOTE);
        assert!(active(&s.w, &me).contains(&raes), "{tier:?}: the owner reads it whole");
    }
}

/// M7(d): a note about a contact kept for a sealed project is not there
/// to the owner's assistant (the member reads it whole), and a
/// conversation a line's rule routed into a sealed project keeps none.
#[test]
fn sealed_walls_hold_for_shared_notes() {
    let mut s = setup();
    let me = s.w.member();
    let vault = s.w.project("Vault");
    let sealed: CompartmentId = made(&s.w.ok(me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault wall".into(), sealed: true })));
    s.w.ok(me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    let hal: ContactId = made(&s.w.ok(
        me.clone(),
        Command::ContactAdd(ContactAdd { id: None, name: "Hal".into(), addresses: vec![Address { channel: "imessage".into(), address: "+15550188".into(), kind: Some("phone".into()) }], place: None, projects: vec![vault.clone()] }),
    ));
    let about_hal = note_of(&s.w.ok(me.clone(), note(AssistantNoteScope::WithOwner, Some(&hal), "Hal's keys", "In the vault.")));
    let mine = owners_assistant(&s.w);
    assert!(active(&s.w, &me).contains(&about_hal), "the member reads it whole");
    assert!(!active(&s.w, &mine).contains(&about_hal), "not there to the owner's assistant");
    let held = s.w.refused(mine.clone(), settle(&about_hal));
    let none = s.w.refused(mine.clone(), settle(&no_note()));
    same_words(&held, about_hal.as_str(), &none, NO_NOTE);
    let held = s.w.refused(mine.clone(), note(AssistantNoteScope::WithOwner, Some(&hal), "x", "x"));
    let none = s.w.refused(mine.clone(), note(AssistantNoteScope::WithOwner, Some(&nobody()), "x", "x"));
    same_words(&held, hal.as_str(), &none, NOBODY);
    // A trusted conversation a line's rule routed into the sealed project.
    const RINA: &str = "+15550170";
    s.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at(RINA), "hello", 1)));
    s.w.ok(me.clone(), Command::ChannelRuleSet(ChannelRuleSet { channel: "imessage".into(), matches: RINA.into(), project: Some(vault.clone()), place: None, on: true, reply: String::new() }));
    let vault_place = s.w.place("Vault guests", 2);
    s.w.ok(me.clone(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: vault_place.clone() }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![vault.clone()] }, ..Reach::nowhere() }), force: true }));
    let request = s.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == RINA && r.state == RequestState::Waiting).unwrap().id;
    let rina = approve(&mut s.w, &vault_place, &request, Tier::Trusted, Some("Rina"));
    let routed = conversation(&s.w, &rina);
    let Actor::Thread { thread } = &routed else { unreachable!() };
    assert_eq!(s.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.as_ref(), Some(&vault), "the premise: routed into the sealed project");
    let refused_write = s.w.refused(routed.clone(), note(AssistantNoteScope::WithOwner, None, "x", "x"));
    assert!(refused_write.to_string().contains("sealed compartment"), "{refused_write}");
    assert!(refused(listed(&s.w, &routed, AssistantNoteListArgs::default()).unwrap_err()).to_string().contains("sealed compartment"));
}

/// M7(e): a trusted contact's helper keeps notes as that contact (their
/// author, the helper's thread), and once the contact is made read only
/// it keeps none.
#[test]
fn a_contacts_helper_keeps_notes_as_its_contact_and_none_once_read_only() {
    let mut s = setup();
    let tara = conversation(&s.w, &s.tara);
    let Actor::Thread { thread: hers } = &tara else { unreachable!() };
    assert_eq!(s.w.hub(Command::HubTurnWanted(TurnWanted { thread: hers.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output, Output::Started);
    let helper: ThreadId = made(&s.w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: hers.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap());
    let as_helper = World::agent(&helper);
    let kept = note_of(&s.w.ok(as_helper.clone(), note(AssistantNoteScope::TrustedCircle, None, "Found a table", "At Nobu, 8pm.")));
    let kept = row(&s.w, &kept);
    assert_eq!((kept.author_contact_id.as_ref(), kept.author_thread.as_ref()), (Some(&s.tara), Some(&helper)));
    s.w.ok(as_helper.clone(), settle(&kept.id));
    s.w.ok(s.w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: s.tara.clone(), access: AccessChoice::preset(Tier::ReadOnly) }));
    assert!(matches!(s.w.refused(as_helper.clone(), note(AssistantNoteScope::WithOwner, None, "x", "x")), Rejected::NotAllowed { .. }));
    assert!(matches!(refused(listed(&s.w, &as_helper, AssistantNoteListArgs::default()).unwrap_err()), Rejected::NotAllowed { .. }));
}

/// M7(f): a `with_owner` note kept with a group is the group's and the
/// owner's alone: a member's own 1:1 conversation neither reads nor
/// settles it.
#[test]
fn a_groups_with_owner_note_is_not_its_members_one_to_one() {
    let mut s = setup();
    let with_group = note_of(&s.w.ok(s.w.member(), note(AssistantNoteScope::WithOwner, Some(&s.trusted_group), "Group dinner", "Friday at 8.")));
    let group = conversation(&s.w, &s.trusted_group);
    assert_eq!(active(&s.w, &group), vec![with_group.clone()]);
    s.w.ok(group.clone(), note(AssistantNoteScope::WithOwner, None, "From the group", "Kept with it."));
    let tara = conversation(&s.w, &s.tara);
    assert!(active(&s.w, &tara).is_empty(), "Tara is one of its people, but her 1:1 reads none of its notes");
    let theirs = s.w.refused(tara.clone(), settle(&with_group));
    let none = s.w.refused(tara.clone(), settle(&no_note()));
    same_words(&theirs, with_group.as_str(), &none, NO_NOTE);
}

/// S1 review M1: a list reads newest first, a page at a time, only until
/// its limit: the newest it may read whatever is written around them (many
/// it may not read, many settled since), one written at the same moment as
/// another neither lost nor said twice, and by contact as by scope.
#[test]
fn a_list_gives_the_newest_it_may_read_past_pages_it_may_not() {
    let S { mut w, tara, rae, rory, .. } = setup();
    let mine = owners_assistant(&w);
    let taras = conversation(&w, &tara);
    let mut readable = Vec::new();
    // All at one moment, then a page and more on either side of them that
    // she may not read or that are settled.
    for n in 0..5 {
        readable.push(note_of(&w.ok(mine.clone(), note(AssistantNoteScope::TrustedCircle, None, &format!("Old {n}"), "to read"))));
    }
    for n in 0..80 {
        w.pass(1);
        w.ok(mine.clone(), note(AssistantNoteScope::TrustedCircle, Some(&rory), &format!("Of Rory {n}"), "not hers"));
        w.ok(mine.clone(), note(AssistantNoteScope::OwnerOnly, None, &format!("His {n}"), "not hers"));
        let gone = note_of(&w.ok(mine.clone(), note(AssistantNoteScope::TrustedCircle, None, &format!("Gone {n}"), "settled")));
        w.ok(mine.clone(), settle(&gone));
    }
    w.pass(1);
    let about_rae = note_of(&w.ok(mine.clone(), note(AssistantNoteScope::TrustedCircle, Some(&rae), "Of Rae", "hers to read")));
    let with_her = note_of(&w.ok(mine.clone(), note(AssistantNoteScope::WithOwner, Some(&tara), "With her", "hers alone")));
    readable.extend([about_rae.clone(), with_her.clone()]);

    let all = listed(&w, &taras, AssistantNoteListArgs::default()).unwrap();
    assert_eq!(sorted(all.clone()), sorted(readable.clone()), "every one she may read, once");
    assert_eq!(sorted(all[..2].to_vec()), sorted(vec![about_rae.clone(), with_her]), "newest first");
    for limit in 1..=7 {
        assert_eq!(listed(&w, &taras, AssistantNoteListArgs { limit: Some(limit), ..Default::default() }).unwrap(), all[..limit as usize], "the first {limit}");
    }
    assert_eq!(listed(&w, &taras, AssistantNoteListArgs { contact_id: Some(rae), ..Default::default() }).unwrap(), vec![about_rae]);
    let settled = AssistantNoteListArgs { status: Some(AssistantNoteStatus::Settled), limit: Some(500), ..Default::default() };
    assert_eq!(listed(&w, &taras, settled).unwrap().len(), 80);
    assert_eq!(listed(&w, &mine, AssistantNoteListArgs { limit: Some(500), ..Default::default() }).unwrap().len(), 5 + 160 + 2);
}
