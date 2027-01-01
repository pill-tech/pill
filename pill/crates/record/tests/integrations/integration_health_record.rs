//! Integration health checks, as the record keeps them
//! (`architecture/integrations/health-checks`, Wave IH-1): a profile's
//! failures in a row and its incidents (`hub.integration_profile_checked`),
//! a transient failure counted before it is `unreachable`, a missing
//! program and the member's own sign-out; Pill's message to the owner's
//! assistant (`A2aParty::Hub`); one sign-in ask at a time per profile or
//! connection, dismissed with a no, and answered by itself once a check
//! finds it good again; and a sign-in naming a profile kept for a sealed
//! compartment, or gone, failing closed.
//!
//! Run with `cargo test -p pill-record --test integrations integration_health_record::`.

use crate::common;

use common::*;
use pill_proto::assistant::{A2aKind, A2aMessage, A2aParty, A2aReply, A2aSend, A2aState};
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::{json, Value};

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Uber connected, with one profile, `Home`.
fn uber(w: &mut World) -> IntegrationProfileId {
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: "uber".into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: None,
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    );
    made(&w.ok(
        w.member(),
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: "uber".into(),
            name: "Home".into(),
            slug: None,
            account_label: "me@example.com".into(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
        }),
    ))
}

fn profile(w: &World, id: &IntegrationProfileId) -> IntegrationProfileRow {
    w.store.find::<IntegrationProfileRow>(id.as_str()).unwrap().expect("the profile")
}

fn checked(w: &mut World, id: &IntegrationProfileId, state: ProfileAuthState, reason: Option<&str>, transient: bool) {
    let mut checked = IntegrationProfileChecked::found(id.clone(), state, reason.map(Into::into));
    checked.transient = transient;
    w.hub(Command::HubIntegrationProfileChecked(checked)).unwrap();
    w.pass(1_000);
}

fn connect_part(profile: Option<&IntegrationProfileId>, connection: Option<&ConnectionId>) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Connect {
            connection: connection.cloned(),
            account: Some("Uber · me@example.com".into()),
            integration_id: profile.map(|_| "uber".into()),
            integration_profile: profile.cloned(),
        },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn raise(title: &str, thread: Option<&ThreadId>, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: thread.cloned(),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: pill_proto::ask::Brief { context: "Uber is signed out: rides and receipts stop until it is signed in again.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

fn answer(ask: &AskId, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value, through: "web".into(), note: String::new(), expect_rev: None })
}

/// Scenario 2: a transient failure (a 503, a timeout, a slow keychain, a
/// locked database) is counted and changes nothing the first time; the
/// second in a row is `unreachable`, never `expired`, and opens one
/// incident; a pass clears the count. Scenario 3: a program not found is
/// `missing_binary`, a new incident (a failure of another kind). The
/// member's own sign-out opens none to tell.
/// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: a profile the hub says starts
/// unchecked (its way in signs in) is never said to be signed in, nor used,
/// until a check of it passes; one sent without it starts `ok`, as before.
/// The word round-trips: left out, it reads `false`, and `false` is never
/// written out.
#[test]
fn a_profile_that_starts_unchecked_is_signed_in_only_once_a_check_passes() {
    let mut w = World::new();
    let home = uber(&mut w);
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok, "sent without it: as before");
    let add = |name: &str, start_unchecked: bool| {
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            integration_id: "uber".into(),
            name: name.into(),
            slug: None,
            account_label: String::new(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
            start_unchecked,
        })
    };
    let work: IntegrationProfileId = made(&w.ok(w.member(), add("Work", true)));
    let row = profile(&w, &work);
    assert_eq!(row.auth_state, ProfileAuthState::Unchecked);
    assert!(!row.auth_state.usable(), "never used before a check passes");
    // A check that finds it signed out keeps it out; one that passes signs it in.
    checked(&mut w, &work, ProfileAuthState::Expired, Some("its test's JSON does not say `data.authenticated` is true"), false);
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Expired);
    checked(&mut w, &work, ProfileAuthState::Ok, None, false);
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok);
    // The wire: left out reads false; false is never written; true is.
    let bare: IntegrationProfileAdd = serde_json::from_value(serde_json::json!({ "integration_id": "uber", "name": "x" })).unwrap();
    assert!(!bare.start_unchecked);
    assert!(serde_json::to_value(&bare).unwrap().get("start_unchecked").is_none());
    let Command::IntegrationProfileAdd(marked) = add("y", true) else { unreachable!() };
    assert_eq!(serde_json::to_value(&marked).unwrap()["start_unchecked"], true);
}

/// `itm_01MA7KBN3MNKNZXSTJW38FBPSA` Review 2 P2-A: passing outages never
/// move a profile no check has passed yet to `unreachable` (usable, and
/// counted as connected): it stays unchecked, used by nothing, its failures
/// counted, until a check finds it one way or the other.
#[test]
fn an_unchecked_profile_stays_unchecked_through_passing_outages() {
    let mut w = World::new();
    let _home = uber(&mut w);
    let work: IntegrationProfileId = made(&w.ok(
        w.member(),
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            integration_id: "uber".into(),
            name: "Work".into(),
            slug: None,
            account_label: String::new(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
            start_unchecked: true,
        }),
    ));
    for n in 1..=3u32 {
        checked(&mut w, &work, ProfileAuthState::Unreachable, Some("connection timed out"), true);
        let row = profile(&w, &work);
        assert_eq!(row.auth_state, ProfileAuthState::Unchecked, "after {n} passing outages");
        assert!(!row.auth_state.usable(), "never used: {n}");
        assert_eq!(row.health_consecutive_failures, n, "counted");
        assert_eq!(row.health_incident_epoch, 0, "no incident");
    }
    // A pass signs it in; from then on outages count as before.
    checked(&mut w, &work, ProfileAuthState::Ok, None, false);
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok);
    for _ in 0..2 {
        checked(&mut w, &work, ProfileAuthState::Unreachable, Some("connection timed out"), true);
    }
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Unreachable, "a profile found good once is unreachable as before");
}

#[test]
fn transient_failures_are_counted_before_a_profile_is_unreachable() {
    let mut w = World::new();
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_consecutive_failures, row.health_incident_epoch), (ProfileAuthState::Ok, 0, 0));

    checked(&mut w, &home, ProfileAuthState::Unreachable, Some("Keychain read timed out"), true);
    let row = profile(&w, &home);
    assert_eq!(row.auth_state, ProfileAuthState::Ok, "a first transient failure leaves it good");
    assert_eq!((row.health_consecutive_failures, row.health_incident_epoch), (1, 0), "counted, no incident");
    assert_eq!(row.auth_reason, None);
    assert_eq!(row.last_health_error.as_deref(), Some("Keychain read timed out"));

    checked(&mut w, &home, ProfileAuthState::Unreachable, Some("database is locked"), true);
    let row = profile(&w, &home);
    assert_eq!(row.auth_state, ProfileAuthState::Unreachable, "the second in a row: unreachable, never expired");
    assert_eq!((row.health_consecutive_failures, row.health_incident_epoch, row.health_notified_epoch), (2, 1, 0), "one incident, not told yet");
    assert!(row.health_incident_at.is_some());

    // Still failing: the same incident.
    checked(&mut w, &home, ProfileAuthState::Unreachable, Some("answered 503"), true);
    assert_eq!(profile(&w, &home).health_incident_epoch, 1);

    // Back: cleared, and a new failure is a new incident.
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_consecutive_failures, row.last_health_error.as_deref()), (ProfileAuthState::Ok, 0, None));
    checked(&mut w, &home, ProfileAuthState::MissingBinary, Some("uber is not installed on this machine"), false);
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_incident_epoch), (ProfileAuthState::MissingBinary, 2), "missing: never left as it was");
    checked(&mut w, &home, ProfileAuthState::Expired, Some("not logged in"), false);
    assert_eq!(profile(&w, &home).health_incident_epoch, 3, "broken another way: a new incident");
    // A passing outage says nothing new of a profile signed out.
    checked(&mut w, &home, ProfileAuthState::Unreachable, Some("answered 503"), true);
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_incident_epoch, row.auth_reason.as_deref()), (ProfileAuthState::Expired, 3, Some("not logged in")));

    // The incident told is marked so, never past the one it is at, never back.
    let mark = |epoch| Command::HubIntegrationProfileChecked(IntegrationProfileChecked { notified_epoch: Some(epoch), ..IntegrationProfileChecked::found(home.clone(), ProfileAuthState::Ok, None) });
    w.hub(mark(9)).unwrap();
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_notified_epoch), (ProfileAuthState::Expired, 3), "only marked: what was found stands");
    assert!(matches!(w.hub(mark(1)).unwrap().output, Output::Skipped { .. }));

    // The member's own sign-out is told as told already.
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::quiet(home.clone(), ProfileAuthState::Expired, Some("Signed out".into())))).unwrap();
    let row = profile(&w, &home);
    assert_eq!((row.health_incident_epoch, row.health_notified_epoch), (4, 4), "nothing waits to be told");
}

/// Scenario 1: Pill writes to the owner's assistant as itself
/// (`A2aParty::Hub`, "Pill"), never as the assistant to itself, and the
/// assistant decides on it; nothing else writes as Pill or to it.
#[test]
fn pill_tells_the_owners_assistant_as_itself() {
    let mut w = World::new();
    let alert = |to: Option<A2aParty>| Command::AssistantA2aSend(A2aSend { id: None, to, on_behalf: None, kind: A2aKind::Alert, text: "Pill's health check: Uber · me@example.com is signed out.".into(), urgent: false, spend: None });
    let message: A2aId = made(&w.hub(alert(Some(A2aParty::Owner))).unwrap());
    let row = w.store.find::<A2aMessage>(message.as_str()).unwrap().unwrap();
    assert_eq!((row.from, row.to), (A2aParty::Hub, A2aParty::Owner));
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    let landed = w.store.find::<Thread>(mine.as_str()).unwrap().unwrap().queued.last().cloned().expect("it lands with the assistant");
    assert!(landed.text.starts_with("[Agent-to-agent from Pill"), "{}", landed.text);
    w.ok(World::agent(&mine), Command::AssistantA2aReply(A2aReply { message: message.clone(), decision: A2aState::Handled, text: "signed in again and checked".into() }));
    assert_eq!(w.store.find::<A2aMessage>(message.as_str()).unwrap().unwrap().state, A2aState::Handled);

    // Nobody writes to Pill, nor as it.
    assert!(w.hub(alert(Some(A2aParty::Hub))).is_err());
    let project = w.project("Ops");
    let worker = w.thread(Some(&project), "deploy");
    let on_behalf = Command::AssistantA2aSend(A2aSend { id: None, to: None, on_behalf: Some(A2aParty::Hub), kind: A2aKind::Alert, text: "as Pill".into(), urgent: false, spend: None });
    assert!(matches!(w.refused(World::agent(&worker), on_behalf), Rejected::Invalid { .. }));
    // The member writing is the owner, as before.
    let by_member: A2aId = made(&w.ok(w.member(), Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Thread { thread: worker.clone() }), on_behalf: None, kind: A2aKind::Request, text: "hi".into(), urgent: false, spend: None })));
    assert_eq!(w.store.find::<A2aMessage>(by_member.as_str()).unwrap().unwrap().from, A2aParty::Owner);
}

/// Scenario 5: one sign-in ask at a time per profile or connection,
/// whoever asks: a second is refused naming the first. The member's no
/// dismisses it (a `connect` part takes one), and a new ask may follow.
#[test]
fn one_sign_in_ask_at_a_time_and_a_no_dismisses_it() {
    let mut w = World::new();
    let home = uber(&mut w);
    let first = raised(&w.ok(w.member(), raise("Sign in to Uber again", None, vec![connect_part(Some(&home), None)])));
    let refused = w.refused(w.member(), raise("Uber is signed out", None, vec![connect_part(Some(&home), None)]));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(refused.to_string().contains(first.as_str()), "it names the open ask: {refused}");

    w.ok(w.member(), answer(&first, AnswerValue::No));
    let ask = w.ask(&first);
    assert_eq!(ask.state, AskState::Answered, "dismissed");
    assert_eq!(ask.parts[0].answer.as_ref().map(|a| &a.value), Some(&AnswerValue::No));
    raised(&w.ok(w.member(), raise("Uber is signed out again", None, vec![connect_part(Some(&home), None)])));

    // A profile's sign-in names its integration too.
    let mut bare = connect_part(Some(&home), None);
    if let PartSpec::Connect { integration_id, .. } = &mut bare.spec {
        *integration_id = None;
    }
    assert!(matches!(w.refused(w.member(), raise("No integration", None, vec![bare])), Rejected::AskRefused { .. }));
}

/// A profile's sign-in needs no account's words: one naming only its
/// `integration_id` and `integration_profile` is raised, kept as written,
/// held to one at a time by its profile, and answered by itself once the
/// profile is found good again.
#[test]
fn a_profile_sign_in_without_an_account_round_trips() {
    let mut w = World::new();
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Expired, Some("not logged in"), false);
    let bare = || {
        let mut part = connect_part(Some(&home), None);
        if let PartSpec::Connect { account, .. } = &mut part.spec {
            *account = None;
        }
        part
    };
    let ask = raised(&w.ok(w.member(), raise("Sign in to Uber again", None, vec![bare()])));
    let row = w.ask(&ask);
    assert!(
        matches!(&row.parts[0].spec, PartSpec::Connect { connection: None, account: None, integration_id: Some(id), integration_profile: Some(p) } if id == "uber" && p == &home),
        "kept as written: {:?}",
        row.parts[0].spec
    );
    let refused = w.refused(w.member(), raise("Uber is signed out", None, vec![bare()]));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains(ask.as_str()), "one at a time, by its profile: {refused}");
    let refused = w.refused(w.member(), raise("Uber is signed out", None, vec![connect_part(Some(&home), None)]));
    assert!(matches!(refused, Rejected::Conflict { .. }), "with an account's words or without, one sign-in: {refused}");
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered, "answered by itself");
    assert_eq!(row.parts[0].answer.as_ref().map(|a| a.through.as_str()), Some("integration_health"));
}

/// Scenario 6: an open sign-in ask is answered by itself once a check
/// finds what it names good again: a profile (`hub.integration_profile_checked`)
/// and a legacy connection (`hub.connection_checked`), through
/// `integration_health`.
#[test]
fn a_sign_in_ask_is_answered_by_itself_once_found_good_again() {
    let mut w = World::new();
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Expired, Some("not logged in"), false);
    let ask = raised(&w.ok(w.member(), raise("Sign in to Uber again", None, vec![connect_part(Some(&home), None)])));
    // Still signed out: nothing.
    checked(&mut w, &home, ProfileAuthState::Expired, Some("not logged in"), false);
    assert_eq!(w.ask(&ask).state, AskState::Open);
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered, "answered by itself");
    let given = row.parts[0].answer.as_ref().expect("its part answered");
    assert_eq!(given.through, "integration_health");
    assert!(matches!(given.value, AnswerValue::Given { .. }));

    // A legacy connection, signed out, then good again.
    let tool: ConnectionId = made(&w.ok(w.member(), command("connection.make", json!({ "name": "Legacy tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "legacy-tool" } }))));
    let version = |w: &World| w.store.find::<Connection>(tool.as_str()).unwrap().unwrap().reader.versions.last().map_or(0, |v| v.number);
    let state = |state: ConnectionState, v: u32| Command::HubConnectionChecked(ConnectionChecked { connection: tool.clone(), version: v, state, reason: None });
    let v = version(&w);
    w.hub(state(ConnectionState::SignIn, v)).unwrap();
    let legacy = raised(&w.ok(w.member(), raise("Sign in to the legacy tool", None, vec![connect_part(None, Some(&tool))])));
    assert!(matches!(w.refused(w.member(), raise("Again", None, vec![connect_part(None, Some(&tool))])), Rejected::Conflict { .. }), "one at a time for a connection too");
    w.hub(state(ConnectionState::Ok, v)).unwrap();
    let row = w.ask(&legacy);
    assert_eq!(row.state, AskState::Answered);
    assert_eq!(row.parts[0].answer.as_ref().unwrap().through, "integration_health");
}

/// Scenario 7's record half: a standing approval for the owner's
/// assistant to sign in again is the member's alone to make, and covers
/// its gate for the owner's assistant thread.
#[test]
fn a_standing_approval_to_sign_in_again_is_the_members_alone() {
    let mut w = World::new();
    let rule = |gate: &str| {
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: "My assistant may sign Uber in again.".into(),
            origin: None,
            kind: RuleKind::Standing { standing: Standing { gate: gate.into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: true } },
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        })
    };
    let project = w.project("Ops");
    let worker = w.thread(Some(&project), "deploy");
    assert!(w.send(World::agent(&worker), rule("integration.auto_reauth:uber")).is_err(), "never a thread's");
    w.ok(w.member(), rule("integration.auto_reauth:uber"));
    // The owner's assistant thread, made as Pill writes to it.
    w.hub(Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Owner), on_behalf: None, kind: A2aKind::Alert, text: "hello".into(), urgent: false, spend: None })).unwrap();
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    let covered = w.store.standing_for(&mine, "integration.auto_reauth:uber", None, w.now).unwrap();
    assert_eq!(covered.len(), 1, "covers the owner's assistant");
    assert!(w.store.standing_for(&mine, "integration.auto_reauth:github", None, w.now).unwrap().is_empty(), "its own gate alone");
}

/// Scenario 8's record half: a sign-in naming a profile given only to a
/// sealed compartment's project is refused to open work as a profile not
/// there, and let through for that project's work; one whose profile is
/// gone is held from every thread.
#[test]
fn a_sign_in_naming_a_sealed_or_gone_profile_fails_closed() {
    let mut w = World::new();
    let home = uber(&mut w);
    let launch = w.project("Spring launch");
    let client_a = w.project("Client A");
    let clients: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_a.clone(), compartment: Some(clients) }));
    w.ok(
        w.member(),
        Command::IntegrationSetAccess(IntegrationSetAccess {
            place: IntegrationPlace::Project { project: client_a.clone() },
            integration_id: "uber".into(),
            all_profiles: true,
            max_capability_tier: CapabilityTier::Standard,
            profiles: Vec::new(),
            runtime: None,
        }),
    );
    let sealed = w.thread(Some(&client_a), "The client brief");
    let open = w.thread(Some(&launch), "The announcement");
    let refused = w.refused(World::agent(&open), raise("Uber again", Some(&open), vec![connect_part(Some(&home), None)]));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.id == home.as_str()), "as a profile not there: {refused:?}");
    w.send(World::agent(&sealed), raise("Uber again", Some(&sealed), vec![connect_part(Some(&home), None)])).expect("its own compartment's work asks");

    // Gone: an ask naming it is held from every thread.
    let ask = w.store.all::<Ask>().unwrap().into_iter().find(|a| a.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { integration_profile: Some(p), .. } if p == &home))).expect("the ask").id;
    let thread_row = |w: &World, t: &ThreadId| w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
    assert!(w.store.asks_kept_from(&thread_row(&w, &open), [&w.ask(&ask)]).unwrap().contains(&ask), "open work: held");
    assert!(!w.store.asks_kept_from(&thread_row(&w, &sealed), [&w.ask(&ask)]).unwrap().contains(&ask), "its compartment's work: told");
    w.ok(w.member(), Command::IntegrationProfileRemove(IntegrationProfileRemove { profile: home.clone() }));
    assert!(w.store.asks_kept_from(&thread_row(&w, &sealed), [&w.ask(&ask)]).unwrap().contains(&ask), "gone: held from every thread");
}

/// P2-1: a profile no check has found good yet (just added, being signed
/// in) opens no incident when its first tests fail; once a check passed,
/// a failure does.
#[test]
fn a_profile_being_set_up_opens_no_incident_until_found_good() {
    let mut w = World::new();
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Expired, Some("not logged in"), false);
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_incident_epoch, row.health_last_ok_at), (ProfileAuthState::Expired, 0, None));
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    assert!(profile(&w, &home).health_last_ok_at.is_some());
    checked(&mut w, &home, ProfileAuthState::Expired, Some("not logged in"), false);
    assert_eq!(profile(&w, &home).health_incident_epoch, 1, "found good once: an incident");
}

/// P2-2: an ask raised while the profile or connection was good already
/// (the assistant's turn behind the member's fix) is answered by the next
/// check that passes, not only by one that finds it good again.
#[test]
fn an_ask_raised_while_it_was_good_is_answered_by_the_next_pass() {
    let mut w = World::new();
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let ask = raised(&w.ok(w.member(), raise("Sign in to Uber again", None, vec![connect_part(Some(&home), None)])));
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    assert_eq!(row.parts[0].answer.as_ref().unwrap().through, "integration_health");

    let tool: ConnectionId = made(&w.ok(w.member(), command("connection.make", json!({ "name": "Legacy tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "legacy-tool" } }))));
    let v = w.store.find::<Connection>(tool.as_str()).unwrap().unwrap().reader.versions.last().map_or(0, |v| v.number);
    let ok = || Command::HubConnectionChecked(ConnectionChecked { connection: tool.clone(), version: v, state: ConnectionState::Ok, reason: None });
    w.hub(ok()).unwrap();
    let legacy = raised(&w.ok(w.member(), raise("Sign in to the legacy tool", None, vec![connect_part(None, Some(&tool))])));
    w.pass(1_000);
    w.hub(ok()).unwrap();
    assert_eq!(w.ask(&legacy).state, AskState::Answered, "good already, answered by the next pass");
}

/// M6: one sign-in names a profile or a connection, never both, and a
/// profile of the integration it names.
#[test]
fn a_sign_in_names_one_profile_of_its_own_integration() {
    let mut w = World::new();
    let home = uber(&mut w);
    let tool: ConnectionId = made(&w.ok(w.member(), command("connection.make", json!({ "name": "Legacy tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "legacy-tool" } }))));
    assert!(matches!(w.refused(w.member(), raise("Both", None, vec![connect_part(Some(&home), Some(&tool))])), Rejected::AskRefused { .. }));
    let mut other = connect_part(Some(&home), None);
    if let PartSpec::Connect { integration_id, .. } = &mut other.spec {
        *integration_id = Some("github".into());
    }
    let refused = w.refused(w.member(), raise("Another integration", None, vec![other]));
    assert!(refused.to_string().contains("a profile of uber"), "{refused}");
}

/// A sealed project, its thread, and Uber's Home profile given to Personal
/// & Home and to that sealed project too.
fn sealed_story(w: &mut World) -> (IntegrationProfileId, ThreadId) {
    let home = uber(w);
    let client_a = w.project("Client A");
    let clients: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_a.clone(), compartment: Some(clients) }));
    for place in [IntegrationPlace::Home, IntegrationPlace::Project { project: client_a.clone() }] {
        w.ok(
            w.member(),
            Command::IntegrationSetAccess(IntegrationSetAccess { place, integration_id: "uber".into(), all_profiles: true, max_capability_tier: CapabilityTier::Standard, profiles: Vec::new(), runtime: None }),
        );
    }
    let sealed = w.thread(Some(&client_a), "The client brief");
    (home, sealed)
}

/// M12: a sealed project's own thread raises a sign-in for a profile
/// given to it, though the profile is given to Personal & Home too.
/// P2-3: a second sign-in for it is refused without naming the first
/// ask to a thread that does not see it (the member's, the workspace's,
/// is kept from sealed work), and naming it to the member.
#[test]
fn a_sealed_projects_thread_signs_in_its_own_profile_and_is_told_no_ask_id_across_the_wall() {
    let mut w = World::new();
    let (home, sealed) = sealed_story(&mut w);
    let members = raised(&w.ok(w.member(), raise("Sign in to Uber again", None, vec![connect_part(Some(&home), None)])));
    let refused = w.refused(World::agent(&sealed), raise("Uber again", Some(&sealed), vec![connect_part(Some(&home), None)]));
    assert!(matches!(refused, Rejected::Conflict { .. }), "seen, and refused as a second ask: {refused:?}");
    assert!(!refused.to_string().contains(members.as_str()), "no ask id across the wall: {refused}");
    let to_member = w.refused(w.member(), raise("Again", None, vec![connect_part(Some(&home), None)]));
    assert!(to_member.to_string().contains(members.as_str()), "{to_member}");
    // Withdrawn, the sealed thread's own sign-in goes ahead.
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: members, note: String::new() }));
    w.send(World::agent(&sealed), raise("Uber again", Some(&sealed), vec![connect_part(Some(&home), None)])).expect("its own profile's sign-in");
}

/// P2-8: a profile not answering lately (`unreachable`) is still used: it
/// says nothing of the sign-in.
#[test]
fn an_unreachable_profile_is_still_used() {
    assert!(ProfileAuthState::Unreachable.usable());
    for state in [ProfileAuthState::Expired, ProfileAuthState::PermissionRevoked, ProfileAuthState::MissingBinary, ProfileAuthState::Locked, ProfileAuthState::Unchecked] {
        assert!(!state.usable(), "{state:?}");
    }
}

/// Step 4b P2-A: a profile being set up stays one however its first checks
/// fail: a transient failure first (it stays `ok`, tested) and a sign-in
/// ended after, or two transient ones, open no incident. Only a profile a
/// check passed, or one kept before (good at its last check, no failure
/// since: stamped found good once), opens one.
#[test]
fn a_transient_first_failure_never_makes_a_profile_being_set_up_found_good() {
    let mut w = World::new();
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Unreachable, Some("Keychain read timed out (uber_guard)"), true);
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_consecutive_failures, row.health_last_ok_at), (ProfileAuthState::Ok, 1, None), "the premise: ok, tested, never found good");
    checked(&mut w, &home, ProfileAuthState::Expired, Some("uber: not logged in"), false);
    assert_eq!(profile(&w, &home).health_incident_epoch, 0, "a sign-in ended while set up: no incident");

    let other = {
        let added = Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: "uber".into(),
            name: "Work".into(),
            slug: None,
            account_label: "work@example.com".into(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
        });
        made::<IntegrationProfileId>(&w.ok(w.member(), added))
    };
    for _ in 0..2 {
        checked(&mut w, &other, ProfileAuthState::Unreachable, Some("unexpected output from the tool: exit status 3"), true);
    }
    let row = profile(&w, &other);
    assert_eq!((row.auth_state, row.health_incident_epoch), (ProfileAuthState::Unreachable, 0), "two transient ones while set up: no incident");
}

/// Step 4c M-2: a profile kept before IH-1 (its body with no
/// `health_last_ok_at`; `ok`, tested, no failure in a row) is stamped
/// found good at its last check on its next one, and opens an incident on
/// its first real failure.
#[test]
fn a_profile_kept_before_is_stamped_found_good_and_opens_an_incident() {
    let dir = std::env::temp_dir().join(format!("pill-health-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let home = uber(&mut w);
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let tested = profile(&w, &home).last_tested_at.expect("tested");
    // As a record kept before IH-1 holds it: no `health_last_ok_at`.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_integration_profile SET body = json_remove(body, '$.health_last_ok_at') WHERE id = ?1", [home.as_str()]).unwrap();
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_last_ok_at, row.health_consecutive_failures, row.last_tested_at), (ProfileAuthState::Ok, None, 0, Some(tested)), "the premise: a row kept before");
    checked(&mut w, &home, ProfileAuthState::Expired, Some("uber: not logged in"), false);
    let row = profile(&w, &home);
    assert_eq!((row.health_last_ok_at, row.health_incident_epoch), (Some(tested), 1), "stamped at its last check, and an incident");
    let _ = std::fs::remove_dir_all(&dir);
}

fn machine(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

/// Uber connected on `on`, its connection's id.
fn uber_on(w: &mut World, on: &NodeId) -> IntegrationConnectionId {
    made(&w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect { integration_id: "uber".into(), tier: IntegrationTier::OpenSourceCli, default_node: Some(on.clone()), way: None, vault: None, enabled: None, capability_tiers: Vec::new() }),
    ))
}

fn uber_profile(w: &mut World, name: &str, node: Option<&NodeId>) -> IntegrationProfileId {
    made(&w.ok(
        w.member(),
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: "uber".into(),
            name: name.into(),
            slug: None,
            account_label: String::new(),
            host: None,
            node: node.cloned(),
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
        }),
    ))
}

/// A profile's machine or way in changed, as the hub sends it
/// (`reset_unchecked`: its way in signs in).
fn moved(profile: &IntegrationProfileId, node: Option<&NodeId>, provider: Option<&str>, clear: Vec<IntegrationProfileField>, reset_unchecked: bool) -> Command {
    Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
        profile: profile.clone(),
        name: None,
        slug: None,
        account_label: None,
        host: None,
        node: node.cloned(),
        capability_tier: None,
        git: None,
        provider: provider.map(str::to_owned),
        fields: None,
        clear,
        allow_agent_managed_nodes: None,
        reset_unchecked,
    })
}

/// WA P1 follow-up: a profile whose way in signs in, moved to another
/// machine or another way in (its way cleared too), is not checked yet:
/// never said to be signed in where its sign-in is not, its reason and its
/// run of failures let go, its incidents kept as counted. A field given as
/// it was, or a machine named that is the one it runs on already, moves
/// nothing; a way that signs in to nothing (the hub's word left off) keeps
/// its state.
#[test]
fn a_profile_moved_to_another_machine_or_way_in_is_not_checked_yet() {
    let mut w = World::new();
    let (mac, studio) = (machine(&mut w, "Mac", 1), machine(&mut w, "Studio", 2));
    uber_on(&mut w, &mac);
    let home = uber_profile(&mut w, "Home", None);
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);

    // Its own machine named the connection's: where it runs is the same.
    w.ok(w.member(), moved(&home, Some(&mac), None, Vec::new(), true));
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok, "still where its sign-in is");
    let again = w.ok(w.member(), moved(&home, Some(&mac), None, Vec::new(), true));
    assert!(matches!(again.output, Output::Skipped { .. }), "the same machine again moves nothing: {:?}", again.output);

    // Signed out, then moved: not checked yet, its reason and failures let go.
    checked(&mut w, &home, ProfileAuthState::Expired, Some("signed out"), false);
    let before = profile(&w, &home);
    assert_eq!(before.auth_state, ProfileAuthState::Expired);
    w.ok(w.member(), moved(&home, Some(&studio), None, Vec::new(), true));
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.auth_reason.clone(), row.health_consecutive_failures, row.last_health_error.clone()), (ProfileAuthState::Unchecked, None, 0, None));
    assert_eq!(row.health_incident_epoch, before.health_incident_epoch, "incidents kept as counted");
    assert!(!row.auth_state.usable());

    // Another way in, then the same one again, then cleared.
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    w.ok(w.member(), moved(&home, None, Some("key"), Vec::new(), true));
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Unchecked, "another way in");
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let again = w.ok(w.member(), moved(&home, None, Some("key"), Vec::new(), true));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok, "the same way in moves nothing");
    w.ok(w.member(), moved(&home, None, None, vec![IntegrationProfileField::Provider], true));
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Unchecked, "its way cleared");

    // Back to the connection's machine (its own cleared) is a move too.
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    w.ok(w.member(), moved(&home, None, None, vec![IntegrationProfileField::Node], true));
    assert_eq!(profile(&w, &home).node_id, None);
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Unchecked, "back on the Mac, from the Studio");

    // A way in that signs in to nothing: moved, it keeps its state.
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    w.ok(w.member(), moved(&home, Some(&studio), None, Vec::new(), false));
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok);
    // The word round-trips: left out reads false, false is never written.
    let bare: IntegrationProfileUpdate = serde_json::from_value(json!({ "profile": home })).unwrap();
    assert!(!bare.reset_unchecked);
    assert!(serde_json::to_value(&bare).unwrap().get("reset_unchecked").is_none());
}

/// A forge's profile given another server, by its values, its host or its Git
/// settings, is not checked yet, on the hub's word as a move is; its server said
/// again as it was moves nothing. Another integration's values are no server.
#[test]
fn a_forges_profile_given_another_server_is_not_checked_yet() {
    let mut w = World::new();
    let mac = machine(&mut w, "Mac", 1);
    uber_on(&mut w, &mac);
    w.ok(w.member(), command("integration.connect", json!({ "integration_id": "gitlab", "default_node": mac })));
    let lab: IntegrationProfileId = made(&w.ok(w.member(), command("integration.profile_add", json!({ "integration_id": "gitlab", "name": "Lab", "provider": "token", "capability_tier": "standard" }))));
    let uber = uber_profile(&mut w, "Home", None);
    for (of, change, hub_says, after) in [
        (&lab, json!({ "fields": { "host": "GitLab.com" } }), true, ProfileAuthState::Ok),
        (&lab, json!({ "fields": { "host": "git.example.org" } }), false, ProfileAuthState::Ok),
        (&lab, json!({ "fields": { "host": "git.example.net" } }), true, ProfileAuthState::Unchecked),
        (&lab, json!({ "host": "code.example.org" }), true, ProfileAuthState::Unchecked),
        (&lab, json!({ "git": { "forge": "gitlab", "base_url": "https://code.example.net" } }), true, ProfileAuthState::Unchecked),
        (&lab, json!({ "clear": ["fields"] }), true, ProfileAuthState::Unchecked),
        (&uber, json!({ "fields": { "host": "git.example.org" } }), true, ProfileAuthState::Ok),
    ] {
        checked(&mut w, of, ProfileAuthState::Ok, None, false);
        let mut args = change.clone();
        args["profile"] = json!(of);
        args["reset_unchecked"] = json!(hub_says);
        w.ok(w.member(), command("integration.profile_update", args));
        assert_eq!(profile(&w, of).auth_state, after, "{change}");
    }
}

/// The owner's own profile that goes to another machine, or to none, with its
/// Git account is not checked yet there; a change that leaves it where it is
/// keeps what its check found.
#[test]
fn an_owners_own_profile_moved_with_its_git_account_is_not_checked_yet() {
    let mut w = World::new();
    let (mac, studio) = (machine(&mut w, "Mac", 1), machine(&mut w, "Studio", 2));
    w.ok(w.member(), command("integration.connect", json!({ "integration_id": "forgejo" })));
    let own: IntegrationProfileId = made(&w.ok(w.member(), command("integration.profile_add", json!({ "integration_id": "forgejo", "name": "Own", "account_label": "octo", "capability_tier": "standard", "fields": { "server": "https://git.example.org" } }))));
    let account: GitAccountId = made(&w.ok(w.member(), command("git_account.add", json!({ "forge": "forgejo", "host": "git.example.org", "login": "octo", "sign_in": { "kind": "cli", "node": mac } }))));
    assert_eq!(profile(&w, &own).node_id.as_ref(), Some(&mac), "the premise: on the account's machine");
    for (change, on, after) in [
        (json!({ "login": "octo-too" }), Some(&mac), ProfileAuthState::Ok),
        (json!({ "sign_in": { "kind": "cli", "node": studio } }), Some(&studio), ProfileAuthState::Unchecked),
        (json!({ "sign_in": { "kind": "app", "secret_ref": "git:octo" } }), None, ProfileAuthState::Unchecked),
    ] {
        checked(&mut w, &own, ProfileAuthState::Ok, None, false);
        let mut args = change.clone();
        args["git_account"] = json!(account);
        w.ok(w.member(), command("git_account.update", args));
        let row = profile(&w, &own);
        assert_eq!((row.node_id.as_ref(), row.auth_state), (on, after), "{change}");
    }
}

/// A connection's machine moved: each profile that follows it (no machine
/// of its own) and signs in (the hub's word) is not checked yet. A profile
/// on a machine of its own, or one whose way in signs in to nothing (not
/// named), keeps its state; the connection's machine named as it was moves
/// nothing.
#[test]
fn a_connections_machine_moved_makes_the_signed_in_profiles_that_follow_it_not_checked_yet() {
    let mut w = World::new();
    let (mac, studio, laptop) = (machine(&mut w, "Mac", 1), machine(&mut w, "Studio", 2), machine(&mut w, "Laptop", 3));
    let connection = uber_on(&mut w, &mac);
    let follows = uber_profile(&mut w, "Home", None);
    let keyless = uber_profile(&mut w, "Open", None);
    let own = uber_profile(&mut w, "Work", Some(&laptop));
    for id in [&follows, &keyless, &own] {
        checked(&mut w, id, ProfileAuthState::Ok, None, false);
    }
    let move_to = |node: &NodeId| {
        Command::IntegrationUpdate(IntegrationUpdate {
            label: None,
            connection: connection.clone(),
            default_node: Some(node.clone()),
            way: None,
            vault: None,
            enabled: None,
            proxy_allowed: None,
            clear: Vec::new(),
            reset_unchecked: vec![follows.clone(), own.clone()],
        })
    };
    let same = w.ok(w.member(), move_to(&mac));
    assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
    assert_eq!(profile(&w, &follows).auth_state, ProfileAuthState::Ok, "the same machine moves nothing");

    w.ok(w.member(), move_to(&studio));
    assert_eq!(profile(&w, &follows).auth_state, ProfileAuthState::Unchecked, "it follows the connection, and signs in");
    assert_eq!(profile(&w, &keyless).auth_state, ProfileAuthState::Ok, "it signs in to nothing");
    assert_eq!(profile(&w, &own).auth_state, ProfileAuthState::Ok, "on a machine of its own");
    let Command::IntegrationUpdate(bare) = command("integration.update", json!({ "connection": connection })) else { unreachable!() };
    assert!(bare.reset_unchecked.is_empty());
    assert!(serde_json::to_value(&bare).unwrap().get("reset_unchecked").is_none());
}

/// Wave 4C: a check's finding is of the place it ran at. A profile moved to
/// another machine (its own, or its connection's) or way in before the
/// finding is written stays not checked where it runs now, with no
/// incident, whatever was found; a profile that did not move, or one moved
/// back, takes it as before, and one with nothing to compare always does.
#[test]
fn a_finding_of_a_place_a_profile_has_left_is_not_kept() {
    let mut w = World::new();
    let (mac, studio) = (machine(&mut w, "Mac", 1), machine(&mut w, "Studio", 2));
    let connection = uber_on(&mut w, &mac);
    let home = uber_profile(&mut w, "Home", None);
    checked(&mut w, &home, ProfileAuthState::Ok, None, false);
    let at = |w: &World| {
        let connection = w.store.find::<IntegrationConnectionRow>(connection.as_str()).unwrap().unwrap();
        IntegrationCheckedAt::of(Some(&connection), &profile(w, &home))
    };
    let found = |state: ProfileAuthState, at: &IntegrationCheckedAt| {
        let reason = (state != ProfileAuthState::Ok).then(|| "not allowed".to_owned());
        Command::HubIntegrationProfileChecked(IntegrationProfileChecked { checked_at: Some(at.clone()), ..IntegrationProfileChecked::found(home.clone(), state, reason) })
    };
    let default_node = |node: &NodeId| {
        Command::IntegrationUpdate(IntegrationUpdate {
            label: None,
            connection: connection.clone(),
            default_node: Some(node.clone()),
            way: None,
            vault: None,
            enabled: None,
            proxy_allowed: None,
            clear: Vec::new(),
            reset_unchecked: vec![home.clone()],
        })
    };
    let moves = [
        moved(&home, Some(&studio), None, Vec::new(), true),
        moved(&home, None, Some("key"), Vec::new(), true),
        moved(&home, None, None, vec![IntegrationProfileField::Node, IntegrationProfileField::Provider], true),
        default_node(&studio),
    ];
    for (n, away) in moves.into_iter().enumerate() {
        let before = at(&w);
        w.ok(w.member(), away);
        assert_ne!(at(&w), before, "move {n}");
        for state in [ProfileAuthState::PermissionRevoked, ProfileAuthState::Ok] {
            let kept = w.hub(found(state, &before)).unwrap();
            assert!(matches!(kept.output, Output::Skipped { .. }), "move {n}, {state:?}: {:?}", kept.output);
            let row = profile(&w, &home);
            assert_eq!((row.auth_state, row.auth_reason, row.health_incident_epoch), (ProfileAuthState::Unchecked, None, 0), "move {n}, {state:?}");
        }
        // A check of where it stands now is kept.
        let now = at(&w);
        w.hub(found(ProfileAuthState::Ok, &now)).unwrap();
        assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok, "move {n}");
        w.pass(1_000);
    }
    // Away and back again: what was found there is of where it runs.
    let before = at(&w);
    w.ok(w.member(), default_node(&mac));
    w.ok(w.member(), default_node(&studio));
    w.hub(found(ProfileAuthState::Ok, &before)).unwrap();
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok);
    // Renamed, it has not moved: a lost permission is an incident as ever.
    w.ok(w.member(), command("integration.profile_update", json!({ "profile": home, "name": "House" })));
    w.pass(1_000);
    w.hub(found(ProfileAuthState::PermissionRevoked, &before)).unwrap();
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.health_incident_epoch), (ProfileAuthState::PermissionRevoked, 1));
    // Left out, nothing is compared, and nothing is written of it.
    let bare = IntegrationProfileChecked::found(home.clone(), ProfileAuthState::Ok, None);
    assert!(serde_json::to_value(&bare).unwrap().get("checked_at").is_none());
    w.pass(1_000);
    w.hub(Command::HubIntegrationProfileChecked(bare)).unwrap();
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok);
}

/// A check of a forge's profile begun at one server and told once the profile
/// names another is not kept: it stays not checked, whatever was found. One
/// that says no server, an older hub's, is kept as it was.
#[test]
fn a_finding_at_a_server_a_forges_profile_has_left_is_not_kept() {
    let mut w = World::new();
    let mac = machine(&mut w, "Mac", 1);
    w.ok(w.member(), command("integration.connect", json!({ "integration_id": "forgejo", "default_node": mac })));
    let Output::Created { row } = w.ok(w.member(), command("integration.profile_add", json!({ "integration_id": "forgejo", "name": "Work", "fields": { "server": "https://git.example.org" } }))).output else { panic!("no profile") };
    let work: IntegrationProfileId = row.id.parse().unwrap();
    let at = |w: &World| {
        let connection = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == "forgejo").unwrap();
        IntegrationCheckedAt::of(Some(&connection), &profile(w, &work))
    };
    let found = |state: ProfileAuthState, at: IntegrationCheckedAt| {
        let reason = (state != ProfileAuthState::Ok).then(|| "not allowed".to_owned());
        Command::HubIntegrationProfileChecked(IntegrationProfileChecked { checked_at: Some(at), ..IntegrationProfileChecked::found(work.clone(), state, reason) })
    };
    let before = at(&w);
    w.hub(found(ProfileAuthState::Ok, before.clone())).unwrap();
    // The same server, written otherwise, is no other.
    w.ok(w.member(), command("integration.profile_update", json!({ "profile": work, "fields": { "server": "https://GIT.example.org:443/" }, "reset_unchecked": true })));
    w.pass(1_000);
    assert!(!matches!(w.hub(found(ProfileAuthState::Ok, before.clone())).unwrap().output, Output::Skipped { .. }));
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok);

    w.ok(w.member(), command("integration.profile_update", json!({ "profile": work, "fields": { "server": "https://git.example.net" }, "reset_unchecked": true })));
    for state in [ProfileAuthState::PermissionRevoked, ProfileAuthState::Ok] {
        w.pass(1_000);
        let kept = w.hub(found(state, before.clone())).unwrap();
        assert!(matches!(kept.output, Output::Skipped { .. }), "{state:?}: {:?}", kept.output);
        let row = profile(&w, &work);
        assert_eq!((row.auth_state, row.auth_reason, row.health_incident_epoch), (ProfileAuthState::Unchecked, None, 0), "{state:?}");
    }
    let now = at(&w);
    w.hub(found(ProfileAuthState::Ok, now)).unwrap();
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok, "a check of the server it names now");
    w.pass(1_000);
    w.hub(found(ProfileAuthState::PermissionRevoked, IntegrationCheckedAt { servers: None, ..before })).unwrap();
    assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::PermissionRevoked, "an older hub's says none");
}

/// The same however its server is changed: by its host, by its Git settings'
/// address, or with its values cleared.
#[test]
fn a_finding_is_not_kept_however_a_forges_profile_left_its_server() {
    let mut w = World::new();
    let mac = machine(&mut w, "Mac", 1);
    w.ok(w.member(), command("integration.connect", json!({ "integration_id": "gitlab", "default_node": mac })));
    let add = json!({ "integration_id": "gitlab", "name": "Lab", "provider": "token", "capability_tier": "standard", "fields": { "host": "git.example.org" } });
    let lab: IntegrationProfileId = made(&w.ok(w.member(), command("integration.profile_add", add)));
    let at = |w: &World| {
        let connection = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == "gitlab");
        IntegrationCheckedAt::of(connection.as_ref(), &profile(w, &lab))
    };
    let passed = |at: IntegrationCheckedAt| Command::HubIntegrationProfileChecked(IntegrationProfileChecked { checked_at: Some(at), ..IntegrationProfileChecked::found(lab.clone(), ProfileAuthState::Ok, None) });
    for change in [
        json!({ "host": "code.example.org" }),
        json!({ "git": { "forge": "gitlab", "base_url": "https://code.example.net" } }),
        json!({ "clear": ["fields"] }),
    ] {
        let before = at(&w);
        w.hub(passed(before.clone())).unwrap();
        assert_eq!(profile(&w, &lab).auth_state, ProfileAuthState::Ok, "{change}");
        let mut args = change.clone();
        args["profile"] = json!(lab);
        args["reset_unchecked"] = json!(true);
        w.ok(w.member(), command("integration.profile_update", args));
        w.pass(1_000);
        let late = w.hub(passed(before)).unwrap();
        assert!(matches!(late.output, Output::Skipped { .. }), "{change}: {:?}", late.output);
        assert_eq!(profile(&w, &lab).auth_state, ProfileAuthState::Unchecked, "{change}");
    }
}

/// A check begun under one slug and told once the profile has another is not
/// kept where it says that slug: the sign-in it found was under the old one. One
/// that leaves the slug out (a profile that stays signed in, or an older hub's)
/// is kept, and so is any where the name alone changed.
#[test]
fn a_finding_under_a_slug_a_profile_has_left_is_not_kept() {
    for (integration, fields) in [("uber", json!({})), ("forgejo", json!({ "server": "https://git.example.org" }))] {
        let mut w = World::new();
        let mac = machine(&mut w, "Mac", 1);
        w.ok(w.member(), command("integration.connect", json!({ "integration_id": integration, "default_node": mac })));
        let add = json!({ "integration_id": integration, "name": "Work", "slug": "work", "fields": fields });
        let work: IntegrationProfileId = made(&w.ok(w.member(), command("integration.profile_add", add)));
        let at = |w: &World| {
            let connection = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == integration);
            IntegrationCheckedAt::of(connection.as_ref(), &profile(w, &work))
        };
        let found = |state: ProfileAuthState, at: &IntegrationCheckedAt| {
            let reason = (state != ProfileAuthState::Ok).then(|| "not allowed".to_owned());
            Command::HubIntegrationProfileChecked(IntegrationProfileChecked { checked_at: Some(at.clone()), ..IntegrationProfileChecked::found(work.clone(), state, reason) })
        };
        let before = at(&w);
        w.ok(w.member(), command("integration.profile_update", json!({ "profile": work, "name": "House" })));
        w.pass(1_000);
        w.hub(found(ProfileAuthState::Ok, &before)).unwrap();
        assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok, "{integration}: named otherwise alone");

        w.ok(w.member(), command("integration.profile_update", json!({ "profile": work, "slug": "home", "reset_unchecked": true })));
        for state in [ProfileAuthState::PermissionRevoked, ProfileAuthState::Ok] {
            w.pass(1_000);
            let kept = w.hub(found(state, &before)).unwrap();
            assert!(matches!(kept.output, Output::Skipped { .. }), "{integration}, {state:?}: {:?}", kept.output);
            let row = profile(&w, &work);
            assert_eq!((row.auth_state, row.auth_reason, row.health_incident_epoch), (ProfileAuthState::Unchecked, None, 0), "{integration}, {state:?}");
        }
        let now = at(&w);
        w.hub(found(ProfileAuthState::Ok, &now)).unwrap();
        assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok, "{integration}: a check under the slug it has now");

        // One whose sign-in goes by no slug: renamed, it stays as it was, and
        // what was being checked is of it still.
        let before = at(&w).under_any_slug();
        w.ok(w.member(), command("integration.profile_update", json!({ "profile": work, "slug": "office" })));
        assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::Ok, "{integration}");
        w.pass(1_000);
        w.hub(found(ProfileAuthState::PermissionRevoked, &before)).unwrap();
        assert_eq!(profile(&w, &work).auth_state, ProfileAuthState::PermissionRevoked, "{integration}");
    }
}

/// Wave 4C: a thread asking for a profile not checked yet is told what
/// moves it on: a test, or, where its check found macOS has not asked for
/// the permission, the member's own press, which no test makes.
#[test]
fn an_unchecked_profile_macos_has_not_asked_for_is_never_sent_to_a_test() {
    let mut w = World::new();
    let project = w.project("Atlas");
    let thread = w.thread(Some(&project), "Book a ride");
    let home = uber(&mut w);
    let mac = machine(&mut w, "Mac", 1);
    w.ok(w.member(), moved(&home, Some(&mac), None, Vec::new(), true));
    let asks = |w: &mut World| {
        let ask = Command::HubIntegrationRequestAccess(IntegrationRequestAccess {
            integration_id: "uber".into(),
            profile: Some(home.clone()),
            all_profiles: false,
            thread: thread.clone(),
            requested_tier: CapabilityTier::Standard,
            reason: "To book the ride".into(),
            blocking: false,
        });
        match w.hub(ask).unwrap_err() {
            Rejected::Invalid { reason } => reason,
            other => panic!("{other:?}"),
        }
    };
    let said = asks(&mut w);
    assert!(said.contains("run Test connection") && said.contains("integration_profile_test"), "{said}");
    let not_asked = format!("Pill Node {} access to your calendars yet", integrations_exec::LOCAL_PERMISSION_NOT_ASKED);
    checked(&mut w, &home, ProfileAuthState::Unchecked, Some(&not_asked), false);
    let said = asks(&mut w);
    assert!(said.contains("Allow access") && said.contains("a test never has macOS ask"), "{said}");
    assert!(!said.contains("run Test connection") && !said.contains("integration_profile_test"), "{said}");
}

/// A sign-in just put in a profile's place names whose it is in the very
/// write that says it passed: the account before is never read beside it.
/// One that names none clears it; a check that did not pass, or of a
/// profile moved since, changes no name.
#[test]
fn a_passed_checks_account_is_kept_in_the_same_write() {
    let mut w = World::new();
    let mac = machine(&mut w, "Mac", 1);
    let studio = machine(&mut w, "Studio", 2);
    let connection = uber_on(&mut w, &mac);
    let home = uber_profile(&mut w, "Home", None);
    let found = |state: ProfileAuthState, label: Option<&str>, at: Option<IntegrationCheckedAt>| {
        let reason = (state != ProfileAuthState::Ok).then(|| "not signed in".to_owned());
        Command::HubIntegrationProfileChecked(IntegrationProfileChecked { account_label: label.map(str::to_owned), checked_at: at, ..IntegrationProfileChecked::found(home.clone(), state, reason) })
    };
    let here = IntegrationCheckedAt::of(w.store.find::<IntegrationConnectionRow>(connection.as_str()).unwrap().as_ref(), &profile(&w, &home));
    let elsewhere = IntegrationCheckedAt { node: Some(studio), ..here.clone() };
    for (state, label, at, after) in [
        (ProfileAuthState::Ok, Some(" octo-work "), Some(here.clone()), "octo-work"),
        (ProfileAuthState::Ok, None, None, "octo-work"),
        (ProfileAuthState::Expired, Some("octo-home"), None, "octo-work"),
        (ProfileAuthState::Ok, Some("octo-home"), Some(elsewhere), "octo-work"),
        (ProfileAuthState::Ok, Some("octo-home"), Some(here.clone()), "octo-home"),
        (ProfileAuthState::Ok, Some(""), Some(here), ""),
    ] {
        w.hub(found(state, label, at)).unwrap();
        assert_eq!(profile(&w, &home).account_label, after, "{state:?} {label:?}");
    }
}

/// A sign-in that may have been replaced, its machine gone quiet before it
/// said so: not checked yet, under nobody's name, in one write. Nothing is
/// found of it, so no failure is counted and no incident opened; said again
/// it changes nothing, and a profile moved since is left as it is.
#[test]
fn a_profile_not_known_any_more_is_not_checked_yet_and_names_nobody() {
    let mut w = World::new();
    let mac = machine(&mut w, "Mac", 1);
    let studio = machine(&mut w, "Studio", 2);
    let connection = uber_on(&mut w, &mac);
    let home = uber_profile(&mut w, "Home", None);
    let here = IntegrationCheckedAt::of(w.store.find::<IntegrationConnectionRow>(connection.as_str()).unwrap().as_ref(), &profile(&w, &home));
    let elsewhere = IntegrationCheckedAt { node: Some(studio), ..here.clone() };
    let with = |state: ProfileAuthState, label: Option<&str>, at: &IntegrationCheckedAt| {
        Command::HubIntegrationProfileChecked(IntegrationProfileChecked { account_label: label.map(str::to_owned), checked_at: Some(at.clone()), ..IntegrationProfileChecked::found(home.clone(), state, None) })
    };
    w.hub(with(ProfileAuthState::Ok, Some("old@example.com"), &here)).unwrap();
    w.pass(1_000);
    // Failing for now, too: what is let go of is more than its state.
    checked(&mut w, &home, ProfileAuthState::Unreachable, Some("timed out"), true);
    let before = profile(&w, &home);
    assert_eq!((before.auth_state, before.account_label.as_str(), before.health_consecutive_failures), (ProfileAuthState::Ok, "old@example.com", 1));
    assert!(before.last_health_error.is_some());

    // Moved meanwhile: what was asked was asked of the place it left.
    let moved = w.hub(with(ProfileAuthState::Unchecked, Some(""), &elsewhere)).unwrap();
    assert!(matches!(moved.output, Output::Skipped { .. }), "{:?}", moved.output);
    assert_eq!(profile(&w, &home), before);

    w.hub(with(ProfileAuthState::Unchecked, Some(""), &here)).unwrap();
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.account_label.as_str(), row.auth_reason.clone()), (ProfileAuthState::Unchecked, "", None));
    assert_eq!((row.health_consecutive_failures, row.last_health_error.clone(), row.health_incident_epoch), (0, None, before.health_incident_epoch));
    assert_eq!((row.last_tested_at, row.health_last_ok_at), (before.last_tested_at, before.health_last_ok_at), "no test ran");
    // Again: nothing to do. A label alone is still kept, and none leaves it.
    w.pass(1_000);
    for label in [Some(""), None] {
        let again = w.hub(with(ProfileAuthState::Unchecked, label, &here)).unwrap();
        assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    }
    w.hub(with(ProfileAuthState::Unchecked, Some("new@example.com"), &here)).unwrap();
    w.hub(with(ProfileAuthState::Unchecked, None, &here)).unwrap();
    assert_eq!(profile(&w, &home).account_label, "new@example.com");
    // The next check that passes finds it good as ever.
    w.hub(with(ProfileAuthState::Ok, None, &here)).unwrap();
    assert_eq!(profile(&w, &home).auth_state, ProfileAuthState::Ok);
}

/// What was asked before a newer check, and never answered, says nothing of
/// the sign-in that check found: whether the profile had been tested before
/// it was asked, or never.
#[test]
fn an_answer_never_given_does_not_undo_a_check_made_since() {
    let mut w = World::new();
    let home = uber(&mut w);
    let asked = |w: &World| profile(w, &home).last_tested_at.unwrap_or(0);
    let not_known = |last_tested: Millis| Command::HubIntegrationProfileChecked(IntegrationProfileChecked { account_label: Some(String::new()), last_tested: Some(last_tested), ..IntegrationProfileChecked::found(home.clone(), ProfileAuthState::Unchecked, None) });
    let signed_in = |label: &str| Command::HubIntegrationProfileChecked(IntegrationProfileChecked { account_label: Some(label.into()), ..IntegrationProfileChecked::found(home.clone(), ProfileAuthState::Ok, None) });
    assert_eq!(asked(&w), 0, "never tested");
    for label in ["first@example.com", "second@example.com"] {
        let before = asked(&w);
        w.pass(1_000);
        w.hub(signed_in(label)).unwrap();
        let kept = profile(&w, &home);
        let late = w.hub(not_known(before)).unwrap();
        assert!(matches!(late.output, Output::Skipped { .. }), "{:?}", late.output);
        assert_eq!(profile(&w, &home), kept);
    }
    // Nothing since: it is not known any more.
    let before = asked(&w);
    w.pass(1_000);
    w.hub(not_known(before)).unwrap();
    let row = profile(&w, &home);
    assert_eq!((row.auth_state, row.account_label.as_str()), (ProfileAuthState::Unchecked, ""));
}
