//! View offers end to end on a real hub (Foundations F4-A): a reviewed
//! stock View earned at one of two moments, shown as one card per member
//! and scope, answered privately and compare-and-set across two devices.
//! `Not now` waits thirty days and then still wants new evidence; `Dismiss`
//! holds a family (or a whole workflow) until a deliberate reset; the same
//! evidence burns nothing; a tie stays quiet; a guide-only record never
//! offers a View; one unsolicited impression per scope a week, shared with
//! every proactive path; a card gone stale is let go when read; a browse of
//! the catalog resets nothing; and nothing here is a thread's, a View's or
//! another member's to reach.
//!
//! Run with `cargo test -p pill-hub --test views view_offers::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::stock_views::{StockViewScope, StockViewSpec};
use pill_hub::view_offers::catalog::{FitScope, FitSignals, WorkflowFit};
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const DAY: i64 = 24 * 60 * 60 * 1000;

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer["result"].clone()
}

fn read_refused(client: &mut Client, name: &str, args: Value) -> String {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], false, "{name} was not refused: {answer}");
    answer.to_string()
}

fn template(id: &'static str, title: &'static str, icon: &'static str, scope: StockViewScope) -> StockViewSpec {
    StockViewSpec {
        template_id: id,
        template_version: "1.0.0",
        kit: 2,
        title,
        icon,
        scope,
        layout: SidebarPageLayout::Wide,
        contracts: &[],
        html: "<main class=\"u-page\"><h2>Sample</h2><div id=\"rows\"></div></main><script>pill.ready();</script>",
        bundle_sha256: "",
        sample_json: r#"{"rows":[{"title":"Sample row"}]}"#,
    }
}

fn fit(id: &str, family: &str, candidate: &str, templates: &[&str], contracts: &[&str], terms: &[&str], scope: FitScope) -> WorkflowFit {
    let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    WorkflowFit {
        id: id.into(),
        scope,
        workflow_family: family.into(),
        candidate_family: candidate.into(),
        templates: strings(templates),
        contracts: strings(contracts),
        signals: FitSignals { intent_terms: strings(terms), markers: vec!["ledger_csv".into()], extensions: vec!["csv".into()] },
        exclude: vec!["payroll".into()],
        volume_threshold: 25,
        local_fallback: true,
        guide_id: format!("guide.{candidate}"),
        guide_sha256: "sha256:0000".into(),
        reason: format!("Keeps your {candidate} in one place"),
        sample_summary: format!("Sample {candidate}"),
    }
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    clock: std::sync::Arc<ManualClock>,
    ana: Client,
    ana_phone: Client,
    bea: Client,
    owner: MemberId,
    household: ProjectId,
    studio: ProjectId,
    worker: Client,
    worker_id: ThreadId,
}

async fn world(name: &str) -> World {
    world_with(name, None).await
}

/// A world whose hub is told which product features to offer
/// (`PILL_HUB_FEATURES`).
async fn world_with(name: &str, features: Option<&str>) -> World {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = features.map(str::to_owned);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let bea_id: MemberId = IdGen::new().id(2);
    {
        let row = Member { id: bea_id.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea_id.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = |id: &MemberId| json!({ "kind": "member", "member": id.to_string(), "key": hub.keys.local_key() });
    let mut ana = Client::connect(&hub.config.socket, member(&owner));
    let ana_phone = Client::connect(&hub.config.socket, member(&owner));
    let bea = Client::connect(&hub.config.socket, member(&bea_id));
    ana.harness("a-harness");
    let household = ProjectId::parse(&ana.created("project.create", json!({ "name": "Household" }))).unwrap();
    let studio = ProjectId::parse(&ana.created("project.create", json!({ "name": "Studio" }))).unwrap();
    let me = Actor::Member { member: owner.clone() };
    let thread: ThreadId = made(&apply(&hub, "worker", me, Command::ThreadCreate(serde_json::from_value(json!({ "project": household, "title": "Keeps the books" })).unwrap())).await);
    let token = hub.tokens.for_thread(&thread, t0).unwrap();
    let mut worker = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (worker.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));

    // The reviewed catalog and the stock registry this hub weighs against.
    let registry: &'static [StockViewSpec] = Box::leak(
        vec![
            template("finance.budget", "Budget", "wallet", StockViewScope::Project),
            template("finance.invoices", "Invoices", "receipt", StockViewScope::Project),
            template("work.tasks", "Tasks", "kanban", StockViewScope::Project),
            template("personal.habits", "Habits", "check-square", StockViewScope::Home),
        ]
        .into_boxed_slice(),
    );
    let offers = hub.way.view_offers();
    offers.register_stock_registry(registry);
    offers
        .register_catalog(vec![
            fit("budget", "finance", "budget", &["finance.budget"], &["finance.transactions@1"], &["budget", "spending", "bills"], FitScope::Project),
            fit("invoices", "finance", "invoices", &["finance.invoices"], &["finance.invoices@1"], &["invoice", "invoices", "bills"], FitScope::Project),
            fit("tasks", "work", "tasks", &["work.tasks"], &["work.items@1"], &["tasks", "todo"], FitScope::Project),
            fit("habits", "personal", "habits", &["personal.habits"], &[], &["habit", "habits"], FitScope::Home),
            // Zero-View admission: a guide alone, for words no View fits.
            fit("tax-guide", "finance", "tax-guide", &[], &[], &["tax", "taxes"], FitScope::Both),
        ])
        .unwrap();
    World { _scratch: scratch, hub, clock, ana, ana_phone, bea, owner, household, studio, worker, worker_id: thread }
}

fn project(scope: &ProjectId) -> Value {
    json!({ "project": scope })
}

fn evaluate(client: &mut Client, scope: Value, moment: &str, trigger: Option<&str>, signals: Value) -> Value {
    let mut args = json!({ "scope": scope, "moment": moment, "signals": signals });
    if let Some(trigger) = trigger {
        args["trigger"] = json!(trigger);
    }
    read(client, "view_offer.evaluate", args)
}

/// The card an evaluation showed: panics with the answer where none was.
fn card(answer: &Value) -> Value {
    assert!(answer["offer"].is_object(), "no card: {answer}");
    answer["offer"].clone()
}

fn quiet(answer: &Value) -> &str {
    assert!(answer["offer"].is_null(), "a card was shown: {answer}");
    answer["suppressed_reason"].as_str().unwrap_or("")
}

fn respond(client: &mut Client, scope: Value, card: &Value, action: &str, expected_rev: u64, whole_workflow: bool) -> Value {
    read(
        client,
        "view_offer.respond",
        json!({ "scope": scope, "workflow_family": card["workflow_family"], "candidate_family": card["candidate_family"], "offer_id": card["offer_id"], "action": action, "expected_rev": expected_rev, "whole_workflow": whole_workflow }),
    )
}

fn current(client: &mut Client, scope: Value) -> Value {
    read(client, "view_offer.current", json!({ "scope": scope }))
}

/// A budget need said with intent and a cadence (4 + 2): earned.
fn budget_said() -> Value {
    json!({ "committed": true, "intent": "We want a monthly budget for household spending", "explicit_cadence": true })
}

async fn views_in(hub: &Hub) -> usize {
    hub.record.read(|store| store.all::<SidebarPage>()).await.unwrap().len()
}

/// Moment 1, the one card, the same evidence burning nothing, a preview
/// that makes no View, a browse that resets nothing, and each member's
/// own state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_committed_framing_earns_one_card_once_and_previewing_it_makes_nothing() {
    let mut w = world("view-offers-moment-one").await;
    let scope = project(&w.household);

    // A draft, an unsent message or a canceled setup: nothing.
    let draft = json!({ "committed": false, "intent": "We want a monthly budget for household spending", "explicit_cadence": true });
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, draft)), "not_committed");
    // A name alone: nothing concrete.
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, json!({ "committed": true, "intent": "Household" }))), "no_fit");

    let shown = card(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, budget_said()));
    assert_eq!((shown["template_id"].as_str(), shown["candidate_family"].as_str(), shown["cas_rev"].as_u64()), (Some("finance.budget"), Some("budget"), Some(1)));
    assert_eq!(shown["title"], "Budget");
    assert!(shown["offer_id"].as_str().is_some_and(|id| id.starts_with("vof_")), "{shown}");
    // A card names its catalog entry and template: never a View row.
    assert!(shown.get("html").is_none() && shown.get("id").is_none() && shown.get("page").is_none(), "{shown}");

    // The same evidence again (a repeated event): a no-op.
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, budget_said())), "same_evidence");
    // Both of the member's devices read the one card.
    assert_eq!(card(&current(&mut w.ana_phone, scope.clone())), shown);
    // Another member reads none of it, and has her own.
    assert!(current(&mut w.bea, scope.clone())["offer"].is_null());
    let hers = card(&evaluate(&mut w.bea, scope.clone(), "creation_or_ideation", None, budget_said()));
    assert_ne!(hers["offer_id"], shown["offer_id"]);
    let answered = respond(&mut w.bea, scope.clone(), &shown, "dismiss", 1, false);
    assert_eq!(answered["ok"], false, "another member's card is no card of hers: {answered}");
    assert_eq!(answered["code"], "not_found");
    assert_eq!(card(&current(&mut w.ana, scope.clone()))["offer_id"], shown["offer_id"]);

    // A preview reads the stock sample: no View made, pinned or bound,
    // and the card's state and revision unchanged.
    let before = views_in(&w.hub).await;
    let previewed = respond(&mut w.ana, scope.clone(), &shown, "preview", 1, false);
    assert_eq!((previewed["ok"].as_bool(), previewed["state"].as_str(), previewed["cas_rev"].as_u64()), (Some(true), Some("active"), Some(1)), "{previewed}");
    let bundle = read(&mut w.ana, "view_offer.preview_bundle", json!({ "template_id": "finance.budget" }));
    assert_eq!((bundle["template_id"].as_str(), bundle["template_version"].as_str(), bundle["layout"].as_str()), (Some("finance.budget"), Some("1.0.0"), Some("wide")));
    assert_eq!(bundle["kit"], 2, "the kit its html is made with");
    assert!(bundle["html"].as_str().unwrap().contains("pill.ready()") && bundle["sample_json"].as_str().unwrap().contains("Sample row"), "{bundle}");
    assert_eq!(views_in(&w.hub).await, before, "a preview makes no View");
    assert!(read_refused(&mut w.ana, "view_offer.preview_bundle", json!({ "template_id": "finance.nothing" })).contains("no stock View"));
    assert_eq!(card(&current(&mut w.ana, scope.clone()))["cas_rev"], 1);

    // Unresolved scopes are quiet; a project not there is refused.
    assert_eq!(quiet(&evaluate(&mut w.ana, json!({}), "creation_or_ideation", None, budget_said())), "unresolved_scope");
    assert_eq!(quiet(&evaluate(&mut w.ana, json!({ "project": w.household, "home": true }), "creation_or_ideation", None, budget_said())), "unresolved_scope");
    assert!(read_refused(&mut w.ana, "view_offer.evaluate", json!({ "scope": { "project": "prj_01JD0000000000000000000099" }, "moment": "creation_or_ideation", "signals": budget_said() })).contains("no such project"));
}

/// Two devices answer at once: one wins, the other reads a conflict, and
/// the dismissal is never lost. A dismissal holds through new evidence, a
/// browse and time, until the member's deliberate reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_devices_never_lose_a_dismissal_and_only_a_deliberate_reset_lifts_it() {
    let mut w = world("view-offers-cas").await;
    let scope = project(&w.household);
    let shown = card(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, budget_said()));

    let won = respond(&mut w.ana, scope.clone(), &shown, "dismiss", 1, false);
    assert_eq!((won["ok"].as_bool(), won["state"].as_str(), won["cas_rev"].as_u64()), (Some(true), Some("dismissed"), Some(2)), "{won}");
    let lost = respond(&mut w.ana_phone, scope.clone(), &shown, "not_now", 1, false);
    assert_eq!((lost["ok"].as_bool(), lost["code"].as_str(), lost["cas_rev"].as_u64()), (Some(false), Some("conflict"), Some(2)), "{lost}");
    assert!(current(&mut w.ana_phone, scope.clone())["offer"].is_null(), "no card on either device");

    // A browse of the catalog resets nothing; new evidence, a template
    // bump or a reconnect, a year on, never brings a dismissed family back.
    read(&mut w.ana, "view_offer.preview_bundle", json!({ "template_id": "finance.budget" }));
    w.clock.advance(365 * DAY);
    let stronger = json!({ "intent": "a budget for spending", "episodes_30d": 6, "actionable_records": 400, "usable_contracts": ["finance.transactions@1"] });
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("integration_usable"), stronger.clone())), "quieted");

    // The member's deliberate reset lifts it.
    let reset = read(&mut w.ana, "view_offer.respond", json!({ "scope": scope, "workflow_family": "finance", "candidate_family": "budget", "action": "reset", "expected_rev": 2 }));
    assert_eq!((reset["ok"].as_bool(), reset["state"].as_str(), reset["cas_rev"].as_u64()), (Some(true), Some("idle"), Some(3)), "{reset}");
    let again = card(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("integration_usable"), stronger));
    assert_eq!(again["cas_rev"], 4);
    // A stale revision answers a conflict, never a lost write.
    let stale = respond(&mut w.ana_phone, scope.clone(), &again, "dismiss", 3, false);
    assert_eq!(stale["code"], "conflict", "{stale}");
}

/// `Not now` quiets a family for thirty days, and after them only fresh,
/// materially different evidence brings it back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn not_now_waits_thirty_days_and_then_still_wants_new_evidence() {
    let mut w = world("view-offers-not-now").await;
    let scope = project(&w.household);
    let said = json!({ "intent": "track our spending budget", "episodes_30d": 2 });
    let shown = card(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("second_episode"), said.clone()));
    let answered = respond(&mut w.ana, scope.clone(), &shown, "not_now", shown["cas_rev"].as_u64().unwrap(), false);
    assert_eq!(answered["state"], "not_now", "{answered}");

    let fresh = json!({ "intent": "track our spending budget", "episodes_30d": 5, "actionable_records": 60 });
    w.clock.advance(10 * DAY);
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("volume_crossed"), fresh.clone())), "quieted", "cooling down");
    w.clock.advance(21 * DAY);
    // Expiry alone never redisplays it: the same evidence stays quiet.
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("second_episode"), said)), "quieted");
    // Retried words with the same classes and buckets are the same evidence.
    let reworded = json!({ "intent": "a spending budget, please", "episodes_30d": 3 });
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("second_episode"), reworded)), "quieted");
    let back = card(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("volume_crossed"), fresh));
    assert_eq!((back["candidate_family"].as_str(), back["cas_rev"].as_u64()), (Some("budget"), Some(3)));
}

/// A whole workflow dismissed quiets every candidate in it until the
/// workflow's own reset; another workflow is untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_whole_workflow_dismissal_quiets_every_candidate_in_it() {
    let mut w = world("view-offers-whole-workflow").await;
    let scope = project(&w.household);
    let shown = card(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, budget_said()));
    let answered = respond(&mut w.ana, scope.clone(), &shown, "dismiss", 1, true);
    assert_eq!(answered["state"], "workflow_dismissed", "{answered}");

    w.clock.advance(8 * DAY);
    let invoices = json!({ "intent": "chase unpaid invoices", "actionable_records": 80 });
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("volume_crossed"), invoices.clone())), "quieted");
    // Another workflow family in the scope is its own.
    let tasks = json!({ "intent": "keep our todo tasks", "episodes_30d": 3 });
    let other = card(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("second_episode"), tasks));
    assert_eq!(other["workflow_family"], "work");
    respond(&mut w.ana, scope.clone(), &other, "not_now", other["cas_rev"].as_u64().unwrap(), false);

    // The candidate reset alone leaves the workflow quiet; the workflow's lifts it.
    let reset = |client: &mut Client, rev: u64, whole: bool| read(client, "view_offer.respond", json!({ "scope": scope, "workflow_family": "finance", "candidate_family": "budget", "action": "reset", "expected_rev": rev, "whole_workflow": whole }));
    assert_eq!(reset(&mut w.ana, 2, false)["ok"], true);
    w.clock.advance(8 * DAY);
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("volume_crossed"), invoices.clone())), "quieted");
    assert_eq!(reset(&mut w.ana, 3, true)["ok"], true);
    let back = card(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("volume_crossed"), invoices));
    assert_eq!(back["candidate_family"], "invoices");
}

/// The score's gates: a tie stays quiet, a connection or a marker or an
/// Outcome alone never qualifies, a guide-only record never offers a View,
/// and every veto beats any score.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ties_lone_signals_guides_and_vetoes_stay_quiet() {
    let mut w = world("view-offers-gates").await;
    let scope = project(&w.household);
    let later = |w: &mut World, trigger: &str, signals: Value| evaluate(&mut w.ana, project(&w.household), "later_pause", Some(trigger), signals);

    // `bills` fits Budget and Invoices alike: a tie says nothing.
    assert_eq!(quiet(&later(&mut w, "second_episode", json!({ "intent": "our bills", "episodes_30d": 3 }))), "ambiguous");
    // A connection, a marker or a new Outcome alone (3 < 6).
    assert_eq!(quiet(&later(&mut w, "integration_usable", json!({ "usable_contracts": ["finance.transactions@1"] }))), "not_earned");
    assert_eq!(quiet(&later(&mut w, "marker_changed", json!({ "markers": ["ledger_csv"] }))), "not_earned");
    assert_eq!(quiet(&later(&mut w, "sub_workflow_changed", json!({ "outcome": "Set a household budget" }))), "not_earned");
    // The Outcome that repeats the intent is one fact, not two.
    assert_eq!(quiet(&later(&mut w, "sub_workflow_changed", json!({ "intent": "Household budget", "outcome": "household  BUDGET", "usable_contracts": ["finance.transactions@1"] }))), "not_earned");
    // Zero-View admission: words only a guide fits never offer a View.
    assert_eq!(quiet(&later(&mut w, "second_episode", json!({ "intent": "file our taxes", "episodes_30d": 4, "actionable_records": 300 }))), "no_fit");
    // Vetoes: an exclusion term, Pill's own answer sufficing, no trigger.
    assert_eq!(quiet(&later(&mut w, "second_episode", json!({ "intent": "a budget for payroll", "episodes_30d": 4 }))), "no_fit");
    assert_eq!(quiet(&later(&mut w, "second_episode", json!({ "intent": "a budget", "episodes_30d": 4, "native_sufficiency": "one_off_lookup" }))), "native_sufficient");
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", None, json!({ "intent": "a budget", "episodes_30d": 4 }))), "no_trigger");
    // A Home record never on a project's sidebar, nor a project's on Home.
    assert_eq!(quiet(&later(&mut w, "second_episode", json!({ "intent": "my daily habits", "episodes_30d": 4 }))), "no_fit");
    let home = card(&evaluate(&mut w.ana, json!({ "home": true }), "later_pause", Some("second_episode"), json!({ "intent": "my daily habits", "episodes_30d": 4 })));
    assert_eq!(home["template_id"], "personal.habits");
    assert_eq!(quiet(&evaluate(&mut w.bea, json!({ "home": true }), "later_pause", Some("second_episode"), json!({ "intent": "a budget", "episodes_30d": 4 }))), "no_fit");
    // Nothing earned or vetoed burned the week's impression: a clear
    // budget need still shows.
    let shown = card(&later(&mut w, "second_episode", json!({ "intent": "a budget", "episodes_30d": 4 })));
    assert_eq!(shown["candidate_family"], "budget");
}

/// One card per scope, one unsolicited impression a week, shared with
/// every proactive path (`integration_suggest`, setup, discussion).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_impression_a_week_per_scope_shared_with_every_proactive_path() {
    let mut w = world("view-offers-lease").await;
    let offers = w.hub.way.view_offers().clone();
    let clock = w.clock.clone();
    let now = || clock.now();
    let scope_key = w.household.to_string();
    // Another path showed a suggestion here first.
    assert!(offers.try_claim_proactive_lease(&w.owner, &scope_key, "integration_suggest", now()).unwrap());
    assert!(!offers.try_claim_proactive_lease(&w.owner, &scope_key, "setup", now()).unwrap());
    assert_eq!(quiet(&evaluate(&mut w.ana, project(&w.household), "creation_or_ideation", None, budget_said())), "impression_window");
    // Another scope's lease is its own.
    let studio = card(&evaluate(&mut w.ana, project(&w.studio), "creation_or_ideation", None, json!({ "committed": true, "intent": "plan our todo tasks", "explicit_cadence": true })));
    assert_eq!(studio["template_id"], "work.tasks");
    // A card shown holds the lease for every other path, and the one card
    // holds the scope for every other family.
    assert!(!offers.proactive_lease_open(&w.owner, &w.studio.to_string(), now()).unwrap());
    w.clock.advance(7 * DAY);
    assert_eq!(quiet(&evaluate(&mut w.ana, project(&w.studio), "later_pause", Some("volume_crossed"), json!({ "intent": "a budget", "actionable_records": 90 }))), "card_active");
    // A week on, the first scope's window is open again.
    let shown = card(&evaluate(&mut w.ana, project(&w.household), "creation_or_ideation", None, budget_said()));
    assert_eq!(shown["candidate_family"], "budget");
    assert!(!offers.try_claim_proactive_lease(&w.owner, &scope_key, "discussion", now()).unwrap());
}

/// A card is checked again when read: work already there, a pending
/// `outcome_propose` or an archived project lets it go, and the same
/// evidence never shows it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_card_is_let_go_when_read() {
    let mut w = world("view-offers-stale").await;
    let tasks = json!({ "committed": true, "intent": "plan our todo tasks", "explicit_cadence": true });
    let shown = card(&evaluate(&mut w.ana, project(&w.household), "creation_or_ideation", None, tasks.clone()));
    assert_eq!(shown["template_id"], "work.tasks");

    // The project's agent publishes a View reading the same contract.
    let html = "<main class=\"u-page\"><h2>Tasks</h2><div id=\"rows\"></div></main><script>pill.ready();</script>";
    let published = w.worker.ask(json!({ "do": "command", "name": "sidebar_page.upsert", "args": { "slug": "tasks", "title": "Tasks", "html": html, "contracts": [{ "slot": "tasks", "contract": "work.items@1", "mode": "read_write" }] } }));
    assert_eq!(published["ok"], true, "{published}");
    assert_eq!(quiet(&current(&mut w.ana, project(&w.household))), "already_there");
    assert!(current(&mut w.ana_phone, project(&w.household))["offer"].is_null(), "let go on every device");
    w.clock.advance(8 * DAY);
    assert_eq!(quiet(&evaluate(&mut w.ana, project(&w.household), "creation_or_ideation", None, tasks)), "no_fit", "the equivalent View is there");

    // An archived project earns nothing, and lets its card go.
    let shown = card(&evaluate(&mut w.ana, project(&w.studio), "creation_or_ideation", None, budget_said_project()));
    assert_eq!(shown["template_id"], "finance.budget");
    w.ana.done("project.archive", json!({ "project": w.studio }));
    assert_eq!(quiet(&current(&mut w.ana, project(&w.studio))), "archived");
    assert_eq!(quiet(&evaluate(&mut w.ana, project(&w.studio), "creation_or_ideation", None, budget_said_project())), "archived");
}

fn budget_said_project() -> Value {
    json!({ "committed": true, "intent": "a budget for the studio", "explicit_cadence": true, "actionable_records": 30 })
}

/// Only the member's app reaches `view_offer.*`: never a thread (an
/// agent, a contact's or the assistant's conversation), never a tool,
/// never a View's bridge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_members_app_reaches_view_offers() {
    let mut w = world("view-offers-boundary").await;
    for name in pill_proto::reads::VIEW_OFFER_READS {
        // A thread (an agent's, a contact's or the assistant's conversation) is refused.
        read_refused(&mut w.worker, name, json!({ "scope": { "project": w.household }, "moment": "creation_or_ideation", "template_id": "finance.budget" }));
        assert!(pill_proto::reads::APP_ONLY_READS.contains(name), "{name}");
        assert!(!pill_proto::read_names().contains(name), "{name} is in the list of reads");
        assert!(!pill_hub::tools::WORKER_TOOLS.contains(name) && !pill_hub::tools::WORKER_TOOLS.contains(&pill_hub::tools::tool_name(name).as_str()), "{name} is a tool");
        assert!(pill_hub::sidebar_page_bridge::resolve(name).is_none() && pill_hub::sidebar_page_bridge::read_scope(name).is_none(), "{name} reaches a View's bridge");
    }
    // The private store is beside the record, never inside it.
    let card = card(&evaluate(&mut w.ana, project(&w.household), "creation_or_ideation", None, budget_said()));
    assert!(w.hub.config.data.join(pill_hub::view_offers::store::FILE).exists(), "kept in the hub's private view_offers.db");
    let record = std::fs::read(w.hub.config.record_path()).unwrap();
    let id = card["offer_id"].as_str().unwrap();
    assert!(!record.windows(id.len()).any(|window| window == id.as_bytes()), "an offer never reaches the record");
}

/// Review 1 P2-4: dismissing one of two tied families never makes the
/// other look clear. The tie stays quiet, a week and more on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dismissing_one_tied_family_never_promotes_its_sibling() {
    let mut w = world("view-offers-tied-sibling").await;
    let scope = project(&w.household);
    let tie = json!({ "intent": "our bills", "episodes_30d": 3 });
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("second_episode"), tie.clone())), "ambiguous");
    // The member is shown Budget on its own evidence, and dismisses it.
    let shown = card(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, budget_said()));
    assert_eq!(shown["candidate_family"], "budget");
    assert_eq!(respond(&mut w.ana, scope.clone(), &shown, "dismiss", 1, false)["state"], "dismissed");
    w.clock.advance(8 * DAY);
    // Budget and Invoices still tie: Invoices never earns the card.
    assert_eq!(quiet(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("second_episode"), tie)), "ambiguous");
    // Invoices clear on its own evidence still speaks.
    let invoices = card(&evaluate(&mut w.ana, scope.clone(), "later_pause", Some("volume_crossed"), json!({ "intent": "chase unpaid invoices", "actionable_records": 80 })));
    assert_eq!(invoices["candidate_family"], "invoices");
}

const MATRIX: &str = "video_production.delivery_matrix";

/// The Delivery Matrix as an earlier release shipped it: this release's
/// template at an older version, with a bundle of its own.
fn older_matrix() -> &'static [StockViewSpec] {
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let html = "<main class=\"u-page\"><h2>Delivery Matrix</h2></main><script>pill.ready();</script>";
    Box::leak(vec![StockViewSpec { template_version: "0.9.0", kit: 2, html, bundle_sha256: "", ..*now }].into_boxed_slice())
}

/// A copy of the older Delivery Matrix on a project's sidebar, as the hub
/// that shipped it made it.
async fn install_older(w: &World, project: &ProjectId, slug: &str) -> SidebarPageId {
    let older = older_matrix();
    let pages = pill_hub::sidebar_pages::SidebarPages::new(w.hub.config.data.join("sidebar_pages")).with_stock_views(older);
    let made = pill_hub::stock_views::publish(&w.hub.record, &pages, w.hub.way.view_contracts(), None, older[0].upsert(Some(project.clone()), slug).unwrap()).await.unwrap();
    match made.output {
        Output::SidebarPage { id, .. } => id,
        other => panic!("{other:?}"),
    }
}

async fn page_row(hub: &Hub, page: &SidebarPageId) -> SidebarPage {
    let id = page.clone();
    hub.record.read(move |store| store.find::<SidebarPage>(id.as_str())).await.unwrap().unwrap()
}

/// A stock View installed from an older release is told of the version this
/// one ships, and brought to it when the member says so, as a version of its
/// own: once, on the version the member saw, and never over an edit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unedited_built_in_view_is_updated_and_an_edited_one_is_left_alone() {
    let mut w = world("view-offers-updates").await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([]), "nothing installed");

    let kept = install_older(&w, &w.household, "delivery").await;
    let edited = install_older(&w, &w.studio, "delivery").await;
    let mine = "<main class=\"u-page\"><h2>Ours</h2></main><script>pill.ready();</script>";
    w.ana.done("sidebar_page.upsert", json!({ "page": edited, "html": mine, "contracts": [] }));
    let fork = page_row(&w.hub, &edited).await;
    assert_eq!(fork.origin.as_ref().map(|o| o.state), Some(SidebarPageOriginState::Forked));

    // Only the unedited copy is said, to every member alike.
    let before = page_row(&w.hub, &kept).await;
    let said = json!([{ "page": kept, "version": before.version, "from": "0.9.0", "to": now.template_version, "kit": now.kit }]);
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], said);
    assert_eq!(read(&mut w.bea, "view_offer.updates", json!({}))["updates"], said);

    // Not on a version it has moved on from, not a fork, not one not there.
    let update = |client: &mut Client, page: &SidebarPageId, version: u32| read(client, "view_offer.update", json!({ "page": page, "expected_version": version }));
    assert_eq!(update(&mut w.ana, &kept, before.version + 1)["code"], "conflict");
    assert_eq!(update(&mut w.ana, &edited, fork.version)["code"], "invalid");
    assert_eq!(update(&mut w.ana, &IdGen::new().id(7), 1)["code"], "not_found");
    assert_eq!(page_row(&w.hub, &kept).await, before);
    assert_eq!(page_row(&w.hub, &edited).await, fork);

    // The record holds the same comparison, for an edit made in between.
    let raced = SidebarPageUpsert { expected_version: Some(before.version + 1), ..now.upgrade(kept.clone()) };
    assert!(matches!(w.hub.way.publish_stock_view(raced).await, Err(Rejected::Conflict { .. })));
    assert_eq!(page_row(&w.hub, &kept).await, before);

    // Taken: this release's bundle, still built in, the older one in history.
    assert_eq!(update(&mut w.ana, &kept, before.version), json!({ "ok": true, "to": now.template_version }));
    let after = page_row(&w.hub, &kept).await;
    assert_eq!(after.origin, Some(now.origin()));
    assert_eq!((after.version, after.slug.as_str(), &after.project, &after.rank, after.status), (before.version + 1, "delivery", &before.project, &before.rank, before.status));
    assert_eq!(after.versions.last().and_then(|v| v.note.as_deref()), Some(format!("Updated to {}", now.template_version).as_str()));
    assert_eq!(read(&mut w.ana, "sidebar_page.read", json!({ "page": kept, "html": true }))["html"], now.html);
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([]));

    // The second of two devices is told it moved on; nothing is published twice.
    assert_eq!(update(&mut w.ana_phone, &kept, before.version)["code"], "conflict");
    assert_eq!(update(&mut w.ana_phone, &kept, after.version)["code"], "invalid");
    assert_eq!(page_row(&w.hub, &kept).await, after);

    // Brought back to the older version, it is held there, with no edits to
    // lose: told of the newer one again, and it moves only when asked.
    w.ana.done("sidebar_page.revert", json!({ "page": kept, "version": before.version }));
    let held = page_row(&w.hub, &kept).await;
    assert!(held.is_older_stock());
    let said = json!([{ "page": kept, "version": held.version, "from": "0.9.0", "to": now.template_version, "kit": now.kit }]);
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], said);
    assert_eq!(page_row(&w.hub, &kept).await, held);
}

/// A version made with kit 3 is offered as an update only by a hub that
/// offers kit 3; on any other the View stays on the one it has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kit_3_version_is_offered_only_by_a_hub_that_offers_kit_3() {
    for (name, features, offered) in [("view-offers-kit-2", "-views_kit_3", false), ("view-offers-kit-3", "views_kit_3", true)] {
        let mut w = world_with(name, Some(features)).await;
        let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
        let html: &'static str = Box::leak(now.html.replacen("class=\"u-page", "class=\"u-wb u-page", 1).into_boxed_str());
        assert_ne!(html, now.html);
        let three: &'static [StockViewSpec] = Box::leak(vec![StockViewSpec { template_version: "99.0.0", kit: 3, html, bundle_sha256: "", ..*now }].into_boxed_slice());
        assert_eq!(pill_hub::stock_views::validate_stock_views(three), Ok(()));
        w.hub.way.view_offers().register_stock_registry(three);
        let kept = install_older(&w, &w.household, "delivery").await;
        let before = page_row(&w.hub, &kept).await;
        assert_eq!(before.kit_version, 2);

        let updates = read(&mut w.ana, "view_offer.updates", json!({}))["updates"].clone();
        if offered {
            assert_eq!(updates, json!([{ "page": kept, "version": before.version, "from": "0.9.0", "to": "99.0.0", "kit": 3 }]));
        } else {
            assert_eq!(updates, json!([]));
            // Asked for all the same, it is refused and nothing moves.
            assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": kept, "expected_version": before.version }))["code"], "invalid");
            assert_eq!(page_row(&w.hub, &kept).await, before);
        }
    }
}

/// A template made with kit 3 earns a card only on a hub that offers kit 3,
/// and one shown before is let go when read on a hub that does not. Its
/// preview says which kit its bundle is made with on either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kit_3_template_earns_a_card_only_on_a_hub_that_offers_kit_3() {
    for (name, features, offered) in [("view-offers-card-kit-2", "-views_kit_3", false), ("view-offers-card-kit-3", "views_kit_3", true)] {
        let mut w = world_with(name, Some(features)).await;
        let scope = project(&w.household);
        // A kit 2 template earns its card on either hub.
        let shown = card(&evaluate(&mut w.ana, scope.clone(), "creation_or_ideation", None, budget_said()));

        // The same template, now shipped in kit 3.
        let budget = template("finance.budget", "Budget", "wallet", StockViewScope::Project);
        let three: &'static [StockViewSpec] = Box::leak(vec![StockViewSpec { template_version: "2.0.0", kit: 3, ..budget }].into_boxed_slice());
        w.hub.way.view_offers().register_stock_registry(three);
        let now = current(&mut w.ana, scope.clone());
        let hers = evaluate(&mut w.bea, scope.clone(), "creation_or_ideation", None, budget_said());
        if offered {
            assert_eq!(card(&now), shown);
            assert_eq!(card(&hers)["template_version"], "2.0.0");
        } else {
            assert_eq!(quiet(&now), "template_gone");
            assert_eq!(quiet(&hers), "no_fit");
        }

        let bundle = read(&mut w.ana, "view_offer.preview_bundle", json!({ "template_id": "finance.budget" }));
        assert_eq!((bundle["template_version"].as_str(), bundle["kit"].as_u64()), (Some("2.0.0"), Some(3)));
    }
}

/// What the member made of a built-in View (its title, icon, layout and
/// status) is not an edit of it: still offered the update, and all of it
/// kept through one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_renamed_built_in_view_keeps_its_own_words_through_an_update() {
    let mut w = world("view-offers-renamed").await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let kept = install_older(&w, &w.household, "delivery").await;
    w.ana.done("sidebar_page.update_meta", json!({ "page": kept, "title": "Night Ferry deliveries", "icon": "kanban", "layout": "reading" }));
    w.ana.done("sidebar_page.archive", json!({ "page": kept }));
    let before = page_row(&w.hub, &kept).await;
    assert_eq!((before.title.as_str(), before.icon.as_str(), before.layout, before.status), ("Night Ferry deliveries", "kanban", SidebarPageLayout::Reading, SidebarPageStatus::Archived));
    assert_ne!((now.title, now.icon, now.layout), (before.title.as_str(), before.icon.as_str(), before.layout), "none of them the template's own");
    assert_eq!(before.origin.as_ref().map(|o| o.state), Some(SidebarPageOriginState::BuiltIn));

    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"][0]["page"], json!(kept), "hidden, and still offered");
    assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": kept, "expected_version": before.version }))["ok"], true);
    let after = page_row(&w.hub, &kept).await;
    assert_eq!((after.version, &after.origin), (before.version + 1, &Some(now.origin())));
    assert_eq!((&after.title, &after.icon, after.layout, after.status), (&before.title, &before.icon, before.layout, before.status));
    assert_eq!((&after.slug, &after.project, &after.rank), (&before.slug, &before.project, &before.rank));
}

/// An archived project's Views are left as they are: not offered an update,
/// and not given one asked for by a device that read it before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_archived_projects_views_are_offered_no_update() {
    let mut w = world("view-offers-archived").await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let away = install_older(&w, &w.household, "delivery").await;
    let live = install_older(&w, &w.studio, "delivery").await;
    let offered = |client: &mut Client| -> Vec<String> {
        let mut pages: Vec<String> = read(client, "view_offer.updates", json!({}))["updates"].as_array().unwrap().iter().map(|u| u["page"].as_str().unwrap().to_owned()).collect();
        pages.sort();
        pages
    };
    let mut both = vec![away.to_string(), live.to_string()];
    both.sort();
    assert_eq!(offered(&mut w.ana), both);

    w.ana.done("project.archive", json!({ "project": w.household }));
    let before = page_row(&w.hub, &away).await;
    assert_eq!(offered(&mut w.ana), [live.to_string()]);
    assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": away, "expected_version": before.version }))["code"], "not_found");
    assert_eq!(page_row(&w.hub, &away).await, before, "nothing published into it");
}

/// An update whose caller goes mid-publish (its line dropped, and the read's
/// task with it) is finished all the same: the version the record took has
/// its bundle on disk, and the View's leases are let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_update_cut_off_mid_publish_still_writes_its_bundle_and_lets_leases_go() {
    let mut w = world("view-offers-cut-off").await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let kept = install_older(&w, &w.household, "delivery").await;
    let before = page_row(&w.hub, &kept).await;
    assert!(read(&mut w.ana, "view_contract.open", json!({ "page": kept, "version": before.version }))["lease"].is_string());
    assert_eq!(w.hub.way.view_contracts().lease_count(), 1);
    // The disk alone, with no release's embedded Views to stand in for it.
    let disk = pill_hub::sidebar_pages::SidebarPages::new(w.hub.config.data.join("sidebar_pages")).with_stock_views(&[]);
    let bundle = pill_hub::stock_views::bundle_sha256(now);
    assert_eq!(disk.bundle(&bundle), None);

    // Another writer holds the record's file, so the publish waits in the
    // record as its caller goes (well inside the 5 s the record waits).
    let hold = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    hold.busy_timeout(Duration::from_secs(10)).unwrap();
    hold.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (record, way, member) = (w.hub.record.clone(), w.hub.way.clone(), w.owner.clone());
    let args = json!({ "page": kept, "expected_version": before.version });
    let asked = tokio::spawn(async move {
        let with = pill_hub::registry::ReadWith { now: 1_900_000_000_000, transcripts: None, past: None, places: None, way: Some(&way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        pill_hub::view_offers::read(&record, &with, &Actor::Member { member }, "view_offer.update", args).await
    });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!asked.is_finished(), "the publish waits for the record's file");
    asked.abort();
    assert!(asked.await.unwrap_err().is_cancelled());
    assert_eq!(page_row(&w.hub, &kept).await, before, "nothing published before its caller went");
    hold.execute_batch("ROLLBACK").unwrap();
    drop(hold);

    let until = std::time::Instant::now() + Duration::from_secs(10);
    while page_row(&w.hub, &kept).await.version == before.version {
        assert!(std::time::Instant::now() < until, "the record never took the update");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(page_row(&w.hub, &kept).await.bundle_sha256, bundle);
    while disk.bundle(&bundle).is_none() || w.hub.way.view_contracts().lease_count() != 0 {
        assert!(std::time::Instant::now() < until, "on disk: {}, leases held: {}", disk.bundle(&bundle).is_some(), w.hub.way.view_contracts().lease_count());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(disk.bundle(&bundle).as_deref(), Some(now.html));
}

/// The parts a hub offers here: updates, those of edited Views, and settings.
const EDITS: &str = "stock_view_updates,stock_view_edits,view_customize";
/// A setting, in the block a page declares it in.
const TAB: &str = "<script type=\"application/json\" id=\"pill-customize\">{\"v\":1,\"controls\":[{\"id\":\"tab\",\"at\":\"show\",\"type\":\"choice\",\"label\":\"Opens on\",\"options\":[[\"all\",\"All\"],[\"late\",\"Late\"]],\"default\":\"all\"}]}</script>\n";

/// One line of the Delivery Matrix's styles: an earlier release's, and this
/// one's.
const FIGS: (&str, &str) = (".sk-figs { display: flex; gap: 6px 24px; margin: 0; padding: 8px 16px 10px; }", ".sk-figs { display: flex; flex-wrap: wrap; gap: 6px 24px; margin: 0; padding: 8px 16px 10px; }");

/// The Delivery Matrix of an earlier release, this release's but for one line
/// of its styles, and a setting it had in place of this one's: what the update
/// changes.
fn near_matrix() -> &'static [StockViewSpec] {
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    // A page declares its settings once: its own block makes way for `TAB`.
    let (block, rest) = now.html.split_once("</script>\n").unwrap();
    assert!(block.starts_with(pill_hub::sidebar_page_customize::BLOCK_OPEN) && !rest.contains(pill_hub::sidebar_page_customize::BLOCK_OPEN));
    let html = format!("{TAB}{}", swap(rest, FIGS.1, FIGS.0));
    Box::leak(vec![StockViewSpec { template_version: "0.9.0", html: Box::leak(html.into_boxed_str()), bundle_sha256: "", ..*now }].into_boxed_slice())
}

/// The Delivery Matrix as a page of a few lines, made with `kit`.
fn small_matrix(template_version: &'static str, kit: u32) -> &'static [StockViewSpec] {
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let class = if kit >= 3 { "u-wb u-page" } else { "u-page" };
    let html = format!("<main class=\"{class}\">\n<h2>Delivery Matrix</h2>\n<p>Every cut, by where it goes.</p>\n<p>Checked by hand.</p>\n</main>\n<script>pill.ready();</script>\n");
    Box::leak(vec![StockViewSpec { template_version, kit, html: Box::leak(html.into_boxed_str()), bundle_sha256: "", ..*now }].into_boxed_slice())
}

/// A page with one line of it otherwise.
fn swap(html: &str, was: &str, now: &str) -> String {
    assert_eq!(html.matches(was).count(), 1, "{was}");
    html.replace(was, now)
}

const CSV: (&str, &str) = ("id=\"dm-csv\" aria-label=\"Export CSV\">", "id=\"dm-csv\" aria-label=\"Save CSV\">");

/// A copy of `specs`' first View on a project's sidebar, as the hub that
/// shipped it made it: one that offers kit 3.
async fn install(w: &World, specs: &'static [StockViewSpec], project: &ProjectId, slug: &str) -> SidebarPageId {
    let offers = [format!("{}{}", pill_proto::features::FEATURE_PREFIX, pill_hub::sidebar_pages::VIEWS_KIT_3_FEATURE)];
    let pages = pill_hub::sidebar_pages::SidebarPages::new(w.hub.config.data.join("sidebar_pages")).with_kit(&offers).with_stock_views(specs);
    let made = pill_hub::stock_views::publish(&w.hub.record, &pages, w.hub.way.view_contracts(), None, specs[0].upsert(Some(project.clone()), slug).unwrap()).await.unwrap();
    let Output::SidebarPage { id, .. } = made.output else { panic!("{:?}", made.output) };
    id
}

/// An edited built-in View is told of the newer version, looked at first, and
/// brought to it with its edits; nothing is taken unasked, and nothing over a
/// change made meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edited_built_in_view_takes_an_update_with_its_edits() {
    let mut w = world_with("view-offers-edits", Some(EDITS)).await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let older = near_matrix();
    let page = install(&w, older, &w.household, "delivery").await;
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "html": swap(older[0].html, CSV.0, CSV.1) }));
    let before = page_row(&w.hub, &page).await;
    let update = json!({ "page": page, "version": 2, "from": "0.9.0", "to": now.template_version, "kit": now.kit, "edited": true });
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([update]));

    // Asked for as an unedited one is: never, its edits would be lost.
    let at = |version: u32| json!({ "page": page, "expected_version": version });
    let keeping = |version: u32| json!({ "page": page, "expected_version": version, "keep_edits": true });
    assert_eq!(read(&mut w.ana, "view_offer.update", at(2))["code"], "invalid");
    // Looked at: what was changed, and that it goes onto the new version.
    let check = read(&mut w.ana, "view_offer.update_check", at(2));
    assert_eq!((&check["ok"], &check["check"]["merge"], &check["check"]["yours"], &check["check"]["to"]), (&json!(true), &json!("clean"), &json!(1), &json!(now.template_version)));
    assert!(check["check"]["edits"][0]["now"].as_str().unwrap().contains("Save CSV") && check["check"].get("clashes").is_none(), "{check}");
    // At a version it is not at, or not there.
    for name in ["view_offer.update_check", "view_offer.update", "view_offer.reset"] {
        assert_eq!(read(&mut w.ana, name, at(1))["code"], "conflict", "{name}");
        assert_eq!(read(&mut w.ana, name, json!({ "page": IdGen::new().id::<SidebarPageId>(7), "expected_version": 1 }))["code"], "not_found", "{name}");
    }
    assert_eq!(page_row(&w.hub, &page).await, before, "nothing published");

    // Nothing here can run a page: published all the same, and said so.
    assert_eq!(read(&mut w.ana, "view_offer.update", keeping(2)), json!({ "ok": true, "to": now.template_version, "checked": "static" }));
    let after = page_row(&w.hub, &page).await;
    assert_eq!((after.version, after.origin.clone()), (3, Some(now.carried_origin())));
    assert_eq!(after.versions.last().unwrap().note, Some(format!("Updated to {}, edits kept", now.template_version)));
    assert_eq!(read(&mut w.ana, "sidebar_page.read", json!({ "page": page, "html": true }))["html"], swap(now.html, CSV.0, CSV.1));
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([]));
    assert_eq!(read(&mut w.ana_phone, "view_offer.update", keeping(2))["code"], "conflict", "the second device");
    // Undone, it is an edit of 0.9.0 again, and told of the update again.
    w.ana.done("sidebar_page.revert", json!({ "page": page, "version": 2 }));
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"][0]["edited"], true);

    // Its edits in the new version already: taken as it ships, built in.
    let same = install(&w, older, &w.studio, "same").await;
    w.ana.done("sidebar_page.upsert", json!({ "page": same, "html": now.html }));
    assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": same, "expected_version": 2, "keep_edits": true })), json!({ "ok": true, "to": now.template_version }), "as it ships, there is no new page to check");
    assert_eq!(page_row(&w.hub, &same).await.origin, Some(now.origin()));
}

/// Where both changed one part nothing is published, and an agent is given
/// that part and the member's own changes, never the pages. Carried by hand,
/// its publish says to which version, and it is offered no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edits_that_clash_are_an_agents_to_carry() {
    let mut w = world_with("view-offers-clash", Some(EDITS)).await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let older = near_matrix();
    let page = install(&w, older, &w.household, "delivery").await;
    let mine = swap(older[0].html, FIGS.0, &FIGS.0.replace("gap: 6px 24px;", "gap: 0;"));
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "html": mine }));
    let before = page_row(&w.hub, &page).await;
    let answer = read(&mut w.ana, "view_offer.update", json!({ "page": page, "expected_version": 2, "keep_edits": true }));
    assert_eq!((&answer["ok"], &answer["code"], &answer["check"]["merge"]), (&json!(false), &json!("needs_agent"), &json!("conflict")), "{answer}");
    let clash = &answer["check"]["clashes"][0];
    assert!(clash["yours"].as_str().unwrap().contains("gap: 0;") && clash["theirs"].as_str().unwrap().contains("flex-wrap") && clash["base"].as_str().unwrap().contains("display: flex; gap: 6px"), "{clash}");
    assert!(answer.to_string().len() < 4_000, "never the pages");
    assert_eq!(page_row(&w.hub, &page).await, before);

    let resolved = swap(now.html, FIGS.1, &FIGS.1.replace("gap: 6px 24px;", "gap: 0;"));
    let send = |version: &str| json!({ "do": "command", "id": format!("takes-{version}"), "name": "sidebar_page.upsert", "args": { "page": page, "html": resolved, "takes_update": version } });
    let refused = w.worker.ask(send("9.9.9"));
    assert!(refused["ok"] == false && refused.to_string().contains(now.template_version), "{refused}");
    let taken = w.worker.ask(send(now.template_version));
    assert_eq!(taken["ok"], true, "{taken}");
    assert_eq!(page_row(&w.hub, &page).await.origin, Some(now.carried_origin()));
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([]));
}

/// An agent carries a View's edits to a newer built-in version by saying them
/// alone (`onto`): made on that version's own page, published as made of it,
/// with the slots the member and that version each changed. With nothing left
/// of the member's own in it, it is built in again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edits_are_patched_onto_a_newer_built_in_version() {
    let mut w = world_with("view-offers-onto", Some(EDITS)).await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let older = near_matrix();
    let page = install(&w, older, &w.household, "delivery").await;
    let thread = w.worker_id.clone();
    let patch = |version: u32, onto: &str, find: &str, replace: &str| json!({ "page": page, "expected_version": version, "onto": onto, "edits": [{ "find": find, "replace": replace }] });
    // The member's own: a button, and one more slot.
    let more = ViewContractSlot { slot: "more".into(), ..now.contracts()[0].clone() };
    let slots = [now.contracts(), vec![more]].concat();
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "html": swap(older[0].html, CSV.0, CSV.1), "contracts": slots }));

    for (call, args, why) in [
        ("other", patch(2, "9.9.9", CSV.0, CSV.1), format!("`onto` is `{}`", now.template_version)),
        ("stale", patch(1, now.template_version, CSV.0, CSV.1), "the page is at version 2 now".to_owned()),
        ("theirs", patch(2, now.template_version, FIGS.0, ""), "matched 0 times".to_owned()),
    ] {
        let (_, refused) = Box::pin(w.hub.tools.call_as_thread(&thread, call, "sidebar_page_patch", args)).await;
        assert!(refused.as_deref().is_some_and(|refused| refused.contains(&why)), "{call}: {refused:?}");
    }
    assert_eq!(page_row(&w.hub, &page).await.version, 2);

    let (said, refused) = Box::pin(w.hub.tools.call_as_thread(&thread, "onto", "sidebar_page_patch", patch(2, now.template_version, CSV.0, CSV.1))).await;
    assert_eq!(refused, None);
    assert_eq!(serde_json::from_str::<Value>(&said).unwrap()["output"]["version"], 3, "{said}");
    let row = page_row(&w.hub, &page).await;
    assert_eq!((row.origin.clone(), row.contracts.clone()), (Some(now.carried_origin()), slots));
    assert_eq!(read(&mut w.ana, "sidebar_page.read", json!({ "page": page, "html": true }))["html"], swap(now.html, CSV.0, CSV.1), "the shipped page, and the edit");
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([]));

    // Nothing of its own left: as it ships, built in again.
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "contracts": now.contracts() }));
    let (said, refused) = Box::pin(w.hub.tools.call_as_thread(&thread, "as-shipped", "sidebar_page_patch", patch(4, now.template_version, CSV.0, CSV.0))).await;
    assert_eq!(refused, None, "{said}");
    assert_eq!(page_row(&w.hub, &page).await.origin, Some(now.origin()));

    // A View of the member's own is made of no built-in one.
    let own = w.worker.done("sidebar_page.upsert", json!({ "slug": "own", "title": "Own", "html": "<main class=\"u-page\"><h2>Own</h2></main><script>pill.ready();</script>" }));
    let own = own.to_string().split("spg_").nth(1).map(|rest| format!("spg_{}", &rest[..26])).unwrap();
    let (_, refused) = Box::pin(w.hub.tools.call_as_thread(&thread, "own", "sidebar_page_patch", json!({ "page": own, "expected_version": 1, "onto": "2.0.0", "edits": [{ "find": "Own</h2>", "replace": "" }] }))).await;
    assert!(refused.as_deref().is_some_and(|refused| refused.contains("made from a built-in one")), "{refused:?}");
}

/// Reset to built-in: the newest version as shipped, the edits and the
/// settings gone with the version before, and Undo brings back both. One
/// brought back to an earlier stock version has nothing to lose, and takes
/// the update in one press.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_built_in_view_is_reset_and_the_reset_undone() {
    let mut w = world_with("view-offers-reset", Some(EDITS)).await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let older = near_matrix();
    let page = install(&w, older, &w.household, "delivery").await;
    let mine = swap(older[0].html, CSV.0, CSV.1);
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "html": mine }));
    w.ana.done("sidebar_page.customize", json!({ "page": page, "set": { "tab": "late" } }));
    let at = |version: u32| json!({ "page": page, "expected_version": version });
    assert_eq!(read(&mut w.ana, "view_offer.reset", at(2)), json!({ "ok": true, "to": now.template_version }));
    let row = page_row(&w.hub, &page).await;
    assert_eq!((row.version, row.origin.clone(), row.custom.clone()), (3, Some(now.origin()), None));
    assert_eq!(row.versions.last().unwrap().note, Some(format!("Reset to built-in {}", now.template_version)));
    assert_eq!(read(&mut w.ana, "view_offer.reset", at(3))["code"], "invalid", "as it shipped already");

    w.ana.done("sidebar_page.revert", json!({ "page": page, "version": 2 }));
    let back = read(&mut w.ana, "sidebar_page.read", json!({ "page": page, "html": true }));
    assert_eq!((&back["html"], &back["customize"]["values"], &back["origin"]["template_version"], &back["origin"]["state"]), (&json!(mine), &json!({ "tab": "late" }), &json!("0.9.0"), &json!("forked")));

    // Back to 0.9.0 as it shipped: held there, and one press from the newest.
    w.ana.done("sidebar_page.revert", json!({ "page": page, "version": 1 }));
    let update = read(&mut w.ana, "view_offer.updates", json!({}))["updates"][0].clone();
    assert_eq!((&update["from"], update.get("edited")), (&json!("0.9.0"), None), "{update}");
    assert_eq!(read(&mut w.ana, "view_offer.update", at(5))["ok"], true);
    let row = page_row(&w.hub, &page).await;
    assert_eq!((row.origin.clone(), row.custom.map(|custom| json!(custom.values))), (Some(now.origin()), Some(json!({ "tab": "late" }))), "an update keeps the settings");
    // Only its settings are its own now: reset all the same.
    assert_eq!(read(&mut w.ana, "view_offer.reset", at(6))["ok"], true);
    assert_eq!(page_row(&w.hub, &page).await.version, 7);

    // An archived project's is left as it is.
    w.ana.done("project.archive", json!({ "project": w.household }));
    for name in ["view_offer.update_check", "view_offer.update", "view_offer.reset"] {
        assert_eq!(read(&mut w.ana, name, at(7))["code"], "not_found", "{name}");
    }
}

/// A hub that offers unedited Views their updates alone says nothing of an
/// edited one, and refuses all the rest by name. One that offers no kit 3
/// gives an edited View no version made with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edited_views_are_updated_and_reset_only_where_the_hub_offers_it() {
    let mut w = world_with("view-offers-no-edits", Some("stock_view_updates,view_customize")).await;
    w.hub.way.view_offers().register_stock_registry(pill_hub::stock_views::STOCK_VIEWS);
    let now = pill_hub::stock_views::find(pill_hub::stock_views::STOCK_VIEWS, MATRIX).unwrap();
    let older = near_matrix();
    let page = install(&w, older, &w.household, "delivery").await;
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "html": swap(older[0].html, CSV.0, CSV.1) }));
    let before = page_row(&w.hub, &page).await;
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([]));
    assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": page, "expected_version": 2 }))["code"], "invalid");
    for (name, keep) in [("view_offer.update_check", None), ("view_offer.reset", None), ("view_offer.update", Some(true))] {
        let mut args = json!({ "page": page, "expected_version": 2 });
        keep.into_iter().for_each(|keep| args["keep_edits"] = json!(keep));
        assert!(read_refused(&mut w.ana, name, args).contains("does not offer"), "{name}");
    }
    let taken = w.ana.ask(json!({ "do": "command", "id": "takes", "name": "sidebar_page.upsert", "args": { "page": page, "html": now.html, "takes_update": now.template_version } }));
    assert!(taken["ok"] == false && taken.to_string().contains("does not offer"), "{taken}");
    assert_eq!(page_row(&w.hub, &page).await, before);
    // One whose update was undone has no edits to lose: told of it again, as
    // before it was taken, and it takes it again.
    let undone = install(&w, older, &w.studio, "undone").await;
    assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": undone, "expected_version": 1 }))["ok"], true);
    w.ana.done("sidebar_page.revert", json!({ "page": undone, "version": 1 }));
    assert!(page_row(&w.hub, &undone).await.is_older_stock());
    assert_eq!(read(&mut w.ana, "view_offer.updates", json!({}))["updates"], json!([{ "page": undone, "version": 3, "from": "0.9.0", "to": now.template_version, "kit": now.kit }]));
    assert_eq!(read(&mut w.ana, "view_offer.update", json!({ "page": undone, "expected_version": 3 }))["ok"], true);
    assert_eq!(page_row(&w.hub, &undone).await.origin, Some(now.origin()));

    for (name, features, offered) in [("view-offers-edits-kit-2", "-views_kit_3,stock_view_edits", false), ("view-offers-edits-kit-3", "views_kit_3,stock_view_edits", true)] {
        let mut w = world_with(name, Some(features)).await;
        // The shipped page is kit 3's, and no edit of it is taken where kit 3
        // is not offered: here one of kit 2's, and its kit 3 version.
        let (two, three) = (small_matrix("0.9.0", 2), small_matrix("99.0.0", 3));
        assert_eq!(pill_hub::stock_views::validate_stock_views(three), Ok(()));
        w.hub.way.view_offers().register_stock_registry(three);
        let page = install(&w, two, &w.household, "delivery").await;
        w.ana.done("sidebar_page.upsert", json!({ "page": page, "html": swap(two[0].html, "Checked by hand.", "Checked by Ana.") }));
        let updates = read(&mut w.ana, "view_offer.updates", json!({}))["updates"].clone();
        let check = read(&mut w.ana, "view_offer.update_check", json!({ "page": page, "expected_version": 2 }));
        if offered {
            assert_eq!((&updates[0]["kit"], &updates[0]["edited"], &check["check"]["merge"]), (&json!(3), &json!(true), &json!("clean")));
        } else {
            assert_eq!((&updates, &check["code"]), (&json!([]), &json!("invalid")));
        }
    }
}
