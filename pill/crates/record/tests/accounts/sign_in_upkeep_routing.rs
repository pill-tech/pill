//! A direct sign-in is kept up only while an added harness runs on it: the
//! gateway's view of it names the added harnesses on it alone (never one
//! only available, such as Codex Security before a member adds it), and
//! the ask to sign in to it again follows that, raised and withdrawn as
//! harnesses move onto it and off it, on pill-router or an API provider,
//! and withdrawn on the hub's tick where an earlier hub left one open.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore as _, SqliteStore};

const URL: &str = "http://127.0.0.1:8317";
const CODEX_SECURITY: &str = pill_proto::api::CODEX_SECURITY;

/// An open record on disk, whose rows a test may write as an earlier hub
/// left them.
fn on_disk(tag: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-sign-in-upkeep-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(SqliteStore::open(&path).unwrap()), path)
}

fn edit(path: &std::path::Path, table: &str, id: &str, change: impl FnOnce(&mut serde_json::Value)) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let body: String = raw.query_row(&format!("SELECT body FROM {table} WHERE id = ?"), [id], |row| row.get(0)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&body).unwrap();
    change(&mut value);
    raw.execute(&format!("UPDATE {table} SET body = ? WHERE id = ?"), [value.to_string(), id.to_owned()]).unwrap();
}

const CHATGPT: &str = "ChatGPT";
const MUSE: &str = "Meta";

fn harness(w: &mut World, name: &str, available: bool) {
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd { name: name.into(), icon: None, version: "1".into(), from: String::new(), settings: Default::default(), available }),
    );
}

/// A direct sign-in of `provider`, signed in and up.
fn sign_in(w: &mut World, name: &str, provider: &str) {
    add_account(w, name, provider, AccountKind::SignIn);
}

fn add_account(w: &mut World, name: &str, provider: &str, kind: AccountKind) {
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: provider.into(),
            kind,
            plan: String::new(),
            format: "responses".into(),
            address: "https://models.example".into(),
            credential: if kind == AccountKind::Key { format!("keys/{name}") } else { format!("account:{name}") },
            key_in: None,
            models: Default::default(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    assert_eq!(account(w, name).state, AccountState::Ok);
}

fn account(w: &World, name: &str) -> Account {
    w.store.find::<Account>(name).unwrap().expect("the account is in the record")
}

fn view(w: &World, name: &str) -> AccountView {
    w.store.accounts().unwrap().into_iter().find(|v| v.name == name).expect("the gateway is told of it")
}

fn refused(w: &mut World, name: &str) {
    w.hub(Command::HubAccountLearned(AccountLearned { account: name.into(), learned: Learned::SignIn { cause: "the provider refused the credential".into() } })).unwrap();
}

fn set_auth(w: &mut World, harness: &str, mode: AuthMode) {
    w.ok(w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode, provider: None }));
}

fn connect_pill_router(w: &mut World) {
    w.ok(w.member(), Command::PillRouterConnect(PillRouterConnect { url: URL.into(), enabled: None, verify: false, has_key: true, key: None, secret_ref: None }));
}

/// Every ask to sign in to `name` again, by its state.
fn connect_asks(w: &World, name: &str) -> Vec<Ask> {
    w.store
        .all::<Ask>()
        .unwrap()
        .into_iter()
        .filter(|ask| ask.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { account: Some(a), .. } if a == name)))
        .collect()
}

fn open_connect_asks(w: &World, name: &str) -> usize {
    connect_asks(w, name).iter().filter(|ask| ask.state == AskState::Open).count()
}

/// Codex added, and Codex Security shipped but not added, as a hub seeds
/// them; a ChatGPT sign-in Codex runs on.
fn codex_world(w: &mut World) {
    harness(w, "codex", false);
    harness(w, CODEX_SECURITY, true);
    sign_in(w, CHATGPT, "codex");
    connect_pill_router(w);
}

/// Codex on pill-router, with Codex Security only available and named
/// nowhere in the routing: no added harness runs on the ChatGPT sign-in, so
/// its view names none and is not in use, and a refused credential says it
/// needs signing in without asking the member to.
#[test]
fn an_unadded_codex_security_keeps_no_sign_in_in_use() {
    let mut w = World::new();
    codex_world(&mut w);
    let used = view(&w, CHATGPT);
    assert_eq!(used.harnesses, ["codex"]);
    assert!(used.only_harnesses && used.sign_in_in_use());

    set_auth(&mut w, "codex", AuthMode::PillRouter);
    let unused = view(&w, CHATGPT);
    assert!(unused.harnesses.is_empty(), "Codex Security only available never counts: {:?}", unused.harnesses);
    assert!(!unused.sign_in_in_use());

    refused(&mut w, CHATGPT);
    let row = account(&w, CHATGPT);
    assert_eq!(row.state, AccountState::SignIn, "its state is said as it is");
    assert!(row.cause.is_some() && row.until.is_none());
    assert_eq!(open_connect_asks(&w, CHATGPT), 0, "no member is asked to sign in to a sign-in nothing runs on");
}

/// Codex on pill-router while Codex Security is added and runs on its
/// own account: the ChatGPT sign-in is still in use, and a refused
/// credential asks the member to sign in again.
#[test]
fn a_shared_sign_in_stays_in_use_while_another_added_harness_runs_on_it() {
    let mut w = World::new();
    codex_world(&mut w);
    set_auth(&mut w, "codex", AuthMode::PillRouter);
    harness(&mut w, CODEX_SECURITY, false);
    let used = view(&w, CHATGPT);
    assert_eq!(used.harnesses, [CODEX_SECURITY]);
    assert!(used.sign_in_in_use());
    refused(&mut w, CHATGPT);
    assert_eq!(open_connect_asks(&w, CHATGPT), 1);
}

/// Moving Codex off its sign-in withdraws the open ask to sign in to it
/// again, and leaves another account's ask alone; moving it back while
/// the sign-in still needs it asks again. An ask the member withdrew on an
/// account that stayed in use all along is never raised again.
#[test]
fn moving_a_harness_off_a_sign_in_withdraws_its_ask_and_back_raises_it() {
    let mut w = World::new();
    codex_world(&mut w);
    harness(&mut w, "muse", false);
    sign_in(&mut w, MUSE, "muse");
    assert_eq!(view(&w, MUSE).harnesses, ["muse"]);

    refused(&mut w, CHATGPT);
    refused(&mut w, MUSE);
    assert_eq!((open_connect_asks(&w, CHATGPT), open_connect_asks(&w, MUSE)), (1, 1));
    // The member dismisses Muse's ask.
    let muse_ask = connect_asks(&w, MUSE).remove(0);
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: muse_ask.id.clone(), note: String::new() }));
    assert_eq!(open_connect_asks(&w, MUSE), 0);

    set_auth(&mut w, "codex", AuthMode::PillRouter);
    assert_eq!(open_connect_asks(&w, CHATGPT), 0, "withdrawn as Codex leaves it");
    let gone = connect_asks(&w, CHATGPT);
    assert!(gone.iter().all(|ask| ask.state == AskState::Withdrawn), "{gone:?}");
    assert!(!view(&w, CHATGPT).sign_in_in_use());

    set_auth(&mut w, "codex", AuthMode::Account);
    assert_eq!(view(&w, CHATGPT).harnesses, ["codex"]);
    assert!(view(&w, CHATGPT).sign_in_in_use());
    assert_eq!(open_connect_asks(&w, CHATGPT), 1, "asked again: Codex runs on it and it needs signing in");
    assert_eq!(open_connect_asks(&w, MUSE), 0, "the member's dismissal of an ask on a sign-in in use all along stands");

    // And once more, on its own tick: nothing raised again.
    w.pass(MINUTE);
    w.tick();
    assert_eq!((open_connect_asks(&w, CHATGPT), open_connect_asks(&w, MUSE)), (1, 0));
}

/// Adding Codex Security while Codex is on pill-router brings the ChatGPT
/// sign-in back into use: asked again where it needs signing in.
#[test]
fn adding_a_harness_that_runs_on_a_sign_in_raises_its_ask() {
    let mut w = World::new();
    codex_world(&mut w);
    set_auth(&mut w, "codex", AuthMode::PillRouter);
    refused(&mut w, CHATGPT);
    assert_eq!(open_connect_asks(&w, CHATGPT), 0);
    harness(&mut w, CODEX_SECURITY, false);
    assert_eq!(view(&w, CHATGPT).harnesses, [CODEX_SECURITY]);
    assert_eq!(open_connect_asks(&w, CHATGPT), 1);
}

/// Removing the last added harness on a sign-in withdraws its ask.
#[test]
fn removing_the_last_harness_on_a_sign_in_withdraws_its_ask() {
    let mut w = World::new();
    codex_world(&mut w);
    refused(&mut w, CHATGPT);
    assert_eq!(open_connect_asks(&w, CHATGPT), 1);
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "codex".into() }));
    assert!(view(&w, CHATGPT).harnesses.is_empty());
    assert_eq!(open_connect_asks(&w, CHATGPT), 0);
}

/// Disconnecting pill-router puts its harnesses on API with none chosen:
/// a sign-in nothing ran on stays out of use and unasked.
#[test]
fn disconnecting_pill_router_raises_no_ask_on_a_sign_in_nothing_runs_on() {
    let mut w = World::new();
    codex_world(&mut w);
    set_auth(&mut w, "codex", AuthMode::PillRouter);
    refused(&mut w, CHATGPT);
    w.ok(w.member(), Command::PillRouterDisconnect(PillRouterDisconnect {}));
    assert!(!view(&w, CHATGPT).sign_in_in_use());
    assert_eq!(open_connect_asks(&w, CHATGPT), 0);
}

/// An ask an earlier hub left open on a sign-in no added harness runs on
/// is withdrawn on the next tick, and none is raised on the tick.
#[test]
fn a_stale_ask_left_by_an_earlier_hub_is_withdrawn_on_the_tick() {
    let (mut w, path) = on_disk("stale");
    codex_world(&mut w);
    refused(&mut w, CHATGPT);
    assert_eq!(open_connect_asks(&w, CHATGPT), 1);
    // As an earlier hub left it: Codex on pill-router, the ask still open.
    edit(&path, "r_workspace", WORKSPACE_KEY, |ws| ws["routing"]["harnesses"]["codex"] = serde_json::json!({ "mode": "pill_router" }));
    assert!(!view(&w, CHATGPT).sign_in_in_use());
    assert_eq!(open_connect_asks(&w, CHATGPT), 1);

    w.pass(MINUTE);
    w.tick();
    assert_eq!(open_connect_asks(&w, CHATGPT), 0, "withdrawn on the tick");
    w.pass(MINUTE);
    w.tick();
    assert_eq!(open_connect_asks(&w, CHATGPT), 0);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Key accounts, and sign-ins of a provider pill ships no harness of, are
/// kept up and asked of as ever.
#[test]
fn other_accounts_are_asked_of_as_ever() {
    let mut w = World::new();
    codex_world(&mut w);
    sign_in(&mut w, "Custom", "acme");
    assert!(view(&w, "Custom").harnesses.is_empty());
    assert!(view(&w, "Custom").sign_in_in_use());
    refused(&mut w, "Custom");
    assert_eq!(open_connect_asks(&w, "Custom"), 1);
    // A key refused asks for another, whatever harness runs on it.
    add_account(&mut w, "A key", "a provider", AccountKind::Key);
    assert!(view(&w, "A key").sign_in_in_use());
    refused(&mut w, "A key");
    assert_eq!(open_connect_asks(&w, "A key"), 1);
    assert!(connect_asks(&w, "A key")[0].title.contains("key"), "{:?}", connect_asks(&w, "A key")[0].title);
}

fn broker(on: bool) -> Command {
    let models = if on { std::collections::BTreeMap::from([("gemini-4-neon".to_owned(), String::new())]) } else { Default::default() };
    Command::HubAntigravityBroker(AntigravityBroker { on, models, efforts: Default::default() })
}

/// With pill-router's grant broker, Antigravity runs on the account leased
/// from it: the open ask to sign in to its direct sign-in again is
/// withdrawn. Once the broker is gone it runs on that sign-in again, which
/// still needs signing in: asked again.
#[test]
fn the_grant_broker_takes_antigravity_off_its_direct_sign_in_and_back() {
    let mut w = World::new();
    harness(&mut w, "antigravity", false);
    sign_in(&mut w, "Google", "google-antigravity");
    assert_eq!(view(&w, "Google").harnesses, ["antigravity"]);
    refused(&mut w, "Google");
    assert_eq!(open_connect_asks(&w, "Google"), 1);

    w.hub(broker(true)).unwrap();
    assert!(!view(&w, "Google").sign_in_in_use(), "Antigravity runs on the leased account");
    assert_eq!(open_connect_asks(&w, "Google"), 0);

    w.hub(broker(false)).unwrap();
    assert!(view(&w, "Google").sign_in_in_use());
    assert_eq!(account(&w, "Google").state, AccountState::SignIn);
    assert_eq!(open_connect_asks(&w, "Google"), 1, "back on it, and it needs signing in");
}

/// Two Codex sign-ins (an older record's): Codex runs on the first made.
/// Removing it puts Codex on the second, which needs signing in: asked.
#[test]
fn removing_a_sign_in_asks_of_the_one_that_takes_its_harnesses() {
    let (mut w, path) = on_disk("second");
    codex_world(&mut w);
    sign_in(&mut w, "Second", "acme");
    edit(&path, "r_account", "Second", |row| row["provider"] = serde_json::json!("codex"));
    assert!(!view(&w, "Second").sign_in_in_use(), "Codex runs on the first made");
    refused(&mut w, "Second");
    assert_eq!(open_connect_asks(&w, "Second"), 0);

    w.ok(w.member(), Command::AccountRemove(OnAccount { account: CHATGPT.into() }));
    assert_eq!(view(&w, "Second").harnesses, ["codex"]);
    assert_eq!(open_connect_asks(&w, "Second"), 1);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

fn spend(on: Option<bool>) -> Command {
    match on {
        None => Command::AccountSpendReset(AccountSpendReset { account: CHATGPT.into(), reset_id: Some("r1".into()), clears: String::new() }),
        Some(on) => Command::AccountSpendWhenBest(AccountSpendWhenBest { account: CHATGPT.into(), reset_id: Some("r1".into()), clears: String::new(), on }),
    }
}

fn conflict_reason(rejected: Rejected) -> String {
    match rejected {
        Rejected::Conflict { reason } => reason,
        other => panic!("not refused as a conflict: {other:?}"),
    }
}

/// A sign-in no added harness runs on spends no saved reset, arms none and
/// has its models asked for by nobody; one armed already may still be
/// disarmed.
#[test]
fn a_sign_in_no_harness_runs_on_spends_arms_and_refreshes_nothing() {
    let mut w = World::new();
    codex_world(&mut w);
    let reset = SavedReset { id: "r1".into(), label: "Reset".into(), clears: "seven_day".into(), left: 2, usable: true, expires_at: Some(START + 30 * DAY), ..SavedReset::default() };
    w.hub(Command::HubAccountRead(AccountRead { account: CHATGPT.into(), plan: None, windows: None, saved_resets: Some(vec![reset]), back: false })).unwrap();
    w.ok(w.member(), spend(Some(true)));
    w.ok(w.member(), Command::AccountDiscoverModels(OnAccount { account: CHATGPT.into() }));

    set_auth(&mut w, "codex", AuthMode::PillRouter);
    let why = conflict_reason(w.refused(w.member(), spend(None)));
    assert!(why.contains("no added harness runs on"), "{why}");
    w.ok(w.member(), spend(Some(false)));
    let why = conflict_reason(w.refused(w.member(), spend(Some(true))));
    assert!(why.contains("before arming a saved reset"), "{why}");
    match w.refused(w.member(), Command::AccountDiscoverModels(OnAccount { account: CHATGPT.into() })) {
        Rejected::Invalid { reason } => assert!(reason.contains("before refreshing its models"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(account(&w, CHATGPT).saved_resets[0].left, 2, "nothing spent");

    set_auth(&mut w, "codex", AuthMode::Account);
    w.ok(w.member(), spend(None));
    assert_eq!(account(&w, CHATGPT).saved_resets[0].left, 1);
}

/// Removing the last harness row leaves a record with none, which reads
/// every account harness as there; no sign-in is asked of for it.
#[test]
fn removing_the_last_harness_row_raises_no_ask() {
    let mut w = World::new();
    harness(&mut w, "codex", false);
    sign_in(&mut w, MUSE, "muse");
    assert!(!view(&w, MUSE).sign_in_in_use(), "Muse Code is not added");
    refused(&mut w, MUSE);
    assert_eq!(open_connect_asks(&w, MUSE), 0);
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "codex".into() }));
    assert!(w.store.all::<Harness>().unwrap().is_empty());
    assert_eq!(open_connect_asks(&w, MUSE), 0);
}
