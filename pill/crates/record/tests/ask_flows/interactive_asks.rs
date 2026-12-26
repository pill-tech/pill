//! Interactive asks (Slice 1): a `model` part answered with Pill's own
//! model picker, a `text` part that starts with an editable proposal, and a
//! proposal (a `change` part) the member edits in Inbox before saying yes
//! (`ask.edit` with a typed `patch`), the asker told what was confirmed.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::TOLD;
use serde_json::{json, Value};

const CONTEXT: &str = "Hive asks so the project's work can go on: this ask is a test fixture.";

fn part(value: Value) -> NewPart {
    serde_json::from_value(value).expect("a part reads")
}

fn raise(thread: &ThreadId, title: &str, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: Brief { context: CONTEXT.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn answer(ask: &AskId, part: &str, value: AnswerValue, expect_rev: Option<Revision>) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: part.into(),
        value,
        through: "web".into(),
        note: String::new(),
        expect_rev,
    })
}

fn edit(ask: &AskId, part: &str, patch: AskEditPatch, expect_rev: Option<Revision>) -> Command {
    Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: ask.clone(), part: part.into(), messages: Vec::new(), patch: Some(patch), expect_rev })
}

fn change(proposal: ProposalPatch) -> AskEditPatch {
    AskEditPatch::Change { after: None, proposal: Some(proposal) }
}

fn model(name: &str, harness: Option<&str>, effort: Option<&str>) -> RoleModel {
    RoleModel { model: name.into(), harness: harness.map(str::to_owned), effort: effort.map(str::to_owned), speed: None, source: None }
}

/// What the hub last queued on a thread to tell it.
fn told(w: &World, thread: &ThreadId) -> String {
    w.store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .unwrap()
        .queued
        .iter()
        .rev()
        .find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .map(|m| m.text.clone())
        .expect("the asker is told")
}

/// A project and its Hive, which asks the member.
fn hive_world(name: &str) -> (World, ProjectId, ThreadId) {
    let mut w = World::new();
    let project = w.project(name);
    let hive = w.hive(&project);
    (w, project, hive)
}

/// Raised and the id of the ask.
fn raised(w: &mut World, by: &ThreadId, title: &str, parts: Vec<NewPart>) -> AskId {
    made(&w.ok(World::agent(by), raise(by, title, parts)))
}

fn refused_why(rejected: &Rejected) -> String {
    rejected.to_string()
}

// ------------------------------------------------------------- model part

/// A `model` part is refused without its question, with a `recommended`
/// (a model goes in `suggested`), with a suggestion that names no model,
/// and with a control character in its words.
#[test]
fn a_model_part_is_refused_as_it_is_raised_when_it_lacks_or_misplaces_something() {
    let (mut w, _, hive) = hive_world("Research");
    for (bad, says) in [
        (json!({ "kind": "model", "question": "  " }), "`question`"),
        (json!({ "kind": "model", "question": "Which model?", "recommended": "claude-opus-5-5" }), "`suggested`"),
        (json!({ "kind": "model", "question": "Which model?", "suggested": { "model": "  " } }), "`suggested`"),
        (json!({ "kind": "model", "question": "Which\nmodel?" }), "control"),
        (json!({ "kind": "model", "question": "Which model?", "why": "Fast\u{7}" }), "`why`"),
        (json!({ "kind": "model", "question": "Which model?", "suggested": { "model": "m", "harness": "h".repeat(129) } }), "`harness`"),
    ] {
        let rejected = w.refused(World::agent(&hive), raise(&hive, "Pick a model", vec![part(bad.clone())]));
        assert!(matches!(rejected, Rejected::AskRefused { .. }), "{bad}: {rejected:?}");
        assert!(format!("{rejected:?}").contains(says), "{bad} should say {says}: {rejected:?}");
    }
    // As the example says it, it is raised.
    raised(&mut w, &hive, "Pick a model", vec![part(PartKind::Model.example())]);
}

/// A `text` part's prefill: never with `recommended`, its placeholder on one
/// line, and its `initial` on one line unless the part is multiline.
#[test]
fn a_text_parts_prefill_is_checked_as_it_is_raised() {
    let (mut w, _, hive) = hive_world("Copy");
    for bad in [
        json!({ "kind": "text", "question": "The headline?", "initial": "Spring is here", "recommended": "Spring is here" }),
        json!({ "kind": "text", "question": "The headline?", "placeholder": "One\nline" }),
        json!({ "kind": "text", "question": "The headline?", "initial": "Two\nlines" }),
        json!({ "kind": "text", "question": "The headline?", "initial": "x".repeat(EDIT_TEXT_MOST + 1), "multiline": true }),
    ] {
        let rejected = w.refused(World::agent(&hive), raise(&hive, "Write it", vec![part(bad.clone())]));
        assert!(matches!(rejected, Rejected::AskRefused { .. }), "{bad}: {rejected:?}");
    }
    let ask = raised(
        &mut w,
        &hive,
        "Write it",
        vec![part(json!({ "kind": "text", "question": "The note?", "multiline": true, "initial": "Dear all,\n\tthanks.", "placeholder": "A short note" }))],
    );
    let PartSpec::Text { initial, placeholder, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!((initial.as_str(), placeholder.as_str()), ("Dear all,\n\tthanks.", "A short note"));
}

/// A model is answered picked (its harness one that is added, its effort
/// in the model's own spelling) or, where the part allows it, as "Use
/// default"; the asker is told which, in words.
#[test]
fn a_model_is_answered_picked_or_default_and_the_asker_is_told_it() {
    let (mut w, _, hive) = hive_world("Research");
    w.harness("a harness");
    let ask = raised(&mut w, &hive, "Pick a model", vec![part(json!({ "id": "m", "kind": "model", "question": "Which model for research?" }))]);
    // No "Use default" here, and no harness that is not added.
    let r = w.refused(w.member(), answer(&ask, "m", AnswerValue::Model { model: None }, None));
    assert!(refused_why(&r).contains("Use default"), "{r}");
    w.refused(w.member(), answer(&ask, "m", AnswerValue::Model { model: Some(model("m-1", Some("no such harness"), None)) }, None));
    let r = w.refused(w.member(), answer(&ask, "m", AnswerValue::Model { model: Some(model(" ", None, None)) }, None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    assert_eq!(w.ask(&ask).state, AskState::Open);
    // Picked: kept trimmed, its effort in the usual spelling.
    w.ok(w.member(), answer(&ask, "m", AnswerValue::Model { model: Some(model(" m-1 ", Some("a harness"), Some("HIGH"))) }, None));
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    assert_eq!(row.parts[0].answer.as_ref().unwrap().value, AnswerValue::Model { model: Some(model("m-1", Some("a harness"), Some("high"))) });
    let said = told(&w, &hive);
    assert!(said.contains("Which model for research?: m-1 (a harness, effort: high)"), "{said}");

    // "Use default", where allowed; and a model with an effort only.
    let ask = raised(
        &mut w,
        &hive,
        "Pick models",
        vec![
            part(json!({ "id": "a", "kind": "model", "question": "The writer's model?", "allow_clear": true })),
            part(json!({ "id": "b", "kind": "model", "question": "The checker's model?" })),
        ],
    );
    w.ok(w.member(), answer(&ask, "a", AnswerValue::Model { model: None }, None));
    w.ok(w.member(), answer(&ask, "b", AnswerValue::Model { model: Some(model("m-2", None, Some("low"))) }, None));
    // Every message told since the ask was raised, together.
    let said: String = w
        .store
        .find::<Thread>(hive.as_str())
        .unwrap()
        .unwrap()
        .queued
        .iter()
        .filter(|m| m.id.starts_with(TOLD))
        .map(|m| m.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(said.contains("The writer's model?: default model"), "{said}");
    assert!(said.contains("The checker's model?: m-2 (effort: low)"), "{said}");
    // Words answer it too, and are never a pick.
    let ask = raised(&mut w, &hive, "Pick a model", vec![part(json!({ "kind": "model", "question": "Which model?" }))]);
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Text { text: "Whatever is cheapest".into() }, None));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
}

// ------------------------------------------------------------------- edit

/// `ask.edit` as drafts always sent it still rewrites a draft; a typed
/// draft patch does the same; `messages` and a `patch` together are
/// refused; and a proposal's patch never reaches a draft or a secret.
#[test]
fn a_draft_is_edited_as_before_and_a_patch_reaches_only_what_it_names() {
    let (mut w, _, hive) = hive_world("Outreach");
    // A member's own ask for Hive's discussion: Hive's role drafts nothing
    // outward, so it never raises a draft itself.
    let ask: AskId = made(&w.ok(w.member(), raise(&hive, "Reply to the supplier", vec![{
        let mut draft = part(PartKind::Draft.example());
        draft.id = Some("d".into());
        draft
    }])));
    let legacy = Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: ask.clone(), part: "d".into(), messages: vec!["Hi there".into()], patch: None, expect_rev: None });
    assert_eq!(w.ok(w.member(), legacy).output, Output::Done);
    let PartSpec::Draft { text, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!(text, "Hi there");
    let both = Command::AskEdit(AskEdit {
        retention_sources: Default::default(),
        ask: ask.clone(),
        part: "d".into(),
        messages: vec!["Hi".into()],
        patch: Some(AskEditPatch::Draft { messages: vec!["Hello".into()] }),
        expect_rev: None,
    });
    assert!(matches!(w.refused(w.member(), both), Rejected::Invalid { .. }));
    w.ok(w.member(), edit(&ask, "d", AskEditPatch::Draft { messages: vec!["Hello".into(), "Thanks".into()] }, None));
    let PartSpec::Draft { text, messages, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
    assert_eq!((text.as_str(), messages.len()), ("Hello\n\nThanks", 2));
    // A proposal's patch on a draft is refused: it is no proposal.
    let r = w.refused(w.member(), edit(&ask, "d", change(ProposalPatch::Rule { text: "x".into() }), None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");

    // A secret is never edited into anything.
    let secret: AskId = made(&w.ok(w.member(), raise(&hive, "A token", vec![part(PartKind::Secret.example())])));
    let before = w.ask(&secret);
    let r = w.refused(w.member(), edit(&secret, "p1", AskEditPatch::Change { after: Some("GITHUB_TOKEN=abc".into()), proposal: None }, None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    assert_eq!(w.ask(&secret), before);
}

/// A rule's change raised in words: the member rewrites its words, only
/// he may, and the asker is told what he confirmed.
#[test]
fn a_proposal_is_edited_by_the_member_alone_and_the_asker_is_told_what_was_confirmed() {
    let (mut w, project, hive) = hive_world("The office move");
    let ask = raised(&mut w, &hive, "A rule for drafts", vec![part(PartKind::Change.example())]);
    let before = w.ask(&ask);
    // Hive (an agent), another thread, and the owner's assistant thread
    // may not: a proposal's fields are the member's.
    let patch = AskEditPatch::Change { after: Some("Never send a draft after 20:00.".into()), proposal: None };
    let worker = w.thread(Some(&project), "A worker");
    for by in [hive.clone(), worker] {
        let r = w.refused(World::agent(&by), edit(&ask, "p1", patch.clone(), None));
        assert!(matches!(r, Rejected::NotAllowed { .. } | Rejected::MembersOnly { .. }), "{r:?}");
    }
    if let Some(assistant) = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread {
        let r = w.refused(World::agent(&assistant), edit(&ask, "p1", patch.clone(), None));
        assert!(matches!(r, Rejected::NotAllowed { .. } | Rejected::MembersOnly { .. }), "{r:?}");
    }
    assert_eq!(w.ask(&ask), before, "nothing changed");
    // Both words and a rule patch at once is refused.
    let r = w.refused(
        w.member(),
        edit(&ask, "p1", AskEditPatch::Change { after: Some("A".into()), proposal: Some(ProposalPatch::Rule { text: "B".into() }) }, None),
    );
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    // The member may.
    let edited = w.ok(w.member(), edit(&ask, "p1", patch.clone(), None));
    assert_eq!(edited.output, Output::Done);
    assert_eq!(events_of(&edited.events, EventKind::AskEdited).len(), 1);
    let row = w.ask(&ask);
    let PartSpec::Change { after, .. } = &row.parts[0].spec else { panic!() };
    assert_eq!(after, "Never send a draft after 20:00.");
    assert!(row.parts[0].edited_by_member && !row.parts[0].blocks.is_empty());
    // The same again says so.
    assert!(matches!(w.ok(w.member(), edit(&ask, "p1", patch, None)).output, Output::Skipped { .. }));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes, None));
    let said = told(&w, &hive);
    assert!(said.contains("edited by member before confirming") && said.contains("Never send a draft after 20:00."), "{said}");
}

/// An edit is against the part as it was read: one its asker rewrote since
/// is refused before anything else is said of it, and the edit itself is
/// not a rewrite, so an answer given against the revision read before it
/// still holds.
#[test]
fn an_edit_is_refused_on_a_part_rewritten_since_and_never_counts_as_a_rewrite() {
    let (mut w, _, hive) = hive_world("Venues");
    // A part its asker rewrote (`ask.update` rewrites a question, never a
    // proposal, which is raised in an ask of its own).
    let ask = raised(&mut w, &hive, "The venue", vec![part(json!({ "id": "q", "kind": "text", "question": "Which venue?" }))]);
    let read = w.ask(&ask).parts[0].updated_rev;
    w.ok(
        World::agent(&hive),
        Command::AskUpdate(serde_json::from_value(json!({
            "ask": ask, "reason": "The hall fell through, so the question changed.",
            "replace_parts": [{ "id": "q", "kind": "text", "question": "Which venue instead of the hall?" }]
        })).unwrap()),
    );
    let now = w.ask(&ask).parts[0].updated_rev;
    assert!(now > read);
    let patch = AskEditPatch::Change { after: Some("The roof terrace".into()), proposal: None };
    let r = w.refused(w.member(), edit(&ask, "q", patch.clone(), Some(read)));
    assert!(matches!(r, Rejected::Conflict { .. }), "rewritten since it was read: {r:?}");
    let r = w.refused(w.member(), edit(&ask, "q", patch, Some(now)));
    assert!(matches!(r, Rejected::Invalid { .. }), "read as it is now, it is still no proposal: {r:?}");

    // A proposal edited at the revision read stays at it: an answer against
    // that revision still holds.
    let ask = raised(&mut w, &hive, "A rule for venues", vec![part(json!({ "id": "r", "kind": "change", "of": { "kind": "rule" }, "after": "Book venues a month ahead." }))]);
    let read = w.ask(&ask).parts[0].updated_rev;
    let patch = AskEditPatch::Change { after: Some("Book venues three weeks ahead.".into()), proposal: None };
    w.ok(w.member(), edit(&ask, "r", patch, Some(read)));
    assert_eq!(w.ask(&ask).parts[0].updated_rev, read, "an edit is no rewrite");
    w.ok(w.member(), answer(&ask, "r", AnswerValue::Yes, Some(read)));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
}

/// A proposed outcome edited before the yes is made as edited, and Hive
/// is told it was.
#[test]
fn an_outcome_edited_before_the_yes_is_made_as_edited() {
    let (mut w, project, hive) = hive_world("Spring launch");
    let ask: AskId = made(&w.ok(World::agent(&hive), Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() })));
    // A rule's words do not fit an outcome.
    let r = w.refused(w.member(), edit(&ask, "p1", change(ProposalPatch::Rule { text: "x".into() }), None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    let r = w.refused(w.member(), edit(&ask, "p1", change(ProposalPatch::Outcome { title: Some("  ".into()), statement: None }), None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    w.ok(
        w.member(),
        edit(&ask, "p1", change(ProposalPatch::Outcome { title: Some("Press kit and photos ready".into()), statement: Some("Kit, photos and quotes in one folder.".into()) }), None),
    );
    let row = w.ask(&ask);
    let PartSpec::Change { of: Some(ChangeOf::Outcome { title, statement }), after, .. } = &row.parts[0].spec else { panic!() };
    assert_eq!((title.as_str(), statement.as_str(), after.as_str()), ("Press kit and photos ready", "Kit, photos and quotes in one folder.", "Kit, photos and quotes in one folder."));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes, None));
    let made = w.store.all::<Outcome>().unwrap().into_iter().find(|o| o.project == project && o.title == "Press kit and photos ready");
    assert!(made.is_some(), "the outcome is made as edited");
    let said = told(&w, &hive);
    assert!(said.contains("edited by member before confirming") && said.contains("Press kit and photos ready"), "{said}");
}

/// A role's change a thread asked for: the member changes how many run at
/// once before saying yes, and the yes applies what he confirmed. Its id
/// and what it picks up are never the patch's.
#[test]
fn a_roles_change_edited_before_the_yes_applies_what_was_confirmed() {
    let (mut w, project, _) = hive_world("Books");
    let helper = w.thread(Some(&project), "A helper");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let asked = w.ok(
        World::agent(&helper),
        Command::RoleUpdate(serde_json::from_value(json!({ "role": workhorse, "at_once": 2 })).unwrap()),
    );
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    let part = ask.parts[0].id.clone();
    // Nothing a role patch does not name: a mismatched patch is refused.
    let r = w.refused(w.member(), edit(&ask.id, &part, change(ProposalPatch::Outcome { title: Some("x".into()), statement: None }), None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    let r = w.refused(
        w.member(),
        edit(&ask.id, &part, change(ProposalPatch::Role { name: None, model: None, clear_model: false, at_once: Some(0), clear_at_once: false, text: None }), None),
    );
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    w.ok(
        w.member(),
        edit(&ask.id, &part, change(ProposalPatch::Role { name: None, model: None, clear_model: false, at_once: Some(5), clear_at_once: false, text: None }), None),
    );
    let row = w.ask(&ask.id);
    let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &row.parts[0].spec else { panic!() };
    let Command::RoleUpdate(update) = &**command else { panic!("{command:?}") };
    assert_eq!((&update.role, update.at_once), (&workhorse, Some(5)));
    w.ok(w.member(), answer(&ask.id, &part, AnswerValue::Yes, None));
    let role = w.store.find::<Role>(workhorse.as_str()).unwrap().unwrap();
    assert_eq!(role.at_once, Some(5));
    let said = told(&w, &helper);
    assert!(said.contains("edited by member before confirming") && said.contains("5 at once"), "{said}");
}

/// A rule the member rewrote is told to the asker word for word, however
/// long and on however many lines: never cut to a preview (P2-3).
#[test]
fn an_edited_rule_is_told_whole() {
    let (mut w, _, hive) = hive_world("The office move");
    let ask = raised(&mut w, &hive, "A rule for drafts", vec![part(PartKind::Change.example())]);
    let rule = format!("Never send a draft after 20:00.\n{}", "Hold it for the morning and say so to the member in one line, ".repeat(6));
    assert!(rule.chars().count() > 250);
    w.ok(w.member(), edit(&ask, "p1", AskEditPatch::Change { after: Some(rule.clone()), proposal: None }, None));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes, None));
    let said = told(&w, &hive);
    // Every line of it, whole (the told text indents each line under its answer).
    assert!(rule.lines().all(|line| said.contains(line.trim())) && said.contains("```"), "{said}");
}

/// A proposed routine's words and model are the member's to change before
/// the yes, never its programs: a prompt only where it runs a turn, a
/// model never on a project's routine (it runs as the project's Hive).
#[test]
fn a_proposed_routines_words_are_edited_and_its_programs_never() {
    let (mut w, project, hive) = hive_world("Research");
    let propose = |does: Value| -> Command {
        Command::RoutinePropose(
            serde_json::from_value(json!({ "scope": { "kind": "project", "project": project }, "name": "Weekly digest", "when": { "kind": "manual" }, "does": does })).unwrap(),
        )
    };
    let ask: AskId = made(&w.ok(World::agent(&hive), propose(json!({ "kind": "turn", "text": "Sum up the week's reading" }))));
    // A project's routine runs on its Hive's model: none of its own.
    let r = w.refused(w.member(), edit(&ask, "p1", change(ProposalPatch::Routine { name: None, prompt: None, model: Some(model("m", None, None)), clear_model: false }), None));
    assert!(matches!(r, Rejected::Invalid { .. } | Rejected::NotAllowed { .. }), "{r:?}");
    // A rule's words do not fit a routine.
    let r = w.refused(w.member(), edit(&ask, "p1", change(ProposalPatch::Rule { text: "x".into() }), None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
    w.ok(
        w.member(),
        edit(&ask, "p1", change(ProposalPatch::Routine { name: Some("Friday digest".into()), prompt: Some("Sum up the week's reading in five lines".into()), model: None, clear_model: false }), None),
    );
    let row = w.ask(&ask);
    let PartSpec::Change { of: Some(ChangeOf::Routine { routine }), .. } = &row.parts[0].spec else { panic!() };
    assert_eq!(routine.name, "Friday digest");
    assert!(matches!(&routine.does, RoutineDoes::Turn { text, .. } if text == "Sum up the week's reading in five lines"));
    assert!(routine.gate.is_none(), "nothing of its programs is added");
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes, None));
    let routine_row = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Friday digest").expect("made as edited");
    assert!(matches!(&routine_row.does, RoutineDoes::Turn { text, .. } if text == "Sum up the week's reading in five lines"));
    assert!(told(&w, &hive).contains("edited by member before confirming"));

    // A routine that runs no turn has no prompt to edit.
    let filing: AskId = made(&w.ok(World::agent(&hive), Command::RoutinePropose(
        serde_json::from_value(json!({ "scope": { "kind": "project", "project": project }, "name": "Inbox clear", "when": { "kind": "manual" }, "does": { "kind": "check", "name": "inbox-clear" } })).unwrap(),
    )));
    let r = w.refused(w.member(), edit(&filing, "p1", change(ProposalPatch::Routine { name: None, prompt: Some("Do more".into()), model: None, clear_model: false }), None));
    assert!(matches!(r, Rejected::Invalid { .. }), "{r:?}");
}
