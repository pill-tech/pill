//! What is left to set up (`RecordStore::setup_needs`) with pill-router as
//! the only provider: an added harness put on it, while it is connected and
//! on, needs no account; switched off, disconnected, with no harness added,
//! with none put on it, or one it never reaches, an account (a provider or
//! an account) is still needed. A default model pill-router serves reads
//! the same; one that names a harness not added does not count as one.
//!
//! Run with `cargo test -p pill-record --test projects setup_needs_pill_router::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const URL: &str = "http://127.0.0.1:8317";

fn needs(w: &World) -> Vec<&'static str> {
    w.store.setup_needs().unwrap()
}

fn connect(w: &mut World) {
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: true, has_key: true, key: None, secret_ref: None }));
}

fn switch(w: &mut World, on: bool) {
    w.ok(w.member(), Command::PillRouterUpdate(PillRouterUpdate { verify: false, enabled: Some(on), ..PillRouterUpdate::default() }));
}

fn disconnect(w: &mut World) {
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
}

fn on_pill_router(w: &mut World, harness: &str) {
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::PillRouter, provider: None }));
}

fn sync(w: &mut World, ids: &[&str]) {
    let models = ids
        .iter()
        .map(|id| PillRouterModel { id: (*id).into(), aliases: Vec::new(), wires: vec![PillRouterWire::OpenaiChat], harnesses: Vec::new(), available: true, http_tools_supported: true, enabled: true, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None })
        .collect();
    w.hub(Command::HubPillRouterSynced(HubPillRouterSynced { url: None, has_key: None, status: PillRouterStatus { ok: true, ..Default::default() }, models })).unwrap();
}

/// OpenCode added and put on pill-router, connected and on.
fn ready_on_pill_router() -> World {
    let mut w = World::new();
    w.harness("opencode");
    connect(&mut w);
    on_pill_router(&mut w, "opencode");
    w
}

#[test]
fn a_harness_on_pill_router_needs_no_account() {
    let w = ready_on_pill_router();
    assert!(w.store.all::<Account>().unwrap().is_empty(), "no account at all");
    assert_eq!(needs(&w), Vec::<&str>::new());
}

#[test]
fn pill_router_switched_off_or_disconnected_needs_an_account_again() {
    let mut w = ready_on_pill_router();
    switch(&mut w, false);
    assert_eq!(needs(&w), ["account"], "switched off");
    switch(&mut w, true);
    assert_eq!(needs(&w), Vec::<&str>::new(), "on again");
    disconnect(&mut w);
    assert_eq!(needs(&w), ["account"], "disconnected");
}

#[test]
fn pill_router_with_no_harness_added_needs_both() {
    let mut w = World::new();
    assert_eq!(needs(&w), ["harness", "account"]);
    connect(&mut w);
    assert_eq!(needs(&w), ["harness", "account"], "nothing added runs on it");
}

/// A harness with nothing set up runs on its node's own sign-in
/// (`auth_ready_with` takes it as ready): never counted as on pill-router.
#[test]
fn an_added_harness_not_put_on_pill_router_still_needs_an_account() {
    let mut w = World::new();
    w.harness("opencode");
    w.harness("claude-code");
    connect(&mut w);
    sync(&mut w, &["glm-5"]);
    assert_eq!(needs(&w), ["account"]);
    // Put on it: ready.
    on_pill_router(&mut w, "opencode");
    assert_eq!(needs(&w), Vec::<&str>::new());
}

/// A harness pill-router never reaches (`PILL_ROUTER_UNREACHABLE`) runs on
/// its own sign-in alone: put on pill-router it has nothing to run on. Muse
/// Code reaches it now (OpenAI's Responses API), so it is ready there.
#[test]
fn a_harness_pill_router_never_reaches_is_not_ready_on_it() {
    let mut w = World::new();
    w.harness("muse");
    connect(&mut w);
    let set = w.send(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "muse".into(), mode: AuthMode::PillRouter, provider: None }));
    let reaches = pill_proto::api::pill_router_unreachable("muse").is_none();
    if set.is_ok() {
        assert_eq!(needs(&w).is_empty(), reaches, "{:?}", needs(&w));
    } else {
        assert!(!reaches, "a reachable harness is put on pill-router: {set:?}");
        assert_eq!(needs(&w), ["account"]);
    }
}

/// An account still makes it ready, pill-router or not, as before.
#[test]
fn an_account_still_makes_it_ready_with_pill_router_off() {
    let mut w = ready_on_pill_router();
    switch(&mut w, false);
    w.account("mine");
    assert_eq!(needs(&w), Vec::<&str>::new());
}

/// The workspace's default model, synced from pill-router (no account
/// serves it): ready while the harness that runs it is on pill-router and
/// pill-router is on, whether the default names that harness or none.
#[test]
fn a_default_model_pill_router_serves_is_ready_and_fails_closed() {
    for harness in [None, Some("opencode")] {
        let mut w = ready_on_pill_router();
        sync(&mut w, &["glm-5"]);
        assert!(w.store.find::<Model>("glm-5").unwrap().is_some(), "synced as a row");
        w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "glm-5".into(), harness: harness.map(str::to_owned), effort: None, speed: None }));
        assert_eq!(needs(&w), Vec::<&str>::new(), "{harness:?}");
        switch(&mut w, false);
        assert_eq!(needs(&w), ["account"], "switched off, {harness:?}");
        switch(&mut w, true);
        disconnect(&mut w);
        assert_eq!(needs(&w), ["account"], "disconnected, {harness:?}");
    }
}

/// A default model pill-router served, in a harness since taken off it
/// (back on its node's own sign-in): with no account and nothing else on
/// pill-router, an account is needed again.
#[test]
fn a_default_model_in_a_harness_taken_off_pill_router_is_not_ready() {
    let mut w = World::new();
    w.harness("opencode");
    connect(&mut w);
    sync(&mut w, &["glm-5"]);
    // Set while OpenCode is on pill-router, then taken off it.
    on_pill_router(&mut w, "opencode");
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "glm-5".into(), harness: Some("opencode".into()), effort: None, speed: None }));
    assert_eq!(needs(&w), Vec::<&str>::new());
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: "opencode".into(), mode: AuthMode::Account, provider: None }));
    assert_eq!(needs(&w), ["account"], "on its own sign-in, with no account");
}

fn default_in(w: &mut World, model: &str, harness: &str) {
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: model.into(), harness: Some(harness.into()), effort: None, speed: None }));
}

fn take_out(w: &mut World, harness: &str) {
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: harness.into() }));
    let kept = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().and_then(|ws| ws.default_model).and_then(|d| d.harness);
    assert_eq!(kept.as_deref(), Some(harness), "the premise: the default still names it");
}

/// A default model that names a harness no longer added never stands in for
/// one: with no other harness added, one is needed, whether pill-router or
/// an account serves the model. Another added and put on pill-router is
/// ready on its own.
#[test]
fn a_default_model_naming_a_harness_not_added_still_needs_one() {
    let mut w = ready_on_pill_router();
    sync(&mut w, &["glm-5"]);
    default_in(&mut w, "glm-5", "opencode");
    assert_eq!(needs(&w), Vec::<&str>::new());
    take_out(&mut w, "opencode");
    assert_eq!(needs(&w), ["harness", "account"], "served by pill-router");
    w.harness("pi");
    on_pill_router(&mut w, "pi");
    assert_eq!(needs(&w), Vec::<&str>::new(), "another harness on pill-router");

    let mut w = World::new();
    w.account("mine");
    w.runs_on("mine");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "everyday".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["mine".into()] }));
    default_in(&mut w, "everyday", "a harness");
    assert_eq!(needs(&w), Vec::<&str>::new());
    take_out(&mut w, "a harness");
    assert_eq!(needs(&w), ["harness"], "served by an account");
}

/// With no default model set and nothing ever run, new work starts on the
/// hub's own pick: a model pill-router serves, in the one harness on it. So
/// a first Home thread that names nothing has something to run on, with no
/// account, until pill-router is switched off.
#[test]
fn with_no_default_model_new_work_runs_on_the_one_harness_on_pill_router() {
    let mut w = ready_on_pill_router();
    let picked = |w: &World| w.store.workspace_default().unwrap().map(|d| (d.model, d.harness));
    assert_eq!(picked(&w), None, "pill-router serves nothing yet");
    sync(&mut w, &["glm-5"]);
    assert!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().default_model.is_none(), "none set");
    assert_eq!(picked(&w), Some(("glm-5".to_owned(), Some("opencode".to_owned()))));

    let created = w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Plan my week")));
    let home: ThreadId = made(&created);
    assert!(!w.store.no_model_resolves(&home).unwrap(), "a Home thread that names nothing runs on it");
    switch(&mut w, false);
    assert_eq!(picked(&w), None, "switched off");
    assert!(w.store.no_model_resolves(&home).unwrap(), "switched off");
}
