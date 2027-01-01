//! A role's model, harness, limits and permissions are the member's alone.
//! A thread proposes them with `role.update` itself: the record checks the
//! change, then raises it as a change ask on any turn the member did not
//! start (on his own direct word it is applied at once as him:
//! `direct_authority`), and his yes applies it as him, in the same step.
//! What the yes would refuse is refused at once, never asked. A role's
//! words stay its own project's threads' to change: another project's
//! thread proposes them, and the member is asked.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    })
}

/// A thread on a turn the hub started, not on the member's word.
fn on_the_hubs_turn(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), "Set the reviewer up properly".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, wants(thread));
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Hub))), "{row:?}");
}

/// The thread is still on the hub's turn: the answers given since
/// did not end it.
fn still_the_hubs_turn(w: &World, thread: &ThreadId) {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert!(matches!(row.turn_by, Some(Actor::Hub)), "{row:?}");
}

fn role_update(args: serde_json::Value) -> Command {
    Command::RoleUpdate(serde_json::from_value(args).expect("a role's change"))
}

fn role_row(w: &World, role: &RoleId) -> Role {
    w.store.find::<Role>(role.as_str()).unwrap().unwrap()
}

fn answer(ask: &Ask, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.id.clone(),
        part: ask.parts[0].id.clone(),
        value,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    })
}

/// The ask a command raised.
fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("asked of the member: {other:?}"),
    }
}

/// The ask's change: the command a yes runs, what it is now and what it
/// would be.
fn change_of(ask: &Ask) -> (Command, String, String) {
    match &ask.parts[0].spec {
        PartSpec::Change {
            of: Some(ChangeOf::Setting { command }),
            before,
            after,
        } => ((**command).clone(), before.clone(), after.clone()),
        other => panic!("an executable change: {other:?}"),
    }
}

/// Whether text names a row by its id (`rol_01...`) rather than its name.
fn names_an_id(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|word| {
        word.split_once('_')
            .is_some_and(|(prefix, rest)| (3..=4).contains(&prefix.len()) && prefix.chars().all(|c| c.is_ascii_lowercase()) && rest.len() == 26)
    })
}

/// The labels the app reads off a change's words (`asks/fields.ts`,
/// `splitFields`): each "; "-separated segment that starts with a label
/// (a capital, then up to 39 letters, digits, spaces, `'` or brackets)
/// and ": ", any other folded into the one before. None when the text
/// does not start with one, so the app shows it as plain words.
fn app_labels(text: &str) -> Option<Vec<String>> {
    let label = |seg: &str| {
        let (label, _) = seg.split_once(": ")?;
        let mut chars = label.chars();
        let ok = chars.next().is_some_and(|c| c.is_ascii_uppercase())
            && label.chars().count() <= 40
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '\'' | '(' | ')'));
        ok.then(|| label.trim().to_owned())
    };
    let mut out: Vec<String> = Vec::new();
    for seg in text.trim().split("; ") {
        match label(seg) {
            Some(label) => out.push(label),
            None if out.is_empty() => return None,
            None => {}
        }
    }
    Some(out)
}

/// Two harnesses that run `careful`, which offers two efforts, and a third
/// that has no name for it; a project with a reviewer role on nothing yet.
struct Setup {
    w: World,
    launch: ProjectId,
    reviewer: RoleId,
}

fn setup() -> Setup {
    let mut w = World::new();
    w.account("the main account");
    for harness in ["the first harness", "the second harness", "a third harness"] {
        w.harness(harness);
    }
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "careful".into(),
            names: ModelNames {
                harnesses: vec![
                    HarnessName { harness: "the first harness".into(), name: "careful-large".into() },
                    HarnessName { harness: "the second harness".into(), name: "large".into() },
                ],
                providers: Vec::new(),
            },
            efforts: vec!["low".into(), "high".into()],
            accounts: vec!["the main account".into()],
        }),
    );
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: launch.clone() });
    Setup { w, launch, reviewer }
}

/// (a) and (b): a thread's change to a role's model, harness, effort and
/// limit is asked even on the member's own turn; the ask reads in plain
/// words; his yes applies it as him in the same step, and his no leaves the
/// role as it was.
#[test]
fn a_roles_model_and_limit_from_a_thread_are_asked_off_his_word_and_his_yes_applies_them() {
    let Setup { mut w, launch, reviewer } = setup();
    let talk = w.discussion(&launch, "Hive");
    on_the_hubs_turn(&mut w, &talk);
    let before = role_row(&w, &reviewer);

    let proposal = role_update(json!({
        "role": reviewer,
        "model": "careful",
        "harness": "the first harness",
        "effort": "high",
        "at_once": 2,
    }));
    let sent = w.ok(World::agent(&talk), proposal.clone());
    let ask = raised(&sent);
    assert_eq!(ask.thread, Some(talk.clone()));
    assert_eq!(events_of(&sent.events, EventKind::SettingAsked).len(), 1);
    assert!(events_of(&sent.events, EventKind::SettingChanged).is_empty(), "applied on a thread's word");
    assert_eq!(role_row(&w, &reviewer), before, "changed before the member's yes");

    // The yes runs exactly what the thread proposed.
    let (command, was, will) = change_of(&ask);
    assert_eq!(command, proposal);
    // In plain words: the role by its name, each field it changes as it
    // is and as it would be; never an id or a field's own name.
    assert!(ask.title.contains("Reviewer") && ask.title.contains("model") && ask.title.contains("threads at once"), "{}", ask.title);
    // One pick, said once: its harness and effort are the rows' to say.
    assert!(ask.title.ends_with(": model and threads at once"), "{}", ask.title);
    assert!(was.contains("Model: The workspace's default") && was.contains("Threads at once: No limit") && was.contains("Effort: Its model's default"), "{was}");
    assert!(
        will.contains("Model: careful") && will.contains("Harness: the first harness") && will.contains("Effort: high") && will.contains("Threads at once: 2"),
        "{will}"
    );
    // What it would run on is said whole: its fallbacks too, unchanged.
    assert!(was.contains("Fallbacks: None: it waits") && will.contains("Fallbacks: None: it waits"), "{was} / {will}");
    for text in [&ask.title, &was, &will] {
        assert!(!names_an_id(text) && !text.contains("at_once") && !text.contains("role.update"), "{text}");
    }

    // His yes applies it, as him, in the same step.
    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!(row.model.as_deref(), Some("careful"));
    assert_eq!(row.harness.as_deref(), Some("the first harness"));
    assert_eq!(row.effort.as_deref(), Some("high"));
    assert_eq!(row.at_once, Some(2));
    assert_eq!(events_of(&yes.events, EventKind::RoleUpdated).len(), 1);
    assert_eq!(events_of(&yes.events, EventKind::SettingChanged).len(), 1);

    // His no changes nothing.
    let sent = w.ok(World::agent(&talk), role_update(json!({ "role": reviewer, "at_once": 5, "reads_only": true })));
    let ask = raised(&sent);
    let kept = role_row(&w, &reviewer);
    w.ok(w.member(), answer(&ask, AnswerValue::No));
    assert_eq!(role_row(&w, &reviewer), kept);
    assert_eq!(kept.at_once, Some(2));

    // A thread whose turn is no one's asks the same way.
    let worker = w.thread(Some(&launch), "Print quotes");
    w.role_change_asked(&worker, serde_json::from_value(json!({ "role": reviewer, "clear": ["at_once"] })).unwrap());
    assert_eq!(role_row(&w, &reviewer).at_once, Some(2));
}

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// A compartment that is sealed, with a project in it.
fn sealed_project(w: &mut World, name: &str) -> (ProjectId, CompartmentId) {
    let project = w.project(name);
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": sealed })));
    (project, sealed)
}

fn connection(w: &mut World, name: &str, reach: ProjectReach) -> ConnectionId {
    let id: ConnectionId = made(&w.ok(
        w.member(),
        command(
            "connection.make",
            json!({ "name": name, "reader": "blob:mine", "runs_on": { "on": "kind", "kind": "any" }, "declares": { "reads": [{ "what": "chat" }] } }),
        ),
    ));
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Connection { connection: id.clone() }, reach: Some(Reach { projects: reach, ..Reach::nowhere() }), force: true }),
    );
    id
}

/// Every field that is the member's alone is asked, each in words, with
/// rows by their names: an effort or fallbacks alone too.
#[test]
fn each_of_a_roles_permissions_is_asked_and_said_by_name() {
    let Setup { mut w, launch, reviewer } = setup();
    let office = w.place("The office", 1);
    let chat = connection(&mut w, "Team chat", ProjectReach::Only { projects: vec![launch.clone()] });
    let quarter = w.outcome(&launch, "The spring quarter");
    let worker = w.thread(Some(&launch), "Print quotes");
    for args in [
        json!({ "role": reviewer, "may_use": { "places": [office], "connections": [chat] } }),
        json!({ "role": reviewer, "picks_up": { "outcomes": [quarter], "closes_on": ["check"] } }),
        json!({ "role": reviewer, "may_decide": ["outside"] }),
        json!({ "role": reviewer, "drafts_outward": true }),
        json!({ "role": reviewer, "reads_only": true }),
        json!({ "role": reviewer, "asks_first": "commands" }),
        json!({ "role": reviewer, "effort": "high" }),
        json!({ "role": reviewer, "fallbacks": [{ "model": "careful", "harness": "the second harness" }] }),
        json!({ "role": reviewer, "model": "careful", "harness": "the first harness", "fallbacks": [{ "model": "careful", "harness": "the second harness" }] }),
    ] {
        let ask = w.role_change_asked(&worker, serde_json::from_value(args.clone()).unwrap());
        let (_, was, will) = change_of(&ask);
        for text in [&ask.title, &was, &will] {
            assert!(!names_an_id(text), "{args}: {text}");
        }
        assert_ne!(was, will, "{args}");
    }
    let asked = |w: &mut World, args: serde_json::Value| change_of(&w.role_change_asked(&worker, serde_json::from_value(args).unwrap()));
    // A fallback's effort alone is asked too, and said: the member sees what changes.
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "fallbacks": [{ "model": "careful", "harness": "the second harness" }] })));
    let (_, was, will) = asked(&mut w, json!({ "role": reviewer, "fallbacks": [{ "model": "careful", "harness": "the second harness", "effort": "high" }] }));
    assert_ne!(was, will);
    assert!(was.contains("Fallbacks: careful in the second harness") && !was.contains("effort"), "{was}");
    assert!(will.contains("Fallbacks: careful in the second harness, high effort"), "{will}");
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "clear": ["fallbacks"] })));
    let (_, _, will) = asked(&mut w, json!({ "role": reviewer, "may_use": { "places": [office], "connections": [chat] } }));
    assert!(will.contains("Places The office") && will.contains("connections Team chat"), "{will}");
    let (_, was, will) = asked(&mut w, json!({ "role": reviewer, "picks_up": { "outcomes": [quarter], "closes_on": ["check"] } }));
    assert!(was.contains("Picks up: Any item in its scope") && will.contains("Picks up: Items under The spring quarter that close on check"), "{was} / {will}");
    let (_, _, will) = asked(&mut w, json!({ "role": reviewer, "picks_up": { "closes_on": ["answer"] } }));
    assert!(will.contains("Picks up: Items that close on answer"), "{will}");
    let (_, was, will) = asked(&mut w, json!({ "role": reviewer, "asks_first": "commands" }));
    assert!(was.contains("As the workspace says") && will.contains("Ask before commands"), "{was} / {will}");
    let (_, was, will) = asked(&mut w, json!({ "role": reviewer, "reads_only": true }));
    assert!(was.contains("Read only: No") && will.contains("Read only: Yes"), "{was} / {will}");
    // Read by the app as its own field, not folded into the one before.
    assert_eq!(app_labels(&was), Some(vec!["Read only".to_owned()]), "{was}");
    assert_eq!(app_labels(&will), Some(vec!["Read only".to_owned()]), "{will}");
    let (_, _, will) = asked(&mut w, json!({ "role": reviewer, "model": "careful", "harness": "the first harness", "fallbacks": [{ "model": "careful", "harness": "the second harness" }] }));
    assert!(will.contains("careful in the second harness"), "{will}");
    // An effort alone, and fallbacks alone, never apply on a thread's word.
    assert_eq!(role_row(&w, &reviewer).effort, None);
    assert!(role_row(&w, &reviewer).fallbacks.is_empty());
}

/// A role's change drawn: each field a crisp value with what it was, never
/// the words' sentences; what it runs on whole, but no row for an effort, a
/// speed or fallbacks it has neither now nor then.
#[test]
fn a_roles_change_is_drawn_in_crisp_values_with_what_each_was() {
    let Setup { mut w, launch, reviewer } = setup();
    let office = w.place("The office", 1);
    let chat = connection(&mut w, "Team chat", ProjectReach::Only { projects: vec![launch.clone()] });
    let quarter = w.outcome(&launch, "The spring quarter");
    let worker = w.thread(Some(&launch), "Print quotes");
    let mut drawn = |args: serde_json::Value| -> Vec<(String, String, String)> {
        let ask = w.role_change_asked(&worker, serde_json::from_value(args).unwrap());
        ask.parts[0]
            .blocks
            .iter()
            .filter_map(|block| match block {
                ReviewBlock::Meta(meta) => Some(meta.items.iter().map(|i| (i.label.clone(), i.value.clone(), i.note.clone()))),
                _ => None,
            })
            .flatten()
            .collect()
    };
    let row = |label: &str, value: &str, note: &str| (label.to_owned(), value.to_owned(), note.to_owned());
    assert_eq!(
        drawn(json!({ "role": reviewer, "model": "careful", "harness": "the first harness", "at_once": 2 })),
        vec![row("Model", "careful", "Was: Default model"), row("Harness", "the first harness", "Was: Default"), row("Threads at once", "2", "Was: No limit")]
    );
    assert_eq!(drawn(json!({ "role": reviewer, "may_use": { "places": [office], "connections": [] } })), vec![row("Places", "The office", "Was: None")]);
    assert_eq!(
        drawn(json!({ "role": reviewer, "may_use": { "places": [office], "connections": [chat] }, "reads_only": true, "drafts_outward": true })),
        vec![
            row("Read only", "On", "Was: Off"),
            row("Integrations", "Team chat", "Was: None"),
            row("Places", "The office", "Was: None"),
            row("Drafts outward messages", "On", "Was: Off"),
        ]
    );
    assert_eq!(
        drawn(json!({ "role": reviewer, "picks_up": { "outcomes": [quarter], "closes_on": ["check"] }, "asks_first": "commands" })),
        vec![row("Approval level", "Ask before commands", "Was: Workspace default"), row("Picks up", "The spring quarter; closes on check", "Was: Any task")]
    );
}

/// The rows a role's change draws: a label, its value and its note each.
fn rows_of(ask: &Ask) -> Vec<(String, String, String)> {
    ask.parts[0]
        .blocks
        .iter()
        .filter_map(|block| match block {
            ReviewBlock::Meta(meta) => Some(meta.items.iter().map(|i| (i.label.clone(), i.value.clone(), i.note.clone()))),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A role put on another model, or on none, keeps its harness and its
/// effort: both are said with it, in the rows and in the words, as a model
/// may run in several harnesses and the yes leaves the role in this one.
#[test]
fn a_new_model_says_the_harness_and_the_effort_the_role_keeps() {
    let Setup { mut w, launch, reviewer } = setup();
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "quick".into(),
            names: ModelNames {
                harnesses: vec![
                    HarnessName { harness: "the first harness".into(), name: "quick-one".into() },
                    HarnessName { harness: "the second harness".into(), name: "quick-two".into() },
                ],
                providers: Vec::new(),
            },
            efforts: vec!["low".into(), "high".into()],
            accounts: vec!["the main account".into()],
        }),
    );
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "model": "careful", "harness": "the second harness", "effort": "high" })));
    let worker = w.thread(Some(&launch), "Print quotes");
    let row = |label: &str, value: &str, note: &str| (label.to_owned(), value.to_owned(), note.to_owned());

    let none = w.role_change_asked(&worker, serde_json::from_value(json!({ "role": reviewer, "clear": ["model"] })).unwrap());
    assert_eq!(rows_of(&none), vec![row("Model", "Default model", "Was: careful"), row("Harness", "the second harness", ""), row("Effort", "high", "")]);

    let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "model": "quick" }))));
    assert_eq!(rows_of(&ask), vec![row("Model", "quick", "Was: careful"), row("Harness", "the second harness", ""), row("Effort", "high", "")]);
    let (_, was, will) = change_of(&ask);
    assert!(was.contains("Harness: the second harness") && will.contains("Harness: the second harness"), "{was} / {will}");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let kept = role_row(&w, &reviewer);
    assert_eq!((kept.model.as_deref(), kept.harness.as_deref(), kept.effort.as_deref()), (Some("quick"), Some("the second harness"), Some("high")));
}

/// A place or an integration may itself be called "None": giving a role one,
/// or taking it away, is said by what is given, never read as nothing.
#[test]
fn a_place_and_an_integration_called_none_are_said_when_given_and_when_taken() {
    let Setup { mut w, launch, reviewer } = setup();
    let place = w.place("None", 1);
    let chat = connection(&mut w, "None", ProjectReach::Only { projects: vec![launch.clone()] });
    let worker = w.thread(Some(&launch), "Print quotes");
    let row = |label: &str| (label.to_owned(), "None".to_owned(), String::new());
    let asked = |w: &mut World, args: serde_json::Value| rows_of(&w.role_change_asked(&worker, serde_json::from_value(args).unwrap()));

    assert_eq!(asked(&mut w, json!({ "role": reviewer, "may_use": { "places": [place], "connections": [] } })), vec![row("Places")]);
    assert_eq!(asked(&mut w, json!({ "role": reviewer, "may_use": { "places": [place], "connections": [chat] } })), vec![row("Integrations"), row("Places")]);
    w.ok(w.member(), command("role.update", json!({ "role": reviewer, "may_use": { "places": [place], "connections": [chat] } })));
    assert_eq!(asked(&mut w, json!({ "role": reviewer, "may_use": { "places": [], "connections": [chat] } })), vec![row("Integrations"), row("Places")]);
    assert_eq!(asked(&mut w, json!({ "role": reviewer, "clear": ["may_use"] })), vec![row("Integrations"), row("Places")]);
}

/// (c): the walls hold. Another open project's role is never changed by a
/// thread of another project, but proposed: asked of the member, naming
/// that project, and applied on his yes. One kept for a sealed compartment,
/// or one not there, is refused as nothing and never asked about.
#[test]
fn another_projects_role_is_asked_a_sealed_or_missing_one_refused() {
    let Setup { mut w, launch, .. } = setup();
    let office = w.project("The office move");
    let theirs = w.role("Movers", |r| r.scope = Scope::Project { project: office.clone() });
    let (client_a, _) = sealed_project(&mut w, "Client A");
    let hidden = w.role("Client reviewer", |r| r.scope = Scope::Project { project: client_a.clone() });

    let press = w.discussion(&launch, "The press kit");
    on_the_hubs_turn(&mut w, &press);
    let setup = w.thread(None, "Setting up");
    on_the_hubs_turn(&mut w, &setup);

    let lift = |role: &RoleId| role_update(json!({ "role": role, "at_once": 3, "model": "careful", "harness": "the first harness" }));
    let ghost: RoleId = "rol_01JD0000000000000000000000".parse().unwrap();
    for thread in [&press, &setup] {
        let sealed_one = w.refused(World::agent(thread), lift(&hidden));
        let missing_one = w.refused(World::agent(thread), lift(&ghost));
        assert!(matches!(sealed_one, Rejected::NotFound { .. }), "{sealed_one:?}");
        assert!(matches!(missing_one, Rejected::NotFound { .. }), "{missing_one:?}");
        assert_eq!(
            sealed_one.to_string().replace(hidden.as_str(), "<id>"),
            missing_one.to_string().replace(ghost.as_str(), "<id>"),
            "a sealed role and a missing one read apart"
        );
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "asked about a role the thread may not see");
    assert_eq!(role_row(&w, &hidden).at_once, None);

    // Another open project's role, from a project's thread on the member's
    // own turn: asked, never applied on the thread's word.
    still_the_hubs_turn(&w, &press);
    let before = role_row(&w, &theirs);
    let sent = w.ok(World::agent(&press), lift(&theirs));
    let ask = raised(&sent);
    assert!(events_of(&sent.events, EventKind::SettingChanged).is_empty(), "applied on a thread's word");
    assert_eq!(role_row(&w, &theirs), before, "changed before the member's yes");
    assert!(ask.title.starts_with("Change the role Movers in The office move: "), "{}", ask.title);
    assert!(ask.title.contains("model"), "{}", ask.title);
    assert!(!names_an_id(&ask.title), "{}", ask.title);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &theirs);
    assert_eq!(row.at_once, Some(3));
    assert_eq!(row.model.as_deref(), Some("careful"));
    assert_eq!(row.harness.as_deref(), Some("the first harness"));

    // Its words alone, which its own project's threads change at once, are
    // asked too from another project's thread, even on his own turn.
    still_the_hubs_turn(&w, &press);
    let sent = w.ok(World::agent(&press), role_update(json!({ "role": theirs, "name": "Packers", "text": "Packs the boxes." })));
    let ask = raised(&sent);
    assert!(events_of(&sent.events, EventKind::SettingChanged).is_empty(), "applied on a thread's word");
    assert_eq!(role_row(&w, &theirs).name, "Movers");
    assert!(ask.title.starts_with("Change the role Movers in The office move: name"), "{}", ask.title);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(role_row(&w, &theirs).name, "Packers");
    assert_eq!(role_row(&w, &theirs).text, "Packs the boxes.");

    // A thread outside every project names the project too; one of the
    // role's own project does not.
    still_the_hubs_turn(&w, &setup);
    let sent = w.ok(World::agent(&setup), role_update(json!({ "role": theirs, "at_once": 4 })));
    assert!(raised(&sent).title.starts_with("Change the role Packers in The office move: "), "{}", raised(&sent).title);
    let own = w.role("Writers", |r| r.scope = Scope::Project { project: launch.clone() });
    let sent = w.ok(World::agent(&press), role_update(json!({ "role": own, "at_once": 2 })));
    assert!(raised(&sent).title.starts_with("Change the role Writers: "), "{}", raised(&sent).title);

    // Restated as it is, nothing is asked.
    let same = w.ok(World::agent(&press), role_update(json!({ "role": theirs, "name": "Packers" })));
    assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
    // What the yes would refuse is refused now, never asked.
    let asks = w.store.all::<Ask>().unwrap().len();
    assert!(!matches!(w.refused(World::agent(&press), role_update(json!({ "role": theirs, "name": "" }))), Rejected::NotFound { .. }));
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "asked about a change the yes would refuse");
}

/// A thread inside a sealed compartment sees no open project: another
/// open project's role, and its name, are refused to it as nothing, as a
/// missing one is, and never asked about.
#[test]
fn a_sealed_thread_never_proposes_an_open_projects_role() {
    let Setup { mut w, launch, reviewer } = setup();
    let (client_a, _) = sealed_project(&mut w, "Client A");
    let audit = w.discussion(&client_a, "Client A audit");
    let ghost: RoleId = "rol_01JD0000000000000000000000".parse().unwrap();
    for args in [json!({ "at_once": 3 }), json!({ "name": "Peek" })] {
        let with = |role: &RoleId| {
            let mut a = args.clone();
            a["role"] = json!(role);
            role_update(a)
        };
        let open_one = w.refused(World::agent(&audit), with(&reviewer));
        let missing_one = w.refused(World::agent(&audit), with(&ghost));
        assert!(matches!(&open_one, Rejected::NotFound { row } if row.kind == RowKind::Role), "{open_one:?}");
        assert_eq!(
            open_one.to_string().replace(reviewer.as_str(), "<id>"),
            missing_one.to_string().replace(ghost.as_str(), "<id>"),
            "an open role and a missing one read apart to a sealed thread"
        );
    }
    let renamed = w.refused(
        World::agent(&audit),
        Command::ProjectRename(ProjectRename { project: launch.clone(), name: "Peek".into() }),
    );
    assert!(matches!(&renamed, Rejected::NotFound { row } if row.kind == RowKind::Project), "{renamed:?}");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "asked across a sealed wall");
    assert_eq!(role_row(&w, &reviewer).name, "Reviewer");
}

/// The rows a proposal names are checked against what the thread may see
/// before anything else: an outcome, a place or a connection of a sealed
/// compartment reads exactly as one that is not there, and is never asked
/// about; a gate a sealed project hands the role is refused without naming
/// that project.
#[test]
fn a_proposal_never_tells_a_thread_of_a_sealed_row() {
    let Setup { mut w, launch, reviewer } = setup();
    let (client_a, sealed) = sealed_project(&mut w, "Client A");
    let secret = w.outcome(&client_a, "The secret merger");
    let vault = w.place("The client vault", 1);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place: vault.clone() },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![sealed.clone()] }, ..Reach::nowhere() }),
            force: true,
        }),
    );
    let their_chat = connection(&mut w, "Client chat", ProjectReach::Compartments { compartments: vec![sealed.clone()] });
    let talk = w.discussion(&launch, "Hive");
    let ghost = |prefix: &str| format!("{prefix}_01JD0000000000000000000000");
    let pairs = [
        (json!({ "role": reviewer, "picks_up": { "outcomes": [secret] } }), json!({ "role": reviewer, "picks_up": { "outcomes": [ghost("out")] } })),
        (json!({ "role": reviewer, "may_use": { "places": [vault] } }), json!({ "role": reviewer, "may_use": { "places": [ghost("plc")] } })),
        (json!({ "role": reviewer, "may_use": { "connections": [their_chat] } }), json!({ "role": reviewer, "may_use": { "connections": [ghost("con")] } })),
    ];
    for (kept, missing) in pairs {
        let sealed_one = w.refused(World::agent(&talk), role_update(kept.clone()));
        let missing_one = w.refused(World::agent(&talk), role_update(missing));
        let kind = |refused: &Rejected| match refused {
            Rejected::NotFound { row } => row.kind,
            other => panic!("{kept}: refused as {other:?}, not as nothing"),
        };
        assert_eq!(kind(&sealed_one), kind(&missing_one), "{kept}");
        assert!(!sealed_one.to_string().contains("secret merger"), "{sealed_one}");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "asked about a sealed row");

    // A workspace role a sealed project hands a gate to: narrowing it is
    // refused without the project's name.
    let judge = w.role("Judge", |r| r.may_decide = vec!["outside".into()]);
    let mut gates = default_gates();
    gates[0].decides = Decides::Role { role: judge.clone() };
    assert_eq!(gates[0].name, "outside");
    w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: client_a.clone(), gates }));
    let refused = w.refused(World::agent(&talk), role_update(json!({ "role": judge, "clear": ["may_decide"] })));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(!refused.to_string().contains("Client A") && refused.to_string().contains("Another project"), "{refused}");
    // The member is told which.
    let refused = w.refused(w.member(), role_update(json!({ "role": judge, "clear": ["may_decide"] })));
    assert!(refused.to_string().contains("Client A"), "{refused}");
}

/// (d): what the member's yes would refuse is refused when it is proposed,
/// so no ask is raised he could only say yes to in vain.
#[test]
fn an_invalid_proposal_is_refused_before_it_is_asked() {
    let Setup { mut w, launch, reviewer } = setup();
    let office = w.project("The office move");
    let elsewhere = w.outcome(&office, "Moving day");
    let talk = w.discussion(&launch, "Hive");
    on_the_hubs_turn(&mut w, &talk);
    let before = role_row(&w, &reviewer);
    let harness_needed = |r: &Rejected| matches!(r, Rejected::HarnessNeeded { .. });
    let invalid = |r: &Rejected| matches!(r, Rejected::Invalid { .. });
    let not_found = |r: &Rejected| matches!(r, Rejected::NotFound { .. });
    type Case<'a> = (serde_json::Value, &'a dyn Fn(&Rejected) -> bool, &'a str);
    let cases: [Case; 11] = [
        (json!({ "role": reviewer, "model": "careful" }), &harness_needed, "two harnesses run it: the role names one"),
        (json!({ "role": reviewer, "model": "careful", "harness": "a third harness" }), &harness_needed, "a harness with no name for it"),
        (json!({ "role": reviewer, "model": "careful", "harness": "a harness nobody added" }), &invalid, "a harness nobody added"),
        (json!({ "role": reviewer, "fallbacks": [{ "model": "careful", "harness": "a third harness" }] }), &harness_needed, "a fallback no harness runs"),
        (json!({ "role": reviewer, "model": "careful", "harness": "the first harness", "effort": "turbo" }), &invalid, "an effort the model does not offer"),
        (json!({ "role": reviewer, "effort": "turbo" }), &invalid, "no effort at all, on a role with no model"),
        (json!({ "role": reviewer, "at_once": 0 }), &invalid, "no thread at once"),
        (json!({ "role": reviewer, "model": "careful", "clear": ["model"] }), &invalid, "set and emptied"),
        (json!({ "role": reviewer, "at_once": 2, "clear": ["at_once"] }), &invalid, "set and emptied"),
        (json!({ "role": reviewer, "picks_up": { "outcomes": [elsewhere] } }), &invalid, "another project's outcome"),
        (json!({ "role": "rol_01JD0000000000000000000000", "at_once": 2 }), &not_found, "a role not there"),
    ];
    for (args, expected, why) in cases {
        let refused = w.refused(World::agent(&talk), role_update(args.clone()));
        assert!(expected(&refused), "{why}: {args}: {refused:?}");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "an invalid change was asked");
    assert_eq!(role_row(&w, &reviewer), before);
    // One the model offers is asked, and kept in the model's own spelling.
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": reviewer, "model": "careful", "harness": "the first harness", "effort": "HIGH" }))));
    let Command::RoleUpdate(kept) = change_of(&ask).0 else { panic!() };
    assert_eq!(kept.effort.as_deref(), Some("high"));
}

/// The member's own change checks an effort as a thread's does, and keeps
/// it in its model's spelling; a role with no model takes a known effort.
#[test]
fn an_effort_is_checked_and_kept_alike_whoever_sends_it() {
    let Setup { mut w, launch, reviewer } = setup();
    assert!(matches!(w.refused(w.member(), role_update(json!({ "role": reviewer, "effort": "turbo" }))), Rejected::Invalid { .. }));
    w.ok(w.member(), role_update(json!({ "role": reviewer, "effort": "XHigh" })));
    assert_eq!(role_row(&w, &reviewer).effort.as_deref(), Some("xhigh"));
    w.ok(w.member(), role_update(json!({ "role": reviewer, "model": "careful", "harness": "the first harness", "effort": "Low" })));
    assert_eq!(role_row(&w, &reviewer).effort.as_deref(), Some("low"));
    // A thread's, on a role with no model: asked, and the yes keeps it so.
    let other = w.role("Checker", |r| r.scope = Scope::Project { project: launch.clone() });
    let talk = w.discussion(&launch, "Hive");
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": other, "effort": "MEDIUM" }))));
    // With no new model, what changes of it is named by itself.
    assert!(ask.title.ends_with(": effort"), "{}", ask.title);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(role_row(&w, &other).effort.as_deref(), Some("medium"));
}

/// The ask keeps only what changes: what the thread restated as it already
/// is never goes in it, so the yes does exactly what the words say.
#[test]
fn the_ask_keeps_only_what_changes() {
    let Setup { mut w, launch, reviewer } = setup();
    let talk = w.discussion(&launch, "Hive");
    let sent = w.ok(
        World::agent(&talk),
        role_update(json!({ "role": reviewer, "text": "Reads every change twice.", "reads_only": false, "drafts_outward": false, "at_once": 3, "clear": ["model", "asks_first"] })),
    );
    let ask = raised(&sent);
    let (command, _, _) = change_of(&ask);
    assert_eq!(command, role_update(json!({ "role": reviewer, "text": "Reads every change twice.", "at_once": 3 })));
    assert!(ask.title.ends_with(": threads at once and when to use"), "{}", ask.title);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!((row.at_once, row.text.as_str()), (Some(3), "Reads every change twice."));
}

/// A yes given after the role changed, or after it was removed, makes no
/// change: the ask is withdrawn with why, and the thread is told to
/// propose it anew.
#[test]
fn a_yes_after_the_role_changed_or_went_makes_no_change() {
    let Setup { mut w, launch, reviewer } = setup();
    let talk = w.discussion(&launch, "Hive");
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": reviewer, "at_once": 3 }))));
    w.ok(w.member(), role_update(json!({ "role": reviewer, "reads_only": true })));
    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(events_of(&yes.events, EventKind::RoleUpdated).is_empty());
    assert_eq!(role_row(&w, &reviewer).at_once, None);
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
    let told = w.store.find::<Thread>(talk.as_str()).unwrap().unwrap();
    assert!(told.queued.iter().any(|m| m.text.contains("the role changed after you proposed it")), "{:?}", told.queued);

    // Removed: the same.
    let gone = w.role("Short-lived", |r| r.scope = Scope::Project { project: launch.clone() });
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": gone, "at_once": 2 }))));
    w.ok(w.member(), Command::RoleRemove(OnRole { role: gone.clone() }));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
    assert!(w.store.find::<Role>(gone.as_str()).unwrap().is_none());
}

/// A yes the record now refuses, though the role is as the ask showed it
/// (its model stopped offering the effort asked), lapses as a changed
/// role's does: nothing changes, the ask is withdrawn, never left open on
/// a yes that cannot run, and the thread is told why.
#[test]
fn a_yes_the_record_now_refuses_lapses_with_why() {
    let Setup { mut w, launch, reviewer } = setup();
    w.ok(w.member(), role_update(json!({ "role": reviewer, "model": "careful", "harness": "the first harness" })));
    let talk = w.discussion(&launch, "Hive");
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": reviewer, "effort": "high" }))));
    let rev = role_row(&w, &reviewer).rev;
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "careful".into(), names: None, efforts: Some(vec!["low".into()]), accounts: None }));
    assert_eq!(role_row(&w, &reviewer).rev, rev, "the role itself is as the ask showed it");
    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(events_of(&yes.events, EventKind::RoleUpdated).is_empty());
    assert_eq!(role_row(&w, &reviewer).effort, None);
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn);
    assert!(ask.parts[0].answer.as_ref().is_some_and(|a| a.used.is_some()), "{:?}", ask.parts[0].answer);
    assert!(events_of(&yes.events, EventKind::SettingChanged).is_empty());
    // The member is told in plain words: no ids, no code, no raw refusal.
    let note = ask.withdrawn.as_ref().expect("withdrawn with a note").note.clone();
    assert!(note.contains("Reviewer") && !names_an_id(&note) && !note.contains('`') && !note.contains("offers no effort"), "{note}");
    let told = w.store.find::<Thread>(talk.as_str()).unwrap().unwrap();
    assert!(
        told.queued.iter().any(|m| m.text.contains("could no longer be made as you proposed it") && m.text.contains("offers no effort `high`")),
        "{:?}",
        told.queued
    );

    // A harness removed since: the same, the member's note still words alone.
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": reviewer, "fallbacks": [{ "model": "careful", "harness": "the second harness" }] }))));
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "the second harness".into() }));
    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(events_of(&yes.events, EventKind::RoleUpdated).is_empty());
    assert!(events_of(&yes.events, EventKind::SettingChanged).is_empty());
    assert!(role_row(&w, &reviewer).fallbacks.is_empty());
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn);
    let note = ask.withdrawn.as_ref().expect("withdrawn with a note").note.clone();
    assert!(!names_an_id(&note) && !note.contains('`') && !note.contains("HarnessNeeded") && !note.contains('['), "{note}");
    let told = w.store.find::<Thread>(talk.as_str()).unwrap().unwrap();
    assert_eq!(told.queued.iter().filter(|m| m.text.contains("could no longer be made as you proposed it")).count(), 2, "{:?}", told.queued);
}

/// A yes the record refuses for what the member sees (a sealed project
/// handing the role a gate since it was asked) tells the thread why only
/// as the thread may read it: "Another project", never the sealed one's
/// name.
#[test]
fn a_refused_yes_never_tells_the_thread_of_a_sealed_project() {
    let Setup { mut w, launch, .. } = setup();
    let (client_a, _) = sealed_project(&mut w, "Client A");
    let judge = w.role("Judge", |r| r.may_decide = vec!["outside".into()]);
    let talk = w.discussion(&launch, "Hive");
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": judge, "clear": ["may_decide"] }))));
    let rev = role_row(&w, &judge).rev;
    let mut gates = default_gates();
    gates[0].decides = Decides::Role { role: judge.clone() };
    assert_eq!(gates[0].name, "outside");
    w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: client_a.clone(), gates }));
    assert_eq!(role_row(&w, &judge).rev, rev, "the role itself is as the ask showed it");
    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(events_of(&yes.events, EventKind::RoleUpdated).is_empty());
    assert!(events_of(&yes.events, EventKind::SettingChanged).is_empty());
    assert_eq!(role_row(&w, &judge).may_decide, vec!["outside".to_owned()]);
    let ask = w.ask(&ask.id);
    assert_eq!(ask.state, AskState::Withdrawn);
    let told = w.store.find::<Thread>(talk.as_str()).unwrap().unwrap();
    let texts: Vec<&str> = told.queued.iter().map(|m| m.text.as_str()).collect();
    let refusal = texts.iter().find(|t| t.contains("could no longer be made as you proposed it")).unwrap_or_else(|| panic!("{texts:?}"));
    assert!(refusal.contains("Another project") && !refusal.contains("Client A"), "{refusal}");
    assert!(texts.iter().all(|t| !t.contains("Client A")), "{texts:?}");
}

/// A new project's Hive and workhorse keep an effort as `role.update`
/// keeps one: in the model's own spelling, one it does not offer refused,
/// an empty one none.
#[test]
fn a_new_projects_roles_keep_an_effort_as_a_roles_change_does() {
    let Setup { mut w, .. } = setup();
    let on = |effort: &str| Some(RoleModel { model: "careful".into(), harness: Some("the first harness".into()), effort: Some(effort.into()), speed: None, source: None });
    let create = |name: &str, hive, workhorse| Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive, workhorse });
    let project: ProjectId = made(&w.ok(w.member(), create("Autumn", on("HIGH"), on("  "))));
    let hive = role_row(&w, &w.project_role(&project, ProjectRole::Hive));
    let workhorse = role_row(&w, &w.project_role(&project, ProjectRole::Workhorse));
    assert_eq!((hive.effort.as_deref(), workhorse.effort), (Some("high"), None));
    match w.refused(w.member(), create("Winter", on("turbo"), None)) {
        Rejected::Invalid { reason } => assert!(reason.contains("offers no effort `turbo`"), "{reason}"),
        other => panic!("not refused as invalid: {other:?}"),
    }
}

/// The workspace default's effort, passed on as it is stored, never stops
/// a project being made once its model stops offering it: the role is
/// given none. Any other effort the model does not offer is still refused.
#[test]
fn a_stale_default_effort_never_stops_a_new_project() {
    let Setup { mut w, .. } = setup();
    w.ok(
        w.member(),
        Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "careful".into(), harness: Some("the first harness".into()), effort: Some("high".into()), speed: None }),
    );
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "careful".into(), names: None, efforts: Some(vec!["low".into()]), accounts: None }));
    let stored = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().default_model.expect("a default model");
    assert_eq!(stored.effort.as_deref(), Some("high"), "the default keeps the effort it was given");
    let on = |effort: &str| Some(RoleModel { model: "careful".into(), harness: Some("the first harness".into()), effort: Some(effort.into()), speed: None, source: None });
    let create = |name: &str, hive, workhorse| Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive, workhorse });
    let project: ProjectId = made(&w.ok(w.member(), create("Autumn", on("high"), on(" HIGH "))));
    let hive = role_row(&w, &w.project_role(&project, ProjectRole::Hive));
    let workhorse = role_row(&w, &w.project_role(&project, ProjectRole::Workhorse));
    assert_eq!((hive.model.as_deref(), hive.effort.as_deref(), workhorse.effort.as_deref()), (Some("careful"), None, None));
    // One the model still offers, the same as the default's: in its spelling.
    let project: ProjectId = made(&w.ok(w.member(), create("Summer", on("LOW"), None)));
    assert_eq!(role_row(&w, &w.project_role(&project, ProjectRole::Hive)).effort.as_deref(), Some("low"));
    match w.refused(w.member(), create("Winter", on("turbo"), None)) {
        Rejected::Invalid { reason } => assert!(reason.contains("offers no effort `turbo`"), "{reason}"),
        other => panic!("not refused as invalid: {other:?}"),
    }
}

/// A thread outside every project asks too, and the yes applies it; so
/// does one about a built-in role's model.
#[test]
fn a_home_thread_and_a_built_in_role_are_asked_and_applied() {
    let Setup { mut w, launch, reviewer } = setup();
    let home = w.thread(None, "Setting up");
    on_the_hubs_turn(&mut w, &home);
    let ask = raised(&w.ok(World::agent(&home), role_update(json!({ "role": reviewer, "at_once": 2 }))));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(role_row(&w, &reviewer).at_once, Some(2));

    let titles = w.store.all::<Role>().unwrap().into_iter().find(|r| r.built_in == Some(SystemJob::Titles)).unwrap().id;
    let talk = w.discussion(&launch, "Hive");
    on_the_hubs_turn(&mut w, &talk);
    let ask = raised(&w.ok(World::agent(&talk), role_update(json!({ "role": titles, "model": "careful" }))));
    assert!(ask.title.contains("model"), "{}", ask.title);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(role_row(&w, &titles).model.as_deref(), Some("careful"));
}

/// A plain ask carrying a role's change is refused: it would read as one
/// and change nothing. It is proposed with `role_update`.
#[test]
fn a_plain_ask_cannot_carry_a_roles_change() {
    let Setup { mut w, launch, reviewer } = setup();
    let talk = w.discussion(&launch, "Hive");
    let mut part = PartKind::Change.example();
    part["id"] = "p1".into();
    part["of"] = json!({ "kind": "role", "role": reviewer });
    let plain = Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(talk.clone()),
        to: None,
        title: "Run the reviewer on careful".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "The reviewer role needs a stronger model for long diffs: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    });
    let refused = w.refused(World::agent(&talk), plain);
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("`role_update`"), "{refused}");
    // A thread's role made with a model is refused with the way to do it.
    let made_with = command("role.create", json!({ "scope": { "kind": "project", "project": launch }, "name": "Second reader", "model": "careful" }));
    let refused = w.refused(World::agent(&talk), made_with);
    assert!(matches!(refused, Rejected::MembersOnly { .. }) && refused.to_string().contains("propose the rest with `role_update`"), "{refused}");
}

/// (e): a role's words are still its own project's threads' to change, at
/// once. Its effort and fallbacks, like its model, are asked. A
/// member's-alone change that changes nothing is skipped, never asked;
/// one that only restates what is the member's beside new words is the
/// thread's own, at once.
#[test]
fn a_roles_words_are_still_its_projects_threads_to_change() {
    let Setup { mut w, launch, reviewer } = setup();
    let talk = w.discussion(&launch, "Hive");
    let worker = w.thread(Some(&launch), "Print quotes");
    for (thread, name) in [(&talk, "Second reader"), (&worker, "Careful reader")] {
        let done = w.ok(World::agent(thread), role_update(json!({ "role": reviewer, "name": name, "text": "When a change needs a careful second read." })));
        assert!(matches!(done.output, Output::Done), "{:?}", done.output);
        let row = role_row(&w, &reviewer);
        assert_eq!((row.name.as_str(), row.text.as_str()), (name, "When a change needs a careful second read."));
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty());
    for args in [
        json!({ "role": reviewer, "effort": "high" }),
        json!({ "role": reviewer, "fallbacks": [{ "model": "careful", "harness": "the second harness" }] }),
    ] {
        let sent = w.ok(World::agent(&worker), role_update(args.clone()));
        assert!(matches!(sent.output, Output::Raised { .. }), "{args}: {:?}", sent.output);
    }
    assert_eq!(role_row(&w, &reviewer).effort, None);
    assert!(role_row(&w, &reviewer).fallbacks.is_empty());

    // Already so: skipped.
    let asks = w.store.all::<Ask>().unwrap().len();
    let skipped = w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "reads_only": false })));
    assert!(matches!(skipped.output, Output::Skipped { .. }), "{:?}", skipped.output);
    // Restated beside new words: the words are the thread's own.
    let done = w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "reads_only": false, "text": "Reads twice." })));
    assert!(matches!(done.output, Output::Done), "{:?}", done.output);
    assert_eq!(role_row(&w, &reviewer).text, "Reads twice.");
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks);

    // The member changes it himself at once, as before.
    w.ok(w.member(), role_update(json!({ "role": reviewer, "at_once": 4 })));
    assert_eq!(role_row(&w, &reviewer).at_once, Some(4));
}

/// An API provider at a made-up address that serves `models`.
fn api_provider(w: &mut World, name: &str, models: &[&str]) {
    let models: serde_json::Map<String, serde_json::Value> = models.iter().map(|m| ((*m).to_owned(), json!(""))).collect();
    let add = json!({
        "name": name, "preset": "custom", "base_url": "https://models.example.com", "wire": "openai_compatible",
        "models": models, "harnesses": [], "credential": format!("keys/{name}"),
    });
    w.ok(w.member(), command("api_provider.add", add));
}

/// OpenCode on two API providers at once, each serving `glm-5.3` and
/// `kimi-k3` (Router alone `qwen-4`), and a role that runs `glm-5.3` in it with no source chosen.
fn setup_sources() -> Setup {
    let mut w = World::new();
    w.harness("opencode");
    api_provider(&mut w, "Router", &["glm-5.3", "kimi-k3", "qwen-4"]);
    api_provider(&mut w, "Moon", &["glm-5.3", "kimi-k3"]);
    w.ok(w.member(), command("harness.set_sources", json!({ "harness": "opencode", "account": false, "pill_router": false, "providers": ["Router", "Moon"] })));
    let launch = w.project("Spring launch");
    let reviewer = w.role("Reviewer", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.model = Some("glm-5.3".into());
        r.harness = Some("opencode".into());
    });
    Setup { w, launch, reviewer }
}

/// The rows an ask draws for its change: a label, what it would be, and what
/// it is said to have been.
fn drawn(ask: &Ask) -> Vec<(String, String, String)> {
    ask.parts[0]
        .blocks
        .iter()
        .filter_map(|block| match block {
            ReviewBlock::Meta(meta) => Some(meta.items.iter().map(|i| (i.label.clone(), i.value.clone(), i.note.clone()))),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A role's source alone is a change: asked of the member with what it is
/// and what it would be, drawn as a row of its own, and applied on his yes;
/// emptied, the same. One restated as it is changes nothing.
#[test]
fn a_roles_source_alone_is_asked_said_and_applied() {
    let Setup { mut w, launch, reviewer } = setup_sources();
    let worker = w.thread(Some(&launch), "Print quotes");
    let steps = [
        (json!({ "role": reviewer, "source": "api:Moon" }), "The first that serves its model", "Moon", Some("api:Moon")),
        (json!({ "role": reviewer, "source": "api:Router" }), "Moon", "Router", Some("api:Router")),
        (json!({ "role": reviewer, "clear": ["source"] }), "Router", "The first that serves its model", None),
    ];
    for (args, then, now, kept) in steps {
        let ask = raised(&w.ok(World::agent(&worker), role_update(args.clone())));
        assert_eq!(ask.title, "Change the role Reviewer: source", "{args}");
        let (command, was, will) = change_of(&ask);
        assert_eq!(command, role_update(args.clone()));
        assert_eq!((was, will), (format!("Source: {then}"), format!("Source: {now}")), "{args}");
        let rows = drawn(&ask);
        assert!(matches!(rows.as_slice(), [(label, value, note)] if label == "Source" && value == now && note.contains(then)), "{args}: {rows:?}");
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        assert_eq!(role_row(&w, &reviewer).source.as_deref(), kept, "{args}");
    }
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    let again = w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
}

/// A source changed beside other fields is said with them, in the title, the
/// words and the rows, never applied unsaid.
#[test]
fn a_roles_source_is_said_beside_what_else_changes() {
    let Setup { mut w, launch, reviewer } = setup_sources();
    let worker = w.thread(Some(&launch), "Print quotes");
    let ask = w.role_change_asked(&worker, serde_json::from_value(json!({ "role": reviewer, "source": "api:Moon", "at_once": 2 })).unwrap());
    assert_eq!(ask.title, "Change the role Reviewer: source and threads at once");
    let (_, was, will) = change_of(&ask);
    assert_eq!(was, "Source: The first that serves its model; Threads at once: No limit");
    assert_eq!(will, "Source: Moon; Threads at once: 2");
    assert_eq!(app_labels(&will), Some(vec!["Source".to_owned(), "Threads at once".to_owned()]));
    assert_eq!(drawn(&ask).iter().map(|(label, ..)| label.as_str()).collect::<Vec<_>>(), ["Source", "Threads at once"]);

    // A new model empties the source chosen for the one before: said too.
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    let ask = w.role_change_asked(&worker, serde_json::from_value(json!({ "role": reviewer, "model": "kimi-k3" })).unwrap());
    let (_, was, will) = change_of(&ask);
    assert!(was.contains("Source: Moon") && will.contains("Source: The first that serves its model"), "{was} / {will}");
}

/// A new model with the source restated: the ask says the source it would
/// run on, after its model and before its effort, and the yes keeps it.
#[test]
fn a_source_restated_with_a_new_model_is_said_and_kept() {
    let Setup { mut w, launch, reviewer } = setup_sources();
    let worker = w.thread(Some(&launch), "Print quotes");
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "model": "kimi-k3", "source": "api:Moon" }))));
    let (_, was, will) = change_of(&ask);
    let labels = ["Model", "Harness", "Source", "Effort", "Speed", "Fallbacks"].map(str::to_owned).to_vec();
    assert_eq!((app_labels(&was), app_labels(&will)), (Some(labels.clone()), Some(labels)), "{was} / {will}");
    assert!(was.contains("Source: Moon") && will.contains("Source: Moon"), "{was} / {will}");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!((row.model.as_deref(), row.source.as_deref()), (Some("kimi-k3"), Some("api:Moon")));
}

/// A provider out of the asking thread's reach is never named to it: what
/// the role runs on now is said without the name.
#[test]
fn a_provider_out_of_the_threads_reach_is_not_named_in_its_ask() {
    let Setup { mut w, launch, reviewer } = setup_sources();
    let other = w.project("The office move");
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    let reach = Reach { projects: ProjectReach::Only { projects: vec![other] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Account { account: "Moon".into() }, reach: Some(reach), force: true }));
    let worker = w.thread(Some(&launch), "Print quotes");
    let ask = w.role_change_asked(&worker, serde_json::from_value(json!({ "role": reviewer, "source": "api:Router" })).unwrap());
    let (_, was, will) = change_of(&ask);
    assert_eq!((was.as_str(), will.as_str()), ("Source: An API provider", "Source: Router"));
    assert!(!format!("{:?}", ask.parts[0].blocks).contains("Moon"), "{:?}", ask.parts[0].blocks);
}

/// [`setup_sources`] with Pi on the same two providers, and a harness that
/// takes no source, which runs `careful`.
fn setup_harnesses() -> Setup {
    let mut all = setup_sources();
    let w = &mut all.w;
    w.harness("pi");
    w.ok(w.member(), command("harness.set_sources", json!({ "harness": "pi", "account": false, "pill_router": false, "providers": ["Router", "Moon"] })));
    w.account("the main account");
    w.harness("the first harness");
    let careful = json!({
        "name": "careful", "names": { "harnesses": [{ "harness": "the first harness", "name": "careful-large" }], "providers": [] },
        "efforts": ["low", "high"], "accounts": ["the main account"],
    });
    w.ok(w.member(), command("model.add", careful));
    all
}

/// The member's edit of a role's ask before he answers it; the ask as it
/// then reads.
fn edited(w: &mut World, ask: &Ask, mut proposal: serde_json::Value) -> Ask {
    proposal["kind"] = json!("role");
    let patch = json!({ "kind": "change", "proposal": proposal });
    w.ok(w.member(), command("ask.edit", json!({ "ask": ask.id, "part": ask.parts[0].id, "patch": patch })));
    w.ask(&ask.id)
}

/// Another harness with the source restated: said, and kept on the yes,
/// though the model stays as it was.
#[test]
fn a_source_restated_with_a_new_harness_is_said_and_kept() {
    let Setup { mut w, launch, reviewer } = setup_harnesses();
    let worker = w.thread(Some(&launch), "Print quotes");
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "harness": "pi", "source": "api:Moon" }))));
    let (command, was, will) = change_of(&ask);
    assert_eq!(command, role_update(json!({ "role": reviewer, "harness": "pi", "source": "api:Moon" })));
    assert!(was.contains("Source: Moon") && will.contains("Source: Moon"), "{was} / {will}");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.source.as_deref()), (Some("glm-5.3"), Some("pi"), Some("api:Moon")));
}

/// The member's edit of a role's change keeps its source where it serves the
/// model and harness he picks, and drops it where it does not: never refused
/// for a source he has no way to take out.
#[test]
fn an_edited_role_change_keeps_its_source_only_where_it_serves_his_pick() {
    let moon = Some("api:Moon");
    // The model with its source restated; then a source with no model named.
    let model = json!({ "model": "kimi-k3", "source": "api:Moon" });
    let source = json!({ "source": "api:Moon", "at_once": 2 });
    let cases = [
        (&model, json!({ "model": { "model": "kimi-k3", "harness": "opencode", "effort": "high" } }), (Some("kimi-k3"), Some("opencode"), moon)),
        (&model, json!({ "model": { "model": "kimi-k3", "effort": "high" } }), (Some("kimi-k3"), Some("opencode"), moon)),
        (&model, json!({ "name": "Second reader", "text": "Reads twice.", "at_once": 3 }), (Some("kimi-k3"), Some("opencode"), moon)),
        (&model, json!({ "model": { "model": "careful", "harness": "the first harness" } }), (Some("careful"), Some("the first harness"), None)),
        (&model, json!({ "model": { "model": "kimi-k3", "harness": "pi" } }), (Some("kimi-k3"), Some("pi"), moon)),
        (&model, json!({ "model": { "model": "qwen-4", "harness": "opencode" } }), (Some("qwen-4"), Some("opencode"), None)),
        (&model, json!({ "clear_model": true }), (None, None, None)),
        (&source, json!({ "model": { "model": "glm-5.3", "harness": "opencode", "effort": "high" } }), (Some("glm-5.3"), Some("opencode"), moon)),
        (&source, json!({ "model": { "model": "kimi-k3", "harness": "pi" } }), (Some("kimi-k3"), Some("pi"), moon)),
        (&source, json!({ "model": { "model": "careful", "harness": "the first harness" } }), (Some("careful"), Some("the first harness"), None)),
        (&source, json!({ "clear_model": true }), (None, None, None)),
    ];
    for (asked, edit, (model, harness, kept)) in cases {
        let Setup { mut w, launch, reviewer } = setup_harnesses();
        let worker = w.thread(Some(&launch), "Print quotes");
        // Restated: the role is on Moon already where the model changes.
        if asked.get("model").is_some() {
            w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
        }
        let mut args = asked.clone();
        args["role"] = json!(reviewer);
        let ask = raised(&w.ok(World::agent(&worker), role_update(args)));
        let ask = edited(&mut w, &ask, edit.clone());
        let (command, _, will) = change_of(&ask);
        let Command::RoleUpdate(command) = command else { panic!("a role's change: {command:?}") };
        assert_eq!(command.source.as_deref(), kept, "{asked} edited {edit}");
        assert_eq!(will.contains("Source: Moon"), kept.is_some(), "{asked} edited {edit}: {will}");
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        let row = role_row(&w, &reviewer);
        assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.source.as_deref()), (model, harness, kept), "{asked} edited {edit}");
    }
}

/// Edited back to the model the role has, its source kept as it is too, the
/// change asks nothing: the edit is refused, and the ask stays as it was.
#[test]
fn an_edit_back_to_what_the_role_has_is_refused_as_no_change() {
    let Setup { mut w, launch, reviewer } = setup_harnesses();
    let worker = w.thread(Some(&launch), "Print quotes");
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
    let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "model": "kimi-k3", "source": "api:Moon" }))));
    let patch = json!({ "kind": "change", "proposal": { "kind": "role", "model": { "model": "glm-5.3", "harness": "opencode" } } });
    let refused = w.refused(w.member(), command("ask.edit", json!({ "ask": ask.id, "part": ask.parts[0].id, "patch": patch })));
    assert!(refused.to_string().contains("changes nothing"), "{refused}");
    assert_eq!(change_of(&w.ask(&ask.id)), change_of(&ask));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!((row.model.as_deref(), row.source.as_deref()), (Some("kimi-k3"), Some("api:Moon")));
}

/// A new role's ask the same: its source stays only where it serves what the
/// member picks.
#[test]
fn an_edited_new_role_keeps_its_source_only_where_it_serves_his_pick() {
    let cases = [
        (json!({ "model": { "model": "glm-5.3", "harness": "pi" } }), (Some("glm-5.3"), Some("pi"), Some("api:Moon"))),
        (json!({ "model": { "model": "kimi-k3", "harness": "opencode", "effort": "high" } }), (Some("kimi-k3"), Some("opencode"), Some("api:Moon"))),
        (json!({ "model": { "model": "careful", "harness": "the first harness" } }), (Some("careful"), Some("the first harness"), None)),
        (json!({ "model": { "model": "qwen-4", "harness": "opencode" } }), (Some("qwen-4"), Some("opencode"), None)),
        (json!({ "clear_model": true }), (None, None, None)),
    ];
    for (edit, (model, harness, kept)) in cases {
        let Setup { mut w, launch, .. } = setup_harnesses();
        let hive = w.hive(&launch);
        let args = json!({ "scope": { "kind": "project", "project": launch }, "name": "Research", "model": "kimi-k3", "harness": "opencode", "source": "api:Moon" });
        let context = "The launch needs long reading done. Yes makes a role for it; no leaves the roles as they are.";
        let propose = json!({ "title": "A role for reading", "context": context, "changes": [{ "change": { "name": "role.create", "args": args }, "why": "Reading needs its own role" }] });
        let ask = raised(&w.ok(World::agent(&hive), command("settings.propose", propose)));
        let ask = edited(&mut w, &ask, edit.clone());
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        let row = w.store.all::<Role>().unwrap().into_iter().find(|r| r.name == "Research").unwrap_or_else(|| panic!("made on the yes: {edit}"));
        assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.source.as_deref()), (model, harness, kept), "{edit}");
    }
}

/// Whatever empties a role's source on its own (another model or harness, or
/// either emptied) says so to the member: in the words, in a drawn row that
/// names the one it had, and in the change itself, never only in the yes.
#[test]
fn a_source_emptied_by_what_else_changes_is_never_unsaid() {
    let moon = "Moon";
    for args in [
        json!({ "model": "kimi-k3" }),
        json!({ "harness": "pi" }),
        json!({ "model": "careful", "harness": "the first harness" }),
        json!({ "clear": ["model"] }),
        json!({ "clear": ["harness"] }),
        json!({ "clear": ["model", "harness"] }),
    ] {
        // Its harness alone is emptied only where just one runs its model.
        let Setup { mut w, launch, reviewer } = if args == json!({ "clear": ["harness"] }) { setup_sources() } else { setup_harnesses() };
        let worker = w.thread(Some(&launch), "Print quotes");
        w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));
        let mut asked = args.clone();
        asked["role"] = json!(reviewer);
        let ask = raised(&w.ok(World::agent(&worker), role_update(asked)));
        let (command, was, will) = change_of(&ask);
        // A harness with one way in has no first of several to take.
        let first = if args["harness"] == "the first harness" { "The one its harness runs on" } else { "The first that serves its model" };
        assert!(was.contains(&format!("Source: {moon}")) && will.contains(&format!("Source: {first}")), "{args}: {was} / {will}");
        assert!(drawn(&ask).iter().any(|(label, _, note)| label == "Source" && note == &format!("Was: {moon}")), "{args}: {:?}", drawn(&ask));
        let Command::RoleUpdate(command) = command else { panic!("a role's change: {command:?}") };
        assert!(command.clear.contains(&RoleField::Source), "{args}: {command:?}");
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        assert_eq!(role_row(&w, &reviewer).source, None, "{args}");
    }
}

/// All the hub has told a thread, in order.
fn told(w: &World, thread: &ThreadId) -> String {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    row.queued.iter().filter(|m| m.id.starts_with(pill_record::TOLD)).map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// Everything waiting for a thread's next turn, a setting's yes that could
/// not be done among it, which is not queued as [`told`] reads.
fn queued(w: &World, thread: &ThreadId) -> String {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// Moon kept to another project, out of reach of a thread in `Spring launch`.
fn moon_out_of_reach(w: &mut World) {
    let other = w.project("The office move");
    let reach = Reach { projects: ProjectReach::Only { projects: vec![other] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Account { account: "Moon".into() }, reach: Some(reach), force: true }));
}

/// Several changes to roles as one ask of the member, from the Hive.
fn bundle(changes: &[serde_json::Value], together: bool) -> Command {
    let changes = changes.iter().map(|change| json!({ "change": change, "why": "The launch needs it" })).collect::<Vec<_>>();
    let context = "The launch needs its roles set up. Yes changes them as shown; no leaves them as they are.";
    command("settings.propose", json!({ "title": "Roles for the launch", "context": context, "together": together, "changes": changes }))
}

/// A change to a role, as one of a bundle.
fn bundled(role: &RoleId, mut args: serde_json::Value) -> serde_json::Value {
    args["role"] = json!(role);
    json!({ "name": "role.update", "args": args })
}

fn part_command(ask: &Ask, at: usize) -> RoleUpdate {
    match &ask.parts[at].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::RoleUpdate(a) => a.clone(),
            other => panic!("a role's change: {other:?}"),
        },
        other => panic!("a setting: {other:?}"),
    }
}

/// The value a part's card draws for a role's source, if it draws one.
fn source_row(ask: &Ask, at: usize) -> Option<String> {
    let rows = ask.parts[at].blocks.iter().filter_map(|block| match block {
        ReviewBlock::Meta(meta) => Some(meta.items.iter()),
        _ => None,
    });
    rows.flatten().find(|item| item.label == "Source").map(|item| item.value.clone())
}

fn answer_part(ask: &Ask, at: usize, value: AnswerValue) -> Command {
    let Command::AskAnswer(mut given) = answer(ask, value) else { unreachable!() };
    given.part = ask.parts[at].id.clone();
    Command::AskAnswer(given)
}

/// Another model picked for one part of a bundle, in the member's edit.
fn pick_in_part(w: &mut World, ask: &Ask, at: usize, model: &str, harness: &str) -> Ask {
    let patch = json!({ "kind": "change", "proposal": { "kind": "role", "model": { "model": model, "harness": harness } } });
    w.ok(w.member(), command("ask.edit", json!({ "ask": ask.id, "part": ask.parts[at].id, "patch": patch })));
    w.ask(&ask.id)
}

/// The thread that asked is told the source its change was made with after
/// the member's edit, or that it names none any more.
#[test]
fn the_asker_is_told_of_a_source_his_edit_kept_or_dropped() {
    let cases = [
        (json!({ "model": "kimi-k3", "harness": "pi" }), "on kimi-k3 (pi), source \u{201c}api:Moon\u{201d}"),
        (json!({ "model": "qwen-4", "harness": "opencode" }), "on qwen-4 (opencode), no source named"),
    ];
    for (pick, said) in cases {
        let Setup { mut w, launch, reviewer } = setup_harnesses();
        let worker = w.thread(Some(&launch), "Print quotes");
        let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "model": "kimi-k3", "source": "api:Moon" }))));
        let ask = edited(&mut w, &ask, json!({ "model": pick }));
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        let told = told(&w, &worker);
        assert!(told.contains(said), "{pick}: {told}");

        // A new role the same.
        let hive = w.hive(&launch);
        let args = json!({ "scope": { "kind": "project", "project": launch }, "name": "Research", "model": "kimi-k3", "harness": "opencode", "source": "api:Moon" });
        let ask = raised(&w.ok(World::agent(&hive), bundle(&[json!({ "name": "role.create", "args": args })], true)));
        let ask = edited(&mut w, &ask, json!({ "model": pick }));
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        let told = self::told(&w, &hive);
        assert!(told.contains(said), "{pick}: {told}");
    }
}

/// A provider taken out of the asking thread's reach since it asked is not
/// kept in the member's edit to another model, though it serves that.
#[test]
fn an_edit_never_keeps_a_provider_out_of_the_askers_reach() {
    let Setup { mut w, launch, reviewer } = setup_harnesses();
    let worker = w.thread(Some(&launch), "Print quotes");
    let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "source": "api:Moon" }))));
    moon_out_of_reach(&mut w);
    let ask = edited(&mut w, &ask, json!({ "model": { "model": "kimi-k3", "harness": "opencode" } }));
    assert_eq!(part_command(&ask, 0).source, None);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!((row.model.as_deref(), row.source), (Some("kimi-k3"), None));
}

/// A provider taken out of the asking thread's reach between its ask and the
/// member's yes: nothing is made, and the thread is told in the words it
/// reads of a provider that is not there. A role changed and one made alike.
#[test]
fn a_yes_never_puts_a_role_on_a_provider_out_of_the_askers_reach_since() {
    let not_there = "does not run on `api:Moon` now";
    let Setup { mut w, launch, reviewer } = setup_sources();
    let worker = w.thread(Some(&launch), "Print quotes");
    let ask = raised(&w.ok(World::agent(&worker), role_update(json!({ "role": reviewer, "source": "api:Moon" }))));
    moon_out_of_reach(&mut w);
    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(events_of(&yes.events, EventKind::RoleUpdated).is_empty());
    assert_eq!(role_row(&w, &reviewer).source, None);
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
    let heard = queued(&w, &worker);
    assert!(heard.contains(not_there), "{heard}");
    // The member's own change is held to no thread's reach.
    w.ok(w.member(), role_update(json!({ "role": reviewer, "source": "api:Moon" })));

    let Setup { mut w, launch, .. } = setup_sources();
    let hive = w.hive(&launch);
    let args = json!({ "scope": { "kind": "project", "project": launch }, "name": "Research", "model": "kimi-k3", "harness": "opencode", "source": "api:Moon" });
    let ask = raised(&w.ok(World::agent(&hive), bundle(&[json!({ "name": "role.create", "args": args })], true)));
    moon_out_of_reach(&mut w);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(w.store.all::<Role>().unwrap().iter().all(|r| r.name != "Research"), "made on a provider out of its reach");
    let heard = queued(&w, &hive);
    assert!(heard.contains(not_there), "{heard}");
}

/// A source in one change of a bundle and a model in another end the same
/// in either order: the later one's card shows the source, and the yeses
/// leave the role on it.
#[test]
fn a_bundled_source_is_kept_by_a_new_model_after_it() {
    let (source, model) = (json!({ "source": "api:Moon" }), json!({ "model": "kimi-k3" }));
    for changes in [[&source, &model], [&model, &source]] {
        let Setup { mut w, launch, reviewer } = setup_sources();
        let hive = w.hive(&launch);
        let parts = changes.map(|args| bundled(&reviewer, args.clone()));
        let ask = raised(&w.ok(World::agent(&hive), bundle(&parts, true)));
        assert_eq!(source_row(&ask, 1).as_deref(), Some("Moon"), "{changes:?}: {:?}", ask.parts[1].blocks);
        w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
        w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
        let row = role_row(&w, &reviewer);
        assert_eq!((row.model.as_deref(), row.source.as_deref()), (Some("kimi-k3"), Some("api:Moon")), "{changes:?}");
    }
}

/// Changes to one role that hold alone and not together are refused as they
/// are proposed, never on the member's yes. One that clears the source, or
/// bundled apart, or to another role, is asked as it is.
#[test]
fn a_bundled_source_that_does_not_serve_the_model_beside_it_is_refused_at_once() {
    let Setup { mut w, launch, reviewer } = setup_sources();
    let hive = w.hive(&launch);
    let (source, model) = (json!({ "source": "api:Moon" }), json!({ "model": "qwen-4" }));
    let changes = |list: &[&serde_json::Value]| list.iter().map(|args| bundled(&reviewer, (*args).clone())).collect::<Vec<_>>();
    let before = w.store.all::<Ask>().unwrap().len();
    let said = w.refused(World::agent(&hive), bundle(&changes(&[&source, &model]), true)).to_string();
    assert!(said.contains("change 2: a change before it puts this role on `api:Moon`") && said.contains("or clear it here"), "{said}");
    let said = w.refused(World::agent(&hive), bundle(&changes(&[&model, &source]), true)).to_string();
    assert!(said.contains("change 2 does not hold once the changes to this role before it are made"), "{said}");
    assert_eq!(w.store.all::<Ask>().unwrap().len(), before, "nothing is asked");

    // Apart, each is its own: the later yes finds the role changed.
    let ask = raised(&w.ok(World::agent(&hive), bundle(&changes(&[&source, &model]), false)));
    assert_eq!((part_command(&ask, 1).source, source_row(&ask, 1)), (None, None));
    // Another role's model is not on it.
    let other = w.role("Second reader", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.model = Some("glm-5.3".into());
        r.harness = Some("opencode".into());
    });
    let ask = raised(&w.ok(World::agent(&hive), bundle(&[bundled(&reviewer, source.clone()), bundled(&other, model.clone())], true)));
    assert_eq!(part_command(&ask, 1).source, None);

    // Cleared there: asked, and the yeses leave none.
    let cleared = json!({ "model": "qwen-4", "clear": ["source"] });
    let ask = raised(&w.ok(World::agent(&hive), bundle(&changes(&[&source, &cleared]), true)));
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
    w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
    let row = role_row(&w, &reviewer);
    assert_eq!((row.model.as_deref(), row.source), (Some("qwen-4"), None));
}

/// The member picks another model in a later change of a bundle: a source an
/// earlier one puts the role on stays where it serves his pick, and is shown
/// there, whether that change named a model or not. One he said no to is not
/// brought back by it.
#[test]
fn an_edited_later_change_keeps_the_source_of_one_before_it() {
    let cases = [
        (json!({ "model": "kimi-k3" }), "glm-5.3", true, Some("api:Moon")),
        (json!({ "at_once": 2 }), "kimi-k3", true, Some("api:Moon")),
        (json!({ "at_once": 2 }), "qwen-4", true, None),
        (json!({ "at_once": 2 }), "kimi-k3", false, None),
    ];
    for (later, pick, first, kept) in cases {
        let Setup { mut w, launch, reviewer } = setup_harnesses();
        let hive = w.hive(&launch);
        let parts = [bundled(&reviewer, json!({ "source": "api:Moon" })), bundled(&reviewer, later.clone())];
        let ask = raised(&w.ok(World::agent(&hive), bundle(&parts, true)));
        w.ok(w.member(), answer_part(&ask, 0, if first { AnswerValue::Yes } else { AnswerValue::No }));
        let ask = pick_in_part(&mut w, &ask, 1, pick, "pi");
        // Where it does not, the card says the source goes.
        assert_eq!(source_row(&ask, 1).as_deref() == Some("Moon"), kept.is_some(), "{later} edited to {pick}");
        w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
        let row = role_row(&w, &reviewer);
        assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.source.as_deref()), (Some(pick), Some("pi"), kept), "{later} edited to {pick}");
    }
}

/// What a role runs on: its model, its harness and its source.
fn runs_on(w: &World, role: &RoleId) -> (Option<String>, Option<String>, Option<String>) {
    let row = role_row(w, role);
    (row.model, row.harness, row.source)
}

fn on(model: &str, harness: &str, source: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    (Some(model.to_owned()), Some(harness.to_owned()), source.map(str::to_owned))
}

/// Changes to the reviewer as one ask whose parts go together, the role
/// first put on `from`: a model and a harness.
fn bundled_from(from: (&str, &str), changes: &[serde_json::Value]) -> (World, RoleId, Ask) {
    let Setup { mut w, launch, reviewer } = setup_harnesses();
    if from != ("glm-5.3", "opencode") {
        w.ok(w.member(), role_update(json!({ "role": reviewer, "model": from.0, "harness": from.1 })));
    }
    let hive = w.hive(&launch);
    let parts = changes.iter().map(|args| bundled(&reviewer, args.clone())).collect::<Vec<_>>();
    let ask = raised(&w.ok(World::agent(&hive), bundle(&parts, true)));
    (w, reviewer, ask)
}

/// Changes to one role that hold only in order are asked, each weighed on
/// what those before it leave, and the yeses make them.
#[test]
fn a_bundled_change_is_weighed_on_the_ones_before_it() {
    let moon = Some("api:Moon");
    let cases = [
        // Alone, the second names a model the role's own harness never runs.
        (("careful", "the first harness"), [json!({ "harness": "opencode", "model": "glm-5.3", "source": "api:Moon" }), json!({ "model": "kimi-k3" })], on("kimi-k3", "opencode", moon)),
        // Alone, the second leaves the role on a model Moon does not serve.
        (("qwen-4", "opencode"), [json!({ "model": "kimi-k3", "source": "api:Moon" }), json!({ "harness": "pi" })], on("kimi-k3", "pi", moon)),
        (("qwen-4", "opencode"), [json!({ "model": "kimi-k3" }), json!({ "source": "api:Moon" })], on("kimi-k3", "opencode", moon)),
    ];
    for (from, changes, then) in cases {
        let (mut w, reviewer, ask) = bundled_from(from, &changes);
        assert_eq!(source_row(&ask, 1).as_deref(), Some("Moon"), "{changes:?}: {:?}", ask.parts[1].blocks);
        w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
        w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
        assert_eq!(runs_on(&w, &reviewer), then, "{changes:?}");
    }
}

/// A later change back to what the role has now changes what one before it
/// makes: it is kept in the ask, and the yeses end on it.
#[test]
fn a_bundled_change_back_to_what_the_role_has_is_kept() {
    let cases = [
        (json!({ "model": "kimi-k3" }), json!({ "model": "glm-5.3" })),
        (json!({ "harness": "pi" }), json!({ "harness": "opencode" })),
        (json!({ "source": "api:Moon" }), json!({ "clear": ["source"] })),
    ];
    for (first, back) in cases {
        let (mut w, reviewer, ask) = bundled_from(("glm-5.3", "opencode"), &[first.clone(), back.clone()]);
        let kept = part_command(&ask, 1);
        let named = |field: &str| back[field].as_str().map(str::to_owned);
        assert_eq!((kept.model, kept.harness), (named("model"), named("harness")), "{first}, {back}");
        assert_eq!(kept.clear.contains(&RoleField::Source), back.get("clear").is_some(), "{first}, {back}: {:?}", kept.clear);
        w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
        assert_eq!(runs_on(&w, &reviewer), on("glm-5.3", "opencode", None), "made together, not one by one");
        w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
        assert_eq!(runs_on(&w, &reviewer), on("glm-5.3", "opencode", None), "{first}, {back}");
        assert_eq!(w.ask(&ask.id).state, AskState::Answered, "{first}, {back}");
    }
}

/// What a later change names that one before it names too stays in it: a no
/// to the one before takes nothing out of it.
#[test]
fn a_no_to_one_bundled_change_takes_nothing_out_of_the_next() {
    let (mut w, reviewer, ask) = bundled_from(("glm-5.3", "opencode"), &[json!({ "model": "kimi-k3" }), json!({ "model": "kimi-k3", "source": "api:Moon" })]);
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::No));
    w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
    assert_eq!(runs_on(&w, &reviewer), on("kimi-k3", "opencode", Some("api:Moon")));
}

/// A change that empties the model or the harness a source before it was
/// chosen for is refused as it is proposed, unless it says what becomes of
/// the source: never put on it unsaid, nor taken off it unsaid.
#[test]
fn a_bundled_source_is_not_carried_onto_an_emptied_model() {
    for field in ["model", "harness"] {
        let Setup { mut w, launch, reviewer } = setup_sources();
        let hive = w.hive(&launch);
        let source = bundled(&reviewer, json!({ "source": "api:Moon" }));
        let said = w.refused(World::agent(&hive), bundle(&[source.clone(), bundled(&reviewer, json!({ "clear": [field] }))], true)).to_string();
        assert!(said.contains("change 2: a change before it puts this role on `api:Moon`") && said.contains(&format!("empties the {field}")) && said.contains("or clear it here"), "{said}");
        assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing is asked");

        let ask = raised(&w.ok(World::agent(&hive), bundle(&[source, bundled(&reviewer, json!({ "clear": [field, "source"] }))], true)));
        w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
        w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
        let (model, harness, source) = runs_on(&w, &reviewer);
        assert_eq!((if field == "model" { model } else { harness }, source), (None, None), "{field}");
    }
}

/// A later change wrong in itself is refused for that, never for a source
/// one before it puts the role on.
#[test]
fn a_bundled_change_wrong_in_itself_is_not_blamed_on_the_source_before_it() {
    let Setup { mut w, launch, reviewer } = setup_harnesses();
    let hive = w.hive(&launch);
    for wrong in [json!({ "model": "kimi-k3", "effort": "turbo" }), json!({ "model": "careful", "harness": "the first harness", "effort": "turbo" })] {
        let parts = [bundled(&reviewer, json!({ "source": "api:Moon" })), bundled(&reviewer, wrong.clone())];
        let said = w.refused(World::agent(&hive), bundle(&parts, true)).to_string();
        assert!(said.contains("turbo") && !said.contains("api:Moon") && !said.contains("change before it"), "{wrong}: {said}");
    }
}

/// A source is the change's that names it: a no to that one, before or
/// after the yes to the next, leaves the role off it, and the next one's
/// card stops showing it. The no taken back, it shows it again.
#[test]
fn a_source_said_no_to_is_not_kept_by_the_change_after_it() {
    let changes = [json!({ "source": "api:Moon" }), json!({ "model": "kimi-k3" })];
    for no_first in [true, false] {
        let (mut w, reviewer, ask) = bundled_from(("glm-5.3", "opencode"), &changes);
        assert_eq!(part_command(&ask, 1).source, None, "the next one's own words name none");
        let mut answers = vec![(0, AnswerValue::No), (1, AnswerValue::Yes)];
        if !no_first {
            answers.reverse();
        }
        for (at, value) in answers {
            w.ok(w.member(), answer_part(&ask, at, value));
        }
        assert_eq!(source_row(&w.ask(&ask.id), 1), None);
        assert_eq!(runs_on(&w, &reviewer), on("kimi-k3", "opencode", None), "no first: {no_first}");
    }

    let (mut w, reviewer, ask) = bundled_from(("glm-5.3", "opencode"), &changes);
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::No));
    assert_eq!(source_row(&w.ask(&ask.id), 1), None);
    w.ok(w.member(), command("ask.take_back", json!({ "ask": ask.id, "part": ask.parts[0].id })));
    assert_eq!(source_row(&w.ask(&ask.id), 1).as_deref(), Some("Moon"));
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
    w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
    assert_eq!(runs_on(&w, &reviewer), on("kimi-k3", "opencode", Some("api:Moon")));
}

/// The member's edit of an earlier change to a model its source does not
/// serve takes the source off the later ones too.
#[test]
fn an_edit_that_drops_a_source_drops_it_from_the_changes_after_it() {
    let (mut w, reviewer, ask) = bundled_from(("glm-5.3", "opencode"), &[json!({ "model": "kimi-k3", "source": "api:Moon" }), json!({ "harness": "pi" })]);
    assert_eq!(source_row(&ask, 1).as_deref(), Some("Moon"));
    let ask = pick_in_part(&mut w, &ask, 0, "qwen-4", "opencode");
    assert_eq!((source_row(&ask, 0), source_row(&ask, 1)), (None, None));
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
    w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
    assert_eq!(runs_on(&w, &reviewer), on("qwen-4", "pi", None));
}

/// A model picked with no harness in a later change runs in the one a change
/// before it puts the role in, so a source that serves it there stays.
#[test]
fn a_pick_with_no_harness_runs_in_the_one_a_change_before_it_names() {
    let first = json!({ "harness": "opencode", "model": "glm-5.3", "source": "api:Moon" });
    let (mut w, reviewer, ask) = bundled_from(("careful", "the first harness"), &[first, json!({ "at_once": 2 })]);
    let patch = json!({ "kind": "change", "proposal": { "kind": "role", "model": { "model": "kimi-k3" } } });
    w.ok(w.member(), command("ask.edit", json!({ "ask": ask.id, "part": ask.parts[1].id, "patch": patch })));
    let ask = w.ask(&ask.id);
    assert_eq!(source_row(&ask, 1).as_deref(), Some("Moon"), "{:?}", ask.parts[1].blocks);
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
    w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
    assert_eq!(runs_on(&w, &reviewer), on("kimi-k3", "opencode", Some("api:Moon")));
    assert_eq!(role_row(&w, &reviewer).at_once, Some(2));
}

/// Edited again, a later change has the source of the one before it
/// whenever his last pick is one it serves, whatever he picked between.
#[test]
fn a_later_change_edited_again_has_the_source_before_it_again() {
    for (picks, kept) in [(["kimi-k3", "glm-5.3"], Some("api:Moon")), (["qwen-4", "kimi-k3"], Some("api:Moon")), (["kimi-k3", "qwen-4"], None)] {
        let (mut w, reviewer, mut ask) = bundled_from(("glm-5.3", "opencode"), &[json!({ "source": "api:Moon" }), json!({ "at_once": 2 })]);
        for pick in picks {
            ask = pick_in_part(&mut w, &ask, 1, pick, "pi");
        }
        assert_eq!(source_row(&ask, 1).as_deref() == Some("Moon"), kept.is_some(), "{picks:?}: {:?}", ask.parts[1].blocks);
        w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
        w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
        assert_eq!(runs_on(&w, &reviewer), on(picks[1], "pi", kept), "{picks:?}");
    }
}

/// A source a declined change named is nothing to the next: his pick there
/// of the model the role runs leaves the role's own source alone, edited
/// before the no or after it. The no taken back, his pick leaves the source
/// of the change before it behind again, and the role ends on none.
#[test]
fn a_pick_after_a_declined_change_keeps_the_roles_own_source() {
    let started = || {
        let Setup { mut w, launch, reviewer } = setup_sources();
        api_provider(&mut w, "Qwen", &["qwen-4"]);
        w.ok(w.member(), command("harness.set_sources", json!({ "harness": "opencode", "account": false, "pill_router": false, "providers": ["Router", "Moon", "Qwen"] })));
        w.ok(w.member(), role_update(json!({ "role": reviewer, "model": "qwen-4", "source": "api:Qwen" })));
        let hive = w.hive(&launch);
        let parts = [bundled(&reviewer, json!({ "model": "kimi-k3", "source": "api:Moon" })), bundled(&reviewer, json!({ "at_once": 2 }))];
        let ask = raised(&w.ok(World::agent(&hive), bundle(&parts, true)));
        (w, reviewer, ask)
    };
    for no_first in [true, false] {
        for taken_back in [false, true] {
            let case = format!("no first: {no_first}, taken back: {taken_back}");
            let (mut w, reviewer, ask) = started();
            assert_eq!(runs_on(&w, &reviewer), on("qwen-4", "opencode", Some("api:Qwen")), "{case}");
            if no_first {
                w.ok(w.member(), answer_part(&ask, 0, AnswerValue::No));
                pick_in_part(&mut w, &ask, 1, "qwen-4", "opencode");
            } else {
                pick_in_part(&mut w, &ask, 1, "qwen-4", "opencode");
                w.ok(w.member(), answer_part(&ask, 0, AnswerValue::No));
            }
            assert_eq!(source_row(&w.ask(&ask.id), 1), None, "its card leaves the source alone, {case}: {:?}", w.ask(&ask.id).parts[1].blocks);
            if taken_back {
                w.ok(w.member(), command("ask.take_back", json!({ "ask": ask.id, "part": ask.parts[0].id })));
                assert!(source_row(&w.ask(&ask.id), 1).is_some(), "its card takes the source off, {case}: {:?}", w.ask(&ask.id).parts[1].blocks);
                w.ok(w.member(), answer_part(&ask, 0, AnswerValue::Yes));
            }
            w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
            assert_eq!(runs_on(&w, &reviewer), on("qwen-4", "opencode", (!taken_back).then_some("api:Qwen")), "{case}");
            assert_eq!(role_row(&w, &reviewer).at_once, Some(2), "{case}");
        }
    }
}

/// A change already made keeps the card it was made from when the no to one
/// before it is taken back.
#[test]
fn a_change_made_keeps_its_card_when_a_no_before_it_is_taken_back() {
    let (mut w, reviewer, ask) = bundled_from(("glm-5.3", "opencode"), &[json!({ "source": "api:Moon" }), json!({ "model": "kimi-k3" })]);
    w.ok(w.member(), answer_part(&ask, 0, AnswerValue::No));
    w.ok(w.member(), answer_part(&ask, 1, AnswerValue::Yes));
    let made = w.ask(&ask.id);
    assert!(made.parts[1].answer.as_ref().is_some_and(|given| given.used.is_some()), "{:?}", made.parts[1].answer);
    w.ok(w.member(), command("ask.take_back", json!({ "ask": ask.id, "part": ask.parts[0].id })));
    let after = w.ask(&ask.id);
    assert!(after.parts[0].answer.is_none());
    assert_eq!((&after.parts[1].spec, &after.parts[1].blocks), (&made.parts[1].spec, &made.parts[1].blocks));
    assert_eq!(runs_on(&w, &reviewer), on("kimi-k3", "opencode", None));
}

/// The member picks a role's model in his edit with no effort and no speed:
/// it runs at its model's own and at `standard`, never at what the role had,
/// whether the model he picks is a new one, the one asked for or the role's
/// own. The ask says so before his yes. A thread's own change that names no
/// effort still leaves the role's as it is.
#[test]
fn a_model_picked_in_an_edit_with_no_effort_or_speed_leaves_none_of_the_roles() {
    let listed = |name: &str| pill_proto::catalog::FoundModel {
        name: name.into(),
        efforts: vec!["low".into(), "high".into()],
        speeds: vec!["standard".into(), "fast".into()],
        ..Default::default()
    };
    let start = |change: serde_json::Value| {
        let Setup { mut w, launch, reviewer } = setup_harnesses();
        let models = ["glm-5.3", "kimi-k3", "qwen-4"].map(listed).to_vec();
        w.hub(Command::HubModelsDiscovered(ModelsDiscovered { account: "Router".into(), models, error: None, hidden: Vec::new() })).unwrap();
        // Codex runs `fast`; opencode runs `standard` alone.
        w.harness("codex");
        w.ok(w.member(), command("harness.set_auth", json!({ "harness": "codex", "mode": "api", "provider": "Router" })));
        w.ok(w.member(), role_update(json!({ "role": reviewer, "harness": "codex", "effort": "high", "speed": "fast" })));
        let worker = w.thread(Some(&launch), "Print quotes");
        let mut args = change;
        args["role"] = json!(reviewer);
        let ask = raised(&w.ok(World::agent(&worker), role_update(args)));
        (w, reviewer, ask)
    };
    let runs = |w: &World, reviewer: &RoleId| {
        let row = role_row(w, reviewer);
        (row.model.unwrap_or_default(), row.effort, row.speed)
    };
    for asked in [json!({ "model": "kimi-k3", "effort": "low" }), json!({ "model": "kimi-k3" })] {
        for (picked, harness) in [("qwen-4", "codex"), ("kimi-k3", "codex"), ("glm-5.3", "codex"), ("qwen-4", "opencode")] {
            let (mut w, reviewer, ask) = start(asked.clone());
            let ask = edited(&mut w, &ask, json!({ "model": { "model": picked, "harness": harness } }));
            let (_, was, will) = change_of(&ask);
            assert!(was.contains("Effort: high") && will.contains("Effort: Its model's default"), "{asked}, {picked} in {harness}: {was} / {will}");
            assert!(was.contains("Speed: Fast") && will.contains("Speed: Standard"), "{asked}, {picked} in {harness}: {was} / {will}");
            w.ok(w.member(), answer(&ask, AnswerValue::Yes));
            assert_eq!(runs(&w, &reviewer), (picked.to_owned(), None, None), "{asked}, {picked} in {harness}");
        }
        // Picked with an effort, after one picked with none: that effort.
        let (mut w, reviewer, ask) = start(asked.clone());
        let ask = edited(&mut w, &ask, json!({ "model": { "model": "qwen-4", "harness": "codex" } }));
        let ask = edited(&mut w, &ask, json!({ "model": { "model": "qwen-4", "harness": "codex", "effort": "low" } }));
        w.ok(w.member(), answer(&ask, AnswerValue::Yes));
        assert_eq!(runs(&w, &reviewer), ("qwen-4".to_owned(), Some("low".to_owned()), None), "{asked}");
    }
    // An edit that leaves the model alone, and no edit: the role's effort.
    let (mut w, reviewer, ask) = start(json!({ "model": "kimi-k3", "at_once": 2 }));
    let ask = edited(&mut w, &ask, json!({ "at_once": 3 }));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(runs(&w, &reviewer), ("kimi-k3".to_owned(), Some("high".to_owned()), None));
}
