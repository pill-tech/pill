//! Several settings proposed to the member as one ask (`settings.propose`):
//! a part each, with why, every one checked as a thread's own setting is
//! checked before it is asked, in one project, several, or the workspace.
//! Together (the default),
//! nothing is made until every part is answered, and then every yes is made
//! at once, or none when what one was asked about changed since. Apart,
//! each yes is made as it is given.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

const WHY: &str = "The member asked to set up research for the spring launch, so these changes add a research role, a rule for it and a slower check-in.";

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn propose(changes: Vec<serde_json::Value>, together: bool) -> Command {
    command(
        "settings.propose",
        json!({
            "title": "Set up research",
            "context": WHY,
            "together": together,
            "changes": changes,
        }),
    )
}

fn role_create(project: &ProjectId) -> serde_json::Value {
    json!({ "change": { "name": "role.create", "args": { "scope": { "kind": "project", "project": project }, "name": "Research", "text": "Long reading and careful summaries" } }, "why": "Reading needs its own role" })
}

fn rule_add(project: &ProjectId) -> serde_json::Value {
    json!({ "change": { "name": "rule.add", "args": { "scope": { "kind": "project", "project": project }, "text": "Cite every source you summarise" } }, "why": "" })
}

fn heartbeat(project: &ProjectId) -> serde_json::Value {
    json!({ "change": { "name": "project.set_hive_heartbeat", "args": { "project": project, "minutes": 30 } }, "why": "Research moves slowly" })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("asked of the member: {other:?}"),
    }
}

fn answer(ask: &Ask, part: &str, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.id.clone(),
        part: part.into(),
        value,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn research(w: &World, project: &ProjectId) -> Option<Role> {
    w.store.all::<Role>().unwrap().into_iter().find(|r| r.name == "Research" && r.scope == Scope::Project { project: project.clone() })
}

fn cited(w: &World) -> bool {
    w.store.all::<Rule>().unwrap().into_iter().any(|r| r.text == "Cite every source you summarise" && r.state == RuleState::Active)
}

fn heartbeat_of(w: &World, project: &ProjectId) -> Option<u32> {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap().settings.hive_heartbeat_mins
}

/// One ask, a part each, together, the member's: each part a setting's
/// change that names what it is and why, and nothing made before his yes.
#[test]
fn a_bundle_is_one_ask_of_the_member_with_a_part_each() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let sent = w.ok(World::agent(&hive), propose(vec![role_create(&launch), rule_add(&launch), heartbeat(&launch)], true));
    let ask = raised(&sent);
    assert_eq!(ask.title, "Set up research");
    assert_eq!(ask.brief.context, WHY);
    assert!(ask.together);
    assert!(ask.for_hive.is_none(), "a setting is the member's to answer");
    assert_eq!(ask.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["c1", "c2", "c3"]);
    for part in &ask.parts {
        assert!(matches!(&part.spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. }), "{:?}", part.spec);
        let Some(ReviewBlock::Meta(header)) = part.blocks.first() else { panic!("a header first: {:?}", part.blocks) };
        assert_eq!(header.items[0].label, "What");
    }
    let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &ask.parts[0].spec else { unreachable!() };
    assert_eq!(command.name(), "role.create");
    assert_eq!(events_of(&sent.events, EventKind::SettingAsked).len(), 3);
    assert!(events_of(&sent.events, EventKind::SettingChanged).is_empty());
    assert!(research(&w, &launch).is_none() && !cited(&w) && heartbeat_of(&w, &launch).is_none(), "made before his yes");
}

/// The rows a part's blocks draw, its header's among them: a label, its
/// value and its note each.
fn drawn(part: &Part) -> Vec<(String, String, String)> {
    part.blocks
        .iter()
        .filter_map(|block| match block {
            ReviewBlock::Meta(meta) => Some(meta.items.iter().map(|i| (i.label.clone(), i.value.clone(), i.note.clone()))),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A bundled role and rule draw what they set and nothing else: the header
/// (what it is and why), then their own fields, never a row for each field
/// left alone. Edited, they are drawn anew the same way with the header
/// kept, and the asker is told of each by what it is.
#[test]
fn a_bundled_role_and_rule_draw_only_what_they_set_and_keep_their_header_when_edited() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let mut role = role_create(&launch);
    role["change"]["args"]["at_once"] = json!(2);
    role["change"]["args"]["reads_only"] = json!(true);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![role, rule_add(&launch)], true)));
    let row = |label: &str, value: &str| (label.to_owned(), value.to_owned(), String::new());
    assert_eq!(
        drawn(&ask.parts[0]),
        vec![
            row("What", "Create the role Research"),
            row("Why", "Reading needs its own role"),
            row("When to use", "Long reading and careful summaries"),
            row("Threads at once", "2"),
            row("Read only", "On"),
            row("Scope", "Spring launch"),
        ]
    );
    assert_eq!(drawn(&ask.parts[1]), vec![row("What", "Add a rule"), row("Text", "Cite every source you summarise"), row("Scope", "Spring launch")]);

    let member = w.member();
    let edit = command("ask.edit", json!({ "ask": ask.id, "part": "c1", "patch": { "kind": "change", "proposal": { "kind": "role", "name": "Reading", "clear_at_once": true } } }));
    w.ok(member, edit);
    let ask = w.store.find::<Ask>(ask.id.as_str()).unwrap().unwrap();
    assert_eq!(
        drawn(&ask.parts[0]),
        vec![
            row("What", "Create the role Reading"),
            row("Why", "Reading needs its own role"),
            row("When to use", "Long reading and careful summaries"),
            row("Read only", "On"),
            row("Scope", "Spring launch"),
        ]
    );
}

/// A new role given a place called "None" says so: a grant is read off what
/// is given, never off its name. The half that gives nothing is not said.
#[test]
fn a_new_roles_place_called_none_is_said() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let place = w.place("None", 1);
    let mut role = role_create(&launch);
    role["change"]["args"]["may_use"] = json!({ "places": [place], "connections": [] });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![role], true)));
    let rows = drawn(&ask.parts[0]);
    assert!(rows.contains(&("Places".to_owned(), "None".to_owned(), String::new())), "{rows:?}");
    assert!(!rows.iter().any(|(label, _, _)| label == "Integrations"), "{rows:?}");
}

/// Another project's rule or role changed in a bundle names that project in
/// its header, the one place the ask says whose it is.
#[test]
fn a_bundle_about_another_project_names_it_in_every_header() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let hive = w.hive(&launch);
    let movers = w.role("Movers", |r| r.scope = Scope::Project { project: office.clone() });
    let member = w.member();
    let rule: RuleId = made(&w.ok(member, command("rule.add", json!({ "scope": { "kind": "project", "project": office }, "text": "Book the lift first" }))));
    let ask = raised(&w.ok(
        World::agent(&hive),
        propose(
            vec![
                json!({ "change": { "name": "role.update", "args": { "role": movers, "may_decide": ["spends"] } }, "why": "Vans are paid on the day" }),
                json!({ "change": { "name": "rule.edit", "args": { "rule": rule, "text": "Book the lift and the van first" } }, "why": "The van was missed" }),
            ],
            true,
        ),
    ));
    let what = |part: &Part| drawn(part).into_iter().find(|(label, _, _)| label == "What").map(|(_, value, _)| value).unwrap();
    assert_eq!(what(&ask.parts[0]), "Change the role Movers in The office move: can approve");
    assert_eq!(what(&ask.parts[1]), "Change a rule in The office move");
}

/// Only a thread proposes, and one to thirty-two changes.
#[test]
fn a_bundle_is_a_threads_of_one_to_thirty_two_changes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let member = w.member();
    let refused = w.refused(member, propose(vec![rule_add(&launch)], true));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&hive), propose(Vec::new(), true));
    assert!(refused.to_string().contains("1 to 32"), "{refused}");
    let refused = w.refused(World::agent(&hive), propose((0..33).map(|_| rule_add(&launch)).collect(), true));
    assert!(refused.to_string().contains("1 to 32"), "{refused}");
    let mut long = rule_add(&launch);
    long["why"] = json!("why\nnot");
    let refused = w.refused(World::agent(&hive), propose(vec![long], true));
    assert!(refused.to_string().contains("why"), "{refused}");
    let thin = command("settings.propose", json!({ "title": "Set up", "context": "ok", "changes": [rule_add(&launch)] }));
    w.refused(World::agent(&hive), thin);
}

/// A change naming a row across a sealed wall is refused exactly as one
/// naming a row that is not there.
#[test]
fn a_sealed_row_reads_as_one_not_there() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let vault = w.project("Vault");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Vault", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": vault, "compartment": sealed })));
    let hidden = w.role("Keeper", |r| r.scope = Scope::Project { project: vault.clone() });
    let missing = "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let hive = w.hive(&launch);
    let rename = |role: &str| json!({ "change": { "name": "role.update", "args": { "role": role, "name": "Renamed" } }, "why": "" });
    let sealed_refusal = w.refused(World::agent(&hive), propose(vec![rule_add(&launch), rename(hidden.as_str())], true));
    let missing_refusal = w.refused(World::agent(&hive), propose(vec![rule_add(&launch), rename(missing)], true));
    let (Rejected::NotFound { row: a }, Rejected::NotFound { row: b }) = (&sealed_refusal, &missing_refusal) else {
        panic!("{sealed_refusal:?} / {missing_refusal:?}");
    };
    assert_eq!(a.kind, b.kind);
    assert_eq!(sealed_refusal.to_string().replace(hidden.as_str(), "X"), missing_refusal.to_string().replace(missing, "X"));
}

/// Together: one yes makes nothing; the last answer makes every yes, in
/// order, and a no is left out.
#[test]
fn together_every_yes_is_made_once_all_are_answered() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![role_create(&launch), rule_add(&launch), heartbeat(&launch)], true)));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    assert!(research(&w, &launch).is_none(), "made before every part was answered");
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::No));
    assert!(research(&w, &launch).is_none() && !cited(&w));
    let last = w.ok(w.member(), answer(&ask, "c3", AnswerValue::Yes));
    assert!(research(&w, &launch).is_some());
    assert!(!cited(&w), "a no is never made");
    assert_eq!(heartbeat_of(&w, &launch), Some(30));
    assert_eq!(events_of(&last.events, EventKind::SettingChanged).len(), 2);
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Answered);
    for id in ["c1", "c3"] {
        assert!(ask.part(id).and_then(|p| p.answer.as_ref()).is_some_and(|a| a.used.is_some()), "{id} used");
    }
}

/// Apart: each yes is made as it is given.
#[test]
fn apart_each_yes_is_made_as_it_is_given() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![rule_add(&launch), heartbeat(&launch)], false)));
    assert!(!ask.together);
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    assert_eq!(heartbeat_of(&w, &launch), Some(30));
    assert!(!cited(&w));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    assert!(cited(&w));
}

/// A role changed after the bundle was asked: nothing of it is made, the
/// ask is withdrawn saying why, and the thread is told.
#[test]
fn a_role_changed_since_stops_the_whole_bundle() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let limit = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "at_once": 2 } }, "why": "Two reviews at a time" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit, rule_add(&launch)], true)));
    // The member changes the role meanwhile.
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "text": "Reviews drafts" })));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    let row = w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap();
    assert_eq!(row.at_once, None, "made though the role changed");
    assert!(!cited(&w), "half a bundle made");
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn);
    let note = ask.withdrawn.map(|w| w.note).unwrap_or_default();
    assert!(note.contains("Reviewer") && note.contains("none of these changes"), "{note}");
}

/// A role changed by an earlier part of the same bundle does not stop a
/// later part about the same role: the bundle was weighed whole first.
#[test]
fn two_parts_about_one_role_are_both_made() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let limit = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "at_once": 2 } }, "why": "" });
    let words = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "text": "Reviews every draft" } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit, words], true)));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    let row = w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap();
    assert_eq!(row.at_once, Some(2));
    assert_eq!(row.text, "Reviews every draft");
}

/// A role's change that changes nothing is refused, naming it, never asked.
#[test]
fn a_change_that_changes_nothing_is_refused() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let same = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "name": "Reviewer" } }, "why": "" });
    let refused = w.refused(World::agent(&hive), propose(vec![rule_add(&launch), same], true));
    assert!(refused.to_string().contains("changes nothing"), "{refused}");
}

/// An outcome and a routine proposed in a bundle are asked as their own
/// commands ask them, and made with the rest once every part is answered.
#[test]
fn an_outcome_and_a_routine_ride_in_a_bundle() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let routine = json!({ "change": { "name": "routine.propose", "args": { "scope": { "kind": "project", "project": launch }, "name": "Weekly digest", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up the week's reading" } } }, "why": "" });
    let outcome = json!({ "change": { "name": "outcome.propose", "args": { "project": launch, "title": "Reading list done", "statement": "Every source read" } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![routine, outcome, rule_add(&launch)], true)));
    assert!(matches!(&ask.parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Routine { .. }), .. }));
    assert!(matches!(&ask.parts[1].spec, PartSpec::Change { of: Some(ChangeOf::Outcome { .. }), .. }));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    assert!(w.store.all::<Routine>().unwrap().iter().all(|r| r.name != "Weekly digest"), "made before every part was answered");
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    w.ok(w.member(), answer(&ask, "c3", AnswerValue::Yes));
    assert!(w.store.all::<Routine>().unwrap().iter().any(|r| r.name == "Weekly digest"));
    assert!(cited(&w));
}

/// A no given last still makes what was said yes to before it, answered one
/// at a time or all in one step.
#[test]
fn a_no_to_the_last_routine_of_a_bundle_makes_the_others() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let routine = |name: &str| json!({ "change": { "name": "routine.propose", "args": { "scope": { "kind": "project", "project": launch }, "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up the week's reading" } } }, "why": "" });
    let made = |w: &World, name: &str| w.store.all::<Routine>().unwrap().iter().filter(|r| r.name == name).count();

    let ask = raised(&w.ok(World::agent(&hive), propose(vec![routine("Weekly digest"), routine("Daily digest")], true)));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    assert_eq!(made(&w, "Weekly digest"), 0, "waits for the other");
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::No));
    assert_eq!((made(&w, "Weekly digest"), made(&w, "Daily digest")), (1, 0));

    let ask = raised(&w.ok(World::agent(&hive), propose(vec![routine("Monthly digest"), routine("Hourly digest")], true)));
    let answers = json!([{ "ask": ask.id, "part": "c1", "value": { "kind": "yes" } }, { "ask": ask.id, "part": "c2", "value": { "kind": "no" } }]);
    let done = w.ok(w.member(), command("ask.answer_many", json!({ "answers": answers, "through": "web" })));
    assert_eq!((made(&w, "Monthly digest"), made(&w, "Hourly digest")), (1, 0));
    assert_eq!(events_of(&done.events, EventKind::RoutineDeclined).len(), 1);
}

/// Two yeses of different kinds in one bundle are one bundle: a role
/// changed since stops the outcome that rode with it too, and nothing is
/// made.
#[test]
fn a_lapsed_setting_stops_an_outcome_in_its_bundle() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let limit = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "at_once": 2 } }, "why": "" });
    let outcome = json!({ "change": { "name": "outcome.propose", "args": { "project": launch, "title": "Reviews on time", "statement": "Every draft reviewed in a day" } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit, outcome], true)));
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "text": "Reviews drafts" })));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    assert!(w.store.all::<Outcome>().unwrap().iter().all(|o| o.title != "Reviews on time"), "an outcome outlived its bundle's lapse");
    assert_eq!(w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().at_once, None);
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn);
    let note = ask.withdrawn.map(|w| w.note).unwrap_or_default();
    assert!(note.contains("none of these changes"), "{note}");
}

/// Apart, a part that lapsed is spent alone: the rest stay open and are
/// made as each is answered, and the member reads why that one was not.
#[test]
fn apart_a_lapsed_part_leaves_the_rest_answerable() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let limit = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "at_once": 2 } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit, rule_add(&launch)], false)));
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "text": "Reviews drafts" })));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    assert_eq!(w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().at_once, None, "made though the role changed");
    let open = w.ask(&ask.id);
    assert_eq!(open.state, AskState::Open, "the other part was withdrawn with it");
    assert!(open.part("c1").and_then(|p| p.answer.as_ref()).is_some_and(|a| a.used.is_some()));
    assert!(open.updates.iter().any(|u| u.reason.contains("Reviewer")), "{:?}", open.updates);
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    assert!(cited(&w));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);
    // Told whole at the end: the lapsed part as not made, never a plain yes.
    let said = told(&w, &hive);
    assert!(said.contains("yes, not made:"), "{said}");
    assert_eq!(said.matches(": yes").count(), said.matches(": yes, not made:").count() + 1, "only the rule's yes is a plain yes: {said}");
}

/// What the hub last queued on a thread to tell it of answers.
fn told(w: &World, thread: &ThreadId) -> String {
    w.store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .unwrap()
        .queued
        .iter()
        .rev()
        .find(|m| m.id.starts_with(pill_record::TOLD))
        .map(|m| m.text.clone())
        .unwrap_or_default()
}

/// Apart, the last part lapsing never withdraws the ask: it is answered,
/// and the asker is told both the yes that was made and the one that was
/// not.
#[test]
fn apart_last_lapsed_part_still_tells_earlier_yeses() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let limit = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "at_once": 2 } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![rule_add(&launch), limit], false)));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    assert!(cited(&w), "the rule is made as its yes is given");
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "text": "Reviews drafts" })));
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    assert_eq!(w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().at_once, None, "made though the role changed");
    let done = w.ask(&ask.id);
    assert_eq!(done.state, AskState::Answered, "withdrawn though a part was made");
    assert!(done.part("c2").and_then(|p| p.answer.as_ref()).is_some_and(|a| a.lapsed.is_some()));
    let said = told(&w, &hive);
    assert!(said.contains("Cite every source") || said.contains("rule"), "{said}");
    assert!(said.contains("yes, not made:") && said.contains("Reviewer"), "{said}");
}

/// A setting the record refuses as it is made, though its row did not
/// change (its harness removed since), rolls back the outcome that rode in
/// its bundle: nothing is made, and the ask stays open.
#[test]
fn a_refused_setting_rolls_back_an_outcome_in_its_bundle() {
    let mut w = World::new();
    w.harness("a harness");
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    let hive = w.hive(&launch);
    let model = json!({ "change": { "name": "role.update", "args": { "role": reviewer, "model": "m", "harness": "a harness" } }, "why": "" });
    let outcome = json!({ "change": { "name": "outcome.propose", "args": { "project": launch, "title": "Reviews on time" } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![model, outcome], true)));
    let rev = w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().rev;
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "a harness".into() }));
    assert_eq!(w.store.find::<Role>(reviewer.as_str()).unwrap().unwrap().rev, rev, "the role itself is as it was");
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    let refused = w.refused(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    assert!(matches!(&refused, Rejected::AskPart { part, .. } if part == "c1"), "the part that stopped it, not the one answered last: {refused:?}");
    assert!(w.store.all::<Outcome>().unwrap().iter().all(|o| o.title != "Reviews on time"), "an outcome outlived its bundle's refusal");
    assert_eq!(w.ask(&ask.id).state, AskState::Open);
}

/// The asker is told each bundled change apart, by what it is, never the
/// same words for every line.
#[test]
fn each_bundled_change_is_told_by_what_it_is() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![role_create(&launch), heartbeat(&launch)], true)));
    w.ok(w.member(), answer(&ask, "c1", AnswerValue::Yes));
    w.ok(w.member(), answer(&ask, "c2", AnswerValue::Yes));
    let told = w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().queued.iter().rev().find(|m| m.id.starts_with(pill_record::TOLD)).map(|m| m.text.clone()).unwrap_or_default();
    assert!(told.contains("Research") && !told.contains("The proposed change"), "{told}");
}

// ------------------------------------------------- across several projects

/// What a part's header says it is.
fn what(part: &Part) -> String {
    drawn(part).into_iter().find(|(label, _, _)| label == "What").map(|(_, value, _)| value).unwrap_or_else(|| panic!("no header: {:?}", part.blocks))
}

fn auditor(w: &mut World, project: &ProjectId) -> RoleId {
    w.role("gate-auditor", |r| r.scope = Scope::Project { project: project.clone() })
}

fn limit(role: &RoleId) -> serde_json::Value {
    json!({ "change": { "name": "role.update", "args": { "role": role, "at_once": 2 } }, "why": "" })
}

fn workspace_rule() -> serde_json::Value {
    json!({ "change": { "name": "rule.add", "args": { "scope": { "kind": "workspace" }, "text": "Audits read the exact commit" } }, "why": "Every project's audits" })
}

fn at_once(w: &World, role: &RoleId) -> Option<u32> {
    w.store.find::<Role>(role.as_str()).unwrap().unwrap().at_once
}

fn audited(w: &World) -> bool {
    w.store.all::<Rule>().unwrap().into_iter().any(|r| r.text == "Audits read the exact commit" && r.scope == Scope::Workspace && r.state == RuleState::Active)
}

/// Every part answered yes in one step, as the app's Approve all sends it.
fn yes_to_all(ask: &Ask) -> Command {
    let answers: Vec<_> = ask.parts.iter().map(|part| json!({ "ask": ask.id, "part": part.id, "value": { "kind": "yes" } })).collect();
    command("ask.answer_many", json!({ "answers": answers, "through": "web" }))
}

/// Changes in two projects and the workspace are one ask, and each part's
/// header says where it is: the asking thread's own project and the
/// workspace too, and never twice where a title names its project already.
#[test]
fn a_bundle_across_projects_says_where_every_part_is() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let (ours, theirs) = (auditor(&mut w, &launch), auditor(&mut w, &books));
    let shared = w.role("Reader", |r| r.scope = Scope::Workspace);
    let hive = w.hive(&launch);
    let routine = json!({ "change": { "name": "routine.propose", "args": { "scope": { "kind": "project", "project": launch }, "name": "Weekly digest", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up the week" } } }, "why": "" });
    let outcome = json!({ "change": { "name": "outcome.propose", "args": { "project": launch, "title": "Audits on time" } }, "why": "" });
    let changes = vec![limit(&ours), limit(&theirs), limit(&shared), rule_add(&launch), workspace_rule(), role_create(&books), heartbeat(&books), routine, outcome];
    let ask = raised(&w.ok(World::agent(&hive), propose(changes, true)));
    assert_eq!(
        ask.parts.iter().map(what).collect::<Vec<_>>(),
        [
            "Change the role gate-auditor in Spring launch: threads at once",
            "Change the role gate-auditor in Books: threads at once",
            "Change the role Reader in Workspace: threads at once",
            "Add a rule in Spring launch",
            "Add a rule in Workspace",
            "Create the role Research in Books",
            &what(&ask.parts[6]),
            "A new routine: Weekly digest in Spring launch",
            "A new outcome: Audits on time in Spring launch",
        ]
    );
    assert_eq!(what(&ask.parts[6]).matches("Books").count(), 1, "{}", what(&ask.parts[6]));
    // In one place, nothing more is said than before.
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit(&ours), rule_add(&launch)], true)));
    assert_eq!(ask.parts.iter().map(what).collect::<Vec<_>>(), ["Change the role gate-auditor: threads at once", "Add a rule"]);
}

/// A rollout over thirteen projects and the workspace, and the most changes
/// one bundle takes, are each one ask whose parts all show what they change,
/// made whole by one step.
#[test]
fn a_rollout_across_many_projects_is_approved_in_one_step() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    for many in [13, 31] {
        let roles: Vec<(String, RoleId)> = (0..many)
            .map(|n| {
                let name = format!("Project {many}-{n}");
                let project = w.project(&name);
                (name, auditor(&mut w, &project))
            })
            .collect();
        let mut changes: Vec<_> = roles.iter().map(|(_, role)| limit(role)).collect();
        let mut rule = workspace_rule();
        rule["change"]["args"]["text"] = json!(format!("Audits of {many}"));
        changes.push(rule);
        let ask = raised(&w.ok(World::agent(&hive), propose(changes, true)));
        assert_eq!(ask.parts.len(), many + 1);
        for (part, (name, _)) in ask.parts.iter().zip(&roles) {
            assert_eq!(what(part), format!("Change the role gate-auditor in {name}: threads at once"));
            assert!(part.blocks.len() > 1, "its fields are shown, not its header alone: {:?}", part.blocks);
        }
        w.ok(w.member(), yes_to_all(&ask));
        assert!(roles.iter().all(|(_, role)| at_once(&w, role) == Some(2)));
        assert!(w.store.all::<Rule>().unwrap().iter().any(|r| r.text == format!("Audits of {many}")));
        assert_eq!(w.ask(&ask.id).state, AskState::Answered);
    }
}

/// A sealed project, and a role in one, read exactly as ones not there, with
/// a project the thread does see beside them and in either order.
#[test]
fn a_sealed_project_in_a_bundle_across_projects_reads_as_one_not_there() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let vault = w.project("Vault");
    let hidden = auditor(&mut w, &vault);
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Vault", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": vault, "compartment": sealed })));
    let hive = w.hive(&launch);
    let no_project = ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    let no_role = RoleId::parse("rol_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    let pairs = [
        (rule_add(&vault), rule_add(&no_project), vault.to_string(), no_project.to_string()),
        (heartbeat(&vault), heartbeat(&no_project), vault.to_string(), no_project.to_string()),
        (limit(&hidden), limit(&no_role), hidden.to_string(), no_role.to_string()),
    ];
    for (sealed, missing, sealed_id, missing_id) in pairs {
        for last in [true, false] {
            let beside = |change: &serde_json::Value| {
                let mut changes = vec![rule_add(&launch), rule_add(&books)];
                changes.insert(if last { 2 } else { 0 }, change.clone());
                propose(changes, true)
            };
            let a = w.refused(World::agent(&hive), beside(&sealed));
            let b = w.refused(World::agent(&hive), beside(&missing));
            assert!(matches!((&a, &b), (Rejected::NotFound { .. }, Rejected::NotFound { .. })), "{a:?} / {b:?}");
            assert_eq!(a.to_string().replace(&sealed_id, "X"), b.to_string().replace(&missing_id, "X"));
            assert!(!a.to_string().contains("Vault"), "{a}");
        }
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "asked all the same");
}

/// What only a project's own Hive proposes is still refused of another
/// project's, whatever else rides in the bundle.
#[test]
fn a_bundle_across_projects_carries_no_more_say_than_each_change_has() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let hive = w.hive(&launch);
    let on = !w.store.find::<Project>(books.as_str()).unwrap().unwrap().settings.memory.on;
    for theirs in [
        json!({ "change": { "name": "outcome.propose", "args": { "project": books, "title": "Close the month" } }, "why": "" }),
        json!({ "change": { "name": "project.set_memory", "args": { "project": books, "on": on } }, "why": "" }),
        json!({ "change": { "name": "routine.propose", "args": { "scope": { "kind": "project", "project": books }, "name": "Close", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Close the month" } } }, "why": "" }),
    ] {
        let refused = w.refused(World::agent(&hive), propose(vec![rule_add(&launch), theirs], true));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    }
}

/// What the hub queued on a thread to tell it a whole bundle lapsed.
fn told_lapsed(w: &World, thread: &ThreadId) -> String {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    row.queued.iter().rev().find(|m| m.id.starts_with("bundle-lapsed:")).map(|m| m.text.clone()).unwrap_or_else(|| panic!("not told: {:?}", row.queued))
}

/// Together, a role changed since in one project stops the changes in every
/// other, and the note and the asker are told which project's it was.
#[test]
fn together_a_role_changed_in_one_project_stops_every_other_and_is_named() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let (ours, theirs) = (auditor(&mut w, &launch), auditor(&mut w, &books));
    let hive = w.hive(&launch);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit(&ours), limit(&theirs), workspace_rule()], true)));
    w.ok(w.member(), command("role.update", json!({ "role": theirs, "text": "Audits the books" })));
    w.ok(w.member(), yes_to_all(&ask));
    assert_eq!((at_once(&w, &ours), at_once(&w, &theirs)), (None, None));
    assert!(!audited(&w), "half a bundle made");
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn);
    let note = ask.withdrawn.map(|w| w.note).unwrap_or_default();
    assert!(note.contains("The role gate-auditor in Books changed") && note.contains("none of these changes"), "{note}");
    let told = told_lapsed(&w, &hive);
    assert!(told.contains("the role gate-auditor in Books changed"), "{told}");
}

/// Together, one project's change the record refuses as it is made rolls
/// back another's made in the same step, and says whose it was.
#[test]
fn together_a_change_refused_in_one_project_rolls_back_the_others() {
    let mut w = World::new();
    w.harness("a harness");
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let (ours, theirs) = (auditor(&mut w, &launch), auditor(&mut w, &books));
    let hive = w.hive(&launch);
    let model = json!({ "change": { "name": "role.update", "args": { "role": theirs, "model": "m", "harness": "a harness" } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit(&ours), workspace_rule(), model], true)));
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "a harness".into() }));
    let refused = w.refused(w.member(), yes_to_all(&ask));
    assert!(matches!(&refused, Rejected::AskPart { part, .. } if part == "c3") && refused.to_string().contains("gate-auditor in Books"), "{refused:?}");
    assert_eq!(at_once(&w, &ours), None, "a change in one project outlived its bundle's refusal");
    assert!(!audited(&w));
    assert_eq!(w.ask(&ask.id).state, AskState::Open);
}

/// A role sealed away from the asker since, then changed, stops the bundle
/// as one removed does: neither it nor its project is named to the thread.
#[test]
fn together_a_role_sealed_away_since_is_not_named() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let (ours, theirs) = (auditor(&mut w, &launch), w.role("Bookkeeper", |r| r.scope = Scope::Project { project: books.clone() }));
    let hive = w.hive(&launch);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit(&ours), limit(&theirs)], true)));
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Private", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": books, "compartment": sealed })));
    w.ok(w.member(), command("project.rename", json!({ "project": books, "name": "Acquisition" })));
    w.ok(w.member(), command("role.update", json!({ "role": theirs, "name": "Closer" })));
    w.ok(w.member(), yes_to_all(&ask));
    assert_eq!((at_once(&w, &ours), at_once(&w, &theirs)), (None, None));
    let note = w.ask(&ask.id).withdrawn.map(|w| w.note).unwrap_or_default();
    let told = told_lapsed(&w, &hive);
    for said in [&note, &told] {
        assert!(!said.is_empty() && !said.contains("Closer") && !said.contains("Acquisition"), "{said}");
    }
}

/// Apart, one project's lapsed change leaves every other to be made, and
/// says which project's it was.
#[test]
fn apart_a_role_changed_in_one_project_leaves_the_others() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let (ours, theirs) = (auditor(&mut w, &launch), auditor(&mut w, &books));
    let hive = w.hive(&launch);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit(&theirs), limit(&ours), workspace_rule()], false)));
    w.ok(w.member(), command("role.update", json!({ "role": theirs, "text": "Audits the books" })));
    w.ok(w.member(), yes_to_all(&ask));
    assert_eq!((at_once(&w, &ours), at_once(&w, &theirs)), (Some(2), None));
    assert!(audited(&w));
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Answered);
    let lapsed: Vec<&str> = ask.parts.iter().filter(|p| p.answer.as_ref().is_some_and(|a| a.lapsed.is_some())).map(|p| p.id.as_str()).collect();
    assert_eq!(lapsed, ["c1"]);
    let told = told(&w, &hive);
    assert!(told.contains("gate-auditor in Books"), "{told}");
}

/// A part the member edits in a bundle across projects still says where it
/// is and why, its own thread's project and an outcome's too; in a bundle of
/// one place, no more than before.
#[test]
fn an_edited_part_still_says_where_it_is_and_why() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Books");
    let hive = w.hive(&launch);
    let outcome = json!({ "change": { "name": "outcome.propose", "args": { "project": launch, "title": "Audits on time" } }, "why": "Two were late" });
    let edit = |ask: &Ask, part: &str, proposal: serde_json::Value| command("ask.edit", json!({ "ask": ask.id, "part": part, "patch": { "kind": "change", "proposal": proposal } }));
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![role_create(&launch), rule_add(&books), workspace_rule(), outcome], true)));
    w.ok(w.member(), edit(&ask, "c1", json!({ "kind": "role", "name": "Reading" })));
    w.ok(w.member(), edit(&ask, "c2", json!({ "kind": "rule", "text": "Cite the page too" })));
    w.ok(w.member(), edit(&ask, "c3", json!({ "kind": "rule", "text": "Audits read one commit" })));
    w.ok(w.member(), edit(&ask, "c4", json!({ "kind": "outcome", "title": "Audits in a day" })));
    let ask = w.ask(&ask.id);
    assert_eq!(ask.parts.iter().map(what).collect::<Vec<_>>(), ["Create the role Reading in Spring launch", "Add a rule in Books", "Add a rule in Workspace", "A new outcome: Audits in a day in Spring launch"]);
    let why = |part: &Part| drawn(part).into_iter().find(|(label, _, _)| label == "Why").map(|(_, value, _)| value);
    assert_eq!(ask.parts.iter().map(why).collect::<Vec<_>>(), [Some("Reading needs its own role".to_owned()), None, Some("Every project's audits".to_owned()), Some("Two were late".to_owned())]);

    let one = raised(&w.ok(World::agent(&hive), propose(vec![role_create(&launch), rule_add(&launch)], true)));
    w.ok(w.member(), edit(&one, "c1", json!({ "kind": "role", "name": "Reading" })));
    assert_eq!(what(&w.ask(&one.id).parts[0]), "Create the role Reading");
}

/// The workspace's changes alone, asked from a project's thread, say they
/// are the workspace's, edited too: the thread's own project is never read
/// into a header that names none.
#[test]
fn a_bundle_of_the_workspace_asked_from_a_project_says_it_is_the_workspaces() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let shared = w.role("Reader", |r| r.scope = Scope::Workspace);
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![limit(&shared), workspace_rule()], true)));
    assert_eq!(ask.parts.iter().map(what).collect::<Vec<_>>(), ["Change the role Reader in Workspace: threads at once", "Add a rule in Workspace"]);
    w.ok(w.member(), command("ask.edit", json!({ "ask": ask.id, "part": "c2", "patch": { "kind": "change", "proposal": { "kind": "rule", "text": "Audits read one commit" } } })));
    assert_eq!(what(&w.ask(&ask.id).parts[1]), "Add a rule in Workspace");
    w.ok(w.member(), command("role.update", json!({ "role": shared, "text": "Reads the exact commit" })));
    w.ok(w.member(), yes_to_all(&ask));
    let note = w.ask(&ask.id).withdrawn.map(|w| w.note).unwrap_or_default();
    assert!(note.contains("The role Reader in Workspace changed"), "{note}");
}

/// A workspace's role is seen from open work alone: changed after the thread
/// that asked went behind a sealed wall, or came to straddle one, it stops
/// the bundle as one removed does, and is named to nobody.
#[test]
fn together_a_workspace_role_is_not_named_to_an_asker_sealed_or_straddling_since() {
    for straddles in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let books = w.project("Books");
        let shared = w.role("Reader", |r| r.scope = Scope::Workspace);
        let asker = if straddles {
            // Its work is the launch's, and its parent's is the books': once
            // the books are sealed, it has a side on each.
            let root = w.hive(&books);
            let mut create = new_thread(Some(&launch), "Launch, from the books");
            create.parent = Some(ThreadParent { thread: root, parent_as: ParentAs::Helper });
            made(&w.ok(w.member(), Command::ThreadCreate(create)))
        } else {
            w.hive(&launch)
        };
        let ask = raised(&w.ok(World::agent(&asker), propose(vec![limit(&shared), rule_add(&launch)], true)));
        let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Private", "sealed": true }))));
        let behind = if straddles { &books } else { &launch };
        w.ok(w.member(), command("project.set_compartment", json!({ "project": behind, "compartment": sealed })));
        w.ok(w.member(), command("role.update", json!({ "role": shared, "name": "Closer" })));
        w.ok(w.member(), yes_to_all(&ask));
        assert_eq!(at_once(&w, &shared), None);
        assert!(!cited(&w), "half a bundle made");
        let after = w.ask(&ask.id);
        assert_eq!(after.state, AskState::Withdrawn);
        let note = after.withdrawn.map(|w| w.note).unwrap_or_default();
        let told = told_lapsed(&w, &asker);
        for said in [&note, &told] {
            assert!(!said.is_empty() && !said.contains("Closer") && !said.contains("Reader"), "straddles: {straddles}: {said}");
        }
        assert!(told.contains("a role was removed"), "read as one removed: {told}");
    }
}

/// A change with no lapse of its own that the record refuses as it is made
/// stops the bundle by its part's id, and the words say which change it was.
#[test]
fn together_a_setting_refused_outright_is_named_by_its_part() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let books = w.project("Networking");
    let hive = w.hive(&launch);
    let rule: RuleId = made(&w.ok(w.member(), command("rule.add", json!({ "scope": { "kind": "project", "project": books }, "text": "Name the port" }))));
    let edit = json!({ "change": { "name": "rule.edit", "args": { "rule": rule, "text": "Name the port and the host" } }, "why": "" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![rule_add(&launch), edit], true)));
    w.ok(w.member(), command("rule.remove", json!({ "rule": rule })));
    let refused = w.refused(w.member(), yes_to_all(&ask));
    assert!(matches!(&refused, Rejected::AskPart { part, .. } if part == "c2"), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains(&what(&ask.parts[1])) && said.contains("in Networking") && said.contains("Nothing in this ask was changed"), "{said}");
    assert!(!cited(&w), "half a bundle made");
    assert_eq!(w.ask(&ask.id).state, AskState::Open);
}

/// A rule's change says what the rule was, asked alone or in a bundle: in the
/// words, and in the row its new words are drawn in, long ones line by line.
/// The member's edit keeps it.
#[test]
fn a_rules_change_says_what_the_rule_was() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let member = w.member().member().cloned().unwrap();
    let mut rule = |text: &str| -> RuleId {
        let origin = json!({ "member": member, "words": text, "at": 1 });
        let made = w.ok(w.member(), command("rule.add", json!({ "scope": { "kind": "project", "project": launch }, "text": text, "origin": origin })));
        match made.output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("a rule: {other:?}"),
        }
    };
    let long = "Cite every source, with its date and its author. ".repeat(8);
    let (short_rule, long_rule) = (rule("Cite every\n  source"), rule(&long));
    let edit = |rule: &RuleId, text: &str| json!({ "change": { "name": "rule.edit", "args": { "rule": rule, "text": text } }, "why": "Dates were missing" });
    let ask = raised(&w.ok(World::agent(&hive), propose(vec![edit(&short_rule, "Cite every source and its date"), edit(&long_rule, "Cite sources")], true)));
    let said = |part: &Part| match &part.spec {
        PartSpec::Change { before, after, .. } => (before.clone(), after.clone()),
        other => panic!("a change: {other:?}"),
    };
    let row = |part: &Part| {
        let items = part.blocks.iter().filter_map(|b| if let ReviewBlock::Meta(m) = b { Some(m.items.clone()) } else { None }).flatten();
        items.filter(|i| !["What", "Why"].contains(&i.label.as_str())).map(|i| (i.label, i.value, i.note)).collect::<Vec<_>>()
    };
    let was = |now: &str| vec![("Text".to_owned(), now.to_owned(), "Was: Cite every source".to_owned())];
    assert_eq!(said(&ask.parts[0]), ("Text: Cite every source".into(), "Text: Cite every source and its date".into()));
    assert_eq!(row(&ask.parts[0]), was("Cite every source and its date"));
    assert_eq!(said(&ask.parts[1]).0, format!("Text: {}", long.trim()));
    assert!(ask.parts[1].blocks.iter().any(|b| matches!(b, ReviewBlock::Diff(d) if d.title == "Text" && d.before == long.trim() && d.after == "Cite sources")), "{:?}", ask.parts[1].blocks);

    let patch = json!({ "kind": "change", "proposal": { "kind": "rule", "text": "Cite every source, dated" } });
    w.ok(w.member(), command("ask.edit", json!({ "ask": ask.id, "part": ask.parts[0].id, "patch": patch })));
    let ask = w.ask(&ask.id);
    assert_eq!(said(&ask.parts[0]), ("Text: Cite every source".into(), "Text: Cite every source, dated".into()));
    assert_eq!(row(&ask.parts[0]), was("Cite every source, dated"));

    // Asked alone; and one that leaves its words says which rule it is.
    let elsewhere = w.project("The office move");
    let other = w.thread(Some(&elsewhere), "Book the van");
    let ask = raised(&w.ok(World::agent(&other), command("rule.edit", json!({ "rule": short_rule, "text": "Cite nothing" }))));
    assert_eq!(said(&ask.parts[0]), ("Text: Cite every source".into(), "Text: Cite nothing".into()));
    assert_eq!(row(&ask.parts[0]), was("Cite nothing"));
    let ask = raised(&w.ok(World::agent(&other), command("rule.edit", json!({ "rule": short_rule, "private": true }))));
    assert_eq!(said(&ask.parts[0]).0, "Cite every source");
    assert_eq!(row(&ask.parts[0]), vec![("Private".into(), "on".into(), String::new()), ("Now".into(), "Cite every source".into(), String::new())]);
}

/// A change that leaves a long rule's words as they are (its privacy, a
/// standing approval's limits) shows them as they are, whole, and never as a
/// diff that takes every word away.
#[test]
fn a_long_rule_whose_words_stay_is_quoted_never_taken_away() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let elsewhere = w.project("The office move");
    let other = w.thread(Some(&elsewhere), "Book the van");
    let member = w.member().member().cloned().unwrap();
    let long = "Cite every source, with its date and its author. ".repeat(8);
    let long = long.trim();
    let standing = |hours: i64| json!({ "gate": "deploys", "limits": { "min_gap": hours * 3_600_000 } });
    let cases = [
        (json!({ "kind": "way" }), json!({ "private": true })),
        (json!({ "kind": "standing", "standing": standing(1) }), json!({ "standing": standing(2) })),
    ];
    for (kind, change) in cases {
        let origin = json!({ "member": member, "words": long, "at": 1 });
        let made = w.ok(w.member(), command("rule.add", json!({ "scope": { "kind": "project", "project": launch }, "text": long, "origin": origin, "kind": kind })));
        let Output::Created { row } = made.output else { panic!("a rule: {:?}", made.output) };
        let mut args = change.clone();
        args["rule"] = json!(row.id);
        let ask = raised(&w.ok(World::agent(&other), command("rule.edit", args)));
        let blocks = &ask.parts[0].blocks;
        let quotes: Vec<_> = blocks.iter().filter_map(|b| if let ReviewBlock::Quote(q) = b { Some((q.title.as_str(), q.text.as_str())) } else { None }).collect();
        assert_eq!(quotes, [("Now", long)], "{change}: {blocks:?}");
        assert!(!blocks.iter().any(|b| matches!(b, ReviewBlock::Diff(_))), "{change}: {blocks:?}");
        assert!(blocks.iter().any(|b| matches!(b, ReviewBlock::Meta(_))), "{change}: what changes is said: {blocks:?}");
    }
}

/// A long rule restated as it is, but for its white space, beside another
/// change: its words once, and no change of them drawn.
#[test]
fn a_long_rule_restated_beside_another_change_is_said_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let elsewhere = w.project("The office move");
    let other = w.thread(Some(&elsewhere), "Book the van");
    let member = w.member().member().cloned().unwrap();
    let long = "Cite every source, with its date and its author. ".repeat(8);
    let long = long.trim();
    let origin = json!({ "member": member, "words": long, "at": 1 });
    let made = w.ok(w.member(), command("rule.add", json!({ "scope": { "kind": "project", "project": launch }, "text": long, "origin": origin })));
    let Output::Created { row } = made.output else { panic!("a rule: {:?}", made.output) };
    let ask = raised(&w.ok(World::agent(&other), command("rule.edit", json!({ "rule": row.id, "text": long.replace(". ", ".\n"), "private": true }))));
    let blocks = &ask.parts[0].blocks;
    assert!(matches!(blocks.as_slice(), [ReviewBlock::Meta(m), ReviewBlock::Quote(q)] if m.items.len() == 1 && m.items[0].label == "Private" && q.title == "Text" && q.text == long), "{blocks:?}");
}
