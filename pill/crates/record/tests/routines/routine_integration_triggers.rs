//! Routines set off by an integration's trigger (a stream or a poll the
//! node that keeps the profile runs, never a webhook) and gates that call
//! an integration before their filter script (Integrations Wave C).
//!
//! What the record holds to: a routine names only a profile its place is
//! given (refused in the same words whether the profile is there or not),
//! an agent's routine waits for the member's yes showing what it watches
//! and what it calls word for word, its events are its own trigger's and
//! never a routine's run's (invariant 9), it stops being set off once its
//! place loses the profile, and a reset starts its cursor afresh.
//!
//! Run with `cargo test -p pill-record --test routines routine_integration_triggers::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const NOT_GIVEN: &str = "this routine's place is not given that integration's profile";

fn node(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

/// GitHub connected on `studio`, with a `work` profile; given to `ops`
/// (when named) at `standard`.
fn github(w: &mut World, studio: &NodeId, ops: Option<&ProjectId>) -> IntegrationProfileId {
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: "github".into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: Some(studio.clone()),
            way: None,
            vault: None,
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    );
    let work: IntegrationProfileId = made(&w.ok(
        w.member(),
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: "github".into(),
            name: "Work".into(),
            slug: Some("work".into()),
            account_label: "octo".into(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Admin,
            git: None,
            provider: None,
            fields: Default::default(),
        }),
    ));
    if let Some(ops) = ops {
        give(w, ops, Some(CapabilityTier::Standard));
    }
    work
}

/// What `ops` is given of GitHub: everything at `tier`, or nothing.
fn give(w: &mut World, ops: &ProjectId, tier: Option<CapabilityTier>) {
    w.ok(
        w.member(),
        Command::IntegrationSetAccess(IntegrationSetAccess {
            place: IntegrationPlace::Project { project: ops.clone() },
            integration_id: "github".into(),
            all_profiles: tier.is_some(),
            max_capability_tier: tier.unwrap_or_default(),
            profiles: Vec::new(),
            runtime: None,
        }),
    );
}

fn trigger_when(profile: &str) -> RoutineWhen {
    RoutineWhen::IntegrationTrigger(IntegrationTriggerWatch {
        integration_id: "github".into(),
        profile_id: profile.into(),
        trigger_id: "prs.opened".into(),
        poll_interval_secs: Some(120),
        debounce_ms: Some(2_000),
        coalesce: true,
        params: Default::default(),
        match_filter: None,
    })
}

fn create(ops: &ProjectId, name: &str, when: RoutineWhen, gate: Option<RoutineGate>) -> RoutineCreate {
    RoutineCreate {
        id: None,
        scope: Scope::Project { project: ops.clone() },
        name: name.into(),
        note: String::new(),
        reads: None,
        when,
        does: RoutineDoes::turn("Review the new pull requests."),
        settings: RoutineSettings::default(),
        gate,
    }
}

fn filter_gate(profile: &str, timeout_ms: Option<u64>) -> RoutineGate {
    RoutineGate {
        script: RoutineScript::Inline { interpreter: "python3".into(), content: "import json,sys\nprs=json.load(sys.stdin)\nnew=[p for p in prs if p['draft'] is False]\nprint(json.dumps(new) if new else '')\n".into() },
        runs_on: RoutineRunsOn::ProjectDefault,
        timeout_ms,
        mode: GateMode::Output,
        env_keys: Vec::new(),
        env_secrets: Default::default(),
        integration_poll: Some(IntegrationPollSpec { integration_id: "github".into(), profile_id: profile.into(), args: vec!["pr".into(), "list".into(), "--json".into(), "number,isDraft".into()], tier: Some(CapabilityTier::ReadOnly) }),
    }
}

fn event(routine: &RoutineId, name: &str, payload: &str) -> Command {
    Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine: routine.clone(),
        event: name.into(),
        payload: Some(payload.into()),
        cause: None,
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    })
}

fn routine(w: &World, id: &RoutineId) -> Routine {
    w.store.find::<Routine>(id.as_str()).unwrap().unwrap()
}

fn runs(w: &World, id: &RoutineId) -> Vec<Run> {
    w.store.all::<Run>().unwrap().into_iter().filter(|r| &r.routine == id).collect()
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("asked of the member: {other:?}"),
    }
}

fn yes(ask: &Ask) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None, note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new() })
}

const LINE: &str = r#"{"integration_id":"github","profile_id":"work","event_type":"prs.opened","item_id":"https://github.com/o/r/pull/7","cursor":"2026-12-15T09:00:00Z","timestamp":1,"payload":{"number":7}}"#;

#[test]
fn a_trigger_names_only_a_profile_its_place_is_given_in_words_that_say_nothing_of_others() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let studio = node(&mut w, "studio", 1);
    github(&mut w, &studio, None);
    // Not given: the same words for the profile that is there and for one
    // that is not, so neither's existence is said.
    for profile in ["work", "nobody-has-this"] {
        let refused = w.refused(w.member(), Command::RoutineCreate(create(&ops, "New PRs", trigger_when(profile), None)));
        assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains(NOT_GIVEN), "{profile}: {refused}");
    }
    give(&mut w, &ops, Some(CapabilityTier::Standard));
    let refused = w.refused(w.member(), Command::RoutineCreate(create(&ops, "New PRs", trigger_when("nobody-has-this"), None)));
    assert!(refused.to_string().contains(NOT_GIVEN), "{refused}");
    // Given: made, on, with a watcher's health of its own.
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create(&ops, "New PRs", trigger_when("work"), None))));
    let row = routine(&w, &id);
    assert_eq!(row.state, RoutineState::On);
    assert!(row.runs_scripts(), "a node runs what sets it off");
    assert_eq!(row.watch.as_ref().map(|h| &h.status), Some(&RoutineWatchStatus::Stopped));
    // Ill-formed is refused as such.
    let mut fast = create(&ops, "Fast", trigger_when("work"), None);
    if let RoutineWhen::IntegrationTrigger(t) = &mut fast.when {
        t.poll_interval_secs = Some(1);
    }
    assert!(matches!(w.refused(w.member(), Command::RoutineCreate(fast)), Rejected::Invalid { .. }));
    // A trigger is a routine's that starts turns or runs a script.
    let mut checks = create(&ops, "Checks", trigger_when("work"), None);
    checks.does = RoutineDoes::Check { name: "x".into() };
    assert!(matches!(w.refused(w.member(), Command::RoutineCreate(checks)), Rejected::Invalid { .. }));
}

#[test]
fn an_agents_trigger_or_integration_gate_waits_for_the_members_yes_showing_it_word_for_word() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let hive = w.hive(&ops);
    let studio = node(&mut w, "studio", 1);
    github(&mut w, &studio, Some(&ops));
    let proposal = create(&ops, "New PRs", trigger_when("work"), None);
    let ask = raised(&w.ok(World::agent(&hive), Command::RoutinePropose(proposal.clone())));
    assert!(w.store.all::<Routine>().unwrap().is_empty(), "nothing is made before the yes");
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("a change") };
    assert!(after.contains("Integration trigger") && after.contains("never a webhook"), "{after}");
    assert!(after.contains("`prs.opened` of `github`, profile `work`") && after.contains("slowed to every 120 s"), "{after}");
    w.ok(w.member(), yes(&ask));
    let made = w.store.all::<Routine>().unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].when, proposal.when, "the trigger round-trips");

    // A gate that calls GitHub first: the call and the filter, together.
    let gated = create(&ops, "Ready PRs", RoutineWhen::Every { interval: 60 * 60 * 1_000 }, Some(filter_gate("work", None)));
    let ask = raised(&w.ok(World::agent(&hive), Command::RoutinePropose(gated.clone())));
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("a change") };
    assert!(after.contains("Integration call, with no shell: `github`, profile `work`, at the read-only level"), "{after}");
    assert!(after.contains(r#"["pr","list","--json","number,isDraft"]"#), "each argument one string: {after}");
    assert!(after.contains("p['draft'] is False"), "the filter word for word: {after}");
    assert!(after.contains("only what the script prints goes on"), "{after}");
    w.ok(w.member(), yes(&ask));
    let row = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Ready PRs").unwrap();
    assert_eq!(row.gate, gated.gate);

    // A change to what it calls is the member's to approve again.
    let mut changed = filter_gate("work", None);
    changed.integration_poll.as_mut().unwrap().args = vec!["issue".into(), "list".into()];
    let asked = w.ok(
        World::agent(&hive),
        Command::RoutineUpdate(RoutineUpdate { routine: row.id.clone(), name: None, note: None, reads: None, when: None, does: None, settings: None, gate: Some(Some(changed)) }),
    );
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
}

#[test]
fn a_gates_call_needs_its_profile_given_and_room_for_both_its_timeouts() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let studio = node(&mut w, "studio", 1);
    github(&mut w, &studio, None);
    let hourly = RoutineWhen::Every { interval: 60 * 60 * 1_000 };
    let refused = w.refused(w.member(), Command::RoutineCreate(create(&ops, "Ready PRs", hourly.clone(), Some(filter_gate("work", None)))));
    assert!(refused.to_string().contains(NOT_GIVEN), "{refused}");
    give(&mut w, &ops, Some(CapabilityTier::ReadOnly));
    // The call has the gate's timeout too: both fit under the cut.
    let refused = w.refused(w.member(), Command::RoutineCreate(create(&ops, "Slow", hourly.clone(), Some(filter_gate("work", Some(GATE_TIMEOUT_MAX_MS))))));
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("twice over"), "{refused}");
    // A filter's output is what goes on: only `output` mode.
    let mut exit_code = filter_gate("work", None);
    exit_code.mode = GateMode::ExitCode;
    assert!(matches!(w.refused(w.member(), Command::RoutineCreate(create(&ops, "Codes", hourly.clone(), Some(exit_code)))), Rejected::Invalid { .. }));
    made::<RoutineId>(&w.ok(w.member(), Command::RoutineCreate(create(&ops, "Ready PRs", hourly, Some(filter_gate("work", None))))));
}

#[test]
fn its_own_events_set_it_off_never_a_routines_and_none_once_its_place_loses_the_profile() {
    let mut w = World::new();
    let ops = w.project("Ops");
    w.hive(&ops);
    let studio = node(&mut w, "studio", 1);
    github(&mut w, &studio, Some(&ops));
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create(&ops, "New PRs", trigger_when("work"), None))));
    // Another trigger's name, or a watcher's, is not its own.
    for other in ["watch", "issues.created"] {
        assert!(matches!(w.hub(event(&id, other, LINE)), Err(Rejected::Invalid { .. })), "{other}");
    }
    // Invariant 9: an event a routine's run made never sets one off.
    let mut looped = event(&id, "prs.opened", LINE);
    if let Command::HubRoutineTriggerEvent(e) = &mut looped {
        e.origin_is_routine = true;
    }
    assert!(matches!(w.hub(looped), Err(Rejected::NotAllowed { .. })));
    // Its own: a run, given the event.
    w.hub(event(&id, "prs.opened", LINE)).expect("its own event is taken");
    let run = runs(&w, &id).pop().expect("a run");
    let trigger = run.trigger.expect("what set it off");
    assert_eq!(trigger.event, "prs.opened");
    assert!(trigger.given().unwrap().contains("\"event_type\":\"prs.opened\""));
    // Its node reports through a watcher's health.
    let report = RoutineWatchReport::Running { node: studio.clone(), started_at: w.now };
    w.hub(Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine: id.clone(), report })).expect("its state is taken");
    assert!(matches!(routine(&w, &id).watch.unwrap().status, RoutineWatchStatus::Running { .. }));
    // Its place loses GitHub: no event sets it off, and it is not turned on
    // again until it is given back.
    w.pass(60_000);
    give(&mut w, &ops, None);
    let refused = w.hub(event(&id, "prs.opened", LINE)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains(NOT_GIVEN), "{refused}");
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: id.clone() }));
    let refused = w.refused(w.member(), Command::RoutineTurnOn(OnRoutine { routine: id.clone() }));
    assert!(refused.to_string().contains(NOT_GIVEN), "{refused}");
    give(&mut w, &ops, Some(CapabilityTier::Standard));
    w.ok(w.member(), Command::RoutineTurnOn(OnRoutine { routine: id }));
}

#[test]
fn a_reset_marks_a_trigger_to_start_its_cursor_afresh_every_time() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let studio = node(&mut w, "studio", 1);
    github(&mut w, &studio, Some(&ops));
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create(&ops, "New PRs", trigger_when("work"), None))));
    assert_eq!(routine(&w, &id).position, None);
    w.ok(w.member(), Command::RoutineResetPosition(OnRoutine { routine: id.clone() }));
    let first = routine(&w, &id).position.expect("a mark");
    assert!(first.starts_with("reset@"), "{first}");
    w.pass(1_000);
    w.ok(w.member(), Command::RoutineResetPosition(OnRoutine { routine: id.clone() }));
    let second = routine(&w, &id).position.expect("a mark");
    assert_ne!(first, second, "each reset is a new mark");
}

/// Trigger Engine v2: what narrows a trigger is what the member says yes
/// to, and an agent that widens it later asks again.
#[test]
fn a_triggers_parameters_and_filter_are_shown_for_the_members_yes_and_a_change_of_either_asks_again() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let hive = w.hive(&ops);
    let studio = node(&mut w, "studio", 1);
    github(&mut w, &studio, Some(&ops));
    let scoped = |repo: &str, login: &str| {
        let mut when = trigger_when("work");
        if let RoutineWhen::IntegrationTrigger(t) = &mut when {
            t.params = [("repo".to_owned(), repo.to_owned())].into();
            t.match_filter = Some(serde_json::from_value(serde_json::json!({ "clauses": [{ "field": "author.login", "op": "eq", "value": login }] })).unwrap());
        }
        when
    };
    let ask = raised(&w.ok(World::agent(&hive), Command::RoutinePropose(create(&ops, "One repo", scoped("octo/app", "ada"), None))));
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("a change") };
    assert!(after.contains("With the parameters:\n```\n{\"repo\":\"octo/app\"}\n```"), "whole, in a fence: {after}");
    assert!(after.contains("Only for events that match all of:\n```\n[{") && after.contains(r#""value":"ada""#), "{after}");
    assert!(after.contains("narrowed by 1 parameter and 1 filter clause"), "{after}");
    w.ok(w.member(), yes(&ask));
    let row = w.store.all::<Routine>().unwrap().into_iter().next().unwrap();
    assert_eq!(row.when, scoped("octo/app", "ada"), "kept as approved");
    for wider in [scoped("octo/other", "ada"), scoped("octo/app", "eve"), trigger_when("work")] {
        let update = Command::RoutineUpdate(RoutineUpdate { routine: row.id.clone(), name: None, note: None, reads: None, when: Some(wider.clone()), does: None, settings: None, gate: None });
        let asked = w.ok(World::agent(&hive), update);
        raised(&asked);
        assert_eq!(routine(&w, &row.id).when, scoped("octo/app", "ada"), "nothing changes before the yes: {wider:?}");
    }
    // Ill-formed is refused before anyone is asked.
    let mut bad = create(&ops, "Bad", scoped("--hostname=x", "ada"), None);
    assert!(matches!(w.refused(w.member(), Command::RoutineCreate(bad.clone())), Rejected::Invalid { .. }));
    bad.when = scoped("octo/app", "ada\nBcc");
    assert!(matches!(w.refused(w.member(), Command::RoutineCreate(bad)), Rejected::Invalid { .. }));
}
