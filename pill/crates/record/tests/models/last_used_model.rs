//! With no default model picked, new work runs on the model the member
//! last used, where it still runs: a Home thread that names none, a new
//! project's Hive and workhorse, and the Assistant, which stays on its own.
//! And a project a thread asks for (`project.create`) is always asked of
//! the member, on his own message too, its team already on a model that
//! runs, so his yes makes a project ready to work.
//!
//! Run with `cargo test -p pill-record --test models last_used_model::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore as _;
use serde_json::{json, Value};

const HARNESS: &str = "a harness";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// A workspace whose one harness runs `models`, added in that order, each
/// at low and high.
fn with_models(models: &[&str]) -> World {
    let mut w = World::new();
    w.place("The machine", 9);
    w.account("the main account");
    w.runs_on("the main account");
    for name in models {
        let add = ModelAdd { name: (*name).into(), names: ModelNames::default(), efforts: vec!["low".into(), "high".into()], accounts: vec!["the main account".into()] };
        w.ok(w.member(), Command::ModelAdd(add));
    }
    w
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread")
}

fn send(w: &mut World, thread: &ThreadId) {
    w.pass(1_000);
    w.ok(w.member(), command("thread.send", json!({ "thread": thread, "text": "Go on" })));
}

/// A thread the member made on `model` and wrote in, a moment after the last.
fn used(w: &mut World, project: Option<&ProjectId>, model: &str, effort: Option<&str>) -> ThreadId {
    let mut create = new_thread(project, model);
    (create.model, create.effort) = (Some(model.into()), effort.map(str::to_owned));
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    send(w, &thread);
    thread
}

fn default_of(w: &World) -> Option<(String, Option<String>)> {
    w.store.workspace_default().unwrap().map(|d| (d.model, d.effort))
}

fn is(model: &str, effort: Option<&str>) -> Option<(String, Option<String>)> {
    Some((model.into(), effort.map(str::to_owned)))
}

fn set_default(w: &mut World, model: &str) {
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: model.into(), harness: None, effort: None, speed: None }));
}

/// The member writes in `thread` and its turn runs, on his direct word.
fn his_turn(w: &mut World, thread: &ThreadId) {
    send(w, thread);
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    assert_eq!(row(w, thread).state, ThreadState::Running, "the premise: his turn runs");
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("not asked: {other:?}"),
    }
}

/// The project a thread's ask is for, as the ask keeps it.
fn asked_for(ask: &Ask) -> ProjectCreate {
    match &ask.parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::ProjectCreate(create) => create.clone(),
            other => panic!("another command: {other:?}"),
        },
        other => panic!("another part: {other:?}"),
    }
}

fn says_yes(w: &mut World, ask: &Ask) -> Ask {
    w.ok(w.member(), command("ask.answer", json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "the app" })));
    w.ask(&ask.id)
}

fn team(w: &World, project: &ProjectId) -> [(Option<String>, Option<String>); 2] {
    [ProjectRole::Hive, ProjectRole::Workhorse].map(|kind| {
        let role = w.store.find::<Role>(w.project_role(project, kind).as_str()).unwrap().unwrap();
        (role.model, role.harness)
    })
}

#[test]
fn with_no_default_the_newest_thread_the_member_wrote_in_says_the_model() {
    let mut w = with_models(&["first", "second", "third"]);
    assert_eq!(default_of(&w), is("first", None), "nothing used yet: the hub's pick");
    used(&mut w, None, "second", Some("high"));
    assert_eq!(default_of(&w), is("second", Some("high")), "with its effort");
    let third = used(&mut w, None, "third", None);
    assert_eq!(default_of(&w), is("third", None));
    // A thread nobody wrote in says nothing, however new.
    w.pass(1_000);
    let mut quiet = new_thread(None, "Quiet");
    quiet.model = Some("first".into());
    w.ok(w.member(), Command::ThreadCreate(quiet));
    assert_eq!(default_of(&w), is("third", None));
    // One the member goes back to is the one used last.
    let second = used(&mut w, None, "second", None);
    send(&mut w, &third);
    assert_eq!(default_of(&w), is("third", None));
    // Settled, it was used all the same.
    w.ok(w.member(), command("thread.archive", json!({ "thread": second })));
    assert_eq!(default_of(&w), is("third", None));
    // His own choice always goes first, and cleared, the last used stands in.
    set_default(&mut w, "first");
    assert_eq!(default_of(&w), is("first", None));
    set_default(&mut w, "");
    assert_eq!(default_of(&w), is("third", None));
}

#[test]
fn a_model_that_no_longer_runs_is_passed_over_for_the_one_used_before_it() {
    let mut w = with_models(&["first", "second", "third"]);
    used(&mut w, None, "second", None);
    used(&mut w, None, "third", None);
    w.ok(w.member(), command("model.remove", json!({ "model": "third" })));
    assert_eq!(default_of(&w), is("second", None));
}

#[test]
fn sealed_works_choice_of_model_stays_inside_its_compartment() {
    let mut w = with_models(&["first", "second"]);
    let vault = w.project("Client A");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "A", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": vault, "compartment": sealed })));
    let hive = w.project_role(&vault, ProjectRole::Hive);
    w.ok(w.member(), command("role.update", json!({ "role": hive, "model": "second" })));
    let talk: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&vault), "Audit"))));
    send(&mut w, &talk);
    assert_eq!(row(&w, &talk).model.as_deref(), Some("second"), "the premise");
    assert_eq!(default_of(&w), is("first", None), "the hub's pick, never the sealed one's");
}

/// What an empty composer sends: a thread that names no model.
#[test]
fn a_new_thread_that_names_no_model_runs_on_the_one_last_used() {
    let mut w = with_models(&["first", "second"]);
    used(&mut w, None, "second", Some("high"));
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Anything"))));
    let made = row(&w, &thread);
    assert_eq!((made.model.as_deref(), made.harness.as_deref(), made.effort.as_deref()), (Some("second"), Some(HARNESS), Some("high")));
    assert!(!made.chosen, "nobody chose it: a default picked later still says what new work runs on");
    set_default(&mut w, "first");
    let thread: ThreadId = made_id(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "After"))));
    assert_eq!((row(&w, &thread).model.as_deref(), row(&w, &thread).effort), (Some("first"), None));
}

fn made_id(applied: &Applied) -> ThreadId {
    common::made(applied)
}

/// A thread's `project.create` is asked of the member even on his own
/// message ("let's build a social app"), with what its team would run on;
/// his yes makes it, ready to work, and the thread is told where to send
/// him.
#[test]
fn a_threads_new_project_is_asked_with_a_team_that_runs() {
    let mut w = with_models(&["first", "second"]);
    let home = used(&mut w, None, "second", Some("high"));
    his_turn(&mut w, &home);
    let before = w.store.all::<Project>().unwrap().len();
    let ask = raised(&w.ok(World::agent(&home), command("project.create", json!({ "name": "Gong", "metadata": { "goals": ["Launch"] } }))));
    assert_eq!(w.store.all::<Project>().unwrap().len(), before, "nothing made before his yes");
    let kept = asked_for(&ask);
    for model in [&kept.hive, &kept.workhorse] {
        let model = model.as_ref().expect("a model is shown for each");
        assert_eq!((model.model.as_str(), model.harness.as_deref(), model.effort.as_deref()), ("second", Some(HARNESS), Some("high")));
    }
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!() };
    assert!(after.contains("Hive: second") && after.contains("Workhorse: second"), "{after}");
    assert!(!after.contains("Launch"), "what it hands over is said to be there, never what: {after}");
    assert!(!ask.title.contains("open project"), "said only of a sealed side's: {}", ask.title);

    let answered = says_yes(&mut w, &ask);
    let made = asked_for(&answered);
    let (project, setup) = (made.id.expect("its id kept on the ask"), made.setup_thread.expect("its setup discussion's too"));
    assert_eq!(team(&w, &project), [(); 2].map(|()| (Some("second".to_owned()), Some(HARNESS.to_owned()))));
    let discussion = row(&w, &setup);
    assert!(discussion.project_setup && discussion.model.as_deref() == Some("second"), "its Hive runs: {discussion:?}");
    let opening = &discussion.queued.first().expect("the hub's opening waits for it").text;
    assert!(opening.contains("Home proposed it, and the member said yes") && opening.contains("Launch"), "{opening}");
    // Told to the thread that asked, by the ids it hands the member on with.
    let told: Vec<String> = row(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    let steered = w.store.events_since(Revision::ZERO).unwrap().iter().map(|e| e.detail.to_string()).collect::<String>();
    assert!(told.iter().any(|t| t.contains(setup.as_str())) || steered.contains(&format!("discussion (`{setup}`)")), "{told:?}");
}

/// With nothing to run on, it is asked all the same, and says so.
#[test]
fn a_new_project_is_asked_even_while_nothing_runs() {
    let mut w = World::new();
    let home = w.thread(None, "Plan");
    let ask = raised(&w.ok(World::agent(&home), command("project.create", json!({ "name": "Gong" }))));
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!() };
    assert_eq!(after, "Hive: No model\nWorkhorse: No model");
    let made = asked_for(&says_yes(&mut w, &ask));
    assert!(team(&w, &made.id.expect("made")).iter().all(|(model, _)| model.is_none()));
}

/// The team follows the default model where one is set, else what the
/// proposing thread runs on, before anything used since elsewhere.
#[test]
fn a_new_projects_team_follows_the_default_then_the_thread_that_proposes_it() {
    let mut w = with_models(&["first", "second", "third"]);
    let home = used(&mut w, None, "second", None);
    used(&mut w, None, "third", None);
    let asks = |w: &mut World, name: &str| asked_for(&raised(&w.ok(World::agent(&home), command("project.create", json!({ "name": name }))))).hive.map(|m| m.model);
    assert_eq!(asks(&mut w, "One").as_deref(), Some("second"));
    set_default(&mut w, "first");
    assert_eq!(asks(&mut w, "Two").as_deref(), Some("first"));
}

/// On his direct word a thread names what the team runs on; it is asked all
/// the same, and one the harness does not run is refused before it is.
#[test]
fn the_models_he_named_are_asked_and_checked() {
    let mut w = with_models(&["first", "second"]);
    let home = used(&mut w, None, "first", None);
    let named = |hive: &str| command("project.create", json!({ "name": "Gong", "hive": { "model": hive } }));
    assert!(matches!(w.refused(World::agent(&home), named("second")), Rejected::MembersOnly { .. }), "not on his word: his to choose");
    his_turn(&mut w, &home);
    let kept = asked_for(&raised(&w.ok(World::agent(&home), named("second"))));
    assert_eq!((kept.hive.unwrap().model.as_str(), kept.workhorse.unwrap().model.as_str()), ("second", "first"), "the one he left out is filled");
    let asks = w.store.all::<Ask>().unwrap().len();
    let missing = command("project.create", json!({ "name": "Gong", "hive": { "model": "second", "harness": "no such harness" } }));
    w.refused(World::agent(&home), missing);
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing asked");
}

/// A setup proposed while nothing ran, or that left its team to the
/// default, is made with a team that runs once something does.
#[test]
fn a_proposal_with_no_team_is_made_with_one_that_runs() {
    let mut w = World::new();
    w.place("The machine", 9);
    let home = w.thread(None, "Plan");
    let ask = raised(&w.ok(World::agent(&home), command("project.propose", json!({ "name": "Books", "context": "The member keeps the books for a small studio and asked for help." }))));
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "late".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
    says_yes(&mut w, &ask);
    let project = w.store.all::<Project>().unwrap().into_iter().find(|p| p.name == "Books").expect("made");
    assert!(team(&w, &project.id).iter().all(|(model, _)| model.as_deref() == Some("late")), "{:?}", team(&w, &project.id));
}

/// A model comes to run only after a thread was made with none.
fn a_model_comes(w: &mut World, name: &str) {
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: name.into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
}

/// P1-1: a Home thread left with no model, written in again once a model
/// runs that nobody picked nor used, starts its turn on the hub's pick:
/// what the app was told new work runs on.
#[test]
fn a_thread_left_with_no_model_starts_its_next_turn_on_the_hubs_pick() {
    let mut w = World::new();
    w.place("The machine", 9);
    let left = w.thread(None, "Never ran");
    assert_eq!(row(&w, &left).model, None, "the premise");
    a_model_comes(&mut w, "one");
    assert_eq!(default_of(&w), is("one", None), "what the app is told");
    his_turn(&mut w, &left);
    let ran = row(&w, &left);
    assert_eq!((ran.model.as_deref(), ran.harness.as_deref()), (Some("one"), Some(HARNESS)));
}

/// P1-1: so does a discussion with a Hive that has no model, one there
/// already and a new one alike.
#[test]
fn a_hive_with_no_model_runs_on_the_hubs_pick() {
    let mut w = World::new();
    w.place("The machine", 9);
    let project = w.project("Gong");
    let talk = w.discussion(&project, "Plan");
    assert_eq!((row(&w, &talk).model, team(&w, &project)[0].0.clone()), (None, None), "the premise");
    a_model_comes(&mut w, "one");
    his_turn(&mut w, &talk);
    assert_eq!(row(&w, &talk).model.as_deref(), Some("one"));
    let new = w.discussion(&project, "Next");
    assert_eq!((row(&w, &new).model.as_deref(), row(&w, &new).harness.as_deref()), (Some("one"), Some(HARNESS)));
}

fn state(w: &mut World, model: &str, state: ModelState) {
    w.hub(Command::HubModelState(ModelStateSet { model: model.into(), state })).unwrap();
}

/// P2-1: a model last used that is signed out, or off, gives way to one
/// that is up, and stands where none is. A default he set never does, nor
/// one only down or at its limit for now.
#[test]
fn a_signed_out_model_last_used_gives_way_to_one_that_is_up() {
    let mut w = with_models(&["first", "second"]);
    used(&mut w, None, "second", None);
    state(&mut w, "second", ModelState::Limited { until: None });
    assert_eq!(default_of(&w), is("second", None), "its limit passes by itself");
    state(&mut w, "second", ModelState::SignIn);
    assert_eq!(default_of(&w), is("first", None));
    state(&mut w, "first", ModelState::SignIn);
    assert_eq!(default_of(&w), is("second", None), "none is up: the last used");
    state(&mut w, "first", ModelState::Up);
    set_default(&mut w, "second");
    assert_eq!(default_of(&w), is("second", None), "he chose it");
}

/// P2-1: the Assistant's own thread stays on its model all the same.
#[test]
fn the_assistant_waits_for_its_own_model_to_be_signed_in() {
    let mut w = with_models(&["first", "second"]);
    used(&mut w, None, "second", None);
    let mine = assistant_line(&mut w);
    his_turn(&mut w, &mine);
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    state(&mut w, "second", ModelState::SignIn);
    his_turn_wanted(&mut w, &mine);
    assert_eq!(row(&w, &mine).model.as_deref(), Some("second"));
}

fn his_turn_wanted(w: &mut World, thread: &ThreadId) {
    send(w, thread);
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
}

/// P2-3: the model he chose for the Assistant can no longer run: he is to
/// pick again, though another model does run. One his default still gives
/// it is no silence.
#[test]
fn an_assistants_chosen_model_that_no_longer_runs_is_to_be_picked_again() {
    let mut w = with_models(&["first"]);
    w.account("another account");
    w.harness("another harness");
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "another harness".into(), mode: AuthMode::Api, provider: Some("another account".into()) }));
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "chosen".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["another account".into()] }));
    let mine = assistant_line(&mut w);
    w.ok(w.member(), command("workspace.set_assistant_model", json!({ "model": "chosen", "harness": "another harness" })));
    assert_eq!(row(&w, &mine).model.as_deref(), Some("chosen"), "the premise");
    assert!(!w.store.no_model_resolves(&mine).unwrap());
    assert!(w.store.assistant_resolves().unwrap() && w.store.assistant_own_runs().unwrap());
    w.ok(w.member(), command("account.turn_off", json!({ "account": "another account" })));
    assert_eq!(default_of(&w), is("first", None), "the premise: another runs");
    assert!(w.store.no_model_resolves(&mine).unwrap(), "never read as resolved for it");
    assert!(!w.store.assistant_resolves().unwrap() && !w.store.assistant_own_runs().unwrap(), "the app holds a send back");
    // A default he picked stands in for a thread that names no model, never
    // for the one there already, which keeps its copy of the one that went.
    set_default(&mut w, "first");
    assert!(w.store.assistant_resolves().unwrap(), "a new thread has one");
    assert!(!w.store.assistant_own_runs().unwrap(), "the app holds a send to his back");
    assert_eq!(row(&w, &mine).model.as_deref(), Some("chosen"));
    assert!(w.store.no_model_resolves(&mine).unwrap(), "as its next turn would wait");
}

/// With no model chosen for the Assistant, it has one to run on as soon as
/// any runs.
#[test]
fn an_assistant_with_none_chosen_resolves_once_a_model_runs() {
    let mut w = World::new();
    assert!(!w.store.assistant_resolves().unwrap());
    a_model_comes(&mut w, "first");
    assert!(w.store.assistant_resolves().unwrap());
}

/// A new conversation is left with no model too, where the one he chose for
/// the Assistant cannot run: never answered on another he did not choose.
#[test]
fn a_new_conversation_is_never_put_on_a_model_he_did_not_choose_for_the_assistant() {
    let mut w = with_models(&["first"]);
    w.account("another account");
    w.harness("another harness");
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "another harness".into(), mode: AuthMode::Api, provider: Some("another account".into()) }));
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "chosen".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["another account".into()] }));
    w.ok(w.member(), command("workspace.set_assistant_model", json!({ "model": "chosen", "harness": "another harness" })));
    w.ok(w.member(), command("account.turn_off", json!({ "account": "another account" })));
    assert_eq!(default_of(&w), is("first", None), "the premise: another runs");
    let mine = assistant_line(&mut w);
    let own = row(&w, &mine);
    assert_eq!((own.model.as_deref(), own.harness.as_deref(), own.follows_assistant), (None, None, Some(true)));
    assert!(w.store.no_model_resolves(&mine).unwrap(), "he is told to pick one");
    // Dana, whom he approved, writes: her conversation is left with none too.
    let address = json!([{ "channel": "iMessage", "address": "+1 555 0142", "kind": "phone" }]);
    w.ok(w.member(), command("contact.add", json!({ "name": "Dana", "addresses": address })));
    let from = ChannelAddress { kind: "phone".into(), address: "+1 555 0142".into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", from, "Are we on for today?", 1))).unwrap();
    let hers = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation()).expect("her conversation");
    assert_eq!((hers.model.as_deref(), hers.harness.as_deref()), (None, None), "{hers:?}");
}

/// What the app is told new work runs on is what a thread is started on: a
/// harness's own default model the record has no row of runs in it.
#[test]
fn a_harnesss_own_default_with_no_row_is_what_a_thread_starts_on() {
    let mut w = World::new();
    w.place("The machine", 9);
    let settings = [("models.default".to_owned(), "its-own".to_owned())].into_iter().collect();
    w.ok(w.member(), Command::HarnessAdd(HarnessAdd { name: HARNESS.into(), icon: None, version: "1".into(), from: String::new(), settings, available: false }));
    let told = w.store.workspace_default().unwrap().map(|d| (d.model, d.harness));
    assert_eq!(told, Some(("its-own".into(), Some(HARNESS.into()))));
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Anything"))));
    assert_eq!((row(&w, &thread).model, row(&w, &thread).harness), (Some("its-own".into()), Some(HARNESS.into())));
}

/// A model up with no harness added to run it (pill-router connected first)
/// is not what new work runs on: the app is told none, as a thread gets.
#[test]
fn a_model_no_added_harness_runs_is_never_what_new_work_runs_on() {
    let mut w = World::new();
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "routed".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }));
    // Pill turns a model on once an account serves it; pill-router serves its own.
    state(&mut w, "routed", ModelState::Up);
    assert_eq!(w.store.find::<Model>("routed").unwrap().unwrap().state, ModelState::Up, "the premise");
    assert_eq!(default_of(&w), None);
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Anything"))));
    assert_eq!((row(&w, &thread).model, row(&w, &thread).harness), (None, None));
}

/// P2-4: an effort its model stopped offering since the ask never stops
/// the yes; the role is given none.
#[test]
fn a_yes_drops_an_effort_no_longer_offered() {
    let mut w = with_models(&["first"]);
    let home = used(&mut w, None, "first", Some("high"));
    let ask = raised(&w.ok(World::agent(&home), command("project.create", json!({ "name": "Gong" }))));
    assert_eq!(asked_for(&ask).hive.unwrap().effort.as_deref(), Some("high"), "the premise");
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "first".into(), names: None, efforts: Some(vec!["low".into()]), accounts: None }));
    let made = asked_for(&says_yes(&mut w, &ask)).id.expect("made");
    let hive = w.store.find::<Role>(w.project_role(&made, ProjectRole::Hive).as_str()).unwrap().unwrap();
    assert_eq!((hive.model.as_deref(), hive.effort), (Some("first"), None));
}

/// The same for a team proposed with `project.propose`: the yes makes the
/// project, its Hive and workhorse each on the model he agreed, with no
/// effort it lacks and any it still offers.
#[test]
fn a_yes_to_a_proposal_drops_an_effort_no_longer_offered() {
    let mut w = with_models(&["first", "second"]);
    let home = used(&mut w, None, "first", None);
    let team = json!({ "name": "Gong", "context": "He asked for one.", "hive": { "model": { "model": "first", "effort": "high" } }, "workhorse": { "model": { "model": "second", "effort": "high" } } });
    let ask = raised(&w.ok(World::agent(&home), command("project.propose", team)));
    w.ok(w.member(), Command::ModelUpdate(ModelUpdate { model: "first".into(), names: None, efforts: Some(vec!["low".into()]), accounts: None }));
    says_yes(&mut w, &ask);
    let made = w.store.all::<Project>().unwrap().into_iter().find(|p| p.name == "Gong").expect("made").id;
    let role = |kind| w.store.find::<Role>(w.project_role(&made, kind).as_str()).unwrap().unwrap();
    let (hive, workhorse) = (role(ProjectRole::Hive), role(ProjectRole::Workhorse));
    assert_eq!((hive.model.as_deref(), hive.effort), (Some("first"), None));
    assert_eq!((workhorse.model.as_deref(), workhorse.effort.as_deref()), (Some("second"), Some("high")));
}

/// P2-4: a model gone since the ask closes it on the yes: nothing is made,
/// no other model is put in its place, and the thread is told to ask anew.
#[test]
fn a_yes_to_a_team_that_no_longer_runs_closes_the_ask_and_makes_nothing() {
    let mut w = with_models(&["first"]);
    let home = used(&mut w, None, "first", None);
    let ask = raised(&w.ok(World::agent(&home), command("project.create", json!({ "name": "Gong" }))));
    let before = w.store.all::<Project>().unwrap().len();
    w.ok(w.member(), command("account.turn_off", json!({ "account": "the main account" })));
    let closed = says_yes(&mut w, &ask);
    assert_eq!(closed.state, AskState::Withdrawn);
    assert!(closed.withdrawn.unwrap().note.contains("no longer runs"));
    assert_eq!(w.store.all::<Project>().unwrap().len(), before, "nothing made");
    assert!(row(&w, &home).queued.iter().any(|m| m.text.contains("propose it anew with project_create")), "{:?}", row(&w, &home).queued);
}

fn assistant_line(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some("dev.pill.sendblue".into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            ..ChannelAdd::default()
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the assistant thread")
}

/// The Assistant takes up the model last used, then stays on it: another
/// thread on another model never moves the conversation the member is in.
#[test]
fn the_assistant_stays_on_the_model_it_talks_on() {
    let mut w = with_models(&["first", "second", "third"]);
    used(&mut w, None, "second", None);
    let mine = assistant_line(&mut w);
    assert_eq!(row(&w, &mine).model.as_deref(), Some("second"));
    his_turn(&mut w, &mine);
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    used(&mut w, None, "third", None);
    his_turn(&mut w, &mine);
    assert_eq!(row(&w, &mine).model.as_deref(), Some("second"), "never the other thread's");
}

/// Nothing resolves only while nothing could run: not once any model runs,
/// picked or not.
#[test]
fn no_model_resolves_only_while_nothing_could_run() {
    let mut w = World::new();
    w.place("The machine", 9);
    let mine = assistant_line(&mut w);
    assert!(w.store.no_model_resolves(&mine).unwrap());
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "one".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
    assert!(!w.store.no_model_resolves(&mine).unwrap(), "the hub's pick runs");
    set_default(&mut w, "one");
    assert!(!w.store.no_model_resolves(&mine).unwrap());
    // Down for now, it is waited for: nothing is to be picked.
    w.hub(Command::HubModelState(ModelStateSet { model: "one".into(), state: ModelState::Off })).unwrap();
    assert!(!w.store.no_model_resolves(&mine).unwrap());
}
