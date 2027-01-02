//! VP-1: the optional Vault password end to end on the hub. Off (the
//! default), the vault is as it was. On, every item is sealed under a key
//! the hub cannot open (`keys::vault_lock`), what the hub signs in with is
//! not, and each use waits for the owner's password: one item, for one use,
//! by the one thread that asked, within four hours (`vault_unlock`). Asked
//! for in Inbox (`vault.unlock_for_ask`) or on a one-use E2EE link
//! (`secret.intake_link` with a `mode`), which also sets the password up.
//!
//! Every password here is hashed at the hub's own cost (Argon2id, 64 MiB).
//!
//! Run with `cargo test -p pill-hub --test vault vault_password::`.

mod anywhere;
mod card_save;

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::vault::{ExternalItem, SecretIntake, SecretIntakeMode, SecretIntakeReply, SecretKind, VaultProvider, VAULT_CARD_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_PASSWORD_FEATURE};
use pill_proto::wire::{HubFrame, JobOut, JobOutKind, JobStream, NodeFrame, StartTurn, VaultCardFilled, VaultLoginFilled, JOB_ENV_FEATURE};
use pill_proto::{Actor, Applied, MemberId, NodeId, Rejected, ThreadId};
use pill_vault_sync::memory::MemoryAdapter;
use serde_json::{json, Value};

const MASTER: &str = "0505050505050505050505050505050505050505050505050505050505050505";
const T0: i64 = 1_900_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const PASSWORD: &str = "a long vault password";
const PAN: &str = "4242424242424242";
const CARD: &str = r#"{"cardholder":"A Member","number":"4242 4242 4242 4242","exp_month":12,"exp_year":2030,"cvv":"987"}"#;
const SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const API_KEY: &str = "sk-live-0123456789abcdef";
const MACHINE: &str = "nod_01JD0000000000000000000061";

struct Hubbed {
    hub: Hub,
    config: Config,
    owner: MemberId,
    clock: Arc<ManualClock>,
    data: std::path::PathBuf,
    _scratch: Scratch,
}

async fn start_hub_with(name: &str, offered: bool) -> Hubbed {
    // Every hub offers it unless told to leave it out.
    start_hub_saying(name, (!offered).then_some("-vault_password")).await
}

/// A hub on Stable, its features what `features` makes of them.
async fn start_hub_saying(name: &str, features: Option<&str>) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    config.features_override = features.map(str::to_owned);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    Hubbed { hub, config, owner, clock, data, _scratch: scratch }
}

async fn start_hub(name: &str) -> Hubbed {
    start_hub_with(name, true).await
}

/// Why it was refused, as the hub said it.
fn why(rejected: &Rejected) -> String {
    let value = serde_json::to_value(rejected).unwrap();
    value["reason"].as_str().or_else(|| value["error"].as_str()).map(str::to_owned).unwrap_or_else(|| value.to_string())
}

fn said(answer: Result<Value, Value>) -> String {
    let answer = answer.expect_err("refused");
    answer["rejected"]["reason"].as_str().map(str::to_owned).unwrap_or_else(|| answer.to_string())
}

impl Hubbed {
    async fn send(&self, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(Actor::Member { member: self.owner.clone() }, None, name, args, vec![]).await
    }

    async fn output(&self, name: &str, args: Value) -> Value {
        serde_json::to_value(self.send(name, args).await.unwrap_or_else(|err| panic!("{name}: {err:?}")).output).unwrap()
    }

    async fn refused(&self, name: &str, args: Value) -> String {
        match self.send(name, args).await {
            Ok(applied) => panic!("{name} was taken: {:?}", applied.output),
            Err(rejected) => why(&rejected),
        }
    }

    fn client(&self) -> Client {
        Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": self.owner.to_string(), "key": self.hub.keys.local_key() }))
    }

    fn thread(&self, thread: &str) -> Client {
        connect_thread(&self.hub, &ThreadId::parse(thread).unwrap(), T0)
    }

    fn project_and_thread(&self) -> (String, String) {
        let mut member = self.client();
        let project = member.created("project.create", json!({ "name": "Trips" }));
        let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
        (project, thread)
    }

    /// A card, a login with its own code, a code and a plain key, each
    /// granted outright wherever a grant is.
    async fn stocked(&self, project: &str) {
        let login = json!({ "username": "me", "password": "hunter2-correct", "urls": ["https://github.com"], "totp_uri": format!("otpauth://totp/GitHub:me?secret={SEED}&issuer=GitHub") }).to_string();
        for (name, kind, value) in [("TRAVEL_CARD", "card", CARD), ("GH_LOGIN", "password", login.as_str()), ("OPS_TOTP", "totp", SEED), ("DEPLOY_KEY", "api_key", API_KEY)] {
            self.send("secret.save", json!({ "name": name, "kind": kind, "label": format!("The {kind}"), "value": value })).await.expect("kept");
        }
        for name in ["TRAVEL_CARD", "GH_LOGIN"] {
            self.send("secret.set_policy", json!({ "secret": name, "projects": { project: { "mode": "blanket" } } })).await.expect("granted");
        }
    }

    /// Turns the password on: its recovery key and Settings' token.
    async fn enable(&self) -> (String, String) {
        let on = self.output("vault.password_enable", json!({ "password": PASSWORD })).await;
        assert_eq!((on["kind"].as_str(), on["ok"].as_bool()), (Some("vault_password_enabled"), Some(true)));
        (on["recovery_key"].as_str().unwrap().to_owned(), on["settings_token"].as_str().unwrap().to_owned())
    }

    fn workspace(&self) -> Value {
        self.client().get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"].clone()
    }

    /// What Inbox was told of the Vault password, oldest first.
    async fn told(&self) -> Vec<String> {
        let mut notices = self.hub.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap();
        notices.retain(|notice| notice.text.contains("Vault password"));
        assert!(notices.iter().all(|notice| notice.for_member), "listed in Inbox until it is dismissed: {notices:?}");
        notices.sort_by_key(|notice| notice.created_rev);
        notices.into_iter().map(|notice| notice.text).collect()
    }

    fn list(&self, token: Option<&str>) -> Value {
        let args = token.map(|token| json!({ "settings_token": token })).unwrap_or_else(|| json!({}));
        read(&mut self.client(), args)
    }

    async fn answer(&self, frame: SecretIntake) -> SecretIntakeReply {
        pill_hub::secret_intake::Intake::new(self.hub.way.clone()).answer(frame, None).await
    }

    async fn again(self) -> Hubbed {
        let Hubbed { hub, config, owner, clock, data, _scratch } = self;
        hub.stop().await;
        let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
        Hubbed { hub, config, owner, clock, data, _scratch }
    }
}

fn read(client: &mut Client, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": "secrets.list", "args": args }));
    assert_eq!(answer["ok"], true, "{answer}");
    answer["result"].clone()
}

fn listed(list: &Value, name: &str) -> Value {
    list["secrets"].as_array().unwrap().iter().find(|s| s["name"] == name).cloned().unwrap_or(Value::Null)
}

fn raise(agent: &mut Client, part: Value) -> Result<String, String> {
    match agent.cmd("ask.raise", json!({ "title": "The vault", "context": "The booking needs an item the owner keeps locked in the vault.", "parts": [part] })) {
        Ok(raised) => Ok(raised["output"]["ask"]["id"].as_str().unwrap().to_owned()),
        Err(refused) => Err(refused["rejected"]["reason"].as_str().map(str::to_owned).unwrap_or_else(|| refused.to_string())),
    }
}

fn unlock_part(secret: &str, action: &str) -> Value {
    json!({ "id": "u", "kind": "vault_unlock", "secret": secret, "action": action, "reason": "Finish the booking", "target": "airline.example.com" })
}

fn spend(amount: i64) -> Value {
    json!({ "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": amount, "currency": "EUR", "how_often": "once", "card": "TRAVEL_CARD" })
}

fn token_of(url: &str) -> String {
    url.split("&t=").nth(1).expect("a token in the link").to_owned()
}

fn submit(token: &str, payload: &str) -> SecretIntake {
    SecretIntake::Submit { token: token.to_owned(), hub_key: None, label: None, payload: json!(payload), deny: false, use_recovery_key: false }
}

/// Makes `column` of the row of `keys.db`'s `table` that `row` picks hold what
/// it never does, so a read of it fails as a fault of the disk would make it.
/// What is given back makes it read again.
fn not_read(h: &Hubbed, table: &str, column: &str, (key, id): (&str, &str)) -> impl FnOnce() + use<> {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let was: rusqlite::types::Value = db.query_row(&format!("SELECT {column} FROM {table} WHERE {key} = ?1"), [id], |row| row.get(0)).unwrap();
    let (put, id) = (format!("UPDATE {table} SET {column} = ?2 WHERE {key} = ?1"), id.to_owned());
    assert_eq!(db.execute(&put, rusqlite::params![id, vec![0xffu8]]).unwrap(), 1);
    move || assert_eq!(db.execute(&put, rusqlite::params![id, was]).unwrap(), 1)
}

fn on_disk(data: &std::path::Path, value: &str) -> Vec<String> {
    fn walk(dir: &std::path::Path, value: &[u8], found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, value, found);
            } else if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(value.len()).any(|w| w == value)) {
                found.push(path.display().to_string());
            }
        }
    }
    let mut found = Vec::new();
    walk(data, value.as_bytes(), &mut found);
    found
}

/// The owner's machine, which fills and runs jobs with secrets.
async fn machine(h: &Hubbed) -> StandIn {
    machine_saying(h, MACHINE, &["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE, JOB_ENV_FEATURE]).await
}

/// A machine of the owner's, connected (again), whose node says just these.
async fn machine_saying(h: &Hubbed, id: &str, features: &[&str]) -> StandIn {
    machine_running(h, id, features, &[]).await
}

/// [`machine_saying`], its node running `jobs` still.
async fn machine_running(h: &Hubbed, id: &str, features: &[&str], jobs: &[pill_proto::JobId]) -> StandIn {
    let mut member = h.client();
    if member.get("row", json!({ "kind": "node", "id": id }))["row"].is_null() {
        member.done("node.pair", json!({ "id": id, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
    }
    let address = format!("ws://{}", h.hub.node_address());
    let node = match StandIn::hello_running(&address, id, &format!("key-of-{id}"), features, jobs).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let id = NodeId::parse(id).unwrap();
    let framed = features.contains(&VAULT_FILL_FRAME_HOST_FEATURE);
    said_connected_when(&h.hub, &id, "what it fills", |nodes| nodes.says(&id, VAULT_CARD_FILL_FEATURE) && nodes.says(&id, VAULT_FILL_FRAME_HOST_FEATURE) == framed).await;
    node
}

/// A fill sent to the machine and not yet answered.
pub(crate) struct Begun {
    asked: tokio::task::JoinHandle<Result<Value, Value>>,
    id: String,
    card: bool,
    pub(crate) value: String,
    /// The frame's host it names.
    pub(crate) frame_host: Option<String>,
}

/// One fill of `agent`'s, as far as the machine it is sent to; or why it was
/// sent to none.
pub(crate) async fn begun(mut agent: Client, machine: &mut StandIn, name: &'static str, args: Value) -> Result<Begun, String> {
    let mut asked = tokio::task::spawn_blocking(move || agent.cmd(name, args));
    let order = machine.until("the fill", |frame| match frame {
        HubFrame::VaultCardFill(order) => Some((order.id.clone(), true, order.value.clone(), order.frame_host.clone())),
        HubFrame::VaultLoginFill(order) => Some((order.id.clone(), false, order.value.clone(), order.frame_host.clone())),
        _ => None,
    });
    let (id, card, value, frame_host) = tokio::select! {
        order = order => order,
        refused = &mut asked => return Err(said(refused.unwrap())),
    };
    Ok(Begun { asked, id, card, value, frame_host })
}

impl Begun {
    /// The machine answers it: filled, or not for this `error`.
    pub(crate) async fn settled(self, machine: &mut StandIn, error: Option<&str>) -> Result<String, String> {
        self.answered(machine, error.is_none(), error).await
    }

    /// The machine answers it, whether it filled the field and what it says
    /// went wrong.
    pub(crate) async fn answered(self, machine: &mut StandIn, ok: bool, error: Option<&str>) -> Result<String, String> {
        let (id, error) = (self.id, error.map(str::to_owned));
        machine.send(&if self.card { NodeFrame::VaultCardFilled(VaultCardFilled { id, ok, error }) } else { NodeFrame::VaultLoginFilled(VaultLoginFilled { id, ok, error }) }).await;
        let told = match self.asked.await.unwrap() {
            Ok(told) => told.to_string(),
            refused => return Err(said(refused)),
        };
        assert!(self.value.len() < 6 || !told.contains(&self.value), "the thread is never told what was typed: {told}");
        Ok(self.value)
    }

    /// What it is told when the machine never answers.
    pub(crate) async fn unanswered(self) -> String {
        said(self.asked.await.unwrap())
    }
}

/// One fill of a thread's, answered by the machine: the value it typed.
async fn filled(h: &Hubbed, machine: &mut StandIn, thread: &str, name: &'static str, args: Value) -> Result<String, String> {
    begun(h.thread(thread), machine, name, args).await?.settled(machine, None).await
}

fn card_fill(field: &str, ask: Option<&str>) -> Value {
    let mut args = json!({ "card": "TRAVEL_CARD", "field": field, "node": MACHINE, "target": "T1" });
    if let Some(ask) = ask {
        args["ask"] = json!(ask);
    }
    args
}

fn login_fill(field: &str, ask: Option<&str>) -> Value {
    let mut args = json!({ "login": "GH_LOGIN", "field": field, "node": MACHINE, "target": "T1" });
    if let Some(ask) = ask {
        args["ask"] = json!(ask);
    }
    args
}

const LOCKED: &str = "the vault is locked with a password";

/// Off, which it is unless the owner turns it on, nothing of the vault is
/// changed: grants fill, codes are given, jobs have their keys, lists and
/// the workspace say nothing of it, and nothing about it may be asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_the_vault_is_as_it_was() {
    let h = start_hub_with("vp-off", false).await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut node = machine(&h).await;
    assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", card_fill("card_number", None)).await.as_deref(), Ok(PAN), "a blanket grant");
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("password", None)).await.as_deref(), Ok("hunter2-correct"));
    let mut agent = h.thread(&thread);
    for _ in 0..2 {
        let code = agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP" })).expect("a code");
        assert_eq!(code["output"]["code"].as_str().map(str::len), Some(6), "{code}");
    }
    let list = h.list(None);
    assert!(list.get("vault_locked").is_none() && listed(&list, "TRAVEL_CARD")["meta"]["last4"] == "4242", "{list}");
    let own = read(&mut agent, json!({}));
    assert!(own.get("vault_locked").is_none() && listed(&own, "TRAVEL_CARD")["policy"]["mode"] == "blanket", "{own}");
    assert!(h.workspace().get("vault_lock").is_none(), "nothing is written where nothing is set");

    // Not offered on this hub: none may be set, by a command or a link.
    assert!(h.refused("vault.password_enable", json!({ "password": PASSWORD })).await.contains("does not offer"));
    assert!(h.refused("secret.intake_link", json!({ "mode": "vault_password_setup" })).await.contains("does not offer"));
    assert!(h.refused("vault.settings_unlock", json!({ "password": PASSWORD })).await.contains("no Vault password is on"));
    assert!(raise(&mut agent, unlock_part("TRAVEL_CARD", "card_fill")).unwrap_err().contains("no Vault password is on"));
    let status = h.output("vault.lock_status", json!({})).await;
    assert_eq!((status["enabled"].as_bool(), status["channels_may_unlock"].as_bool()), (Some(false), Some(true)), "{status}");

    // A spend is approved with a plain yes, as ever.
    let ask = raise(&mut agent, spend(25000)).unwrap();
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "web" })).await.expect("approved");
    node.close().await;
    h.hub.stop().await;
}

/// Turned on, each vault item is locked and what the hub signs in with is
/// not; it holds across a restart; and, off again, all is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_every_item_is_locked_and_what_the_hub_runs_on_is_not() {
    let h = start_hub("vp-enable").await;
    let (project, _) = h.project_and_thread();
    h.stocked(&project).await;
    let mut member = h.client();
    // Kept under names the owner chose, and signed in with by the hub.
    h.hub.keys.put_secret("git:ana", "git-token-0123456789", T0).unwrap();
    member.done("git_account.add", json!({ "forge": "github", "login": "ana", "sign_in": { "kind": "app", "secret_ref": "git:ana" } }));
    h.hub.keys.put_secret("api:acme", "provider-key-0123", T0).unwrap();
    // Named so before the hub kept `lease:` names for itself.
    h.hub.keys.put_secret("lease:flat", "a-door-code-0123", T0).unwrap();

    for bad in ["", "short", "        "] {
        assert!(h.refused("vault.password_enable", json!({ "password": bad })).await.contains("a Vault password is"), "{bad:?}");
    }
    assert!(!h.hub.keys.vault_lock_on());
    let on = h.output("vault.password_enable", json!({ "password": PASSWORD })).await;
    assert_eq!(on["migrated"], 4, "{on}");
    assert_eq!(on["exempt_count"], 2, "the Git account's key, left for the hub to sign in with, and the one named as a lease: {on}");
    assert!(on.get("record_behind").is_none(), "{on}");
    let open = h.list(on["settings_token"].as_str());
    assert_eq!((&listed(&open, "git:ana")["lock_exempt"], &listed(&open, "TRAVEL_CARD")["lock_exempt"]), (&json!(true), &json!(false)), "{open}");
    assert_eq!(listed(&open, "lease:flat")["lock_exempt"], json!(true), "{open}");
    assert_eq!(on["settings_expires_at"], T0 + 15 * MINUTE);
    let recovery = on["recovery_key"].as_str().unwrap().to_owned();
    assert!(recovery.starts_with("PRK1-") && recovery.len() == 69, "{recovery}");
    assert_eq!(h.workspace()["vault_lock"], json!({ "enabled": true, "channels_may_unlock": true }));
    assert!(h.refused("vault.password_enable", json!({ "password": PASSWORD })).await.contains("on already"));

    // The hub's own way of reading one reads none of them, whole or sealed.
    for name in ["TRAVEL_CARD", "GH_LOGIN", "OPS_TOTP", "DEPLOY_KEY"] {
        assert!(h.hub.keys.test_secret(name).is_none(), "{name}");
    }
    assert_eq!(h.hub.keys.test_secret("git:ana").unwrap().0, "git-token-0123456789", "a Git account signs in with it");
    assert_eq!(h.hub.keys.test_secret("api:acme").unwrap().0, "provider-key-0123");

    // Nothing told once, nor any value, is anywhere in its files.
    for secret in [PASSWORD, recovery.as_str(), PAN, API_KEY, SEED, "hunter2-correct"] {
        assert_eq!(on_disk(&h.data, secret), Vec::<String>::new(), "{secret} is on disk");
    }

    // Still locked after a restart, and offered even where it is no longer
    // turned on for new ones, so it can always be opened.
    let mut h = h;
    h.config.features_override = Some("-vault_password".into());
    let h = h.again().await;
    assert!(h.hub.keys.vault_lock_on() && h.hub.keys.test_secret("TRAVEL_CARD").is_none());
    assert_eq!(pill_hub::vault_unlock::advertised(vec![VAULT_PASSWORD_FEATURE.into()], &h.config, &h.hub.keys), [VAULT_PASSWORD_FEATURE], "said once");
    assert_eq!(pill_hub::vault_unlock::advertised(Vec::new(), &h.config, &h.hub.keys), [VAULT_PASSWORD_FEATURE]);
    assert!(h.refused("vault.password_disable", json!({ "password": "not the password" })).await.contains("not the Vault password"));
    assert!(h.hub.keys.vault_lock_on());
    let off = h.output("vault.password_disable", json!({ "recovery_key": recovery.to_lowercase().replace('-', " ") })).await;
    assert_eq!((off["ok"].as_bool(), off["migrated"].as_u64()), (Some(true), Some(4)), "{off}");
    assert_eq!(h.hub.keys.test_secret("DEPLOY_KEY").unwrap().0, API_KEY);
    assert!(h.hub.keys.test_secret("TRAVEL_CARD").unwrap().0.contains(PAN));
    assert!(h.workspace().get("vault_lock").is_none());
    assert_eq!(listed(&h.list(None), "TRAVEL_CARD")["policy"]["projects"][&project]["mode"], "blanket", "its grants were only paused");
    h.hub.stop().await;
}

/// The password and what it opens are the owner's alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_never_sets_uses_or_looks_at_the_password() {
    let h = start_hub("vp-owner").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    for (name, args) in [
        ("vault.lock_status", json!({})),
        ("vault.password_enable", json!({ "password": PASSWORD })),
        ("vault.password_change", json!({ "current_password": PASSWORD, "new_password": "another password" })),
        ("vault.password_disable", json!({ "password": PASSWORD })),
        ("vault.password_set_options", json!({ "channels_may_unlock": false, "settings_token": token })),
        ("vault.settings_unlock", json!({ "password": PASSWORD })),
        ("vault.settings_lock", json!({})),
        ("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })),
        ("vault.replace_secret_for_ask", json!({ "ask": ask, "part": "u", "secret": API_KEY, "password": PASSWORD })),
    ] {
        assert!(agent.cmd(name, args).is_err(), "{name} from a thread");
    }
    // Nor does Settings' token serve one.
    let asked = agent.ask(json!({ "do": "read", "name": "secrets.list", "args": { "settings_token": token } }));
    assert_ne!(asked["ok"], true, "{asked}");
    // Said of its own word, "it came with the password" is refused.
    let forged = h.refused("ask.answer", json!({ "ask": ask, "part": "u", "value": { "kind": "yes" }, "through": "vault_password" })).await;
    assert!(forged.contains("locked with a password"), "{forged}");
    let plain = h.refused("ask.answer", json!({ "ask": ask, "part": "u", "value": { "kind": "yes" }, "through": "web" })).await;
    assert!(plain.contains("locked with a password"), "{plain}");
    assert!(said(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask }))).contains(LOCKED));
    h.hub.stop().await;
}

/// Five wrong ones in a row, and each next waits longer; the right one,
/// or the recovery key, starts it over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_passwords_wait_longer_each_time() {
    let h = start_hub("vp-guess").await;
    let (recovery, _) = h.enable().await;
    for _ in 0..4 {
        assert_eq!(h.refused("vault.settings_unlock", json!({ "password": "a wrong password" })).await, "that is not the Vault password");
    }
    let bad_key = recovery.replacen("PRK1-", "PRK1-ZZZZ-", 1);
    assert_eq!(h.refused("vault.settings_unlock", json!({ "recovery_key": bad_key })).await, "that is not the recovery key", "counted with the rest");
    let wait = h.refused("vault.settings_unlock", json!({ "password": PASSWORD })).await;
    assert_eq!(wait, "too many wrong passwords: try again in 1 seconds", "the right one waits too");
    h.clock.advance(1_000);
    assert_eq!(h.refused("vault.password_disable", json!({ "password": "a wrong password" })).await, "that is not the Vault password", "one count for every way in");
    assert!(h.refused("vault.settings_unlock", json!({ "password": PASSWORD })).await.contains("in 2 seconds"));
    h.clock.advance(2_000);
    h.output("vault.settings_unlock", json!({ "recovery_key": recovery })).await;
    assert_eq!(h.refused("vault.settings_unlock", json!({ "password": "a wrong password" })).await, "that is not the Vault password");
    h.output("vault.settings_unlock", json!({ "password": PASSWORD })).await;
    // One of the two, never both or neither.
    assert!(h.refused("vault.settings_unlock", json!({ "password": PASSWORD, "recovery_key": recovery })).await.contains("not both"));
    assert!(h.refused("vault.settings_unlock", json!({})).await.contains("give the Vault password"));

    // Sent all at once, tries get no more than the wait allows.
    h.clock.advance(HOUR);
    let tries = (0..24).map(|_| {
        let (way, owner) = (h.hub.way.clone(), Actor::Member { member: h.owner.clone() });
        tokio::spawn(async move { way.send(owner, None, "vault.settings_unlock", json!({ "password": "a wrong password" }), vec![]).await.map(|_| ()).map_err(|err| why(&err)) })
    });
    let mut tried = 0;
    for one in tries.collect::<Vec<_>>() {
        if one.await.unwrap() == Err("that is not the Vault password".into()) {
            tried += 1;
        }
    }
    assert!((5..=6).contains(&tried), "{tried} of 24 were tried");
    h.hub.stop().await;
}

/// Kept while the vault is locked, an item is locked with the rest, with
/// nothing opened: typed in a form, answered to an ask, over the local
/// socket, or pulled from a password manager.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_kept_while_locked_is_locked() {
    let h = start_hub("vp-write").await;
    let (_, thread) = h.project_and_thread();
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    // A form's.
    let link = h.output("secret.intake_link", json!({ "name": "FORM_KEY", "secret_kind": "api_key" })).await;
    assert!(h.answer(submit(&token_of(link["url"].as_str().unwrap()), "form-value-0123")).await.ok);
    // An ask's, pasted in Inbox; then written over, still locked; then
    // picked for another ask with nothing opened.
    let part = |name: &str| json!({ "id": "k", "kind": "secret", "name": name, "what": "The key for the deploy", "secret_kind": "api_key" });
    let given = |ask: &str, value: Value| json!({ "ask": ask, "part": "k", "value": value, "through": "web" });
    let ask = raise(&mut agent, part("ASKED_KEY")).unwrap();
    h.send("ask.answer", given(&ask, json!({ "kind": "given", "secret": "asked-value-0123" }))).await.expect("kept");
    let ask = raise(&mut agent, part("ASKED_KEY")).unwrap();
    assert!(matches!(h.send("ask.answer", given(&ask, json!({ "kind": "given", "secret": "x-0123456789" }))).await, Err(Rejected::SecretExists { .. })));
    h.send("ask.answer", given(&ask, json!({ "kind": "given", "secret": "second-value-0123", "replace": true }))).await.expect("written over");
    let ask = raise(&mut agent, part("OTHER_KEY")).unwrap();
    h.send("ask.answer", given(&ask, json!({ "kind": "given", "saved": "ASKED_KEY" }))).await.expect("picked by its name");
    // The local socket's.
    let mut member = h.client();
    assert_eq!(member.ask(json!({ "do": "secret", "name": "SOCKET_KEY", "value": "socket-value-0123" }))["ok"], true);
    for change in [json!({ "do": "secret", "name": "SOCKET_KEY", "value": "x-0123456789" }), json!({ "do": "secret", "name": "SOCKET_KEY", "drop": true })] {
        assert!(member.ask(change).to_string().contains("locked by the Vault password"), "never written over or let go unseen");
    }
    // Settings', only where it is unlocked.
    let save = |token: Option<&str>| {
        let mut args = json!({ "name": "SAVED_KEY", "kind": "api_key", "value": "saved-value-0123" });
        if let Some(token) = token {
            args["settings_token"] = json!(token);
        }
        args
    };
    assert!(h.refused("secret.save", save(None)).await.contains("Settings' Vault is locked"));
    assert!(h.refused("secret.save", save(Some("vsu_nope"))).await.contains("Settings' Vault is locked"));
    h.send("secret.save", save(Some(&token))).await.expect("kept");
    for name in ["FORM_KEY", "ASKED_KEY", "SOCKET_KEY", "SAVED_KEY"] {
        assert!(h.hub.keys.test_secret(name).is_none(), "{name} is not locked");
    }
    assert!(h.refused("secret.delete", json!({ "name": "SAVED_KEY" })).await.contains("Settings' Vault is locked"));
    h.send("secret.delete", json!({ "name": "SAVED_KEY", "settings_token": token })).await.expect("let go");

    // Each opens as it was kept, once the lock is off.
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    for (name, value) in [("FORM_KEY", "form-value-0123"), ("ASKED_KEY", "second-value-0123"), ("SOCKET_KEY", "socket-value-0123")] {
        assert_eq!(h.hub.keys.test_secret(name).unwrap().0, value);
    }
    h.hub.stop().await;
}

/// The heart of it: with a grant or none, a use waits for the owner's
/// password, and one unlock is one use, by its own thread, of its own item,
/// in its own way, within four hours.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_is_one_threads_one_use_for_four_hours() {
    let h = start_hub("vp-lease").await;
    let (project, thread) = h.project_and_thread();
    let elsewhere = h.client().created("thread.create", json!({ "project": project, "title": "Another" }));
    h.stocked(&project).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    let code = |ask: Option<&str>| match ask {
        Some(ask) => json!({ "name": "OPS_TOTP", "ask": ask }),
        None => json!({ "name": "OPS_TOTP" }),
    };
    assert!(said(agent.cmd("secret.totp_code", code(None))).contains(LOCKED), "a code the thread reached freely before");
    // Nor on the owner's own word outside an ask.
    assert!(h.refused("secret.totp_code", code(None)).await.contains(LOCKED));

    let unlock = |ask: &str| json!({ "ask": ask, "part": "u", "password": PASSWORD });
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    assert!(said(agent.cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED), "asked, not answered");
    assert!(h.refused("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": "a wrong password" })).await.contains("not the Vault password"));
    let given = h.output("vault.unlock_for_ask", unlock(&ask)).await;
    assert_eq!(given["unlocked_until"], T0 + 4 * HOUR, "{given}");
    assert!(said(h.thread(&elsewhere).cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED), "another thread's");
    let first = agent.cmd("secret.totp_code", code(Some(&ask))).expect("its one code");
    assert_eq!(first["output"]["code"].as_str().map(str::len), Some(6));
    assert!(said(agent.cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED), "once");
    assert!(h.refused("vault.unlock_for_ask", unlock(&ask)).await.contains("no open part"), "answered already");

    // The record holds that it was given, and nothing of what.
    let row = h.client().ask_row(&ask).to_string();
    assert!(row.contains("vault_password") && !row.contains(PASSWORD) && !row.contains(SEED), "{row}");

    // Unused, it lasts just short of four hours, and no longer.
    for (wait, good) in [(4 * HOUR - 1, true), (4 * HOUR, false)] {
        let ask = raise(&mut agent, unlock_part("OPS_TOTP", "use")).unwrap();
        h.output("vault.unlock_for_ask", unlock(&ask)).await;
        h.clock.advance(wait);
        assert_eq!(agent.cmd("secret.totp_code", code(Some(&ask))).is_ok(), good, "after {wait} ms");
    }

    // Said no to, withdrawn, or its yes taken back, it unlocks nothing.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    let no = h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "deny": true })).await;
    assert!(no.get("unlocked_until").is_none(), "{no}");
    assert!(agent.cmd("secret.totp_code", code(Some(&ask))).is_err());
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.output("vault.unlock_for_ask", unlock(&ask)).await;
    h.send("ask.take_back", json!({ "ask": ask, "part": "u" })).await.expect("taken back");
    assert!(said(agent.cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED));
    let asked = agent
        .cmd("ask.raise", json!({ "title": "The vault", "context": "The booking needs an item the owner keeps locked in the vault.", "parts": [unlock_part("OPS_TOTP", "totp"), { "id": "q", "kind": "text", "question": "Which seat?" }] }))
        .expect("raised");
    let ask = asked["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.output("vault.unlock_for_ask", unlock(&ask)).await;
    h.send("ask.withdraw", json!({ "ask": ask })).await.expect("withdrawn, still open for its other part");
    assert!(said(agent.cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED));

    // Turned off since it was asked, an open one takes a plain yes, and the
    // item is as free as it was; turned on again, that yes opens nothing.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert!(h.refused("vault.unlock_for_ask", unlock(&ask)).await.contains("answer the ask itself"));
    h.send("ask.answer", json!({ "ask": ask, "part": "u", "value": { "kind": "yes" }, "through": "web" })).await.expect("a plain yes");
    assert!(agent.cmd("secret.totp_code", code(None)).is_ok());
    h.enable().await;
    assert!(said(agent.cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED));

    // A restart forgets every unlock.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.output("vault.unlock_for_ask", unlock(&ask)).await;
    drop(agent);
    let h = h.again().await;
    assert!(said(h.thread(&thread).cmd("secret.totp_code", code(Some(&ask)))).contains(LOCKED));
    h.hub.stop().await;
}

/// An ask that could never be used is refused as it is raised, in the same
/// words for an item not kept and one its asker may not know of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_is_asked_only_for_what_its_thread_could_use() {
    let h = start_hub("vp-raise").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.send("secret.save", json!({ "name": "PIN_PAD", "kind": "custom", "value": r#"{"fields":{"pin":"0000"}}"# })).await.expect("kept");
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    for (secret, action, says) in [
        ("NO_SUCH", "use", "nothing is kept"),
        ("api:acme", "use", "nothing is kept"),
        ("TRAVEL_CARD", "totp", "no `totp` use"),
        ("DEPLOY_KEY", "card_fill", "no `card_fill` use"),
        ("PIN_PAD", "use", "custom secret"),
        ("TRAVEL_CARD", "explode", "unknown variant"),
    ] {
        let refused = raise(&mut agent, unlock_part(secret, action)).expect_err(secret);
        assert!(refused.contains(says), "{secret} {action}: {refused}");
    }
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false, "settings_token": token })).await.expect("hidden");
    let (hidden, missing) = (raise(&mut agent, unlock_part("TRAVEL_CARD", "use")).unwrap_err(), raise(&mut agent, unlock_part("NO_SUCH", "use")).unwrap_err());
    assert_eq!(hidden.replace("TRAVEL_CARD", "X"), missing.replace("NO_SUCH", "X"));
    assert!(raise(&mut agent, json!({ "id": "u", "kind": "vault_unlock", "secret": "GH_LOGIN" })).unwrap_err().contains("reason"));
    h.hub.stop().await;
}

/// A card's purchase is one yes: the spend approved and the card unlocked
/// with the password in one step, for one checkout's fields.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spend_and_its_card_are_one_yes_and_one_checkout() {
    let h = start_hub("vp-spend").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", card_fill("card_number", None)).await.unwrap_err().contains(LOCKED), "its blanket grant waits");

    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, spend(25000)).unwrap();
    let plain = h.refused("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "web" })).await;
    assert!(plain.contains("locked with a password"), "no yes without it: {plain}");
    let many = h.refused("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": "pay", "value": { "kind": "yes" } }], "through": "web" })).await;
    assert!(many.contains("locked with a password"), "{many}");
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "pay", "password": PASSWORD })).await;
    assert_eq!(h.client().ask_row(&ask)["state"], "answered");

    // Held to its amount, and refused where nothing could be filled: none
    // of that uses it up.
    let mut over = card_fill("card_number", Some(&ask));
    over["amount_minor"] = json!(30000);
    over["currency"] = json!("EUR");
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", over).await.unwrap_err().contains("approved 25000 EUR"));
    let mut untargeted = card_fill("card_number", Some(&ask));
    untargeted.as_object_mut().unwrap().remove("target");
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", untargeted).await.unwrap_err().contains("target"));
    // Hours later, still one checkout: ten fields, not one more.
    h.clock.advance(3 * HOUR);
    for (field, value) in [("card_number", PAN), ("card_expiry", "12/30"), ("card_cvv", "987"), ("cardholder", "A Member")] {
        assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", card_fill(field, Some(&ask))).await.as_deref(), Ok(value), "{field}");
    }
    for _ in 0..6 {
        filled(&h, &mut node, &thread, "secret.card_fill", card_fill("card_cvv", None)).await.expect("with or without its ask named");
    }
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", card_fill("card_cvv", Some(&ask))).await.unwrap_err().contains(LOCKED), "the eleventh");

    // A no is a no, with no password.
    let ask = raise(&mut agent, spend(100)).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "pay", "deny": true })).await;
    assert_eq!(h.client().ask_row(&ask)["parts"][0]["answer"]["value"]["kind"], "no");
    node.close().await;
    h.hub.stop().await;
}

/// A login's fill and its code are two uses, each with its own unlock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_is_filled_for_one_sign_in_and_its_code_is_another_use() {
    let h = start_hub("vp-login").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    assert!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("password", None)).await.unwrap_err().contains(LOCKED));
    let ask = raise(&mut agent, unlock_part("GH_LOGIN", "login_fill")).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
    assert!(said(agent.cmd("secret.totp_code", json!({ "name": "GH_LOGIN", "ask": ask }))).contains(LOCKED), "another use of the same item");
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("username", Some(&ask))).await.as_deref(), Ok("me"));
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("password", Some(&ask))).await.as_deref(), Ok("hunter2-correct"));
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("totp", Some(&ask))).await.map(|code| code.len()), Ok(6), "its code typed is the same sign-in");
    let ask = raise(&mut agent, unlock_part("GH_LOGIN", "totp")).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
    assert!(agent.cmd("secret.totp_code", json!({ "name": "GH_LOGIN", "ask": ask })).is_ok());
    assert!(agent.cmd("secret.totp_code", json!({ "name": "GH_LOGIN", "ask": ask })).is_err());
    node.close().await;
    h.hub.stop().await;
}

/// A thread started on the machine, so its jobs run there.
async fn worker(member: &mut Client, node: &mut StandIn, project: &str) -> ThreadId {
    let thread = member.created("thread.create", json!({ "title": "Deployer", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    member.done("thread.send", json!({ "thread": thread, "text": "Deploy it" }));
    let turn: StartTurn = node.until("a turn", |frame| match frame { HubFrame::StartTurn(turn) if turn.thread == tid => Some(turn.clone()), _ => None }).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    tid
}

/// A job is given a locked key only on the owner's unlock, used up by that
/// one job, and what it prints of it is hidden; two jobs at once share none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_uses_up_its_unlock_and_never_prints_it() {
    let h = start_hub("vp-job").await;
    let mut node = machine(&h).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Deploys", json!({ "harness": "a-harness" }));
    h.stocked(&project).await;
    let thread = worker(&mut member, &mut node, &project).await;
    let start = json!({ "thread": thread, "command": "deploy", "secrets": { "KEY": "DEPLOY_KEY", "SAME_KEY": "DEPLOY_KEY" } });
    // Off, a job has its key as ever.
    let job = member.created("job.start", start.clone());
    let env = node.until("the job", |frame| if let HubFrame::RunJob(run) = frame { (run.job.as_str() == job).then(|| run.env.clone()) } else { None }).await;
    assert_eq!(env.get("KEY").map(String::as_str), Some(API_KEY));

    h.enable().await;
    let output = |member: &mut Client, job: &str| member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))["result"].clone();
    let refused = |member: &mut Client, job: &str| {
        let row = wait("the job's end", SOON, || Some(output(member, job)).filter(|o| o["state"] == "failed"));
        row["reason"].as_str().unwrap_or_default().to_owned()
    };
    let job = member.created("job.start", start.clone());
    assert!(refused(&mut member, &job).contains(LOCKED));

    let mut agent = h.thread(thread.as_str());
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
    // Two at once: one is given it, whichever is first.
    let jobs = [member.created("job.start", start.clone()), member.created("job.start", start.clone())];
    let (ran, env) = node.until("the job", |frame| if let HubFrame::RunJob(run) = frame { Some((run.job.clone(), run.env.clone())) } else { None }).await;
    assert_eq!((env.get("KEY").map(String::as_str), env.get("SAME_KEY").map(String::as_str)), (Some(API_KEY), Some(API_KEY)), "under each name it asked");
    let other = jobs.iter().find(|job| job.as_str() != ran.as_str()).unwrap();
    assert!(refused(&mut member, other).contains(LOCKED));
    for out in [JobOutKind::Started, JobOutKind::Printed { stream: JobStream::Stdout, text: format!("using {API_KEY}\n") }, JobOutKind::Ended { exit_code: Some(0), stopped: false }] {
        node.send(&NodeFrame::JobOut(JobOut { job: ran.clone(), out })).await;
    }
    let read = wait("the job's end", SOON, || Some(output(&mut member, ran.as_str())).filter(|o| o["state"] == "done"));
    assert!(read.to_string().contains("using ") && !read.to_string().contains(API_KEY), "{read}");
    node.close().await;
    h.hub.stop().await;
}

/// Running when the hub restarts, a job given a locked key is shown no
/// more of what it prints: the hub cannot tell the key any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_outliving_a_restart_is_shown_nothing_more() {
    let h = start_hub("vp-job-restart").await;
    let mut node = machine(&h).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Deploys", json!({ "harness": "a-harness" }));
    h.stocked(&project).await;
    let thread = worker(&mut member, &mut node, &project).await;
    h.enable().await;
    let mut agent = h.thread(thread.as_str());
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
    let job = member.created("job.start", json!({ "thread": thread, "command": "deploy", "secrets": { "KEY": "DEPLOY_KEY" } }));
    let ran = node.until("the job", |frame| if let HubFrame::RunJob(run) = frame { Some(run.job.clone()) } else { None }).await;
    node.send(&NodeFrame::JobOut(JobOut { job: ran.clone(), out: JobOutKind::Started })).await;
    let state = |member: &mut Client| member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))["result"].clone();
    wait("the job, running", SOON, || Some(state(&mut member)).filter(|o| o["state"] == "running"));
    node.close().await;
    drop((member, agent));
    let h = h.again().await;
    let mut node = machine(&h).await;
    for out in [JobOutKind::Printed { stream: JobStream::Stdout, text: format!("using {API_KEY}\n") }, JobOutKind::Ended { exit_code: Some(0), stopped: false }] {
        node.send(&NodeFrame::JobOut(JobOut { job: ran.clone(), out })).await;
    }
    let mut member = h.client();
    let read = wait("the job's end", SOON, || Some(state(&mut member)).filter(|o| o["state"] != "running"));
    assert!(!read.to_string().contains(API_KEY), "{read}");
    node.close().await;
    h.hub.stop().await;
}

/// Locked, Settings is told nothing of the vault, not even how much is in
/// it; unlocked on one screen, that screen alone reads and changes it,
/// until it is locked or 15 minutes pass unused. It unlocks no thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_shows_the_vault_only_where_it_is_unlocked() {
    let h = start_hub("vp-settings").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, first) = h.enable().await;
    let locked = h.list(None);
    assert_eq!((&locked["vault_locked"], &locked["items"], &locked["secrets"], &locked["total"]), (&json!(true), &json!([]), &json!([]), &json!(0)));
    for hidden in ["TRAVEL_CARD", "4242", "GH_LOGIN", "github", "visa"] {
        assert!(!locked.to_string().contains(hidden), "{hidden}: {locked}");
    }
    assert_eq!(h.list(Some("vsu_nope"))["vault_locked"], true);
    // Picking a saved one for an ask, by its name alone.
    let ask = h.send("ask.raise", json!({ "title": "A card", "parts": [{ "id": "c", "kind": "secret", "name": "NEW_CARD", "what": "The card bookings are paid with", "secret_kind": "card" }] })).await.expect("raised");
    let pill_proto::Output::Raised { ask } = ask.output else { unreachable!() };
    let pick = read(&mut h.client(), json!({ "ask": ask.id, "part": "c" }));
    assert_eq!(listed(&pick, "TRAVEL_CARD"), json!({ "name": "TRAVEL_CARD", "version": 1, "kind": "card", "label": "The card", "reachable": true }), "{pick}");
    assert!(!pick.to_string().contains("4242") && !pick.to_string().contains("github.com"), "{pick}");
    let pick = read(&mut h.client(), json!({ "ask": ask.id, "part": "c", "settings_token": first }));
    assert_eq!(listed(&pick, "TRAVEL_CARD")["meta"]["last4"], "4242");
    let names = h.client().ask(json!({ "do": "secrets" }));
    assert!(!names.to_string().contains("TRAVEL_CARD"), "{names}");
    // Whether it is locked not read, it may be: neither told of nor changed.
    let read_again = not_read(&h, "secret", "vault_sealed", ("name", "TRAVEL_CARD"));
    let names = h.client().ask(json!({ "do": "secrets" }));
    assert!(names["ok"] == true && !names.to_string().contains("TRAVEL_CARD"), "{names}");
    for change in [json!({ "do": "secret", "name": "TRAVEL_CARD", "value": "x-0123456789" }), json!({ "do": "secret", "name": "TRAVEL_CARD", "drop": true })] {
        let refused = h.client().ask(change);
        assert!(refused["ok"] == false && refused.to_string().contains("keys.db"), "{refused}");
    }
    read_again();

    let open = h.list(Some(&first));
    assert_eq!((&open["vault_locked"], &listed(&open, "TRAVEL_CARD")["meta"]["last4"]), (&json!(false), &json!("4242")), "{open}");
    assert!(!open.to_string().contains(PAN));
    // It serves no thread, whose own use still waits.
    assert!(said(h.thread(&thread).cmd("secret.totp_code", json!({ "name": "OPS_TOTP" }))).contains(LOCKED));

    // Used, it stays open; looked at, it does not; left 15 minutes, it is
    // locked.
    h.clock.advance(14 * MINUTE);
    assert_eq!(h.list(Some(&first))["vault_locked"], false);
    h.clock.advance(14 * MINUTE);
    let status = h.output("vault.lock_status", json!({ "settings_token": first })).await;
    assert_eq!((status["settings_unlocked"].as_bool(), status["settings_expires_at"].as_i64()), (Some(true), Some(T0 + 29 * MINUTE)), "{status}");
    h.clock.advance(MINUTE);
    assert_eq!(h.list(Some(&first))["vault_locked"], true);

    // Locked by hand, on one screen or all.
    let unlock = json!({ "password": PASSWORD });
    let (a, b) = (h.output("vault.settings_unlock", unlock.clone()).await, h.output("vault.settings_unlock", unlock).await);
    let (a, b) = (a["settings_token"].as_str().unwrap(), b["settings_token"].as_str().unwrap());
    h.output("vault.settings_lock", json!({ "settings_token": a })).await;
    assert_eq!((h.list(Some(a))["vault_locked"].clone(), h.list(Some(b))["vault_locked"].clone()), (json!(true), json!(false)));
    // The switch for links on a channel is Settings' too.
    assert!(h.refused("vault.password_set_options", json!({ "channels_may_unlock": false })).await.contains("Settings' Vault is locked"));
    h.output("vault.password_set_options", json!({ "channels_may_unlock": false, "settings_token": b })).await;
    assert_eq!(h.workspace()["vault_lock"], json!({ "enabled": true, "channels_may_unlock": false }));
    h.output("vault.settings_lock", json!({})).await;
    assert_eq!(h.list(Some(b))["vault_locked"], true);
    h.hub.stop().await;
}

/// A thread is told what each item is, that it is locked, and that no
/// grant uses it now: enough to ask for the right one at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_is_told_what_is_there_and_that_it_is_locked() {
    let h = start_hub("vp-thread-list").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let list = read(&mut h.thread(&thread), json!({}));
    assert_eq!(list["vault_locked"], true, "{list}");
    assert!(list["next"].as_str().unwrap().contains("vault_unlock"), "{list}");
    let (card, login, code) = (listed(&list, "TRAVEL_CARD"), listed(&list, "GH_LOGIN"), listed(&list, "OPS_TOTP"));
    assert_eq!((&card["kind"], &card["meta"]["brand"], &card["meta"]["last4"], &card["meta"]["exp_year"]), (&json!("card"), &json!("visa"), &json!("4242"), &json!(2030)));
    assert_eq!((&login["meta"]["username"], &login["meta"]["urls"][0], &login["label"]), (&json!("me"), &json!("https://github.com/"), &json!("The password")));
    assert_eq!(code["kind"], "totp");
    for item in [&card, &login, &code] {
        assert_eq!(item["policy"]["mode"], "ask_each_time", "{item}");
    }
    for never in [PAN, "987", "hunter2", SEED, API_KEY] {
        assert!(!list.to_string().contains(never), "{never}");
    }
    h.hub.stop().await;
}

/// The password managers these tests sync with, in the one registry this
/// program has: one read whole, one fetched from at each use.
fn managers() -> &'static (MemoryAdapter, MemoryAdapter) {
    static MANAGERS: std::sync::OnceLock<(MemoryAdapter, MemoryAdapter)> = std::sync::OnceLock::new();
    MANAGERS.get_or_init(|| {
        let both = (MemoryAdapter::new(VaultProvider::Bitwarden), MemoryAdapter::new(VaultProvider::OnePassword));
        let mut registry = pill_vault_sync::ProviderRegistry::with_defaults();
        registry.register(Box::new(both.0.clone()));
        registry.register(Box::new(both.1.clone()));
        pill_hub::vault_sync::set_hub_registry_for_tests(registry);
        both
    })
}

/// The owner's assistant thread, made by an assistant line.
fn assistant_thread(h: &Hubbed) -> String {
    let mut member = h.client();
    member.harness("a-harness");
    member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    h.workspace()["assistant_thread"].as_str().expect("an assistant thread").to_owned()
}

/// On a channel, the password goes into a one-use E2EE form, never the
/// chat: right, it answers the ask and unlocks its item; wrong three
/// times, the link is spent; no is said with no password.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_link_takes_the_password_for_one_ask() {
    let h = start_hub("vp-link").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, settings) = h.enable().await;
    let mut agent = h.thread(&thread);
    let mut mine = h.thread(&assistant);
    let link = |client: &mut Client, ask: &str, part: &str| client.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": part })).map(|made| token_of(made["output"]["url"].as_str().unwrap()));
    let get = |token: &str| SecretIntake::GetSpec { token: token.to_owned(), hub_key: None };

    // The asking thread's own, right the first time.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    let token = link(&mut agent, &ask, "u").expect("a link");
    let spec = h.answer(get(&token)).await.spec.unwrap();
    assert_eq!((spec.mode, spec.name.as_str(), spec.action.map(|a| a.as_str()), spec.target.as_deref(), spec.attempts_remaining), (SecretIntakeMode::VaultUnlock, "OPS_TOTP", Some("totp"), Some("airline.example.com"), Some(3)));
    assert_eq!((spec.secret_kind, spec.what.as_str()), (SecretKind::Totp, "Finish the booking"));
    let done = h.answer(submit(&token, PASSWORD)).await;
    assert_eq!(done.kept.expect("unlocked").unlocked_until, Some(T0 + 4 * HOUR));
    assert!(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask })).is_ok());
    assert_eq!(h.answer(submit(&token, PASSWORD)).await.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED), "once");

    // The assistant's, for another thread's spend: shown its amount and its
    // card; two wrong, the third right.
    let ask = raise(&mut agent, spend(25000)).unwrap();
    let token = link(&mut mine, &ask, "pay").expect("the assistant brings it to the owner");
    let spec = h.answer(get(&token)).await.spec.unwrap();
    assert_eq!((spec.amount, spec.currency.as_deref(), spec.card_label.as_deref(), spec.requester.as_str()), (Some(25000), Some("EUR"), Some("Visa 4242"), "Your assistant"));
    for left in [2, 1] {
        let wrong = h.answer(submit(&token, "a wrong password")).await;
        assert!(!wrong.ok && wrong.error.as_deref().is_some_and(|e| e.contains("not the Vault password") && e.contains(&left.to_string())), "{wrong:?}");
        assert_eq!(wrong.spec.unwrap().attempts_remaining, Some(left));
    }
    assert!(h.answer(submit(&token, PASSWORD)).await.ok);
    assert_eq!(h.client().ask_row(&ask)["parts"][0]["answer"]["value"]["kind"], "yes");

    // Three wrong: spent, the ask as open as it was.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    let token = link(&mut agent, &ask, "u").unwrap();
    for _ in 0..3 {
        assert!(!h.answer(submit(&token, "a wrong password")).await.ok);
    }
    h.clock.advance(MINUTE);
    assert_eq!(h.answer(submit(&token, PASSWORD)).await.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED));
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    // A no needs none, and is the ask's answer.
    let token = link(&mut agent, &ask, "u").unwrap();
    let no = h.answer(SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload: Value::Null, deny: true, use_recovery_key: false }).await;
    assert!(no.kept.is_some_and(|kept| kept.denied && kept.unlocked_until.is_none()));
    assert_eq!(h.client().ask_row(&ask)["parts"][0]["answer"]["value"]["kind"], "no");
    // Answered since, a link says so and tries no password.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    let token = link(&mut agent, &ask, "u").unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "deny": true })).await;
    assert!(h.answer(submit(&token, PASSWORD)).await.error.is_some_and(|e| e.contains("no open part")));

    // Whose it is to make: never another thread's.
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    let elsewhere = h.client().created("thread.create", json!({ "project": project, "title": "Another" }));
    assert!(said(link(&mut h.thread(&elsewhere), &ask, "u").map(Value::String)).contains("its own ask"));
    // Kept to the app by the owner: none is made, and one made is not taken.
    let token = link(&mut agent, &ask, "u").unwrap();
    h.output("vault.password_set_options", json!({ "channels_may_unlock": false, "settings_token": settings })).await;
    assert!(said(link(&mut agent, &ask, "u").map(Value::String)).contains("Inbox alone"));
    let shown = h.answer(get(&token)).await;
    assert!(shown.spec.is_none() && shown.error.is_some_and(|e| e.contains("Inbox alone")), "nor does it show what it was for");
    for password in [PASSWORD, "a wrong password"] {
        let refused = h.answer(submit(&token, password)).await;
        assert!(refused.spec.is_none() && refused.error.is_some_and(|e| e.contains("Inbox alone")), "nor does a password sent on it");
    }
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
    h.hub.stop().await;
}

/// A sealed compartment's ask is answered in the app: the assistant makes
/// no link for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_link_carries_a_sealed_compartments_ask_out() {
    let h = start_hub("vp-sealed").await;
    let assistant = assistant_thread(&h);
    let mut member = h.client();
    let sealed = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    let project = member.created("project.create", json!({ "name": "A case" }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": sealed }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Draft" }));
    h.send("secret.save", json!({ "name": "CASE_KEY", "kind": "api_key", "value": API_KEY, "owner": format!("project:{project}") })).await.expect("kept");
    h.enable().await;
    let ask = raise(&mut h.thread(&thread), unlock_part("CASE_KEY", "secret_env")).expect("its own item");
    let refused = said(h.thread(&assistant).cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": "u" })));
    assert!(refused.contains("sealed"), "{refused}");
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
    h.hub.stop().await;
}

/// Someone who has only a channel sets the password up on a link: the
/// vault is locked, and the recovery key is on the form and nowhere else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_setup_link_sets_the_password_and_shows_the_recovery_key_once() {
    let h = start_hub("vp-setup-link").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let setup = json!({ "mode": "vault_password_setup" });
    assert!(said(h.thread(&thread).cmd("secret.intake_link", setup.clone())).contains("his own assistant"));
    let mut mine = h.thread(&assistant);
    let token = token_of(mine.cmd("secret.intake_link", setup.clone()).expect("a link")["output"]["url"].as_str().unwrap());
    let spare = token_of(mine.cmd("secret.intake_link", setup.clone()).expect("another")["output"]["url"].as_str().unwrap());
    let spec = h.answer(SecretIntake::GetSpec { token: token.clone(), hub_key: None }).await.spec.unwrap();
    assert_eq!((spec.mode, spec.attempts_remaining), (SecretIntakeMode::VaultPasswordSetup, None));
    let short = h.answer(submit(&token, "short")).await;
    assert!(short.error.is_some_and(|e| e.contains("at least 8")), "a short one leaves the link good");
    let done = h.answer(submit(&token, PASSWORD)).await;
    assert!(!format!("{done:?}").contains("PRK1-"), "never printed");
    let recovery = done.kept.unwrap().recovery_key.expect("told once").expose().to_owned();
    assert!(h.hub.keys.vault_lock_on() && h.hub.keys.test_secret("TRAVEL_CARD").is_none());
    assert_eq!(h.workspace()["vault_lock"]["enabled"], true);
    assert_eq!(h.answer(submit(&spare, "someone else's")).await.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED), "every other setup link is spent with it");
    assert!(said(mine.cmd("secret.intake_link", setup)).contains("on already"));
    assert_eq!(on_disk(&h.data, &recovery), Vec::<String>::new());
    h.output("vault.settings_unlock", json!({ "recovery_key": recovery })).await;

    // Off again, a link made then is spent by the password being set in
    // the app, and never comes back to life when that one is turned off.
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    let old = token_of(mine.cmd("secret.intake_link", json!({ "mode": "vault_password_setup" })).expect("a link")["output"]["url"].as_str().unwrap());
    h.enable().await;
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(h.answer(submit(&old, "someone else's")).await.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED));
    assert!(!h.hub.keys.vault_lock_on());
    h.hub.stop().await;
}

/// Inbox is told each time the password is turned on, changed or turned off,
/// from a link too, and nothing of a try that changed nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inbox_is_told_of_every_change_to_the_password() {
    let h = start_hub("vp-notices").await;
    let assistant = assistant_thread(&h);
    let (recovery, _) = h.enable().await;
    let on = "The Vault password was set in the app (17 March 2030, 17:46 UTC). If you were not shown a recovery key, make a new one in Settings → Vault.";
    assert_eq!(h.told().await, [on]);
    h.refused("vault.password_change", json!({ "current_password": "a wrong password", "new_password": "a second password" })).await;
    h.refused("vault.password_disable", json!({ "password": "a wrong password" })).await;
    assert_eq!(h.told().await, [on]);
    h.output("vault.password_change", json!({ "current_password": PASSWORD, "new_password": "a second password" })).await;
    let changed = "The Vault password was changed in the app (17 March 2030, 17:46 UTC)";
    assert_eq!(h.told().await, [on, changed]);
    let rotated = h.output("vault.password_change", json!({ "recovery_key": recovery, "new_password": "a third password", "rotate_recovery_key": true })).await;
    let both = "The Vault password and its recovery key were changed in the app (17 March 2030, 17:46 UTC). If you were not shown a recovery key, make a new one in Settings → Vault.";
    assert_eq!(h.told().await, [on, changed, both]);
    h.output("vault.password_disable", json!({ "password": "a third password" })).await;
    let off = "The Vault password was turned off in the app (17 March 2030, 17:46 UTC)";
    assert_eq!(h.told().await, [on, changed, both, off]);
    // Set again, on a link this time: another lock, told of anew.
    let link = h.thread(&assistant).cmd("secret.intake_link", json!({ "mode": "vault_password_setup" })).expect("a link");
    assert!(h.answer(submit(&token_of(link["output"]["url"].as_str().unwrap()), PASSWORD)).await.ok);
    let told = h.told().await;
    assert_eq!(told, [on, changed, both, off, "The Vault password was set on a link (17 March 2030, 17:46 UTC). If you were not shown a recovery key, make a new one in Settings → Vault."]);
    let next = rotated["recovery_key"].as_str().unwrap();
    assert!(told.iter().all(|text| ![recovery.as_str(), next, PASSWORD, "a third password"].iter().any(|secret| text.contains(secret))));
    h.hub.stop().await;
}

/// P2-1, on real lines: a password is set, and its line drops before it is
/// answered. The same command sent again, while the first still runs and
/// after, tells the one recovery key there is, and that key opens the vault.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recovery_key_outlives_the_line_that_asked_for_it() {
    use futures_util::{SinkExt, StreamExt};
    use pill_proto::client::{ClientFrame, FeedFrame};
    use pill_sync::codec::{decode, encode, Packing};
    use tokio_tungstenite::tungstenite::Message;
    let mut h = start_hub("vp-dropped").await;
    h.config.clients = Some("127.0.0.1:0".into());
    let h = h.again().await;
    let token = "a-phones-own-token-0123456789";
    h.client().created("device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest(token) }));
    let address = h.hub.clients.as_ref().expect("listening for clients").address();
    let enable = || async move {
        let (mut line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the clients' address");
        for frame in [json!({ "t": "hello", "token": token }), json!({ "t": "cmd", "id": "enable-1", "name": "vault.password_enable", "args": { "password": PASSWORD } })] {
            let frame: ClientFrame = serde_json::from_value(frame).unwrap();
            line.send(Message::Binary(encode(&frame, Packing::default()).to_vec())).await.unwrap();
        }
        line
    };
    // Its notice waits behind one long write of the record's, so the command
    // is still running once the password is set. (Not a frozen record: no
    // password is set on one.)
    let (let_go, held) = std::sync::mpsc::channel::<()>();
    let record = h.hub.record.clone();
    let writing = tokio::spawn(async move { record.maintain(move |_| Ok(held.recv().is_ok())).await });
    let first = enable().await;
    let set = tokio::time::Instant::now() + SOON;
    while !h.hub.keys.vault_lock_on() {
        assert!(tokio::time::Instant::now() < set, "the password is set");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    drop(first);
    let while_it_runs = enable().await;
    // Long enough for the hub to have read it.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(h.hub.keys.vault_lock_on() && !writing.is_finished(), "the premise: the first still runs");
    let_go.send(()).unwrap();
    assert!(writing.await.unwrap().unwrap());
    let mut keys = Vec::new();
    for sent in [Some(while_it_runs), None] {
        let mut line = match sent {
            Some(line) => line,
            None => enable().await,
        };
        let told = async {
            loop {
                let Some(Ok(message)) = line.next().await else { panic!("the line closed") };
                let Message::Binary(bytes) = message else { continue };
                match decode::<FeedFrame>(&bytes, 64 << 20).unwrap() {
                    FeedFrame::Done(done) => return serde_json::to_value(done.output).unwrap()["recovery_key"].as_str().expect("a recovery key").to_owned(),
                    FeedFrame::Refused(refused) => panic!("{refused:?}"),
                    _ => {}
                }
            }
        };
        keys.push(tokio::time::timeout(SOON, told).await.expect("answered in time"));
    }
    assert_eq!(keys[0], keys[1]);
    h.output("vault.settings_unlock", json!({ "recovery_key": keys[0] })).await;
    h.hub.stop().await;
}

/// VP-3a: while the hub is copied for its move the password is neither set,
/// changed nor turned off, in the app or on a link: `keys.db` may be copied
/// already, and the change would stay behind. Nothing is tried or spent by
/// asking, and the same is taken once the record thaws.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moving_hub_takes_no_change_of_the_password() {
    const MOVING: &str = "being copied for its move";
    let h = start_hub("vp-frozen").await;
    let assistant = assistant_thread(&h);
    let link = h.thread(&assistant).cmd("secret.intake_link", json!({ "mode": "vault_password_setup" })).expect("a link");
    let token = token_of(link["output"]["url"].as_str().unwrap());
    h.hub.record.freeze(true).await;
    assert!(h.refused("vault.password_enable", json!({ "password": PASSWORD })).await.contains(MOVING));
    let refused = h.answer(submit(&token, PASSWORD)).await;
    assert!(!refused.ok && refused.error.is_some_and(|error| error.contains(MOVING)));
    assert!(!h.hub.keys.vault_lock_on());
    h.hub.record.freeze(false).await;
    assert!(h.answer(submit(&token, PASSWORD)).await.ok, "the link is as good as it was");
    assert!(h.hub.keys.vault_lock_on());

    let told = h.told().await;
    h.hub.record.freeze(true).await;
    // More wrong ones than are free: none is tried, so none is waited for.
    for _ in 0..8 {
        assert!(h.refused("vault.password_change", json!({ "current_password": "a wrong password", "new_password": "a second password" })).await.contains(MOVING));
        assert!(h.refused("vault.password_disable", json!({ "password": "a wrong password" })).await.contains(MOVING));
    }
    assert!(h.refused("vault.password_change", json!({ "current_password": PASSWORD, "new_password": "a second password", "rotate_recovery_key": true })).await.contains(MOVING));
    assert!(h.refused("vault.password_disable", json!({ "password": PASSWORD })).await.contains(MOVING));
    h.hub.record.freeze(false).await;
    assert_eq!(h.told().await, told, "nothing was changed");
    h.output("vault.password_change", json!({ "current_password": PASSWORD, "new_password": "a second password" })).await;
    h.output("vault.password_disable", json!({ "password": "a second password" })).await;
    assert!(!h.hub.keys.vault_lock_on());
    h.hub.stop().await;
}

/// Changed, the password before opens nothing, every unlock given on it
/// ends, and the recovery key changes only when asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_password_ends_every_unlock() {
    let h = start_hub("vp-change").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (recovery, settings) = h.enable().await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;

    assert!(h.refused("vault.password_change", json!({ "current_password": "a wrong password", "new_password": "a second password" })).await.contains("not the Vault password"));
    assert!(h.refused("vault.password_change", json!({ "current_password": PASSWORD, "new_password": "short" })).await.contains("at least 8"));
    let changed = h.output("vault.password_change", json!({ "current_password": PASSWORD, "new_password": "a second password" })).await;
    assert!(changed.get("recovery_key").is_none(), "{changed}");
    assert!(said(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask }))).contains(LOCKED));
    assert_eq!(h.list(Some(&settings))["vault_locked"], true);
    assert!(h.refused("vault.settings_unlock", json!({ "password": PASSWORD })).await.contains("not the Vault password"));

    // Forgotten, it is changed with the recovery key, and a new one made.
    let rotated = h.output("vault.password_change", json!({ "recovery_key": recovery, "new_password": "a third password", "rotate_recovery_key": true })).await;
    let next = rotated["recovery_key"].as_str().expect("a new one").to_owned();
    assert_ne!(next, recovery);
    assert!(h.refused("vault.settings_unlock", json!({ "recovery_key": recovery })).await.contains("not the recovery key"));
    let open = h.output("vault.settings_unlock", json!({ "recovery_key": next })).await;
    assert!(listed(&h.list(open["settings_token"].as_str()), "TRAVEL_CARD")["meta"]["last4"] == "4242");
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": "a third password" })).await;
    assert!(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask })).is_ok(), "the same items, under the new password");
    h.hub.stop().await;
}

/// A password manager's sync while the vault is locked: what it pulls is
/// locked, a change on both sides is a conflict with neither lost, and a
/// change owed upstream waits for Settings to be unlocked, never dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_managers_sync_goes_on_while_locked_and_loses_nothing() {
    let manager = managers().0.clone();
    let h = start_hub("vp-sync").await;
    let added = h.output("vault.source_add", json!({ "provider": "bitwarden", "label": "Bitwarden", "locality": "hub", "direction": "two_way", "schedule": { "every": "manual" }, "credential": "bw-0123456789" })).await;
    let source = added["id"].as_str().unwrap().to_owned();
    let upstream = |id: &str, title: &str, password: &str| {
        manager.put_upstream(b"any", ExternalItem::new(id, title).with(|i| {
            i.username = "me".into();
            i.password = password.into();
            i.urls = vec![format!("https://{}.example.com", title.to_lowercase())];
        }))
    };
    let sync = |mode: &str| json!({ "id": source, "mode": mode });
    let login = |title: &str, password: &str| json!({ "username": "me", "password": password, "urls": [format!("https://{}.example.com", title.to_lowercase())] }).to_string();
    upstream("b1", "Bank", "bank-first-0123");
    upstream("b2", "Shop", "shop-first-0123");
    h.output("vault.source_sync", sync("pull")).await;
    let (_, settings) = h.enable().await;
    assert!(h.hub.keys.test_secret("bw/bank").is_none(), "a pulled item is locked with the rest");
    assert!(h.hub.keys.test_secret(&pill_proto::vault::source_secret_name(&source)).is_some(), "its manager's credential is the hub's");

    // Both changed here, from Settings.
    for (name, title) in [("bw/bank", "Bank"), ("bw/shop", "Shop")] {
        h.send("secret.save", json!({ "name": name, "kind": "password", "value": login(title, "local-4567"), "replace": true, "settings_token": settings })).await.expect("owed");
    }
    h.output("vault.settings_lock", json!({})).await;
    // Pushed while locked: owed as before, no try counted.
    let pushed = h.output("vault.source_sync", sync("push")).await;
    assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64()), (Some(0), Some(0)), "{pushed}");
    let owed = h.hub.keys.writebacks(&source);
    assert!(owed.len() == 2 && owed.iter().all(|one| one.attempts == 0), "{owed:?}");
    // One changed upstream too, and a new one: a conflict, and a new item.
    upstream("b1", "Bank", "bank-second-0123");
    upstream("b3", "Forum", "forum-first-0123");
    let pulled = h.output("vault.source_sync", sync("pull")).await;
    assert_eq!((pulled["conflicts"].as_u64(), pulled["changed"].as_u64()), (Some(1), Some(1)), "{pulled}");
    assert!(h.hub.keys.test_secret("bw/forum").is_none() && h.hub.keys.secret_kept("bw/forum"));

    // Unlocked on one screen, what is owed goes from that screen alone; the
    // conflict waits for the owner.
    let open = h.output("vault.settings_unlock", json!({ "password": PASSWORD })).await;
    let token = open["settings_token"].as_str().unwrap();
    for other in [sync("push"), json!({ "id": source, "mode": "push", "settings_token": "vsu_nope" })] {
        let pushed = h.output("vault.source_sync", other).await;
        assert_eq!((pushed["pushed"].as_u64(), pushed["failed"].as_u64()), (Some(0), Some(0)), "never with another screen's: {pushed}");
    }
    let pushed = h.output("vault.source_sync", json!({ "id": source, "mode": "push", "settings_token": token })).await;
    assert_eq!(pushed["pushed"], 1, "{pushed}");

    // What Settings changes of a manager, it changes only unlocked, and
    // refused, nothing of it is done.
    let resolve = json!({ "name": "bw/bank", "resolution": "keep_upstream" });
    for (name, args) in [
        ("vault.source_add", json!({ "provider": "bitwarden", "label": "Another", "locality": "hub", "schedule": { "every": "manual" }, "credential": "bw-another-0123" })),
        ("vault.source_update", json!({ "id": source, "label": "Renamed", "credential": "bw-other-0123" })),
        ("vault.source_delete", json!({ "id": source, "keep_items": true })),
        ("vault.source_delete", json!({ "id": source, "keep_items": false })),
        ("vault.conflict_resolve", resolve.clone()),
        ("vault.item_retake", json!({ "name": "bw/bank" })),
    ] {
        for given in [None, Some("vsu_nope")] {
            let mut args = args.clone();
            if let Some(given) = given {
                args["settings_token"] = json!(given);
            }
            assert!(h.refused(name, args).await.contains("Settings' Vault is locked"), "{name}");
        }
    }
    let sources = h.workspace()["vault_sources"].clone();
    assert_eq!((sources.as_array().map(Vec::len), sources[0]["label"].as_str()), (Some(1), Some("Bitwarden")), "{sources}");
    let with = |mut args: Value| {
        args["settings_token"] = json!(token);
        args
    };
    h.output("vault.source_update", with(json!({ "id": source, "label": "Renamed" }))).await;
    h.output("vault.conflict_resolve", with(resolve)).await;

    // An item unlocked, then changed upstream or let go there: what was
    // unlocked ends with it (P2-2).
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let mut node = machine(&h).await;
    let mut unlocked = Vec::new();
    for name in ["bw/bank", "bw/forum"] {
        let ask = raise(&mut agent, unlock_part(name, "login_fill")).unwrap();
        h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": PASSWORD })).await;
        unlocked.push(json!({ "login": name, "field": "password", "node": MACHINE, "target": "T1", "ask": ask }));
    }
    upstream("b3", "Forum", "forum-second-0123");
    h.output("vault.source_sync", sync("pull")).await;
    assert!(filled(&h, &mut node, &thread, "secret.login_fill", unlocked[1].clone()).await.unwrap_err().contains(LOCKED));
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", unlocked[0].clone()).await.as_deref(), Ok("bank-second-0123"), "one not changed stands");
    node.close().await;

    // Kept as the owner's own, its source let go from the unlocked screen.
    let gone = h.output("vault.source_delete", with(json!({ "id": source, "keep_items": true }))).await;
    assert_eq!(gone["items_dropped"], 0, "{gone}");
    assert!(h.hub.keys.test_secret("bw/shop").is_none(), "and locked still");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    for (name, value) in [("bw/bank", "bank-second-0123"), ("bw/shop", "local-4567"), ("bw/forum", "forum-second-0123")] {
        assert!(h.hub.keys.test_secret(name).unwrap().0.contains(value), "{name}");
    }
    h.hub.stop().await;
}

impl Hubbed {
    /// The owner's yes to `part`, with the password.
    async fn unlock(&self, ask: &str, part: &str) -> Value {
        self.output("vault.unlock_for_ask", json!({ "ask": ask, "part": part, "password": PASSWORD })).await
    }

    /// One command of the owner's, on its way beside others.
    fn sending(&self, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Applied, Rejected>> {
        let (way, owner) = (self.hub.way.clone(), Actor::Member { member: self.owner.clone() });
        tokio::spawn(async move { way.send(owner, None, name, args, vec![]).await })
    }
}

/// P1-1: a name one of the owner's locked items has is taken: a key pasted
/// for a sandbox provider or a channel gets a name of its own, and one
/// refused lets go of its own alone, never of the locked item.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pasted_key_never_takes_a_locked_items_name() {
    let h = start_hub("vp-names").await;
    let mut member = h.client();
    let owners = [("sandbox:pill-sandbox-mock", "owners-sandbox-0123"), ("channel:line:token", "owners-channel-0123")];
    for (name, value) in owners {
        h.hub.keys.put_secret(name, value, T0).unwrap();
    }
    h.enable().await;
    for (name, _) in owners {
        assert!(h.hub.keys.test_secret(name).is_none(), "the premise: {name} is locked");
    }
    let plugin = sandbox_plugin(&h);
    let provider = |name: &str| json!({ "kind": "custom", "plugin": plugin, "name": name, "fields": {}, "key": "pasted-key-0123456789" });
    member.done("sandbox_provider.add", provider("Mock"));
    let named = h.workspace()["sandbox_providers"][0]["credential"].as_str().unwrap().to_owned();
    assert_eq!(named, "sandbox:pill-sandbox-mock-2");
    assert_eq!(h.hub.keys.test_secret(&named).unwrap().0, "pasted-key-0123456789", "the hub's own, never locked");
    let line = json!({ "name": "Line", "kind": "example", "secrets": [{ "name": "token", "value": "pasted-token-0123" }] });
    member.done("channel.add", line.clone());
    assert!(h.hub.keys.secret_kept("channel:line:token-2"));
    assert!(member.cmd("channel.add", line).is_err(), "a second line of the name");
    assert!(!h.hub.keys.secret_kept("channel:line:token-3"), "what was kept for it is let go");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    for (name, value) in owners {
        assert_eq!(h.hub.keys.test_secret(name).map(|(value, _)| value).as_deref(), Some(value), "{name}");
    }
    h.hub.stop().await;
}

/// P1-2: unlocks, Settings opened and the password turned off, all under
/// way as it is changed: once the change is told, nothing the password
/// before opened is left, and what lost to it says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn nothing_opened_before_a_change_outlives_it() {
    let h = start_hub("vp-race").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    let mut was = PASSWORD.to_owned();
    for round in 0..4u64 {
        let next = format!("the password of round {round}");
        let asks: Vec<String> = (0..2)
            .map(|n| {
                // Told apart: the same ask raised twice is one ask.
                let mut part = unlock_part("OPS_TOTP", "totp");
                part["reason"] = json!(format!("Sign in number {n}"));
                raise(&mut agent, part).unwrap()
            })
            .collect();
        let mut under_way: Vec<_> = asks.iter().map(|ask| h.sending("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": was }))).collect();
        under_way.push(h.sending("vault.settings_unlock", json!({ "password": was })));
        tokio::time::sleep(Duration::from_millis(round * 40)).await;
        let changed = h.sending("vault.password_change", json!({ "current_password": was, "new_password": next }));
        changed.await.unwrap().expect("changed");
        for one in under_way {
            match one.await.unwrap() {
                Ok(applied) => {
                    let told = serde_json::to_value(&applied.output).unwrap();
                    if let Some(token) = told["settings_token"].as_str() {
                        assert_eq!(h.list(Some(token))["vault_locked"], true, "round {round}: a screen opened before it");
                    }
                }
                Err(refused) => {
                    let said = why(&refused);
                    assert!(said.contains("changed meanwhile") || said.contains("not the Vault password"), "{said}");
                }
            }
        }
        for ask in &asks {
            let used = agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask }));
            assert!(said(used).contains(LOCKED), "round {round}: an unlock from before it");
        }
        // Wrong ones by now, the old password's tries are let lapse.
        h.clock.advance(MINUTE);
        h.output("vault.settings_unlock", json!({ "password": next })).await;
        was = next;
    }
    // Turned off as it is changed: one of the two, never half of each.
    let off = h.sending("vault.password_disable", json!({ "password": was }));
    let changed = h.sending("vault.password_change", json!({ "current_password": was, "new_password": "the last password" }));
    let (off, changed) = (off.await.unwrap(), changed.await.unwrap());
    assert!(off.is_ok() || changed.is_ok());
    if off.is_ok() {
        assert!(!h.hub.keys.vault_lock_on() && h.hub.keys.test_secret("DEPLOY_KEY").unwrap().0 == API_KEY);
    } else {
        assert!(h.hub.keys.vault_lock_on() && h.hub.keys.test_secret("DEPLOY_KEY").is_none());
        h.output("vault.settings_unlock", json!({ "password": "the last password" })).await;
    }
    h.hub.stop().await;
}

/// P1-3: a fill's unlock is its first tab's: another tab or machine is
/// refused without using any of it, each field after comes within five
/// minutes, and of two tabs at once one has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fills_unlock_is_the_first_tabs_alone() {
    let h = start_hub("vp-tab").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let at = |mut args: Value, target: &str| {
        args["target"] = json!(target);
        args
    };
    let ask = raise(&mut agent, unlock_part("GH_LOGIN", "login_fill")).unwrap();
    h.unlock(&ask, "u").await;
    h.clock.advance(4 * HOUR - 1);
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("username", Some(&ask))).await.as_deref(), Ok("me"), "begun just in time");
    h.clock.advance(4 * MINUTE);
    let other = filled(&h, &mut node, &thread, "secret.login_fill", at(login_fill("password", Some(&ask)), "T2")).await.unwrap_err();
    assert!(other.contains("the one tab"), "{other}");
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("password", Some(&ask))).await.as_deref(), Ok("hunter2-correct"), "the tab it began in");
    h.clock.advance(MINUTE);
    assert!(filled(&h, &mut node, &thread, "secret.login_fill", login_fill("password", Some(&ask))).await.unwrap_err().contains(LOCKED), "five minutes after its first field");

    // Two tabs at once, on one yes.
    let ask = raise(&mut agent, spend(25000)).unwrap();
    h.unlock(&ask, "pay").await;
    let tries: Vec<_> = ["T1", "T2"]
        .into_iter()
        .map(|target| {
            let (mut agent, args) = (h.thread(&thread), at(card_fill("card_cvv", Some(&ask)), target));
            tokio::task::spawn_blocking(move || agent.cmd("secret.card_fill", args).map(|_| target))
        })
        .collect();
    let (id, first) = node.until("the one fill", |frame| if let HubFrame::VaultCardFill(order) = frame { Some((order.id.clone(), order.target.clone())) } else { None }).await;
    node.send(&NodeFrame::VaultCardFilled(VaultCardFilled { id, ok: true, error: None })).await;
    let (mut won, mut refused) = (Vec::new(), 0);
    for one in tries {
        match one.await.unwrap() {
            Ok(target) => won.push(target.to_owned()),
            Err(answer) => {
                assert!(said(Err(answer)).contains("the one tab"));
                refused += 1;
            }
        }
    }
    assert_eq!((won, refused), (vec![first.unwrap()], 1));
    node.close().await;
    h.hub.stop().await;
}

/// What a machine says of a fill whose field is not there.
pub(crate) const NO_FIELD: &str = "no_field: no field matches `selector`";

/// What a machine may say of a fill it did not make that proves nothing: the
/// page may have had the value first, or been told something of it. With no
/// reason, or one no hub knows, too.
pub(crate) const MAYBE_READ: [Option<&str>; 8] = [
    Some("not_taken: the field did not take the value"),
    Some("no_choice: no choice in that list matches"),
    Some("insecure_page: the page is not served over HTTPS"),
    Some("origin_mismatch: the page is on none of the login's own sites"),
    Some("timed_out: the browser did not finish in time"),
    Some("browser_refused: the browser refused a step of the fill"),
    Some("a_later_nodes_code: whatever it means"),
    None,
];

/// A fill's arguments on a machine's tab, both named.
pub(crate) type FillOn = Box<dyn Fn(&str, &str) -> Value>;

/// A card's unlock and a login's, each for its own ask: the ask, the command
/// that fills on it, and its fill on `node`'s tab `target`.
async fn unlocked_fills(h: &Hubbed, thread: &str) -> Vec<(&'static str, FillOn)> {
    let mut each: Vec<(&'static str, FillOn)> = Vec::new();
    for (secret, action) in [("TRAVEL_CARD", "card_fill"), ("GH_LOGIN", "login_fill")] {
        let ask = raise(&mut h.thread(thread), unlock_part(secret, action)).unwrap();
        h.unlock(&ask, "u").await;
        let card = action == "card_fill";
        let fill = move |node: &str, target: &str| {
            let args = if card { card_fill("card_number", Some(&ask)) } else { login_fill("password", Some(&ask)) };
            over(args, json!({ "node": node, "target": target }))
        };
        each.push((if card { "secret.card_fill" } else { "secret.login_fill" }, Box::new(fill)));
    }
    each
}

/// A fill known to have put nothing in a page (its machine away, or none of
/// the owner's, or one that refused it first) takes nothing of its unlock:
/// no field of its ten, none of its five minutes, no tab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fill_that_fills_nothing_leaves_its_unlock_whole() {
    const AWAY: &str = "nod_01JD0000000000000000000062";
    const NONE: &str = "nod_01JD0000000000000000000063";
    let h = start_hub("vp-unfilled").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    h.client().done("node.pair", json!({ "id": AWAY, "name": "An iMac", "public_key": pill_hub::keys::digest("key-of-the-imac") }));
    let mut node = machine(&h).await;
    let fills = unlocked_fills(&h, &thread).await;
    for &(name, ref fill) in &fills {
        for n in 0..4 {
            for (to, why) in [(AWAY, "is away"), (NONE, "only on a machine of the owner's")] {
                let refused = begun(h.thread(&thread), &mut node, name, fill(to, &format!("T{n}"))).await.err().expect("sent nowhere");
                assert!(refused.contains(why), "{name}: {refused}");
            }
            let one = begun(h.thread(&thread), &mut node, name, fill(MACHINE, &format!("T{n}"))).await.expect("sent, in whichever tab");
            assert!(one.settled(&mut node, Some(NO_FIELD)).await.unwrap_err().contains("no_field"));
        }
    }
    h.clock.advance(HOUR);
    for &(name, ref fill) in &fills {
        for n in 0..10 {
            filled(&h, &mut node, &thread, name, fill(MACHINE, "T1")).await.unwrap_or_else(|why| panic!("{name} {n}: {why}"));
        }
        assert!(filled(&h, &mut node, &thread, name, fill(MACHINE, "T1")).await.unwrap_err().contains(LOCKED), "{name}: the eleventh");
    }
    node.close().await;
    h.hub.stop().await;
}

/// A fill a page may have read counts as one made, whatever the machine says
/// of it, and when it says nothing: one of its unlock's ten, its five minutes
/// begun, its tab the one tab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fill_a_page_may_have_read_counts_against_its_unlock() {
    let h = start_hub("vp-maybe-read").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut unanswered = Vec::new();
    for (name, fill) in unlocked_fills(&h, &thread).await {
        unanswered.push((begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T1")).await.expect("sent"), name, fill));
    }
    for error in MAYBE_READ {
        for (name, fill) in unlocked_fills(&h, &thread).await {
            let one = begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T1")).await.expect("sent");
            assert!(one.answered(&mut node, false, error).await.unwrap_err().contains("the field was not filled"), "{name} {error:?}");
            counted_once(&h, &mut node, &thread, name, &fill).await;
        }
    }
    for (one, name, fill) in unanswered {
        let told = one.unanswered().await;
        assert!(told.contains("the machine did not answer"), "{told}");
        counted_once(&h, &mut node, &thread, name, &fill).await;
    }
    // Its five minutes are over, though none of it was filled.
    for (name, fill) in unlocked_fills(&h, &thread).await {
        let one = begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T1")).await.expect("sent");
        assert!(one.answered(&mut node, false, MAYBE_READ[0]).await.is_err());
        h.clock.advance(5 * MINUTE);
        assert!(begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T1")).await.err().expect("over").contains(LOCKED), "{name}");
    }
    node.close().await;
    h.hub.stop().await;
}

/// One field of an unlock is counted, in `T1`: no other tab has it, and nine
/// more fields are all it gives.
async fn counted_once(h: &Hubbed, node: &mut StandIn, thread: &str, name: &'static str, fill: &FillOn) {
    let elsewhere = begun(h.thread(thread), node, name, fill(MACHINE, "T2")).await.err().expect("T1's");
    assert!(elsewhere.contains("the one tab"), "{name}: {elsewhere}");
    for n in 0..9 {
        // The same tab, however its id is written.
        filled(h, node, thread, name, fill(MACHINE, if n % 2 == 0 { "t1" } else { "T1" })).await.unwrap_or_else(|why| panic!("{name} {n}: {why}"));
    }
    assert!(begun(h.thread(thread), node, name, fill(MACHINE, "T1")).await.err().expect("ten in all").contains(LOCKED), "{name}");
}

/// A machine that comes back with an older node while a login is fetched for
/// it live is never sent the fill it was asked for: that node would pass
/// over the frame it names, and might fill another. Its unlock is as whole as
/// it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_back_with_an_older_node_is_never_sent_a_fill_that_names_a_frame() {
    const FILLER: &str = "nod_01JD0000000000000000000064";
    managers();
    let h = start_hub("vp-older-back").await;
    let mut mac = vm_machine(&h).await;
    let (_, thread) = h.project_and_thread();
    let listed = || {
        ExternalItem::new("p1", "Portal").with(|i| {
            i.kind = SecretKind::Password;
            i.username = "me".into();
            i.urls = vec!["https://portal.example.com".into()];
        })
    };
    let full = || listed().with(|i| i.password = "fetched-secret-0123".into());
    pooled_live_source(&h, &mut mac, vec![listed()]).await;
    h.enable().await;
    let ask = raise(&mut h.thread(&thread), unlock_part("1p/portal", "login_fill")).unwrap();
    h.unlock(&ask, "u").await;
    let fill = |target: &str| json!({ "login": "1p/portal", "field": "password", "node": FILLER, "target": target, "ask": ask });

    let mut before = machine_saying(&h, FILLER, &["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE]).await;
    let mut agent = h.thread(&thread);
    let framed = over(fill("T1"), json!({ "frame": "js.chargebee.com" }));
    let asked = tokio::task::spawn_blocking(move || agent.cmd("secret.login_fill", framed));
    let fetch = mac.until("the live fetch", |frame| if let HubFrame::VaultSyncJitFetch(order) = frame { Some(order.id.clone()) } else { None }).await;
    let mut older = machine_saying(&h, FILLER, &["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE]).await;
    mac.send(&NodeFrame::VaultSyncJitFetched(pill_proto::wire::VaultSyncJitFetched { id: fetch, ok: true, item: Some(full()), error: None, detail: None })).await;
    let refused = said(asked.await.unwrap());
    assert!(refused.contains("cannot target a cross-origin frame yet: update it"), "{refused}");
    for node in [&mut before, &mut older] {
        let until = tokio::time::Instant::now() + Duration::from_millis(500);
        while let Ok(frame) = node.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
            assert!(!matches!(frame, HubFrame::VaultLoginFill(_)), "sent the fill");
        }
    }

    // Naming no frame it fills it, in another tab and ten times.
    for n in 0..10 {
        let (one, ()) = tokio::join!(begun(h.thread(&thread), &mut older, "secret.login_fill", fill("T2")), fetched_live(&mut mac, full()));
        let one = one.unwrap_or_else(|why| panic!("{n}: {why}"));
        assert_eq!(one.settled(&mut older, None).await.as_deref(), Ok("fetched-secret-0123"));
    }
    assert!(begun(h.thread(&thread), &mut older, "secret.login_fill", fill("T2")).await.err().expect("the eleventh").contains(LOCKED));
    older.close().await;
    mac.close().await;
    h.hub.stop().await;
}

/// Fills under way count with those made, and hold their tab: never two
/// tabs at once, nor an eleventh; each that fills nothing gives its place
/// back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fills_under_way_hold_their_unlocks_tab_and_count() {
    let h = start_hub("vp-under-way").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut node = machine(&h).await;
    for (name, fill) in unlocked_fills(&h, &thread).await {
        let first = begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T1")).await.expect("sent");
        assert!(begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T2")).await.err().expect("T1's now").contains("the one tab"));
        assert!(first.settled(&mut node, Some(NO_FIELD)).await.is_err());
        filled(&h, &mut node, &thread, name, fill(MACHINE, "T2")).await.expect("T1 filled nothing");
        assert!(begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T1")).await.err().expect("T2's for good").contains("the one tab"));

        let mut under_way = Vec::new();
        for _ in 0..9 {
            under_way.push(begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T2")).await.expect("ten in all"));
        }
        assert!(begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T2")).await.err().expect("an eleventh").contains("being filled now, try again"));
        assert!(under_way.remove(0).settled(&mut node, Some(NO_FIELD)).await.is_err());
        under_way.push(begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T2")).await.expect("one filled nothing"));
        if name == "secret.card_fill" {
            // Hidden, another tab's refusal is a card's not kept, and so is
            // one too many's.
            h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false, "settings_token": token })).await.expect("hidden");
            for target in ["T1", "T2"] {
                let told = begun(h.thread(&thread), &mut node, name, fill(MACHINE, target)).await.err().expect("refused");
                assert!(told.contains("no card is kept") && !told.contains(LOCKED), "{target}: {told}");
            }
        }
        for one in under_way {
            one.settled(&mut node, None).await.expect("filled, though another was refused meanwhile");
        }
        let told = begun(h.thread(&thread), &mut node, name, fill(MACHINE, "T2")).await.err().expect("ten were filled");
        assert!(told.contains(if name == "secret.card_fill" { "no card is kept" } else { LOCKED }), "{told}");
    }
    node.close().await;
    h.hub.stop().await;
}

/// P2-1: an ask unlocked from two screens and a link at once is unlocked
/// once: one answer, one use.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn an_ask_unlocked_twice_at_once_gives_one_use() {
    let h = start_hub("vp-double").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    for _ in 0..3 {
        let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
        let link = agent.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": "u" })).expect("a link");
        let token = token_of(link["output"]["url"].as_str().unwrap());
        let args = json!({ "ask": ask, "part": "u", "password": PASSWORD });
        let screens = [h.sending("vault.unlock_for_ask", args.clone()), h.sending("vault.unlock_for_ask", args)];
        let typed = h.answer(submit(&token, PASSWORD)).await;
        let mut given = usize::from(typed.ok);
        for screen in screens {
            match screen.await.unwrap() {
                Ok(_) => given += 1,
                Err(refused) => assert!(why(&refused).contains("no open"), "{refused:?}"),
            }
        }
        assert_eq!(given, 1);
        let code = json!({ "name": "OPS_TOTP", "ask": ask });
        assert!(agent.cmd("secret.totp_code", code.clone()).is_ok());
        assert!(said(agent.cmd("secret.totp_code", code)).contains(LOCKED), "one yes, one use");
    }
    // Answered as it was read: the revision the screen had is the part's
    // still (what is unlocked is never rewritten in place by its asker).
    let ask = raise(&mut agent, spend(25000)).unwrap();
    let seen = h.client().ask_row(&ask)["rev"].as_i64().unwrap();
    h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "pay", "password": PASSWORD, "expect_rev": seen })).await;
    h.hub.stop().await;
}

/// P2-2: an item kept anew or let go takes what was unlocked of the one
/// before with it, even when another is kept under its name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_secret_changed_ends_what_was_unlocked_of_it() {
    let h = start_hub("vp-replaced").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    let save = json!({ "name": "OPS_TOTP", "kind": "totp", "value": "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP", "replace": true, "settings_token": token });
    for (what, delete) in [("kept anew", false), ("let go", true)] {
        let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
        h.unlock(&ask, "u").await;
        if delete {
            h.output("secret.delete", json!({ "name": "OPS_TOTP", "settings_token": token })).await;
        }
        h.output("secret.save", save.clone()).await;
        assert!(said(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask }))).contains(LOCKED), "{what}");
    }
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.unlock(&ask, "u").await;
    assert!(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask })).is_ok());
    h.hub.stop().await;
}

/// A sandbox provider's plugin on the hub's machine: each sandbox a folder
/// beside it. It makes none while a file `broken` is there. A shell script:
/// the tests that run it are Unix-only.
#[cfg(unix)]
const MOCK: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Mock","fields":{}}' ;;
create) if [ -e "$here/broken" ]; then echo '{"error":{"code":"provider_error","message":"no room"}}'; exit 1; fi
  n="sb-$$"; mkdir "$root/$n"; echo "$n" >> "$here/made"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; if [ -d "$root/$1" ]; then echo "{\"id\":\"$1\",\"state\":\"running\"}"; else echo '{"error":{"code":"not_found"}}'; exit 1; fi ;;
exec) shift; id="$1"; shift; cd "$root/$id" || exit 1; exec "$@" ;;
destroy) shift; rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

#[cfg(unix)]
fn sandbox_plugin(h: &Hubbed) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = h.data.parent().unwrap().join("plugin");
    std::fs::create_dir_all(&dir).unwrap();
    let plugin = dir.join("pill-sandbox-mock");
    std::fs::write(&plugin, MOCK).unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    plugin
}

#[cfg(unix)]
fn output_of(member: &mut Client, job: &str) -> Value {
    member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))["result"].clone()
}

#[cfg(unix)]
fn job_ended(member: &mut Client, job: &str) -> Value {
    wait("the job's end", Duration::from_secs(90), || Some(output_of(member, job)).filter(|o| matches!(o["state"].as_str(), Some("done" | "failed" | "stopped"))))
}

/// P2-3: a job that never began leaves its unlock whole for the next one;
/// one that did uses it up, though it was never confirmed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_never_began_leaves_its_unlock_whole() {
    let h = start_hub("vp-refund").await;
    let mut node = machine(&h).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Deploys", json!({ "harness": "a-harness" }));
    h.stocked(&project).await;
    let thread = worker(&mut member, &mut node, &project).await;
    h.enable().await;
    let mut agent = h.thread(thread.as_str());
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.unlock(&ask, "u").await;
    let start = json!({ "thread": thread, "command": "deploy", "secrets": { "KEY": "DEPLOY_KEY" } });
    // Its machine away, it is sent nowhere.
    node.close().await;
    let id = NodeId::parse(MACHINE).unwrap();
    wait("the machine, away", SOON, || (!h.hub.nodes.says(&id, JOB_ENV_FEATURE)).then_some(()));
    let job = member.created("job.start", start.clone());
    let end = job_ended(&mut member, &job);
    assert!(end["state"] == "failed" && !end.to_string().contains(LOCKED), "{end}");
    // Nor in a sandbox that was never made.
    let plugin = sandbox_plugin(&h);
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let broken = plugin.with_file_name("broken");
    std::fs::write(&broken, "").unwrap();
    let mut boxed = start.clone();
    boxed["command"] = json!("echo ran");
    boxed["sandbox"] = json!({ "upload": false });
    let job = member.created("job.start", boxed.clone());
    let end = job_ended(&mut member, &job);
    assert!(end["state"] == "failed" && !end.to_string().contains(LOCKED), "{end}");
    std::fs::remove_file(&broken).unwrap();
    // The same yes still gives the next job its key, and only that one.
    let mut node = machine(&h).await;
    let job = member.created("job.start", start);
    let env = node.until("the job", |frame| if let HubFrame::RunJob(run) = frame { (run.job.as_str() == job).then(|| run.env.clone()) } else { None }).await;
    assert_eq!(env.get("KEY").map(String::as_str), Some(API_KEY));
    let job = member.created("job.start", boxed);
    let end = job_ended(&mut member, &job);
    assert!(end.to_string().contains(LOCKED), "{end}");
    node.close().await;
    h.hub.stop().await;
}

/// Gap 2, P2-3: a sandbox job is given its locked key on the owner's
/// unlock and never prints it; one whose yes is taken back while it waits
/// for a sandbox never runs; and one a restarted hub finds still running
/// is shown nothing more, its key not known any more.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_job_is_held_to_its_unlock_until_it_starts() {
    let h = start_hub("vp-sandbox").await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Deploys", json!({ "harness": "a-harness" }));
    h.stocked(&project).await;
    let thread = member.created("thread.create", json!({ "project": project, "title": "Deployer", "harness": "a-harness" }));
    let plugin = sandbox_plugin(&h);
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let provider = h.workspace()["sandbox_providers"][0]["id"].as_str().unwrap().to_owned();
    member.done("sandbox_provider.update", json!({ "provider": provider, "max_jobs": 1 }));
    h.enable().await;
    let mut agent = h.thread(&thread);
    let gate = plugin.with_file_name("gate");
    let start = |command: &str, secret: bool| {
        let mut args = json!({ "thread": thread, "command": command, "sandbox": { "upload": false } });
        if secret {
            args["secrets"] = json!({ "KEY": "DEPLOY_KEY" });
        }
        args
    };
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.unlock(&ask, "u").await;
    let job = member.created("job.start", start("echo \"length ${#KEY} value $KEY\"", true));
    let end = job_ended(&mut member, &job);
    let printed = end.to_string();
    assert!(end["state"] == "done" && printed.contains(&format!("length {}", API_KEY.len())) && !printed.contains(API_KEY), "given, and hidden: {end}");
    let job = member.created("job.start", start("echo again", true));
    assert!(job_ended(&mut member, &job).to_string().contains(LOCKED), "used up");

    // The one sandbox taken, the next job waits, its unlock with it.
    std::fs::write(&gate, "").unwrap();
    let held = format!("echo holding; while [ -e '{}' ]; do sleep 0.1; done", gate.display());
    let first = member.created("job.start", start(&held, false));
    wait("the first job, running", SOON, || output_of(&mut member, &first).to_string().contains("holding").then_some(()));
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.unlock(&ask, "u").await;
    let waiting = member.created("job.start", start("echo it ran", true));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(output_of(&mut member, &waiting)["state"], "queued");
    h.output("ask.take_back", json!({ "ask": ask, "part": "u" })).await;
    let made = || std::fs::read_to_string(plugin.with_file_name("made")).unwrap_or_default().lines().count();
    let before = made();
    std::fs::remove_file(&gate).unwrap();
    let end = job_ended(&mut member, &waiting);
    assert!(end["state"] == "failed" && end.to_string().contains(LOCKED), "taken back while it waited: {end}");
    assert_eq!(made(), before, "nothing was made for it");

    // Still running as the hub restarts: blind from there on.
    std::fs::write(&gate, "").unwrap();
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.unlock(&ask, "u").await;
    let held = format!("echo holding; while [ -e '{}' ]; do sleep 0.1; done; echo \"later $KEY\"", gate.display());
    let job = member.created("job.start", start(&held, true));
    wait("the job, running", SOON, || output_of(&mut member, &job).to_string().contains("holding").then_some(()));
    drop((member, agent));
    let h = h.again().await;
    std::fs::remove_file(&gate).unwrap();
    let mut member = h.client();
    let printed = job_ended(&mut member, &job)["chunks"].to_string();
    assert!(!printed.contains(API_KEY) && !printed.contains("later"), "shown nothing it said after: {printed}");
    h.hub.stop().await;
}

/// Gap 1, P2-3: an item its manager keeps is unlocked as any, and fetched
/// at the use: a manager that does not answer leaves the unlock whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_its_manager_keeps_is_unlocked_and_fetched_at_its_use() {
    let manager = managers().1.clone();
    let h = start_hub("vp-jit").await;
    let added = h.output("vault.source_add", json!({ "provider": "onepassword", "label": "1Password", "mode": "jit_metadata", "locality": "hub", "schedule": { "every": "manual" }, "credential": "op-0123456789" })).await;
    let source = added["id"].as_str().unwrap().to_owned();
    let item = || {
        ExternalItem::new("o1", "Portal").with(|i| {
            i.username = "me".into();
            i.password = "portal-first-0123".into();
            i.urls = vec!["https://portal.example.com".into()];
        })
    };
    manager.put_upstream(b"any", item());
    h.output("vault.source_sync", json!({ "id": source, "mode": "pull" })).await;
    h.enable().await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let list = read(&mut agent, json!({}));
    let name = list["secrets"].as_array().unwrap().iter().find(|s| s["label"] == "Portal").unwrap_or_else(|| panic!("{list}"))["name"].as_str().unwrap().to_owned();
    let mut node = machine(&h).await;
    let ask = raise(&mut agent, unlock_part(&name, "login_fill")).unwrap();
    h.unlock(&ask, "u").await;
    let fill = |field: &str, target: &str| json!({ "login": name, "field": field, "node": MACHINE, "target": target, "ask": ask });
    manager.remove_upstream("o1");
    let away = filled(&h, &mut node, &thread, "secret.login_fill", fill("password", "T1")).await.unwrap_err();
    assert!(away.contains("could not be fetched"), "{away}");
    manager.put_upstream(b"any", item());
    // Fetched, and the machine then fills nothing: no less whole.
    for _ in 0..3 {
        let one = begun(h.thread(&thread), &mut node, "secret.login_fill", fill("password", "T1")).await.expect("fetched and sent");
        assert!(one.settled(&mut node, Some(NO_FIELD)).await.unwrap_err().contains("no_field"));
    }
    assert_eq!(filled(&h, &mut node, &thread, "secret.login_fill", fill("password", "T2")).await.as_deref(), Ok("portal-first-0123"), "neither used nor bound to a tab by the one that failed");
    assert!(filled(&h, &mut node, &thread, "secret.login_fill", fill("password", "T1")).await.unwrap_err().contains("the one tab"));
    for _ in 0..9 {
        filled(&h, &mut node, &thread, "secret.login_fill", fill("username", "T2")).await.expect("the same sign-in");
    }
    assert!(filled(&h, &mut node, &thread, "secret.login_fill", fill("username", "T2")).await.unwrap_err().contains(LOCKED), "ten fields");
    node.close().await;
    h.hub.stop().await;
}

/// The owner's machine, which fills, syncs a manager, fetches from it live,
/// and runs threads in an Isolated VM.
async fn vm_machine(h: &Hubbed) -> StandIn {
    use pill_proto::vault::{VAULT_SYNC_FEATURE, VAULT_SYNC_JIT_FEATURE};
    use pill_proto::vm::{VmDriverKind, VmReport, VmSettings};
    let id = NodeId::parse(MACHINE).unwrap();
    h.client().done("node.pair", json!({ "id": MACHINE, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(&format!("key-of-{MACHINE}")) }));
    let features = ["durable_steer", "microvm", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_SYNC_FEATURE, VAULT_SYNC_JIT_FEATURE];
    let mac = match StandIn::hello_full(&format!("ws://{}", h.hub.node_address()), MACHINE, &format!("key-of-{MACHINE}"), None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected_when(&h.hub, &id, VAULT_SYNC_JIT_FEATURE, |nodes| nodes.says(&id, VAULT_SYNC_JIT_FEATURE)).await;
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    h.hub.record.apply(pill_proto::Envelope::new("vm-reported", Actor::Hub, pill_proto::Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: id, report }))).await.unwrap();
    mac
}

/// Where a thread runs: in the machine's Isolated VM, or on the machine.
fn in_the_vm() -> String {
    format!("vm:{MACHINE}")
}

fn on_the_machine() -> String {
    format!("node:{MACHINE}")
}

/// A live-fetch source of the machine's 1Password, its one pull answered
/// with `items` (as listed: no value read).
async fn pooled_live_source(h: &Hubbed, mac: &mut StandIn, items: Vec<ExternalItem>) {
    use pill_proto::wire::VaultSyncBatch;
    let added = h.output("vault.source_add", json!({ "provider": "onepassword", "label": "1Password", "mode": "jit_metadata", "locality": "machine_pool", "machine_pool": [MACHINE], "schedule": { "every": "manual" }, "credential": "op-0123456789" })).await;
    let pulling = h.sending("vault.source_sync", json!({ "id": added["id"], "mode": "pull" }));
    let pull = mac.until("the pull", |frame| if let HubFrame::VaultSyncPull(order) = frame { Some(order.id.clone()) } else { None }).await;
    mac.send(&NodeFrame::VaultSyncBatch(VaultSyncBatch { id: pull, ok: true, items, complete: true, supports_writeback: false, truncated: false, not_kept: None, error: None, detail: None })).await;
    pulling.await.unwrap().expect("pulled");
}

/// A thread's code, on its way.
fn code_asked(h: &Hubbed, thread: &str, name: &str, ask: &str) -> tokio::task::JoinHandle<Result<Applied, Rejected>> {
    let (way, thread, args) = (h.hub.way.clone(), ThreadId::parse(thread).unwrap(), json!({ "name": name, "ask": ask }));
    tokio::spawn(async move { way.send(Actor::Thread { thread }, None, "secret.totp_code", args, vec![]).await })
}

/// The machine's answer to the one live fetch it is asked for.
async fn fetched_live(mac: &mut StandIn, item: ExternalItem) {
    let id = fetch_asked(mac).await;
    fetch_answered(mac, id, item).await;
}

/// The one live fetch the machine is asked for, not yet answered.
async fn fetch_asked(mac: &mut StandIn) -> String {
    mac.until("the live fetch", |frame| if let HubFrame::VaultSyncJitFetch(order) = frame { Some(order.id.clone()) } else { None }).await
}

async fn fetch_answered(mac: &mut StandIn, id: String, item: ExternalItem) {
    use pill_proto::wire::VaultSyncJitFetched;
    mac.send(&NodeFrame::VaultSyncJitFetched(VaultSyncJitFetched { id, ok: true, item: Some(item), error: None, detail: None })).await;
}

/// The code a thread was given, six digits.
fn given_a_code(applied: Applied) {
    let given = serde_json::to_value(&applied.output).unwrap();
    assert_eq!(given["code"].as_str().map(str::len), Some(6), "{given}");
}

/// Refused as a thread in an Isolated VM is.
fn refused_in_a_vm(said: &str) -> bool {
    said.contains("isolated VM")
}

/// VS-1R3 with a Vault password on: an item a machine's manager keeps is
/// refused to a thread in an Isolated VM, as it asks for the unlock (VS-1R4)
/// and, unlocked before it was moved into the VM, as it is used, with no
/// machine asked; hidden, it reads as one not kept. The unlock is left
/// whole: the thread moved out of the VM has its code on that very one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_never_fetches_from_a_machine_for_a_thread_in_a_vm() {
    managers();
    let h = start_hub("vp-vm-jit").await;
    let mut member = h.client();
    let mut mac = vm_machine(&h).await;
    let (project, _) = h.project_and_thread();
    let thread = member.created("thread.create", json!({ "project": project, "title": "In the VM", "target": in_the_vm() }));
    let codes = || ExternalItem::new("o1", "Codes").with(|i| i.kind = SecretKind::Totp);
    pooled_live_source(&h, &mut mac, vec![codes()]).await;
    let (_, token) = h.enable().await;
    let name = "1p/codes";
    let hide = |hidden: bool| json!({ "secret": name, "allow_projects_list": !hidden, "settings_token": token });

    // Asked for in the VM: refused before any ask is raised.
    for action in ["totp", "use"] {
        let refused = raise(&mut h.thread(&thread), unlock_part(name, action)).expect_err("never from a machine");
        assert!(refused_in_a_vm(&refused), "{action}: {refused}");
    }
    // Whether it is fetched live not read: never taken for "it is not".
    let read_again = not_read(&h, "secret", "version", ("name", name));
    let refused = raise(&mut h.thread(&thread), unlock_part(name, "totp")).expect_err("not read");
    assert!(refused.contains("not read just now"), "{refused}");
    read_again();
    h.output("secret.set_policy", hide(true)).await;
    let (hidden, missing) = (raise(&mut h.thread(&thread), unlock_part(name, "totp")).unwrap_err(), raise(&mut h.thread(&thread), unlock_part("1p/none", "totp")).unwrap_err());
    assert!(missing.contains("nothing is kept"), "{missing}");
    assert_eq!(hidden.replace(name, "X"), missing.replace("1p/none", "X"));
    h.output("secret.set_policy", hide(false)).await;

    // Unlocked on the machine, then moved into the VM: refused as it is used.
    member.done("thread.set_target", json!({ "thread": thread, "target": on_the_machine() }));
    let ask = raise(&mut h.thread(&thread), unlock_part(name, "totp")).unwrap();
    h.unlock(&ask, "u").await;
    member.done("thread.set_target", json!({ "thread": thread, "target": in_the_vm() }));
    let refused = code_asked(&h, &thread, name, &ask).await.unwrap().expect_err("never from a machine");
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if refused_in_a_vm(reason)), "{refused:?}");
    h.output("secret.set_policy", hide(true)).await;
    let refused = why(&code_asked(&h, &thread, name, &ask).await.unwrap().expect_err("hidden"));
    assert!(refused.contains("no TOTP key is kept"), "{refused}");
    h.output("secret.set_policy", hide(false)).await;
    let until = tokio::time::Instant::now() + Duration::from_millis(500);
    while let Ok(frame) = mac.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        assert!(!matches!(frame, HubFrame::VaultSyncJitFetch(_)), "the machine was asked for an item");
    }

    member.done("thread.set_target", json!({ "thread": thread, "target": on_the_machine() }));
    let fetching = code_asked(&h, &thread, name, &ask);
    fetched_live(&mut mac, codes().with(|i| i.totp_uri = Some(format!("otpauth://totp/Codes:me?secret={SEED}&issuer=Codes")))).await;
    given_a_code(fetching.await.unwrap().expect("fetched on its machine"));
    mac.close().await;
    h.hub.stop().await;
}

/// VS-1R4 (#62590): a login its manager keeps, listed with no word of a
/// TOTP key, is unlocked for its code while the vault is locked, and its key
/// told only as it is fetched, by the hub (for a thread in an Isolated VM
/// too) or on a machine. One with none gives no code, and says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_logins_code_is_unlocked_and_fetched_from_its_manager() {
    let manager = managers().1.clone();
    let h = start_hub("vp-jit-login").await;
    let mut member = h.client();
    let mut mac = vm_machine(&h).await;
    let (project, _) = h.project_and_thread();
    let outside = member.created("thread.create", json!({ "project": project, "title": "On the machine", "target": on_the_machine() }));
    let inside = member.created("thread.create", json!({ "project": project, "title": "In the VM", "target": in_the_vm() }));
    let login = |id: &str, title: &str| {
        ExternalItem::new(id, title).with(|i| {
            i.kind = SecretKind::Password;
            i.vault = Some("Logins".into());
            i.username = "me".into();
            i.urls = vec!["https://portal.example.com".into()];
        })
    };
    let full = |item: ExternalItem, totp: bool| {
        item.with(|i| {
            i.password = "fetched-secret-0123".into();
            i.totp_uri = totp.then(|| format!("otpauth://totp/Portal:me?secret={SEED}&issuer=Portal"));
        })
    };
    let hub = [("j1", "Hub login"), ("j2", "Plain login")];
    for (id, title) in hub {
        manager.put_upstream(b"any", login(id, title));
    }
    let added = h.output("vault.source_add", json!({ "provider": "onepassword", "label": "Hub 1Password", "mode": "jit_metadata", "locality": "hub", "scope": { "vaults": ["Logins"] }, "schedule": { "every": "manual" }, "credential": "op-9876543210" })).await;
    h.output("vault.source_sync", json!({ "id": added["id"], "mode": "pull" })).await;
    manager.put_upstream(b"any", full(login("j1", "Hub login"), true));
    manager.put_upstream(b"any", full(login("j2", "Plain login"), false));
    pooled_live_source(&h, &mut mac, vec![login("p1", "Pool login")]).await;
    h.stocked(&project).await;
    h.send("secret.save", json!({ "name": "NO_CODE", "kind": "password", "value": json!({ "username": "me", "password": "hunter2-correct", "urls": ["https://example.com"] }).to_string() })).await.expect("kept");
    // Whether its manager may have a code of it not read is no "no".
    let read_again = not_read(&h, "secret", "version", ("name", "1p/logins/hub-login"));
    let refused = h.send("secret.totp_code", json!({ "name": "1p/logins/hub-login" })).await.expect_err("not read");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("not read just now")), "{refused:?}");
    read_again();
    let (_, token) = h.enable().await;
    let list = h.list(Some(&token));
    for name in ["1p/logins/hub-login", "1p/logins/plain-login", "1p/logins/pool-login"] {
        let entry = listed(&list, name);
        assert!(entry["kind"] == "password" && entry["meta"]["has_totp"] != true, "the premise, {name}: {entry}");
        assert!(h.hub.keys.test_secret(name).is_none(), "the premise: {name} is locked");
    }

    // By the hub: for a thread on a machine, and for one in a VM.
    for thread in [&outside, &inside] {
        let ask = raise(&mut h.thread(thread), unlock_part("1p/logins/hub-login", "totp")).unwrap();
        let locked = why(&code_asked(&h, thread, "1p/logins/hub-login", &ask).await.unwrap().expect_err("not unlocked yet"));
        assert!(locked.contains(LOCKED), "{locked}");
        h.unlock(&ask, "u").await;
        given_a_code(code_asked(&h, thread, "1p/logins/hub-login", &ask).await.unwrap().expect("fetched by the hub"));
        assert!(code_asked(&h, thread, "1p/logins/hub-login", &ask).await.unwrap().is_err(), "once");
    }
    // Nor is a link's form shown the use it was made with meanwhile.
    let mut agent = h.thread(&outside);
    let ask = raise(&mut agent, unlock_part("1p/logins/hub-login", "totp")).unwrap();
    let link = agent.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": "u" })).expect("a link");
    let shown = SecretIntake::GetSpec { token: token_of(link["output"]["url"].as_str().unwrap()), hub_key: None };
    let read_again = not_read(&h, "secret", "version", ("name", "1p/logins/hub-login"));
    let reply = h.answer(shown.clone()).await;
    assert!(!reply.ok && reply.spec.is_none() && reply.error.as_deref().is_some_and(|why| why.contains("try again")), "{reply:?}");
    read_again();
    assert!(h.answer(shown).await.ok, "the link as good as it was");
    // One whose fetched item has no TOTP key.
    let ask = raise(&mut h.thread(&outside), unlock_part("1p/logins/plain-login", "totp")).unwrap();
    h.unlock(&ask, "u").await;
    let none = why(&code_asked(&h, &outside, "1p/logins/plain-login", &ask).await.unwrap().expect_err("no key"));
    assert!(none.contains("no TOTP key") && !none.contains("fetched-secret-0123"), "{none}");

    // On its machine: never for the thread in the VM.
    let refused = raise(&mut h.thread(&inside), unlock_part("1p/logins/pool-login", "totp")).expect_err("never from a machine");
    assert!(refused_in_a_vm(&refused), "{refused}");
    let ask = raise(&mut h.thread(&outside), unlock_part("1p/logins/pool-login", "totp")).unwrap();
    h.unlock(&ask, "u").await;
    let fetching = code_asked(&h, &outside, "1p/logins/pool-login", &ask);
    fetched_live(&mut mac, full(login("p1", "Pool login"), true)).await;
    given_a_code(fetching.await.unwrap().expect("fetched on its machine"));

    // A login kept here that has none is refused as it always was.
    let refused = raise(&mut h.thread(&outside), unlock_part("NO_CODE", "totp")).unwrap_err();
    assert!(refused.contains("no `totp` use"), "{refused}");
    mac.close().await;
    h.hub.stop().await;
}

/// VS-1R4 (#62935): a thread in an Isolated VM fills nothing, so it is
/// refused as it asks to; hidden, the item reads as one not kept. Its codes
/// kept here it still has. Moved into the VM since it asked, the owner is
/// told before a password is tried, and may still say no. A spend is its
/// project's, so stays one its threads outside the VM pay with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_asks_for_no_fill_it_could_never_make() {
    let h = start_hub("vp-vm-fill").await;
    let mut member = h.client();
    let mut mac = vm_machine(&h).await;
    let (project, _) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let thread = member.created("thread.create", json!({ "project": project, "title": "In the VM", "target": in_the_vm() }));
    let buyer = member.created("thread.create", json!({ "project": project, "title": "On the machine", "target": on_the_machine() }));
    let mut agent = h.thread(&thread);
    for (secret, action) in [("TRAVEL_CARD", "card_fill"), ("TRAVEL_CARD", "use"), ("GH_LOGIN", "login_fill"), ("GH_LOGIN", "use")] {
        let refused = raise(&mut agent, unlock_part(secret, action)).expect_err("fills nothing");
        assert!(refused_in_a_vm(&refused) && refused.contains("fills no card or login"), "{secret} {action}: {refused}");
    }
    let missing = raise(&mut agent, unlock_part("NO_SUCH", "use")).unwrap_err();
    for (secret, action) in [("TRAVEL_CARD", "card_fill"), ("GH_LOGIN", "login_fill")] {
        h.output("secret.set_policy", json!({ "secret": secret, "allow_projects_list": false, "settings_token": token })).await;
        let hidden = raise(&mut agent, unlock_part(secret, action)).unwrap_err();
        assert_eq!(hidden.replace(secret, "X"), missing.replace("NO_SUCH", "X"), "{action}");
        h.output("secret.set_policy", json!({ "secret": secret, "settings_token": token })).await;
    }
    for secret in ["GH_LOGIN", "OPS_TOTP"] {
        let ask = raise(&mut agent, unlock_part(secret, "totp")).unwrap();
        h.unlock(&ask, "u").await;
        given_a_code(code_asked(&h, &thread, secret, &ask).await.unwrap().expect("kept by the hub"));
    }

    // Moved into the VM since it asked.
    member.done("thread.set_target", json!({ "thread": thread, "target": on_the_machine() }));
    let asks = [("GH_LOGIN", "login_fill"), ("TRAVEL_CARD", "card_fill")].map(|(secret, action)| raise(&mut agent, unlock_part(secret, action)).unwrap());
    member.done("thread.set_target", json!({ "thread": thread, "target": in_the_vm() }));
    for ask in &asks {
        let said = h.refused("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "password": "a wrong password" })).await;
        assert!(refused_in_a_vm(&said), "before the password is looked at: {said}");
    }
    let no = h.output("vault.unlock_for_ask", json!({ "ask": asks[0], "part": "u", "deny": true })).await;
    assert!(no["unlocked_until"].is_null(), "{no}");
    member.done("thread.set_target", json!({ "thread": thread, "target": on_the_machine() }));
    h.unlock(&asks[1], "u").await;

    // A spend raised in the VM, paid by its project's thread outside it.
    member.done("thread.set_target", json!({ "thread": thread, "target": in_the_vm() }));
    let ask = raise(&mut agent, spend(25000)).unwrap();
    h.unlock(&ask, "pay").await;
    assert_eq!(filled(&h, &mut mac, &buyer, "secret.card_fill", card_fill("card_number", Some(&ask))).await.as_deref(), Ok(PAN));
    let refused = filled(&h, &mut mac, &thread, "secret.card_fill", card_fill("card_number", Some(&ask))).await.unwrap_err();
    assert!(refused_in_a_vm(&refused), "{refused}");
    mac.close().await;
    h.hub.stop().await;
}

/// VS-1R4 P1-3 with a Vault password on: a login changed from Settings
/// keeps the notes and TOTP key it is never shown, opened with that very
/// screen's unlock; without it nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_logins_change_keeps_its_notes_and_totp_key() {
    let h = start_hub("vp-save-keeps").await;
    let (_, thread) = h.project_and_thread();
    let totp = format!("otpauth://totp/Bank:me?secret={SEED}&issuer=Bank");
    let save = |password: &str, extra: Value| {
        let mut value = json!({ "username": "me", "password": password, "urls": ["https://bank.example.com"] });
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": value.to_string(), "replace": true })
    };
    h.send("secret.save", save("first-0123", json!({ "totp_uri": totp, "notes": "PIN hint: the old house" }))).await.expect("kept");
    let (_, token) = h.enable().await;
    assert!(h.hub.keys.test_secret("BANK").is_none(), "the premise: locked");
    for given in [None, Some("vsu_nope")] {
        let mut args = save("never-0123", json!({}));
        if let Some(given) = given {
            args["settings_token"] = json!(given);
        }
        assert!(h.refused("secret.save", args).await.contains("Settings' Vault is locked"));
    }
    let mut args = save("second-0123", json!({ "totp_uri": "", "notes": " " }));
    args["settings_token"] = json!(token);
    h.output("secret.save", args).await;
    assert!(h.hub.keys.test_secret("BANK").is_none(), "locked still");
    assert_eq!(listed(&h.list(Some(&token)), "BANK")["meta"]["has_totp"], true);
    let ask = raise(&mut h.thread(&thread), unlock_part("BANK", "totp")).unwrap();
    h.unlock(&ask, "u").await;
    given_a_code(code_asked(&h, &thread, "BANK", &ask).await.unwrap().expect("its TOTP key is kept"));
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    let kept: Value = serde_json::from_str(&h.hub.keys.test_secret("BANK").unwrap().0).unwrap();
    assert_eq!((kept["password"].as_str(), kept["totp_uri"].as_str(), kept["notes"].as_str()), (Some("second-0123"), Some(totp.as_str()), Some("PIN hint: the old house")));
    h.hub.stop().await;
}

/// What no form shows of a card, in Settings or in an ask.
fn billing() -> Value {
    json!({ "billing_name": "A Member", "billing_address": "1 Example Street", "billing_email": "me@example.com", "notes": "For travel alone" })
}

/// Settings' save of the card `TRIPS` over the one kept, expiring in `year`:
/// as its sheet sends it, with `extra`.
fn card_replaced(year: i64, extra: Value) -> Value {
    let card = over(serde_json::from_str(CARD).unwrap(), json!({ "exp_year": year }));
    json!({ "name": "TRIPS", "kind": "card", "label": "Trips", "value": over(card, extra).to_string(), "replace": true })
}

/// The year `TRIPS` expires in, and what no form shows of it.
fn card_kept(h: &Hubbed) -> (Value, Value) {
    let kept = sealed_as(h, "TRIPS");
    let hidden = billing().as_object().unwrap().keys().filter(|key| kept.get(key.as_str()).is_some()).map(|key| (key.clone(), kept[key].clone())).collect();
    (kept["exp_year"].clone(), Value::Object(hidden))
}

/// A card written over from Settings keeps the billing details and notes its
/// sheet never shows; those given are the new ones. Only a card's over a card.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_changed_in_settings_keeps_its_billing_details() {
    let h = start_hub("vp-save-card-keeps").await;
    h.send("secret.save", card_replaced(2030, billing())).await.expect("kept");
    h.output("secret.save", card_replaced(2034, json!({}))).await;
    assert_eq!(card_kept(&h), (json!(2034), billing()));
    let told = listed(&h.list(None), "TRIPS").clone();
    assert_eq!((&told["label"], &told["meta"]["exp_year"]), (&json!("Trips"), &json!(2034)), "{told}");
    h.output("secret.save", card_replaced(2035, json!({ "billing_email": "new@example.com", "billing_name": "", "notes": " " }))).await;
    assert_eq!(card_kept(&h), (json!(2035), over(billing(), json!({ "billing_email": "new@example.com" }))));

    // Together past a secret's most: refused, with nothing written.
    let long = "x".repeat(40 * 1024);
    h.output("secret.save", card_replaced(2036, json!({ "notes": long }))).await;
    let before = h.hub.keys.test_secret("TRIPS").unwrap();
    assert!(h.refused("secret.save", card_replaced(2037, json!({ "billing_address": long }))).await.contains("with what is kept already"));
    assert_eq!(h.hub.keys.test_secret("TRIPS").unwrap(), before, "nothing was written");

    // Another kind's over a card, and a card's over another kind.
    h.output("secret.save", json!({ "name": "TRIPS", "kind": "api_key", "value": API_KEY, "replace": true })).await;
    assert_eq!(h.hub.keys.test_secret("TRIPS").unwrap().0, API_KEY);
    h.output("secret.save", card_replaced(2038, json!({}))).await;
    assert_eq!(card_kept(&h), (json!(2038), json!({})));
    h.hub.stop().await;
}

/// With a Vault password on, a card written over from Settings is opened
/// with that very screen's unlock, for what it is never shown; without it
/// nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_cards_change_keeps_its_billing_details() {
    let h = start_hub("vp-save-card-locked").await;
    h.send("secret.save", card_replaced(2030, billing())).await.expect("kept");
    h.enable().await;
    assert!(h.hub.keys.test_secret("TRIPS").is_none(), "the premise: locked");
    for given in [None, Some("vsu_nope")] {
        let mut args = card_replaced(2033, json!({}));
        if let Some(given) = given {
            args["settings_token"] = json!(given);
        }
        assert!(h.refused("secret.save", args).await.contains("Settings' Vault is locked"));
    }
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(card_kept(&h), (json!(2030), billing()), "left as it was");

    let (_, token) = h.enable().await;
    h.output("secret.save", over(card_replaced(2034, json!({ "notes": "" })), json!({ "settings_token": token }))).await;
    assert!(h.hub.keys.test_secret("TRIPS").is_none(), "locked still");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(card_kept(&h), (json!(2034), billing()));
    h.hub.stop().await;
}

/// A card whose billing details cannot be told is never written over from
/// Settings: not one whose value does not read as a card, nor one whose kind
/// was not read just then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_that_does_not_read_is_never_changed_in_settings() {
    let h = start_hub("vp-save-card-unread").await;
    h.send("secret.save", card_replaced(2030, billing())).await.expect("kept");
    let read_again = not_read(&h, "secret_meta", "kind", ("name", "TRIPS"));
    let refused = h.send("secret.save", card_replaced(2034, json!({}))).await.expect_err("its kind is not told");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("keys.db")), "{refused:?}");
    read_again();
    assert_eq!(card_kept(&h), (json!(2030), billing()), "nothing was written");

    sealed_beneath(&h, "TRIPS", r#"{"v":1,"kind":"card","notes":"cut sho"#);
    let before = h.hub.keys.test_secret("TRIPS").unwrap();
    assert!(h.refused("secret.save", card_replaced(2034, json!({}))).await.contains("the kept secret could not be read"));
    assert_eq!(h.hub.keys.test_secret("TRIPS").unwrap(), before, "nothing was written");
    h.hub.stop().await;
}

/// Settings: nor is a login whose value does not read as one. Its notes and
/// TOTP key may be in it still, so it is never taken for one with none;
/// another kind is written over it whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_that_does_not_read_is_never_changed_in_settings() {
    let h = start_hub("vp-save-login-corrupt").await;
    let save = |password: &str| json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": json!({ "username": "me", "password": password, "urls": ["https://bank.example.com"] }).to_string(), "replace": true });
    h.send("secret.save", save("first-0123")).await.expect("kept");
    sealed_beneath(&h, "BANK", r#"{"v":2,"kind":"password","password":"first-0123","notes":"PIN hint: cut sho"#);
    let before = h.hub.keys.test_secret("BANK").unwrap();
    let noted = h.hub.keys.secret_typed("BANK").unwrap();
    let refused = h.send("secret.save", save("second-0123")).await.expect_err("never written over unread");
    assert!(matches!(&refused, Rejected::Invalid { .. }) && why(&refused).contains("the kept secret could not be read"), "{refused:?}");
    assert!(!why(&refused).contains("0123") && !why(&refused).contains("PIN"), "no value is said back: {refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), before, "nothing was written, its version included");
    assert_eq!(h.hub.keys.secret_typed("BANK").unwrap(), noted, "what is noted of it as it was");

    // As the refusal says to: deleted, then added again.
    h.output("secret.delete", json!({ "name": "BANK" })).await;
    h.output("secret.save", save("second-0123")).await;
    assert_eq!(sealed_as(&h, "BANK")["password"], "second-0123");

    // Another kind has none of a login's fields to keep.
    sealed_beneath(&h, "BANK", "cut sho");
    h.output("secret.save", json!({ "name": "BANK", "kind": "api_key", "value": "sk-sample-0123", "replace": true })).await;
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap().0.as_str(), "sk-sample-0123");
    h.hub.stop().await;
}

/// A login written over while what is noted of it cannot be read is
/// refused as failed, never taken for one with nothing to carry over: its
/// value, notes and TOTP key stay as they were, and the same save sent
/// again once it reads keeps them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_whose_kind_cannot_be_read_is_never_written_over() {
    let h = start_hub("vp-save-unread").await;
    let totp = format!("otpauth://totp/Bank:me?secret={SEED}&issuer=Bank");
    let save = |password: &str, extra: Value| {
        let mut value = json!({ "username": "me", "password": password, "urls": ["https://bank.example.com"] });
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": value.to_string(), "replace": true })
    };
    h.send("secret.save", save("first-0123", json!({ "totp_uri": totp, "notes": "PIN hint: the old house" }))).await.expect("kept");
    let first = h.hub.keys.test_secret("BANK").unwrap();

    // Its value still reads; what is noted of it does not.
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let noted: String = db.query_row("SELECT meta_json FROM secret_meta WHERE name = 'BANK'", [], |row| row.get(0)).unwrap();
    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = x'00' WHERE name = 'BANK'", []).unwrap(), 1);
    let second = save("second-0123", json!({ "totp_uri": "", "notes": "" }));
    let refused = h.send("secret.save", second.clone()).await.expect_err("never written over unread");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("keys.db")), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), first, "nothing was written, its version included");

    // Read again, the same save is taken, with what it was never shown.
    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = ?1 WHERE name = 'BANK'", [&noted]).unwrap(), 1);
    h.output("secret.save", second).await;
    let kept: Value = serde_json::from_str(&h.hub.keys.test_secret("BANK").unwrap().0).unwrap();
    assert_eq!((kept["password"].as_str(), kept["totp_uri"].as_str(), kept["notes"].as_str()), (Some("second-0123"), Some(totp.as_str()), Some("PIN hint: the old house")));
    h.hub.stop().await;
}

/// One whose value was not read just then is refused as failed too, never
/// told to be kept under a new name, which would make a second login without
/// its notes and TOTP key. One that was read and does not open still is told
/// so: no other try reads it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_whose_value_was_not_read_is_saved_again_not_anew() {
    let h = start_hub("vp-save-value-unread").await;
    let save = |password: &str| json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": json!({ "username": "me", "password": password, "urls": ["https://bank.example.com"] }).to_string(), "replace": true });
    h.send("secret.save", save("first-0123")).await.expect("kept");
    let first = h.hub.keys.test_secret("BANK").unwrap();

    let read_again = not_read(&h, "secret", "version", ("name", "BANK"));
    let refused = h.send("secret.save", save("second-0123")).await.expect_err("never written over unread");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("keys.db") && !error.contains("new name")), "{refused:?}");
    read_again();
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), first, "nothing was written");

    let opens_again = not_read(&h, "secret", "value", ("name", "BANK"));
    let refused = h.send("secret.save", save("second-0123")).await.expect_err("it does not open");
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("under a new name")), "{refused:?}");
    opens_again();
    h.output("secret.save", save("second-0123")).await;
    assert!(h.hub.keys.test_secret("BANK").unwrap().0.contains("second-0123"));
    h.hub.stop().await;
}

/// A purchase naming a card that was not read just then is not told that no
/// card is kept, and is raised once it reads. A card the asker does not reach
/// is refused as one never kept, read or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purchase_whose_card_was_not_read_is_asked_again() {
    let h = start_hub("vp-spend-unread").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let elsewhere = h.client().created("project.create", json!({ "name": "Elsewhere" }));
    h.send("secret.save", json!({ "name": "THEIR_CARD", "kind": "card", "value": CARD, "owner": format!("project:{elsewhere}") })).await.expect("kept");
    let mut agent = h.thread(&thread);
    let theirs = || over(spend(25000), json!({ "card": "THEIR_CARD" }));
    let read = raise(&mut agent, theirs()).expect_err("another project's");
    assert!(read.contains("no card is kept"), "{read}");

    let read_again = ["TRAVEL_CARD", "THEIR_CARD"].map(|card| not_read(&h, "secret_meta", "kind", ("name", card)));
    let unread = raise(&mut agent, spend(25000)).expect_err("not read");
    assert!(unread.contains("keys.db") && !unread.contains("no card is kept"), "{unread}");
    assert_eq!(raise(&mut agent, theirs()).expect_err("another project's"), read, "told no more of it");
    read_again.into_iter().for_each(|read| read());
    raise(&mut agent, spend(25000)).expect("raised");
    h.hub.stop().await;
}

/// An ask's `secret` part for `name`, of `kind`.
fn secret_part(name: &str, kind: &str) -> Value {
    json!({ "id": "k", "kind": "secret", "name": name, "what": "What the booking signs in with", "secret_kind": kind })
}

/// The owner's answer to [`secret_part`], written over what is kept.
fn written_over(ask: &str, value: &str) -> Value {
    json!({ "ask": ask, "part": "k", "value": { "kind": "given", "secret": value, "replace": true }, "through": "web" })
}

/// A login as the ask's form gives it: no notes, no TOTP key.
fn form_login(username: &str, password: &str) -> String {
    json!({ "username": username, "password": password, "urls": ["https://bank.example.com"] }).to_string()
}

/// A kept login with what no form shows of it: its TOTP key and notes.
async fn bank_kept(h: &Hubbed) -> String {
    let totp = format!("otpauth://totp/Bank:me?secret={SEED}&issuer=Bank");
    let value = json!({ "username": "me", "password": "first-0123", "urls": ["https://bank.example.com"], "totp_uri": totp, "notes": "PIN hint: the old house" });
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": value.to_string() })).await.expect("kept");
    totp
}

/// The login kept as `name`: its username, password, TOTP key and notes.
fn login_kept(h: &Hubbed, name: &str) -> [String; 4] {
    let kept: Value = serde_json::from_str(&h.hub.keys.test_secret(name).expect("kept, and open").0).unwrap();
    ["username", "password", "totp_uri", "notes"].map(|key| kept[key].as_str().unwrap_or_default().to_owned())
}

/// A login written over by an ask's answer keeps the notes and TOTP key the
/// ask's form never shows. Only a login's over a login: a new one has none,
/// one given its own keeps those, and another kind is written as given.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_written_over_by_an_answer_keeps_its_notes_and_totp_key() {
    let h = start_hub("vp-ask-keeps").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let totp = bank_kept(&h).await;
    let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
    h.send("ask.answer", written_over(&ask, &form_login("new-me", "second-0123"))).await.expect("written over");
    assert_eq!(login_kept(&h, "BANK"), ["new-me", "second-0123", totp.as_str(), "PIN hint: the old house"]);
    let meta = listed(&h.list(None), "BANK")["meta"].clone();
    assert_eq!((meta["has_totp"].as_bool(), meta["username"].as_str()), (Some(true), Some("new-me")), "{meta}");

    // Given its own, those are kept.
    let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
    let own = json!({ "username": "me", "password": "third-0123", "notes": "A new note" }).to_string();
    h.send("ask.answer", written_over(&ask, &own)).await.expect("written over");
    assert_eq!(login_kept(&h, "BANK"), ["me", "third-0123", totp.as_str(), "A new note"]);

    // A new login has nothing carried into it.
    let ask = raise(&mut agent, secret_part("SHOP", "password")).unwrap();
    h.send("ask.answer", json!({ "ask": ask, "part": "k", "value": { "kind": "given", "secret": form_login("me", "shop-0123") }, "through": "web" })).await.expect("kept");
    assert_eq!(login_kept(&h, "SHOP"), ["me", "shop-0123", "", ""]);

    // Nor has a login over another kind, or another kind over a login.
    h.send("secret.save", json!({ "name": "OPS", "kind": "api_key", "value": API_KEY })).await.expect("kept");
    let ask = raise(&mut agent, secret_part("OPS", "password")).unwrap();
    h.send("ask.answer", written_over(&ask, &form_login("me", "ops-0123"))).await.expect("written over");
    assert_eq!(login_kept(&h, "OPS"), ["me", "ops-0123", "", ""]);
    let ask = raise(&mut agent, secret_part("BANK", "api_key")).unwrap();
    h.send("ask.answer", written_over(&ask, API_KEY)).await.expect("written over");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap().0, API_KEY);
    h.hub.stop().await;
}

/// An answer over a login whose kind cannot be read is refused as failed
/// with nothing written, and the ask left open: the same answer sent again
/// once it reads is taken, with the login's notes and TOTP key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_writes_over_a_login_whose_kind_cannot_be_read() {
    let h = start_hub("vp-ask-unread").await;
    let (_, thread) = h.project_and_thread();
    let totp = bank_kept(&h).await;
    let first = h.hub.keys.test_secret("BANK").unwrap();
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let answer = written_over(&ask, &form_login("me", "second-0123"));

    // Its value still reads; what is noted of it does not.
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let noted: String = db.query_row("SELECT meta_json FROM secret_meta WHERE name = 'BANK'", [], |row| row.get(0)).unwrap();
    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = x'00' WHERE name = 'BANK'", []).unwrap(), 1);
    let refused = h.send("ask.answer", answer.clone()).await.expect_err("never written over unread");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("could not be kept") && error.contains("keys.db")), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), first, "nothing was written, its version included");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");

    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = ?1 WHERE name = 'BANK'", [&noted]).unwrap(), 1);
    h.send("ask.answer", answer).await.expect("written over");
    assert_eq!(login_kept(&h, "BANK"), ["me", "second-0123", totp.as_str(), "PIN hint: the old house"]);
    h.hub.stop().await;
}

/// Locked by the Vault password, a login's notes and TOTP key cannot be
/// read, and an answer opens nothing: it is refused, the login left as it
/// was, and picked as saved instead. Another kind is written over as before
/// (`what_is_kept_while_locked_is_locked`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_writes_over_a_locked_login() {
    let h = start_hub("vp-ask-locked").await;
    let (_, thread) = h.project_and_thread();
    let totp = bank_kept(&h).await;
    h.enable().await;
    assert!(h.hub.keys.test_secret("BANK").is_none(), "the premise: locked");
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let refused = h.send("ask.answer", written_over(&ask, &form_login("me", "never-0123"))).await.expect_err("never written over unseen");
    // The app tells it by these words (`client/app/src/asks/refusal.ts`),
    // apart from a secret that could not be read.
    let said = why(&refused);
    assert!(matches!(&refused, Rejected::NotAllowed { .. }) && said.contains("locked by the Vault password") && !said.contains("could not be read"), "{refused:?}");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.send("ask.answer", json!({ "ask": ask, "part": "k", "value": { "kind": "given", "saved": "BANK" }, "through": "web" })).await.expect("picked by its name");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(login_kept(&h, "BANK"), ["me", "first-0123", totp.as_str(), "PIN hint: the old house"]);
    h.hub.stop().await;
}

/// Only a login over a login is refused while locked: one answered over a
/// locked key, which has no notes or TOTP key to lose, is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_writes_a_login_over_a_locked_key() {
    let h = start_hub("vp-ask-locked-key").await;
    let (_, thread) = h.project_and_thread();
    h.send("secret.save", json!({ "name": "OPS", "kind": "api_key", "value": API_KEY })).await.expect("kept");
    h.enable().await;
    assert!(h.hub.keys.test_secret("OPS").is_none(), "the premise: locked");
    let ask = raise(&mut h.thread(&thread), secret_part("OPS", "password")).unwrap();
    h.send("ask.answer", written_over(&ask, &form_login("me", "ops-0123"))).await.expect("written over");
    assert!(h.hub.keys.test_secret("OPS").is_none(), "locked still");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(login_kept(&h, "OPS"), ["me", "ops-0123", "", ""]);
    h.hub.stop().await;
}

/// A locked secret whose kind cannot be read may be a login: refused as
/// failed, to be tried again, never written over as another kind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_writes_over_a_locked_secret_whose_kind_cannot_be_read() {
    let h = start_hub("vp-ask-locked-unread").await;
    let (_, thread) = h.project_and_thread();
    let totp = bank_kept(&h).await;
    h.enable().await;
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let noted: String = db.query_row("SELECT meta_json FROM secret_meta WHERE name = 'BANK'", [], |row| row.get(0)).unwrap();
    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = x'00' WHERE name = 'BANK'", []).unwrap(), 1);
    let refused = h.send("ask.answer", written_over(&ask, &form_login("me", "never-0123"))).await.expect_err("never written over unread");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("could not be kept") && error.contains("keys.db")), "{refused:?}");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = ?1 WHERE name = 'BANK'", [&noted]).unwrap(), 1);
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(login_kept(&h, "BANK"), ["me", "first-0123", totp.as_str(), "PIN hint: the old house"]);
    h.hub.stop().await;
}

/// The owner's answer to [`secret_part`] with the Vault password, or the
/// recovery key, in the same step.
fn replaced(ask: &str, value: &str, proof: (&str, &str)) -> Value {
    json!({ "ask": ask, "part": "k", "secret": value, proof.0: proof.1 })
}

/// A locked login is written over from its ask with the password, or the
/// recovery key, typed there: its notes and TOTP key stay, the vault stays
/// locked, nothing is unlocked for the thread or for Settings, and nothing
/// typed is written anywhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_with_the_password_writes_over_a_locked_login() {
    let h = start_hub("vp-ask-replace").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let totp = bank_kept(&h).await;
    let (recovery, token) = h.enable().await;
    h.output("vault.settings_lock", json!({ "settings_token": token })).await;
    for (proof, user, password) in [(("password", PASSWORD), "new-me", "second-0123"), (("recovery_key", recovery.as_str()), "newer-me", "third-0123")] {
        let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
        let done = h.send("vault.replace_secret_for_ask", replaced(&ask, &form_login(user, password), proof)).await.expect("written over");
        let row = h.client().ask_row(&ask);
        assert_eq!(row["state"], "answered");
        let given = row["parts"][0]["answer"]["value"].clone();
        assert_eq!((given["kind"].as_str(), given["kept"].as_str(), given["how_kept"].as_str()), (Some("given"), Some("BANK"), Some("replaced")), "{given}");
        let told = format!("{row} {}", serde_json::to_string(&done).unwrap());
        for typed in [password, proof.1, SEED, "PIN hint"] {
            assert!(!told.contains(typed), "told of it");
        }
        // Locked still, for the thread that asked, and for every screen.
        assert!(h.hub.keys.vault_lock_on() && h.hub.keys.test_secret("BANK").is_none(), "locked still");
        assert!(said(agent.cmd("secret.totp_code", json!({ "name": "BANK", "ask": ask }))).contains(LOCKED), "no unlock is given");
        assert_eq!(h.output("vault.lock_status", json!({})).await["settings_unlocked"], false);
        assert_eq!(h.list(None)["vault_locked"], true);
        assert!(h.refused("secret.save", json!({ "name": "OTHER", "kind": "api_key", "value": API_KEY })).await.contains("Settings' Vault is locked"));
        // Answered, it is not answered again, whatever the password.
        assert!(h.send("vault.replace_secret_for_ask", replaced(&ask, &form_login(user, "never-0123"), ("password", "a wrong password"))).await.is_err());
        for secret in [PASSWORD, recovery.as_str(), password, "never-0123", SEED, "PIN hint"] {
            assert_eq!(on_disk(&h.data, secret), Vec::<String>::new(), "{secret} is on disk");
        }
    }
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(login_kept(&h, "BANK"), ["newer-me", "third-0123", totp.as_str(), "PIN hint: the old house"]);
    // Off, there is nothing to open: the ask is answered as any other.
    let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
    assert!(h.refused("vault.replace_secret_for_ask", replaced(&ask, &form_login("me", "never-0123"), ("password", PASSWORD))).await.contains("no Vault password is on"));
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.send("ask.answer", written_over(&ask, &form_login("me", "fourth-0123"))).await.expect("written over");
    assert_eq!(login_kept(&h, "BANK"), ["me", "fourth-0123", totp.as_str(), "PIN hint: the old house"]);
    h.hub.stop().await;
}

/// Opened with the password, a locked login keeps all that its ask's form
/// never shows, as one that is not locked does: its label, every address, a
/// username left blank, its notes and its TOTP key, whose issuer and account
/// are in it. The vault stays locked, and nothing is unlocked by it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_login_written_over_with_the_password_keeps_all_its_form_never_shows() {
    let h = start_hub("vp-ask-replace-keeps").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let (bank, app, new) = ("https://bank.example.com/", "https://app.bank.example.net/", "https://new.example.org/");
    let totp = format!("otpauth://totp/Bank:me?secret={SEED}&issuer=Bank");
    let value = json!({ "username": "me", "password": "first-0123", "urls": [bank, app], "totp_uri": totp, "notes": "PIN hint: the old house" });
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": value.to_string() })).await.expect("kept");
    let (_, token) = h.enable().await;
    h.output("vault.settings_lock", json!({ "settings_token": token })).await;
    // As the ask's form sends it (`buildPayload`, client/sync/src/vault.ts).
    let form = |username: &str, password: &str, url: &str| json!({ "v": 1, "kind": "password", "username": username, "password": password, "url": url }).to_string();

    // One it has already is not kept twice; a new one goes first.
    for (username, password, url, name, urls) in [
        ("", "second-0123", "", "me", json!([bank, app])),
        ("", "third-0123", app, "me", json!([app, bank])),
        ("other", "fourth-0123", new, "other", json!([new, app, bank])),
    ] {
        let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
        h.send("vault.replace_secret_for_ask", replaced(&ask, &form(username, password, url), ("password", PASSWORD))).await.expect("written over");
        assert_eq!(h.client().ask_row(&ask)["state"], "answered");
        assert!(h.hub.keys.vault_lock_on() && h.hub.keys.test_secret("BANK").is_none(), "locked still");
        assert!(said(agent.cmd("secret.totp_code", json!({ "name": "BANK", "ask": ask }))).contains(LOCKED), "no unlock is given");
        assert_eq!(h.output("vault.lock_status", json!({})).await["settings_unlocked"], false);
        assert_eq!(h.hub.keys.secret_typed("BANK").unwrap().label.as_deref(), Some("Bank"));

        h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
        let kept = sealed_as(&h, "BANK");
        assert_eq!((&kept["username"], &kept["password"], &kept["urls"]), (&json!(name), &json!(password), &urls));
        assert_eq!((&kept["totp_uri"], &kept["notes"]), (&json!(totp), &json!("PIN hint: the old house")));
        let told = listed(&h.list(None), "BANK");
        assert_eq!((&told["label"], &told["meta"]["urls"], &told["meta"]["has_totp"]), (&json!("Bank"), &urls, &json!(true)), "{told}");
        let (_, token) = h.enable().await;
        h.output("vault.settings_lock", json!({ "settings_token": token })).await;
    }
    h.hub.stop().await;
}

/// The right password writes nothing over a locked login that has no room
/// for the address given, or that opens and is no login: refused, the ask
/// left open and what is kept left as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_login_that_cannot_keep_what_it_has_is_not_written_over() {
    let h = start_hub("vp-ask-replace-full").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let urls: Vec<String> = (0..32).map(|i| format!("https://site{i}.example.com/")).collect();
    let full = json!({ "username": "me", "password": "first-0123", "urls": urls }).to_string();
    let form = json!({ "username": "me", "password": "never-0123", "url": "https://one-more.example.com" }).to_string();
    for (damaged, words) in [(false, "at most 32 urls"), (true, "could not be read")] {
        h.send("secret.save", json!({ "name": "BANK", "kind": "password", "value": full, "replace": true })).await.expect("kept");
        if damaged {
            sealed_beneath(&h, "BANK", "no login");
        }
        let first = h.hub.keys.test_secret("BANK").unwrap().0;
        h.enable().await;
        let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
        let refused = h.send("vault.replace_secret_for_ask", replaced(&ask, &form, ("password", PASSWORD))).await.expect_err("never written over");
        assert!(why(&refused).contains(words), "{refused:?}");
        assert_eq!(h.client().ask_row(&ask)["state"], "open");
        assert!(h.hub.keys.test_secret("BANK").is_none(), "locked still");
        h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
        assert_eq!(h.hub.keys.test_secret("BANK").unwrap().0, first, "nothing was written");
    }
    h.hub.stop().await;
}

/// The same id sent again (its first answer was lost) is told the first
/// answer, and writes nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_logins_replacement_sent_again_is_made_once() {
    let h = start_hub("vp-ask-replace-again").await;
    let (_, thread) = h.project_and_thread();
    bank_kept(&h).await;
    h.enable().await;
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let version = || h.hub.keys.secret_names().into_iter().find(|(name, _)| name == "BANK").expect("kept").1;
    let was = version();
    let again = || h.hub.way.send(Actor::Member { member: h.owner.clone() }, Some("replace-once".into()), "vault.replace_secret_for_ask", replaced(&ask, &form_login("me", "second-0123"), ("password", PASSWORD)), vec![]);
    assert!(!again().await.expect("written over").replayed);
    let now = version();
    assert_ne!(now, was);
    assert!(again().await.expect("told again").replayed);
    assert_eq!(version(), now, "written once");
    h.hub.stop().await;
}

/// A wrong password leaves the ask open and the login as it was, to be tried
/// again; and is one count with every other way in, held to the same wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_password_writes_over_no_locked_login() {
    let h = start_hub("vp-ask-replace-wrong").await;
    let (_, thread) = h.project_and_thread();
    let totp = bank_kept(&h).await;
    let (recovery, _) = h.enable().await;
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let names = h.hub.keys.secret_names();
    let login = form_login("me", "second-0123");
    let bad_key = recovery.replacen("PRK1-", "PRK1-ZZZZ-", 1);
    assert_eq!(h.refused("vault.replace_secret_for_ask", replaced(&ask, &login, ("password", "a wrong password"))).await, "that is not the Vault password");
    assert_eq!(h.refused("vault.replace_secret_for_ask", replaced(&ask, &login, ("recovery_key", &bad_key))).await, "that is not the recovery key");
    // One of the two, never both or neither: no try of either.
    let mut both = replaced(&ask, &login, ("password", PASSWORD));
    both["recovery_key"] = json!(recovery);
    assert!(h.refused("vault.replace_secret_for_ask", both).await.contains("not both"));
    assert!(h.refused("vault.replace_secret_for_ask", json!({ "ask": ask, "part": "k", "secret": login })).await.contains("give the Vault password"));
    assert!(h.refused("vault.replace_secret_for_ask", json!({ "ask": ask, "part": "k", "password": PASSWORD })).await.contains("the secret is empty"));
    for _ in 0..3 {
        assert_eq!(h.refused("vault.settings_unlock", json!({ "password": "a wrong password" })).await, "that is not the Vault password");
    }
    assert!(h.refused("vault.replace_secret_for_ask", replaced(&ask, &login, ("password", PASSWORD))).await.contains("try again in 1 seconds"), "the right one waits too");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    assert_eq!(h.hub.keys.secret_names(), names, "nothing was written, no version included");
    h.clock.advance(1_000);
    h.send("vault.replace_secret_for_ask", replaced(&ask, &login, ("password", PASSWORD))).await.expect("the same ask, tried again");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(login_kept(&h, "BANK"), ["me", "second-0123", totp.as_str(), "PIN hint: the old house"]);
    h.hub.stop().await;
}

/// The owner's alone, and an answer to a part asking for a login alone, as
/// it was read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_login_is_written_over_by_its_owner_for_a_logins_part_alone() {
    use pill_proto::{IdGen, Member, MemberRole, Revision};
    let h = start_hub("vp-ask-replace-owner").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    bank_kept(&h).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    let names = h.hub.keys.secret_names();
    let login = form_login("me", "never-0123");
    let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();

    let bea: MemberId = IdGen::new().id(2);
    let row = Member { id: bea.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
    let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![row.id.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    let hers = h.hub.way.send(Actor::Member { member: bea }, None, "vault.replace_secret_for_ask", replaced(&ask, &login, ("password", PASSWORD)), vec![]).await.expect_err("no owner");
    assert!(why(&hers).contains("the vault is the owner's"), "{hers:?}");
    assert!(agent.cmd("vault.replace_secret_for_ask", replaced(&ask, &login, ("password", PASSWORD))).is_err(), "nor the thread that asked");

    // Another part takes no password with its answer, nor is one tried.
    let key = raise(&mut agent, secret_part("DEPLOY_KEY", "api_key")).unwrap();
    assert!(h.refused("vault.replace_secret_for_ask", replaced(&key, API_KEY, ("password", "a wrong password"))).await.contains("asking for a login"));
    let unlock = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    assert!(h.refused("vault.replace_secret_for_ask", json!({ "ask": unlock, "part": "u", "secret": login, "password": PASSWORD })).await.contains("only a `secret` part"));
    // Nor one read before it was rewritten.
    let mut stale = replaced(&ask, &login, ("password", "a wrong password"));
    stale["expect_rev"] = h.client().ask_row(&ask)["rev"].clone();
    assert!(stale["expect_rev"].is_u64(), "the premise: {stale}");
    let mut plainer = secret_part("BANK", "password");
    plainer["what"] = json!("The bank's own sign-in");
    agent.cmd("ask.update", json!({ "ask": ask, "reason": "Said plainer.", "replace_parts": [plainer] })).expect("rewritten");
    assert!(h.refused("vault.replace_secret_for_ask", stale).await.contains("changed while it was being answered"));
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    assert_eq!(h.hub.keys.secret_names(), names, "nothing was written");
    h.hub.stop().await;
}

/// A login kept for another project's work is refused before the password is
/// looked at, in the same words whatever it is: no try is spent, and nothing
/// told of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_login_past_the_asks_reach_is_refused_before_the_password() {
    let h = start_hub("vp-ask-replace-wall").await;
    let (_, thread) = h.project_and_thread();
    let elsewhere = h.client().created("project.create", json!({ "name": "Elsewhere" }));
    let login = json!({ "username": "them", "password": "theirs-0123", "urls": ["https://bank.example.com"], "notes": "PIN hint" }).to_string();
    for (name, kind, value) in [("THEIR_LOGIN", "password", login.as_str()), ("THEIR_KEY", "api_key", API_KEY)] {
        h.send("secret.save", json!({ "name": name, "kind": kind, "value": value, "owner": format!("project:{elsewhere}") })).await.expect("kept");
    }
    h.enable().await;
    let mut agent = h.thread(&thread);
    let names = h.hub.keys.secret_names();
    for name in ["THEIR_LOGIN", "THEIR_KEY"] {
        let ask = raise(&mut agent, secret_part(name, "password")).unwrap();
        // More than the tries there are: none is spent.
        for given in ["a wrong password", "a wrong password", "a wrong password", PASSWORD] {
            let refused = h.refused("vault.replace_secret_for_ask", replaced(&ask, &form_login("me", "never-0123"), ("password", given))).await;
            assert_eq!(refused, format!("`{name}` is kept for work this ask's project does not share (another project's, or across a compartment's wall): it is never picked or written over from here; keep this one under a new name"));
        }
        assert_eq!(h.client().ask_row(&ask)["state"], "open");
        // Whose it is not read, it is not taken for the ask's own either, nor
        // is the password looked at.
        let read_again = not_read(&h, "secret_meta", "owner", ("name", name));
        for given in ["a wrong password", PASSWORD] {
            let refused = h.refused("vault.replace_secret_for_ask", replaced(&ask, &form_login("me", "never-0123"), ("password", given))).await;
            assert!(refused.contains("keys.db"), "{name}: {refused}");
        }
        read_again();
        assert_eq!(h.client().ask_row(&ask)["state"], "open");
    }
    assert_eq!(h.hub.keys.secret_names(), names, "nothing was written");
    h.output("vault.settings_unlock", json!({ "password": PASSWORD })).await;
    h.hub.stop().await;
}

/// What is noted of the login not read, it is refused as failed with
/// nothing written: the same answer sent again once it reads keeps the notes
/// and TOTP key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_login_that_cannot_be_read_is_never_written_over_with_the_password() {
    let h = start_hub("vp-ask-replace-unread").await;
    let (_, thread) = h.project_and_thread();
    let totp = bank_kept(&h).await;
    h.enable().await;
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let answer = replaced(&ask, &form_login("me", "second-0123"), ("password", PASSWORD));
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let names = h.hub.keys.secret_names();
    // What is noted of it, then its sealed value, each unreadable for a while.
    let noted: String = db.query_row("SELECT meta_json FROM secret_meta WHERE name = 'BANK'", [], |row| row.get(0)).unwrap();
    let sealed: Vec<u8> = db.query_row("SELECT value FROM secret WHERE name = 'BANK'", [], |row| row.get(0)).unwrap();
    let mut torn = sealed.clone();
    *torn.last_mut().unwrap() ^= 1;
    for of_its_value in [false, true] {
        let changed = if of_its_value { db.execute("UPDATE secret SET value = ?1 WHERE name = 'BANK'", [&torn]) } else { db.execute("UPDATE secret_meta SET meta_json = x'00' WHERE name = 'BANK'", []) };
        assert_eq!(changed.unwrap(), 1);
        // Read, and does not open: no other try will do, so it is said to be so.
        let refused = h.refused("vault.replace_secret_for_ask", answer.clone()).await;
        assert_eq!(refused.contains("keep this one under a new name"), of_its_value, "{refused}");
        assert_eq!(h.client().ask_row(&ask)["state"], "open");
        assert_eq!(h.hub.keys.secret_names(), names, "nothing was written, its version included");
        let changed = if of_its_value { db.execute("UPDATE secret SET value = ?1 WHERE name = 'BANK'", [&sealed]) } else { db.execute("UPDATE secret_meta SET meta_json = ?1 WHERE name = 'BANK'", [&noted]) };
        assert_eq!(changed.unwrap(), 1);
    }
    h.send("vault.replace_secret_for_ask", answer).await.expect("written over");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(login_kept(&h, "BANK"), ["me", "second-0123", totp.as_str(), "PIN hint: the old house"]);
    h.hub.stop().await;
}

/// What is kept as `name`, as it is sealed.
fn sealed_as(h: &Hubbed, name: &str) -> Value {
    serde_json::from_str(&h.hub.keys.test_secret(name).expect("kept, and open").0).unwrap()
}

/// A login written over by an answer keeps the label its ask does not name,
/// every address it was kept with and a username left blank: the form shows
/// none of them. An address given goes first. Settings, which shows them
/// all, still clears them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_written_over_by_an_answer_keeps_its_label_addresses_and_username() {
    let h = start_hub("vp-ask-keeps-shown").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let (bank, app, new) = ("https://bank.example.com/", "https://app.bank.example.net/", "https://new.example.org/");
    let value = json!({ "username": "me", "password": "first-0123", "urls": [bank, app] });
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "label": "Bank", "value": value.to_string() })).await.expect("kept");
    // As the ask's form sends it (`buildPayload`, client/sync/src/vault.ts).
    let form = |username: &str, password: &str, url: &str| json!({ "v": 1, "kind": "password", "username": username, "password": password, "url": url }).to_string();

    let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
    h.send("ask.answer", written_over(&ask, &form("", "second-0123", ""))).await.expect("written over");
    let kept = sealed_as(&h, "BANK");
    assert_eq!((&kept["username"], &kept["password"], &kept["urls"]), (&json!("me"), &json!("second-0123"), &json!([bank, app])));
    let told = listed(&h.list(None), "BANK").clone();
    assert_eq!((&told["label"], &told["meta"]["username"], &told["meta"]["urls"]), (&json!("Bank"), &json!("me"), &json!([bank, app])), "{told}");
    assert_eq!(told["meta"]["domains"].as_array().map(Vec::len), Some(2), "filled on both still: {told}");

    // One it has already is not kept twice; a new one goes first.
    for (url, urls) in [(app, json!([app, bank])), (new, json!([new, app, bank]))] {
        let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
        h.send("ask.answer", written_over(&ask, &form("other", "third-0123", url))).await.expect("written over");
        let kept = sealed_as(&h, "BANK");
        assert_eq!((&kept["username"], &kept["urls"]), (&json!("other"), &urls));
    }

    // An ask that names a label gives it.
    let ask = raise(&mut agent, over(secret_part("BANK", "password"), json!({ "label": "Joint account" }))).unwrap();
    h.send("ask.answer", written_over(&ask, &form("", "fourth-0123", ""))).await.expect("written over");
    assert_eq!(listed(&h.list(None), "BANK")["label"], "Joint account");

    // Settings clears what it shows.
    let cleared = json!({ "username": "", "password": "fifth-0123", "urls": [] }).to_string();
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "value": cleared, "replace": true })).await.expect("saved");
    let kept = sealed_as(&h, "BANK");
    assert!(kept["username"] == "" && kept.get("urls").is_none(), "{kept}");
    assert!(listed(&h.list(None), "BANK").get("label").is_none_or(Value::is_null));
    h.hub.stop().await;
}

/// A login with as many addresses as one keeps takes no other from an
/// answer: refused, the ask left open, rather than one let go unsaid.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_pushes_out_a_logins_address() {
    let h = start_hub("vp-ask-urls-full").await;
    let (_, thread) = h.project_and_thread();
    let urls: Vec<String> = (0..32).map(|i| format!("https://site{i}.example.com/")).collect();
    let value = json!({ "username": "me", "password": "first-0123", "urls": urls });
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "value": value.to_string() })).await.expect("kept");
    let first = h.hub.keys.test_secret("BANK").unwrap();
    let ask = raise(&mut h.thread(&thread), secret_part("BANK", "password")).unwrap();
    let form = |url: &str| json!({ "username": "me", "password": "second-0123", "url": url }).to_string();
    let refused = h.send("ask.answer", written_over(&ask, &form("https://one-more.example.com"))).await.expect_err("no room");
    assert!(why(&refused).contains("at most 32 urls"), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), first, "nothing was written");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.send("ask.answer", written_over(&ask, &form(""))).await.expect("written over");
    let kept = sealed_as(&h, "BANK");
    assert_eq!((&kept["password"], &kept["urls"]), (&json!("second-0123"), &json!(urls)));
    h.hub.stop().await;
}

/// A card written over by an answer keeps its label, billing details and
/// notes, which no form shows; those an answer gives are the answer's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_written_over_by_an_answer_keeps_its_billing_details() {
    let h = start_hub("vp-ask-card-keeps").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let billing = json!({ "billing_name": "A Member", "billing_address": "1 Example Street", "billing_email": "me@example.com", "notes": "For travel alone" });
    let card = |year: i64, extra: Value| over(json!({ "v": 1, "kind": "card", "cardholder": "A Member", "number": "4242424242424242", "exp_month": 12, "exp_year": year, "cvv": "123" }), extra).to_string();
    h.send("secret.save", json!({ "name": "TRIPS", "kind": "card", "label": "Trips", "value": card(2030, billing.clone()) })).await.expect("kept");

    let ask = raise(&mut agent, secret_part("TRIPS", "card")).unwrap();
    h.send("ask.answer", written_over(&ask, &card(2034, json!({})))).await.expect("written over");
    let kept = sealed_as(&h, "TRIPS");
    assert_eq!(kept["exp_year"], 2034);
    for (key, value) in billing.as_object().unwrap() {
        assert_eq!(&kept[key], value, "{key}");
    }
    let told = listed(&h.list(None), "TRIPS").clone();
    assert_eq!((&told["label"], &told["meta"]["exp_year"]), (&json!("Trips"), &json!(2034)), "{told}");

    let ask = raise(&mut agent, secret_part("TRIPS", "card")).unwrap();
    h.send("ask.answer", written_over(&ask, &card(2035, json!({ "billing_email": "new@example.com", "notes": " " })))).await.expect("written over");
    let kept = sealed_as(&h, "TRIPS");
    assert_eq!((&kept["billing_email"], &kept["billing_name"], &kept["notes"]), (&json!("new@example.com"), &json!("A Member"), &json!("For travel alone")));
    h.hub.stop().await;
}

/// An ask's `custom` part for `BANK`, asking for `keys`: the first must be
/// filled, the others may be left blank.
fn custom_part(keys: &[&str]) -> Value {
    let fields: Vec<Value> = keys.iter().enumerate().map(|(i, key)| json!({ "key": key, "label": key, "required": i == 0 })).collect();
    over(secret_part("BANK", "custom"), json!({ "fields": fields }))
}

/// A custom secret's payload.
fn custom_of(fields: Value) -> String {
    json!({ "v": 1, "kind": "custom", "fields": fields }).to_string()
}

/// A custom secret written over by an answer keeps the fields its ask does
/// not list, and those left blank. Where they do not all fit in one it is
/// refused, with nothing written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_custom_secret_written_over_by_an_answer_keeps_its_other_fields() {
    let h = start_hub("vp-ask-custom-keeps").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let first = custom_of(json!({ "user": "me", "pin": "0000", "branch": "12" }));
    h.send("secret.save", json!({ "name": "BANK", "kind": "custom", "label": "Bank", "value": first })).await.expect("kept");

    let ask = raise(&mut agent, custom_part(&["pin", "branch", "memo"])).unwrap();
    h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": "1111", "branch": " ", "memo": "new" })))).await.expect("written over");
    assert_eq!(sealed_as(&h, "BANK")["fields"], json!({ "user": "me", "pin": "1111", "branch": "12", "memo": "new" }));
    let told = listed(&h.list(None), "BANK").clone();
    assert_eq!((&told["label"], &told["meta"]["field_keys"]), (&json!("Bank"), &json!(["branch", "memo", "pin", "user"])), "{told}");

    let before = h.hub.keys.test_secret("BANK").unwrap();
    let keys: Vec<String> = (0..13).map(|i| format!("k{i}")).collect();
    let ask = raise(&mut agent, custom_part(&keys.iter().map(String::as_str).collect::<Vec<_>>())).unwrap();
    let all: serde_json::Map<String, Value> = keys.iter().map(|key| (key.clone(), json!("x"))).collect();
    let refused = h.send("ask.answer", written_over(&ask, &custom_of(Value::Object(all)))).await.expect_err("17 fields");
    assert!(why(&refused).contains("at most 16 fields"), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), before, "nothing was written");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.hub.stop().await;
}

/// A plain secret written over by an answer keeps its label, locked or not,
/// and is not written while that cannot be read. One of another kind is
/// another secret: its label goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_written_over_by_an_answer_keeps_its_label() {
    let h = start_hub("vp-ask-label").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    h.send("secret.save", json!({ "name": "OPS", "kind": "api_key", "label": "Ops", "value": API_KEY })).await.expect("kept");
    let label = || h.hub.keys.secret_typed("OPS").expect("kept").label;

    let ask = raise(&mut agent, secret_part("OPS", "generic")).unwrap();
    let read_again = not_read(&h, "secret_meta", "label", ("name", "OPS"));
    let refused = h.send("ask.answer", written_over(&ask, "second-0123456789")).await.expect_err("its label is not read");
    assert!(matches!(&refused, Rejected::Failed { error } if error.contains("could not be kept") && error.contains("keys.db")), "{refused:?}");
    read_again();
    assert_eq!(h.hub.keys.test_secret("OPS").unwrap().0, API_KEY, "nothing was written");
    h.send("ask.answer", written_over(&ask, "second-0123456789")).await.expect("written over");
    assert_eq!((h.hub.keys.test_secret("OPS").unwrap().0.as_str(), label().as_deref()), ("second-0123456789", Some("Ops")));

    h.enable().await;
    let ask = raise(&mut agent, secret_part("OPS", "api_key")).unwrap();
    h.send("ask.answer", written_over(&ask, "third-0123456789")).await.expect("written over, locked");
    assert_eq!(label().as_deref(), Some("Ops"));
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(h.hub.keys.test_secret("OPS").unwrap().0, "third-0123456789");

    let ask = raise(&mut agent, secret_part("OPS", "password")).unwrap();
    h.send("ask.answer", written_over(&ask, &form_login("me", "ops-0123"))).await.expect("written over");
    assert_eq!(label(), None);
    h.hub.stop().await;
}

/// A locked card may hold billing details no form shows, and a locked custom
/// secret fields its ask does not fill: neither is written over unopened. One
/// whose every field the answer fills has none to lose, and is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_writes_over_what_a_locked_secret_may_lose() {
    let h = start_hub("vp-ask-locked-fields").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    h.send("secret.save", json!({ "name": "TRIPS", "kind": "card", "value": over(serde_json::from_str(CARD).unwrap(), json!({ "notes": "For travel alone" })).to_string() })).await.expect("kept");
    h.send("secret.save", json!({ "name": "BANK", "kind": "custom", "label": "Bank", "value": custom_of(json!({ "user": "me", "pin": "0000" })) })).await.expect("kept");
    let first = ["TRIPS", "BANK"].map(|name| h.hub.keys.test_secret(name).unwrap().0);
    h.enable().await;

    for (part, value) in [
        (secret_part("TRIPS", "card"), CARD.to_owned()),
        (custom_part(&["pin"]), custom_of(json!({ "pin": "1111" }))),
        (custom_part(&["pin", "user"]), custom_of(json!({ "pin": "1111", "user": " " }))),
    ] {
        let ask = raise(&mut agent, part).unwrap();
        let refused = h.send("ask.answer", written_over(&ask, &value)).await.expect_err("never written over unseen");
        // The app tells it by these words (`client/app/src/asks/refusal.ts`).
        let said = why(&refused);
        assert!(matches!(&refused, Rejected::NotAllowed { .. }) && said.contains("locked by the Vault password") && !said.contains("could not be read"), "{refused:?}");
        assert_eq!(h.client().ask_row(&ask)["state"], "open");
    }
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(["TRIPS", "BANK"].map(|name| h.hub.keys.test_secret(name).unwrap().0), first, "left as they were");

    h.enable().await;
    let ask = raise(&mut agent, custom_part(&["pin", "user"])).unwrap();
    h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": "1111", "user": "you" })))).await.expect("written over");
    assert!(h.hub.keys.test_secret("BANK").is_none(), "locked still");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(sealed_as(&h, "BANK")["fields"], json!({ "pin": "1111", "user": "you" }));
    assert_eq!(h.hub.keys.secret_typed("BANK").unwrap().label.as_deref(), Some("Bank"));
    h.hub.stop().await;
}

/// What is kept as `name` written over beneath the hub with `value`, still
/// noted as it was, as an older hub or a damaged store left it.
fn sealed_beneath(h: &Hubbed, name: &str, value: &str) {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    type Noted = (Option<String>, Option<String>, Option<String>);
    let (kind, label, meta): Noted = db.query_row("SELECT kind, label, meta_json FROM secret_meta WHERE name = ?1", [name], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
    h.hub.keys.put_secret(name, value, T0).unwrap();
    assert_eq!(db.execute("UPDATE secret_meta SET kind = ?2, label = ?3, meta_json = ?4 WHERE name = ?1", rusqlite::params![name, kind, label, meta]).unwrap(), 1);
}

/// What is noted of `name` set to `meta` beneath the hub.
fn noted_beneath(h: &Hubbed, name: &str, meta: Option<&str>) {
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(db.execute("UPDATE secret_meta SET meta_json = ?2 WHERE name = ?1", rusqlite::params![name, meta]).unwrap(), 1);
}

/// Another TOTP seed than [`SEED`].
const NEW_SEED: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

/// A TOTP key written over by an answer keeps the issuer and account it
/// leaves blank, locked or not, and nothing else of the old key: its digits,
/// period and algorithm go with its seed. Locked with neither noted, it is
/// refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_totp_key_written_over_by_an_answer_keeps_its_issuer_and_account() {
    let h = start_hub("vp-ask-totp-keeps").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let old = json!({ "secret": SEED, "issuer": "Bank", "account": "me", "digits": 8, "period": 60, "algorithm": "SHA256" }).to_string();
    let save = || json!({ "name": "CODES", "kind": "totp", "label": "Codes", "value": old, "replace": true });
    let kept_is = |issuer: &str, account: &str| {
        let kept = sealed_as(&h, "CODES");
        assert_eq!(kept, json!({ "v": 1, "kind": "totp", "secret": NEW_SEED, "issuer": issuer, "account": account, "digits": 6, "period": 30, "algorithm": "SHA1" }));
        let told = listed(&h.list(None), "CODES").clone();
        assert_eq!((&told["label"], &told["meta"]), (&json!("Codes"), &json!({ "issuer": issuer, "account": account, "digits": 6, "period": 30 })), "{told}");
    };
    // As the ask's form sends a bare key, and one of its two names given.
    let blank = json!({ "v": 1, "kind": "totp", "secret": NEW_SEED, "issuer": "", "account": " ", "digits": 6, "period": 30, "algorithm": "SHA1" }).to_string();
    let named = format!("otpauth://totp/you?secret={NEW_SEED}");
    let answers = [(blank.as_str(), "me"), (NEW_SEED, "me"), (named.as_str(), "you")];

    for (value, account) in answers {
        h.send("secret.save", save()).await.expect("kept");
        let ask = raise(&mut agent, secret_part("CODES", "totp")).unwrap();
        h.send("ask.answer", written_over(&ask, value)).await.expect("written over");
        kept_is("Bank", account);
    }
    for (value, account) in answers {
        h.send("secret.save", save()).await.expect("kept");
        h.enable().await;
        assert!(h.hub.keys.test_secret("CODES").is_none(), "the premise: locked");
        let ask = raise(&mut agent, secret_part("CODES", "totp")).unwrap();
        h.send("ask.answer", written_over(&ask, value)).await.expect("written over, locked");
        assert!(h.hub.keys.test_secret("CODES").is_none(), "locked still");
        h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
        kept_is("Bank", account);
    }

    let before = h.hub.keys.test_secret("CODES").unwrap();
    h.enable().await;
    noted_beneath(&h, "CODES", None);
    let ask = raise(&mut agent, secret_part("CODES", "totp")).unwrap();
    let refused = h.send("ask.answer", written_over(&ask, SEED)).await.expect_err("what it would lose is not told");
    assert!(matches!(&refused, Rejected::NotAllowed { .. }) && why(&refused).contains("locked by the Vault password"), "{refused:?}");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(h.hub.keys.test_secret("CODES").unwrap().0, before.0, "left as it was");
    h.hub.stop().await;
}

/// A locked TOTP key kept with no issuer and no account, and noted so, has
/// none to lose: an answer that names neither is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_totp_key_with_no_names_is_written_over_by_an_answer() {
    let h = start_hub("vp-ask-totp-bare").await;
    let (_, thread) = h.project_and_thread();
    h.send("secret.save", json!({ "name": "CODES", "kind": "totp", "value": SEED })).await.expect("kept");
    let meta = listed(&h.list(None), "CODES")["meta"].clone();
    assert_eq!((&meta["issuer"], &meta["account"]), (&json!(""), &json!("")), "the premise: {meta}");
    h.enable().await;
    let ask = raise(&mut h.thread(&thread), secret_part("CODES", "totp")).unwrap();
    h.send("ask.answer", written_over(&ask, NEW_SEED)).await.expect("written over, locked");
    assert!(h.hub.keys.test_secret("CODES").is_none(), "locked still");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    let kept = sealed_as(&h, "CODES");
    assert_eq!((&kept["secret"], &kept["issuer"], &kept["account"]), (&json!(NEW_SEED), &json!(""), &json!("")));
    h.hub.stop().await;
}

/// A locked TOTP key whose issuer or account is not noted is written over
/// only by an answer that gives what is not: nothing is lost unsaid.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_totp_keys_unnoted_names_are_the_answers_to_give() {
    let h = start_hub("vp-ask-totp-unnoted").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let key = |secret: &str, issuer: &str, account: &str| json!({ "secret": secret, "issuer": issuer, "account": account }).to_string();
    let noted_issuer = Some(r#"{"issuer":"Bank"}"#);
    // What is noted, the names answered, and those kept (none: refused).
    for (meta, (issuer, account), kept) in [
        (None, ("Shop", "you"), Some(("Shop", "you"))),
        (Some("{}"), ("Shop", "you"), Some(("Shop", "you"))),
        (Some(r#"{"issuer":7,"account":null}"#), ("Shop", "you"), Some(("Shop", "you"))),
        (noted_issuer, ("", "you"), Some(("Bank", "you"))),
        (noted_issuer, ("Shop", " "), None),
        (Some("{}"), ("Shop", ""), None),
        (None, (" ", "you"), None),
    ] {
        h.send("secret.save", json!({ "name": "CODES", "kind": "totp", "value": key(SEED, "Bank", "me"), "replace": true })).await.expect("kept");
        h.enable().await;
        noted_beneath(&h, "CODES", meta);
        let ask = raise(&mut agent, secret_part("CODES", "totp")).unwrap();
        let answered = h.send("ask.answer", written_over(&ask, &key(NEW_SEED, issuer, account))).await;
        let (secret, issuer, account) = match kept {
            Some((issuer, account)) => {
                answered.unwrap_or_else(|refused| panic!("{meta:?}: {refused:?}"));
                (NEW_SEED, issuer, account)
            }
            None => {
                let refused = answered.expect_err("what it would lose is not told");
                assert!(matches!(&refused, Rejected::NotAllowed { .. }) && why(&refused).contains("locked by the Vault password"), "{meta:?}: {refused:?}");
                assert_eq!(h.client().ask_row(&ask)["state"], "open");
                (SEED, "Bank", "me")
            }
        };
        h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
        let now = sealed_as(&h, "CODES");
        assert_eq!((&now["secret"], &now["issuer"], &now["account"]), (&json!(secret), &json!(issuer), &json!(account)), "{meta:?}");
    }
    h.hub.stop().await;
}

/// A kept secret that opens but does not read as the kind it is noted as may
/// hold what no form shows: an answer over it is refused, with nothing
/// written and the ask left open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_writes_over_a_kept_secret_that_does_not_read() {
    let h = start_hub("vp-ask-corrupt").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    let custom = custom_of(json!({ "pin": "1111" }));
    for (name, kind, value) in [("SHOP", "password", form_login("me", "second-0123")), ("TRIPS", "card", CARD.to_owned()), ("BANK", "custom", custom), ("CODES", "totp", SEED.to_owned())] {
        h.send("secret.save", json!({ "name": name, "kind": kind, "value": value })).await.expect("kept");
        let part = if kind == "custom" { custom_part(&["pin"]) } else { secret_part(name, kind) };
        for corrupt in [r#"{"v":1,"notes":"cut sho"#, r#"{"username":7,"cardholder":7,"fields":7,"secret":7}"#] {
            sealed_beneath(&h, name, corrupt);
            let before = h.hub.keys.test_secret(name).unwrap();
            let ask = raise(&mut agent, part.clone()).unwrap();
            let refused = h.send("ask.answer", written_over(&ask, &value)).await.expect_err("never written over unread");
            // The app tells it by these words (`client/app/src/asks/refusal.ts`).
            assert!(why(&refused).contains("the kept secret could not be read"), "{name}: {refused:?}");
            assert_eq!(h.hub.keys.test_secret(name).unwrap(), before, "{name}: nothing was written");
            assert_eq!(h.client().ask_row(&ask)["state"], "open");
        }
    }
    h.hub.stop().await;
}

/// A locked custom secret with no field noted is one whose fields are not
/// told, never one with none to lose.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_writes_over_a_locked_custom_secret_with_no_field_noted() {
    let h = start_hub("vp-ask-no-keys").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    h.send("secret.save", json!({ "name": "BANK", "kind": "custom", "value": custom_of(json!({ "user": "me", "pin": "0000" })) })).await.expect("kept");
    let first = h.hub.keys.test_secret("BANK").unwrap().0;
    h.enable().await;
    for meta in [Some(r#"{"field_keys":[]}"#), Some("{}"), None] {
        noted_beneath(&h, "BANK", meta);
        let ask = raise(&mut agent, custom_part(&["pin"])).unwrap();
        let refused = h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": "1111" })))).await.expect_err("never written over unseen");
        assert!(matches!(&refused, Rejected::NotAllowed { .. }) && why(&refused).contains("locked by the Vault password"), "{meta:?}: {refused:?}");
        assert_eq!(h.client().ask_row(&ask)["state"], "open");
    }
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap().0, first, "left as it was");
    h.hub.stop().await;
}

/// A login's addresses are counted as they are kept, not as they were
/// written: one of a full login's own, given again, is no 33rd. A new one is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_address_a_full_login_has_already_is_no_other() {
    let h = start_hub("vp-ask-urls-written").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "value": form_login("me", "first-0123") })).await.expect("kept");
    let written: Vec<String> = (0..32).map(|i| format!("https://Site{i}.Example.com")).collect();
    sealed_beneath(&h, "BANK", &json!({ "v": 2, "kind": "password", "username": "me", "password": "first-0123", "urls": written }).to_string());
    let before = h.hub.keys.test_secret("BANK").unwrap();
    let form = |url: &str| json!({ "username": "me", "password": "second-0123", "url": url }).to_string();

    let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
    let refused = h.send("ask.answer", written_over(&ask, &form("https://one-more.example.com"))).await.expect_err("no room");
    assert!(why(&refused).contains("at most 32 urls"), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), before, "nothing was written");

    h.send("ask.answer", written_over(&ask, &form("https://site5.example.com/"))).await.expect("written over");
    let kept = sealed_as(&h, "BANK");
    let urls: Vec<String> = std::iter::once(5).chain((0..32).filter(|i| *i != 5)).map(|i| format!("https://site{i}.example.com/")).collect();
    assert_eq!((&kept["password"], &kept["urls"]), (&json!("second-0123"), &json!(urls)));
    h.hub.stop().await;
}

/// A login kept in the old form, with its one `url`, keeps that address when
/// an answer writes over it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_logins_one_address_is_kept_by_an_answer() {
    let h = start_hub("vp-ask-v1-login").await;
    let (_, thread) = h.project_and_thread();
    let mut agent = h.thread(&thread);
    h.send("secret.save", json!({ "name": "BANK", "kind": "password", "value": form_login("me", "first-0123") })).await.expect("kept");
    let (old, new) = ("https://old.example.com/", "https://new.example.org/");
    for (url, urls) in [("", json!([old])), (new, json!([new, old]))] {
        sealed_beneath(&h, "BANK", &json!({ "v": 1, "kind": "password", "username": "me", "password": "first-0123", "url": old }).to_string());
        let ask = raise(&mut agent, secret_part("BANK", "password")).unwrap();
        h.send("ask.answer", written_over(&ask, &json!({ "username": "", "password": "second-0123", "url": url }).to_string())).await.expect("written over");
        let kept = sealed_as(&h, "BANK");
        assert_eq!((&kept["username"], &kept["password"], &kept["urls"]), (&json!("me"), &json!("second-0123"), &urls));
        assert_eq!(listed(&h.list(None), "BANK")["meta"]["urls"], urls);
    }
    h.hub.stop().await;
}

/// An answer and what is kept, each within a secret's most, that are past it
/// once in one: refused, with nothing written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_and_what_is_kept_stay_within_a_secrets_most() {
    let h = start_hub("vp-ask-too-big").await;
    let (_, thread) = h.project_and_thread();
    let long = "x".repeat(40 * 1024);
    h.send("secret.save", json!({ "name": "BANK", "kind": "custom", "value": custom_of(json!({ "user": long })) })).await.expect("kept");
    let before = h.hub.keys.test_secret("BANK").unwrap();
    let ask = raise(&mut h.thread(&thread), custom_part(&["pin"])).unwrap();
    let refused = h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": long })))).await.expect_err("80 KiB");
    // The app tells it from an answer too long by itself (`client/app/src/asks/refusal.ts`).
    assert!(why(&refused).contains("at most 64 KiB, and with what is kept"), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), before, "nothing was written");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": "1111" })))).await.expect("written over");
    assert_eq!(sealed_as(&h, "BANK")["fields"], json!({ "user": long, "pin": "1111" }));
    h.hub.stop().await;
}

/// A custom secret's answer that would make more fields with those kept than
/// one holds is refused, with nothing written; one that fits is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_and_what_is_kept_stay_within_a_secrets_fields() {
    let h = start_hub("vp-ask-fields-full").await;
    let (_, thread) = h.project_and_thread();
    let fields: serde_json::Map<String, Value> = (0..15).map(|i| (format!("field{i}"), json!("kept"))).collect();
    h.send("secret.save", json!({ "name": "BANK", "kind": "custom", "value": custom_of(Value::Object(fields)) })).await.expect("kept");
    let before = h.hub.keys.test_secret("BANK").unwrap();
    let ask = raise(&mut h.thread(&thread), custom_part(&["pin", "user"])).unwrap();
    let refused = h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": "1111", "user": "me" })))).await.expect_err("17 fields");
    // The app tells it by these words (`client/app/src/asks/refusal.ts`).
    assert!(why(&refused).contains("at most 16 fields"), "{refused:?}");
    assert_eq!(h.hub.keys.test_secret("BANK").unwrap(), before, "nothing was written");
    assert_eq!(h.client().ask_row(&ask)["state"], "open");
    h.send("ask.answer", written_over(&ask, &custom_of(json!({ "pin": "1111" })))).await.expect("16 fields");
    assert_eq!(sealed_as(&h, "BANK")["fields"].as_object().unwrap().len(), 16);
    h.hub.stop().await;
}

/// Gap 3, P2-8: a spend raised outside any thread is its project's: any of
/// its threads pays with it by naming the ask, and no other project's. One
/// nothing could use is told so before a password is asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_own_spend_is_used_by_its_threads_naming_it() {
    let h = start_hub("vp-project-spend").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut member = h.client();
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let outsider = member.created("thread.create", json!({ "project": elsewhere, "title": "Another project's" }));
    let item = member.done("item.file", json!({ "project": project, "title": "Book it" }))["output"]["item"].as_str().unwrap().to_owned();
    h.enable().await;
    let mut raised = |item: Option<&str>| {
        let mut args = json!({ "title": "Pay for the flight", "context": "The flight is held until tonight and needs paying for.", "parts": [spend(25000)] });
        if let Some(item) = item {
            args["item"] = json!(item);
        }
        member.done("ask.raise", args)["output"]["ask"]["id"].as_str().unwrap().to_owned()
    };
    let nowhere = raised(None);
    let refused = h.refused("vault.unlock_for_ask", json!({ "ask": nowhere, "part": "pay", "password": "a wrong password" })).await;
    assert!(refused.contains("nothing could use"), "{refused}");
    let ask = raised(Some(&item));
    let row = h.client().ask_row(&ask);
    assert!(row.get("thread").is_none_or(Value::is_null) && row["project"] == project.as_str(), "the premise: {row}");
    h.unlock(&ask, "pay").await;
    let mut node = machine(&h).await;
    assert!(filled(&h, &mut node, &outsider, "secret.card_fill", card_fill("card_number", Some(&ask))).await.unwrap_err().contains(LOCKED), "another project's");
    let unnamed = filled(&h, &mut node, &thread, "secret.card_fill", card_fill("card_number", None)).await.unwrap_err();
    assert!(unnamed.contains(LOCKED), "its ask not named: {unnamed}");
    assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", card_fill("card_number", Some(&ask))).await.as_deref(), Ok(PAN));
    node.close().await;
    h.hub.stop().await;
}

/// P2-5: a hub stopped between locking the vault and telling the record
/// tells it as it starts, before anyone is served; and the other way
/// round, a lock let go is told too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_record_behind_the_lock_is_told_as_the_hub_starts() {
    async fn swapped(h: Hubbed, keys: &std::path::Path) -> Hubbed {
        let Hubbed { hub, config, owner, clock, data, _scratch } = h;
        hub.stop().await;
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", config.keys_path().display()));
        }
        std::fs::copy(keys, config.keys_path()).unwrap();
        let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
        Hubbed { hub, config, owner, clock, data, _scratch }
    }
    let kept = |h: &Hubbed, name: &str| {
        let to = h.data.parent().unwrap().join(name);
        let _ = std::fs::remove_file(&to);
        let conn = rusqlite::Connection::open(h.config.keys_path()).unwrap();
        conn.execute("VACUUM INTO ?1", [to.to_str().unwrap()]).unwrap();
        to
    };
    let h = start_hub("vp-reconcile").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let open = kept(&h, "open.db");
    let ask = raise(&mut h.thread(&thread), spend(100)).unwrap();
    h.enable().await;
    let locked = kept(&h, "locked.db");
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert!(h.workspace().get("vault_lock").is_none(), "the premise: the record says off");
    let h = swapped(h, &locked).await;
    assert_eq!(h.workspace()["vault_lock"]["enabled"], true);
    let plain = h.refused("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "web" })).await;
    assert!(plain.contains("locked with a password"), "{plain}");
    let h = swapped(h, &open).await;
    assert!(h.workspace().get("vault_lock").is_none());
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "web" })).await.expect("a plain yes again");
    h.hub.stop().await;
}

/// P2-6: a link that lapsed while its wrong password was being checked is
/// not said to have tries left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_lapsed_while_a_password_is_checked_shows_nothing_more() {
    let h = start_hub("vp-lapse").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    let link = agent.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": "u" })).expect("a link");
    let token = token_of(link["output"]["url"].as_str().unwrap());
    // The hashing slots held, so the password's check waits on the clock.
    let busy: Vec<_> = (0..2).map(|_| h.sending("vault.settings_unlock", json!({ "password": "a wrong password" }))).collect();
    let way = h.hub.way.clone();
    let typed = {
        let token = token.clone();
        tokio::spawn(async move { pill_hub::secret_intake::Intake::new(way).answer(submit(&token, "a wrong password"), None).await })
    };
    tokio::time::sleep(Duration::from_millis(30)).await;
    h.clock.advance(HOUR);
    let reply = typed.await.unwrap();
    assert!(!reply.ok && reply.spec.is_none(), "{reply:?}");
    for one in busy {
        let _ = one.await;
    }
    h.hub.stop().await;
}

/// Several spends of one ask, each its own unlock: a fill is on the part
/// it names, or the only one its amount fits, as with no password; a part
/// used up, or begun in another tab, never spills into another's; and of
/// parts that go together, none is used until all are answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_unlocked_spend_of_an_ask_fills_on_its_own_terms() {
    let h = start_hub("vp-multi-spend").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let mut bills = |together: bool| {
        let bill = |id: &str, amount: i64| json!({ "id": id, "kind": "spend", "vendor": id, "item": "This month's bill", "amount": amount, "currency": "EUR", "how_often": "once", "card": "TRAVEL_CARD" });
        let raised = agent
            .cmd("ask.raise", json!({ "title": "Pay the bills", "context": "The household bills are due tonight, each paid on its own page.", "parts": [bill("water", 5000), bill("power", 9000)], "together": together }))
            .expect("raised");
        raised["output"]["ask"]["id"].as_str().unwrap().to_owned()
    };
    let fill = |ask: &str, target: &str, extra: Value| {
        let mut args = card_fill("card_cvv", Some(ask));
        args["target"] = json!(target);
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        args
    };
    let (water, power) = (json!({ "part": "water" }), json!({ "part": "power" }));

    let ask = bills(false);
    h.unlock(&ask, "water").await;
    let early = filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T2", power.clone())).await.unwrap_err();
    assert!(early.contains(LOCKED), "not said yes to: {early}");
    h.unlock(&ask, "power").await;
    for vague in [json!({}), json!({ "amount_minor": 4000, "currency": "EUR" })] {
        let said = filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", vague)).await.unwrap_err();
        assert!(said.contains("pass `part`") && said.contains("water") && said.contains("power"), "{said}");
    }
    let over = filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", json!({ "part": "water", "amount_minor": 9000, "currency": "EUR" }))).await.unwrap_err();
    assert!(over.contains("approved 5000 EUR"), "held to its own part: {over}");
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", json!({ "part": " " }))).await.unwrap_err().contains("`part` must name"));

    for _ in 0..10 {
        filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", water.clone())).await.expect("water's ten");
    }
    let spent = filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", water)).await.unwrap_err();
    assert!(spent.contains(LOCKED), "{spent}");
    let vague = filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T2", json!({}))).await.unwrap_err();
    assert!(vague.contains("pass `part`"), "power is not taken for water: {vague}");
    let only = json!({ "amount_minor": 9000, "currency": "EUR" });
    assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T2", only)).await.as_deref(), Ok("987"), "the one its amount fits, in a tab of its own");
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", power.clone())).await.unwrap_err().contains("the one tab"));

    // Together: neither until both.
    let ask = bills(true);
    h.unlock(&ask, "power").await;
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", power.clone())).await.unwrap_err().contains(LOCKED));
    h.unlock(&ask, "water").await;
    assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(&ask, "T1", power)).await.as_deref(), Ok("987"), "and it waited whole");
    node.close().await;
    h.hub.stop().await;
}

// ---------------------------------- a spend its project's threads may use

/// An unlocked spend is its project's: another of its threads pays with it
/// by naming the ask, never without, in the one tab it began in and within
/// the one count; no other project's thread does, nor learns anything of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlocked_spend_is_paid_by_its_projects_threads_naming_it() {
    let h = start_hub("vp-shared-spend").await;
    let (project, asker) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut member = h.client();
    let buyer = member.created("thread.create", json!({ "project": project, "title": "Make the purchase" }));
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let outsider = member.created("thread.create", json!({ "project": elsewhere, "title": "Another project's" }));
    let mut node = machine(&h).await;
    let fill = "secret.card_fill";
    let with = |ask: &str, extra: Value| {
        let mut args = card_fill("card_number", Some(ask));
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        args
    };

    // Asked with the choice it hangs on, the two going together.
    let mut pay = spend(25000);
    pay["when"] = json!({ "selected": { "part": "plan", "option": "buy" } });
    let choice = json!({ "id": "plan", "kind": "choice", "question": "Which plan do we take?", "options": [{ "id": "buy", "label": "Buy it", "consequence": "Paid now, once." }, { "id": "skip", "label": "Skip it", "consequence": "Nothing is paid." }] });
    let raised = h
        .thread(&asker)
        .cmd("ask.raise", json!({ "title": "Pay for the plan", "context": "The plan is needed for the launch and is paid once.", "parts": [choice, pay], "together": true }))
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.send("ask.answer", json!({ "ask": ask, "part": "plan", "value": { "kind": "chosen", "options": ["buy"] }, "through": "web" })).await.expect("chosen");
    assert!(filled(&h, &mut node, &buyer, fill, with(&ask, json!({}))).await.unwrap_err().contains(LOCKED), "not said yes to yet");
    h.unlock(&ask, "pay").await;

    for extra in [json!({}), json!({ "part": "pay" }), json!({ "part": " " }), json!({ "amount_minor": 99999, "currency": "EUR" })] {
        let said = filled(&h, &mut node, &outsider, fill, with(&ask, extra.clone())).await.unwrap_err();
        assert!(said.contains(LOCKED) && !said.contains("25000"), "another project's {extra}: {said}");
    }
    assert!(filled(&h, &mut node, &buyer, fill, card_fill("card_number", None)).await.unwrap_err().contains(LOCKED), "its ask not named");
    let over = filled(&h, &mut node, &buyer, fill, with(&ask, json!({ "amount_minor": 30000, "currency": "EUR" }))).await.unwrap_err();
    assert!(over.contains("approved 25000 EUR"), "{over}");

    // The buyer begins it: its tab is the one tab, for the asker too.
    assert_eq!(filled(&h, &mut node, &buyer, fill, with(&ask, json!({}))).await.as_deref(), Ok(PAN));
    for thread in [&buyer, &asker] {
        assert!(filled(&h, &mut node, thread, fill, with(&ask, json!({ "target": "T2" }))).await.unwrap_err().contains("the one tab"));
    }
    for n in 0..9 {
        let (thread, args) = if n % 2 == 0 { (&asker, card_fill("card_number", None)) } else { (&buyer, with(&ask, json!({ "part": "pay" }))) };
        assert_eq!(filled(&h, &mut node, thread, fill, args).await.as_deref(), Ok(PAN), "fill {n}");
    }
    for thread in [&buyer, &asker] {
        assert!(filled(&h, &mut node, thread, fill, with(&ask, json!({}))).await.unwrap_err().contains(LOCKED), "the eleventh");
    }

    // Withdrawn, it is nobody's.
    let raised = h
        .thread(&asker)
        .cmd("ask.raise", json!({ "title": "Pay for the flight", "context": "The flight is held until tonight and needs paying for.", "parts": [spend(25000), { "id": "q", "kind": "text", "question": "Which seat?" }] }))
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.unlock(&ask, "pay").await;
    h.send("ask.withdraw", json!({ "ask": ask })).await.expect("withdrawn");
    assert!(filled(&h, &mut node, &buyer, fill, with(&ask, json!({ "amount_minor": 99999, "currency": "EUR" }))).await.unwrap_err().contains(LOCKED));
    node.close().await;
    h.hub.stop().await;
}

/// Raised outside projects, an unlocked spend is its own thread's alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlocked_spend_outside_projects_is_its_askers_alone() {
    let h = start_hub("vp-home-spend").await;
    let (project, inside) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut member = h.client();
    member.harness("a-harness");
    let home = member.created("thread.create", json!({ "title": "Plan the week", "harness": "a-harness" }));
    let other = member.created("thread.create", json!({ "title": "Plan the month", "harness": "a-harness" }));
    let mut node = machine(&h).await;
    let ask = raise(&mut h.thread(&home), spend(25000)).unwrap();
    assert!(h.client().ask_row(&ask).get("project").is_none_or(Value::is_null), "the premise");
    h.unlock(&ask, "pay").await;
    for thread in [&other, &inside] {
        for named in [None, Some(ask.as_str())] {
            assert!(filled(&h, &mut node, thread, "secret.card_fill", card_fill("card_number", named)).await.unwrap_err().contains(LOCKED), "{named:?}");
        }
    }
    assert_eq!(filled(&h, &mut node, &home, "secret.card_fill", card_fill("card_number", Some(&ask))).await.as_deref(), Ok(PAN));
    // Nor is a project's anyone's outside it.
    let ask = raise(&mut h.thread(&inside), spend(25000)).unwrap();
    h.unlock(&ask, "pay").await;
    assert!(filled(&h, &mut node, &other, "secret.card_fill", card_fill("card_number", Some(&ask))).await.unwrap_err().contains(LOCKED));
    node.close().await;
    h.hub.stop().await;
}

/// A `vault_unlock` part's use, whichever it is, stays the asking thread's:
/// another thread of its project has none of it, its ask named or not, and
/// takes nothing from it by trying.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_that_is_no_spend_is_never_its_projects() {
    let h = start_hub("vp-unlock-own").await;
    let mut node = machine(&h).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Trips", json!({ "harness": "a-harness" }));
    h.stocked(&project).await;
    let asker = worker(&mut member, &mut node, &project).await.to_string();
    let sibling = worker(&mut member, &mut node, &project).await.to_string();
    h.enable().await;
    let mut agent = h.thread(&asker);

    for (secret, action, name, value) in [("TRAVEL_CARD", "card_fill", "secret.card_fill", PAN), ("GH_LOGIN", "login_fill", "secret.login_fill", "hunter2-correct")] {
        let ask = raise(&mut agent, unlock_part(secret, action)).unwrap();
        h.unlock(&ask, "u").await;
        let args = |named: Option<&str>| if action == "card_fill" { card_fill("card_number", named) } else { login_fill("password", named) };
        for named in [None, Some(ask.as_str())] {
            assert!(filled(&h, &mut node, &sibling, name, args(named)).await.unwrap_err().contains(LOCKED), "{action} {named:?}");
        }
        assert_eq!(filled(&h, &mut node, &asker, name, args(Some(&ask))).await.as_deref(), Ok(value), "{action}");
    }

    let ask = raise(&mut agent, unlock_part("OPS_TOTP", "totp")).unwrap();
    h.unlock(&ask, "u").await;
    for args in [json!({ "name": "OPS_TOTP" }), json!({ "name": "OPS_TOTP", "ask": ask })] {
        assert!(said(h.thread(&sibling).cmd("secret.totp_code", args)).contains(LOCKED));
    }
    assert!(agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": ask })).is_ok());

    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    h.unlock(&ask, "u").await;
    let start = |thread: &str| json!({ "thread": thread, "command": "deploy", "secrets": { "KEY": "DEPLOY_KEY" } });
    let job = member.created("job.start", start(&sibling));
    let row = wait("the job's end", SOON, || Some(member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))["result"].clone()).filter(|o| o["state"] == "failed"));
    assert!(row["reason"].as_str().unwrap_or_default().contains(LOCKED), "{row}");
    let job = member.created("job.start", start(&asker));
    let env = node.until("the job", |frame| if let HubFrame::RunJob(run) = frame { (run.job.as_str() == job).then(|| run.env.clone()) } else { None }).await;
    assert_eq!(env.get("KEY").map(String::as_str), Some(API_KEY), "still whole");

    // Of one ask with both, the spend alone is shared, by its own part.
    let raised = agent
        .cmd("ask.raise", json!({ "title": "The vault", "context": "The booking needs an item the owner keeps locked in the vault.", "parts": [unlock_part("TRAVEL_CARD", "card_fill"), spend(25000)] }))
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.unlock(&ask, "u").await;
    h.unlock(&ask, "pay").await;
    let on = |part: Option<&str>| {
        let mut args = card_fill("card_number", Some(&ask));
        if let Some(part) = part {
            args["part"] = json!(part);
        }
        args
    };
    for part in [None, Some("u")] {
        assert!(filled(&h, &mut node, &sibling, "secret.card_fill", on(part)).await.unwrap_err().contains(LOCKED), "{part:?}");
    }
    assert_eq!(filled(&h, &mut node, &sibling, "secret.card_fill", on(Some("pay"))).await.as_deref(), Ok(PAN));
    assert_eq!(filled(&h, &mut node, &asker, "secret.card_fill", on(Some("u"))).await.as_deref(), Ok(PAN));
    node.close().await;
    h.hub.stop().await;
}

/// `args` with `extra`'s fields over them.
fn over(mut args: Value, extra: Value) -> Value {
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    args
}

/// An unlocked spend is shared by the project it was asked in, its asker
/// archived since or not, and never goes with its item to another: moved,
/// the unlock is over. Asked from elsewhere about a project's item, it is
/// its asker's alone. An unlock only its asker has is not touched by a move.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlocked_spend_never_follows_its_item_to_another_project() {
    let h = start_hub("vp-spend-item").await;
    let (p, asker) = h.project_and_thread();
    h.stocked(&p).await;
    h.enable().await;
    let mut member = h.client();
    let q = member.created("project.create", json!({ "name": "Elsewhere" }));
    let sibling = member.created("thread.create", json!({ "project": p, "title": "Make the purchase" }));
    let other = member.created("thread.create", json!({ "project": q, "title": "Another project's" }));
    let mut node = machine(&h).await;
    let fill = "secret.card_fill";
    let mut raised = |thread: &str, part: Value| {
        let item = member.done("item.file", json!({ "project": p, "title": "Buy the plan" }))["output"]["item"].as_str().unwrap().to_owned();
        let args = json!({ "title": "Pay for the plan", "context": "The plan is needed for the launch and is paid once.", "item": item, "parts": [part, { "id": "why", "kind": "text", "question": "Which seat?" }] });
        let raised = h.thread(thread).cmd("ask.raise", args).expect("raised");
        let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
        assert_eq!(member.ask_row(&ask)["project"], p.as_str(), "the premise: in its item's project");
        (ask, item)
    };

    let (ask, item) = raised(&asker, spend(25000));
    h.unlock(&ask, "pay").await;
    let (code, code_item) = raised(&asker, unlock_part("OPS_TOTP", "totp"));
    h.unlock(&code, "u").await;
    assert_eq!(filled(&h, &mut node, &sibling, fill, card_fill("card_number", Some(&ask))).await.as_deref(), Ok(PAN));
    for (ask, item) in [(&ask, item), (&code, code_item)] {
        h.client().done("item.move", json!({ "item": item, "project": q }));
        assert_eq!(h.client().ask_row(ask)["project"], q.as_str(), "the premise: moved with it");
    }
    for thread in [&other, &sibling, &asker] {
        assert!(filled(&h, &mut node, thread, fill, card_fill("card_number", Some(&ask))).await.unwrap_err().contains(LOCKED));
    }
    assert!(h.thread(&asker).cmd("secret.totp_code", json!({ "name": "OPS_TOTP", "ask": code })).is_ok(), "its asker's alone, wherever its ask is");

    // Asked from another project about this one's item.
    let (ask, _) = raised(&other, spend(25000));
    h.unlock(&ask, "pay").await;
    for thread in [&sibling, &asker] {
        assert!(filled(&h, &mut node, thread, fill, card_fill("card_number", Some(&ask))).await.unwrap_err().contains(LOCKED));
    }
    assert_eq!(filled(&h, &mut node, &other, fill, card_fill("card_number", Some(&ask))).await.as_deref(), Ok(PAN));

    // Its asker archived, it is its project's still.
    let ask = raise(&mut h.thread(&asker), spend(25000)).unwrap();
    h.unlock(&ask, "pay").await;
    h.client().done("thread.archive", json!({ "thread": asker }));
    assert_eq!(filled(&h, &mut node, &sibling, fill, card_fill("card_number", Some(&ask))).await.as_deref(), Ok(PAN));
    node.close().await;
    h.hub.stop().await;
}

/// A thread of a sealed project that straddles its wall sees none of its
/// asks, and so pays with none, though it reaches the project's own card.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlocked_spend_is_not_a_straddlers() {
    let h = start_hub("vp-spend-straddle").await;
    let (_, outside) = h.project_and_thread();
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "A case" }));
    let sealed = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": sealed }));
    let asker = member.created("thread.create", json!({ "project": project, "title": "Raise the purchase" }));
    let sibling = member.created("thread.create", json!({ "project": project, "title": "Make the purchase" }));
    let straddler = member.created("thread.create", json!({ "project": project, "title": "Straddles", "parent": { "thread": outside, "as": "helper" } }));
    h.send("secret.save", json!({ "name": "OWN_CARD", "kind": "card", "value": CARD, "owner": format!("project:{project}") })).await.expect("kept");
    h.enable().await;
    let mut node = machine(&h).await;
    let ask = raise(&mut h.thread(&asker), over(spend(25000), json!({ "card": "OWN_CARD" }))).unwrap();
    h.unlock(&ask, "pay").await;
    for extra in [json!({}), json!({ "part": "pay" }), json!({ "part": " " })] {
        let args = over(card_fill("card_number", Some(&ask)), over(json!({ "card": "OWN_CARD" }), extra));
        assert!(filled(&h, &mut node, &straddler, "secret.card_fill", args).await.unwrap_err().contains(LOCKED));
    }
    let args = over(card_fill("card_number", Some(&ask)), json!({ "card": "OWN_CARD" }));
    assert_eq!(filled(&h, &mut node, &sibling, "secret.card_fill", args).await.as_deref(), Ok(PAN));
    node.close().await;
    h.hub.stop().await;
}
