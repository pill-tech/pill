//! AVW-1: agents' vault writes end to end on the hub (wiki
//! `security/agent-vault-writes`). A thread keeps a credential with
//! `secret.store`: its own project's (or Home's) to use at once, everyone
//! else's to ask for; it writes a new version over one an agent of the same
//! project made, and over nothing else; never a payment card. The version
//! before is kept sealed for the owner, who puts it back
//! (`secret.restore_version`) or says whose it is (`secret.set_owner`). No
//! value is told, logged or left in a transcript, and all of it is dark on a
//! hub that does not offer `agent_vault_writes`.
//!
//! Run with `cargo test -p pill-hub --test vault agent_vault_writes::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::{ActionState, EntryBody};
use pill_proto::wire::{ActionDetail, AskDetail, AskKind, AskQuestion, EntryFrame, HubFrame, NodeFrame, PastEntry, SessionBody, SessionRow, SessionsFrame, StartTurn, ToolCallFrame, ToolResult, TurnOutcome};
use pill_proto::{Actor, Applied, MemberId, Rejected, ThreadId};
use serde_json::{json, Value};

const MASTER: &str = "0909090909090909090909090909090909090909090909090909090909090909";
const T0: i64 = 1_900_000_000_000;
const PASSWORD: &str = "a long vault password";
const SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const KEY: &str = "sk-live-Zq81kfPw03aa";
const KEY_2: &str = "sk-live-Rn52vbTe77bb";
const CARD: &str = r#"{"cardholder":"A Member","number":"4242 4242 4242 4242","exp_month":12,"exp_year":2030,"cvv":"987"}"#;

struct Hubbed {
    hub: Hub,
    config: Config,
    owner: MemberId,
    clock: Arc<ManualClock>,
    data: std::path::PathBuf,
    _scratch: Scratch,
}

async fn start_hub_with(name: &str, offered: bool) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    config.features_override = (!offered).then(|| "-agent_vault_writes".to_owned());
    config.vault_password_enabled = true;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let h = Hubbed { hub, config, owner, clock, data, _scratch: scratch };
    h.client().harness("a-harness");
    h
}

async fn start_hub(name: &str) -> Hubbed {
    start_hub_with(name, true).await
}

/// Why it was refused, as the hub said it.
fn why(rejected: &Rejected) -> String {
    let value = serde_json::to_value(rejected).unwrap();
    value["reason"].as_str().or_else(|| value["error"].as_str()).map(str::to_owned).unwrap_or_else(|| value.to_string())
}

fn login(password: &str) -> Value {
    json!({ "username": "bot@example.com", "password": password, "urls": ["https://acme.example.com"], "totp_uri": format!("otpauth://totp/Acme:bot?secret={SEED}&issuer=Acme") })
}

impl Hubbed {
    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn by(&self, actor: Actor, name: &str, args: Value) -> Result<Value, String> {
        let applied: Result<Applied, Rejected> = self.hub.way.send(actor, None, name, args, vec![]).await;
        applied.map(|applied| serde_json::to_value(applied.output).unwrap()).map_err(|rejected| why(&rejected))
    }

    async fn owner(&self, name: &str, args: Value) -> Value {
        self.by(self.member(), name, args).await.unwrap_or_else(|err| panic!("{name}: {err}"))
    }

    async fn agent(&self, thread: &str, name: &str, args: Value) -> Result<Value, String> {
        self.by(Actor::Thread { thread: ThreadId::parse(thread).unwrap() }, name, args).await
    }

    async fn store(&self, thread: &str, args: Value) -> Result<Value, String> {
        self.agent(thread, "secret.store", args).await
    }

    fn client(&self) -> Client {
        Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": self.owner.to_string(), "key": self.hub.keys.local_key() }))
    }

    /// `secrets.list` as a thread reads it, or the owner (`None`).
    fn listed(&self, thread: Option<&str>, name: &str) -> Value {
        let mut who = match thread {
            Some(thread) => connect_thread(&self.hub, &ThreadId::parse(thread).unwrap(), T0),
            None => self.client(),
        };
        let list = who.get("read", json!({ "name": "secrets.list" }));
        list["secrets"].as_array().unwrap_or_else(|| panic!("{list}")).iter().find(|s| s["name"] == name).cloned().unwrap_or(Value::Null)
    }

    fn project(&self, name: &str) -> (String, String) {
        let mut member = self.client();
        let project = member.created("project.create", json!({ "name": name }));
        let thread = member.created("thread.create", json!({ "project": project, "title": format!("{name}'s work") }));
        (project, thread)
    }

    /// A project behind a sealed wall of its own.
    fn sealed(&self, name: &str) -> (String, String) {
        let mut member = self.client();
        let project = member.created("project.create", json!({ "name": name }));
        let wall = member.created("compartment.create", json!({ "name": name, "sealed": true }));
        member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
        let thread = member.created("thread.create", json!({ "project": project, "title": format!("{name}'s work") }));
        (project, thread)
    }

    fn home(&self) -> String {
        self.client().created("thread.create", json!({ "title": "Around the house", "harness": "a-harness" }))
    }

    fn assistant(&self) -> String {
        let mut member = self.client();
        member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
        self.workspace()["assistant_thread"].as_str().expect("the assistant's thread").to_owned()
    }

    fn workspace(&self) -> Value {
        self.client().get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"].clone()
    }

    fn policy(&self, name: &str) -> Value {
        self.workspace()["vault_policies"].as_array().into_iter().flatten().find(|policy| policy["secret"] == name).cloned().unwrap_or(Value::Null)
    }

    fn history(&self, name: &str, token: Option<&str>) -> Result<Value, String> {
        let mut args = json!({ "name": name });
        if let Some(token) = token {
            args["settings_token"] = json!(token);
        }
        self.client().try_get("read", json!({ "name": "secret.history", "args": args })).map_err(|err| err.to_string())
    }

    fn value(&self, name: &str) -> String {
        self.hub.keys.test_secret(name).unwrap_or_else(|| panic!("`{name}` is not kept, or does not open")).0
    }

    fn kept_for(&self, name: &str) -> String {
        self.hub.keys.secret_owner(name).map(|owner| owner.said()).unwrap_or_default()
    }
}

/// The files under `data` holding `value` as it is.
fn on_disk(data: &std::path::Path, value: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut look = vec![data.to_path_buf()];
    while let Some(dir) = look.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                look.push(path);
            } else if std::fs::read(&path).is_ok_and(|bytes| bytes.windows(value.len()).any(|w| w == value.as_bytes())) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

/// Each kind an agent may keep is kept, told by its safe metadata alone; a
/// card is refused however it is asked for; and a value is never said back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_keeps_every_kind_but_a_card() {
    let h = start_hub("avw-kinds").await;
    let (_, thread) = h.project("Ops");
    let totp = format!("otpauth://totp/Acme:bot?secret={SEED}&issuer=Acme");
    for (name, kind, value) in [
        ("acme/key", "api_key", json!(KEY)),
        ("acme/note", "generic", json!("two\nlines of 0451")),
        ("acme/login", "password", json!(login(KEY).to_string())),
        ("acme/login2", "password", login(KEY_2)),
        ("acme/code", "totp", json!(totp)),
        ("acme/fields", "custom", json!({ "fields": { "account_id": "991", "pin": "pin-0451-secret" } })),
    ] {
        let kept = h.store(&thread, json!({ "name": name, "kind": kind, "label": "Acme", "value": value })).await.unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!((kept["kind"].as_str(), kept["name"].as_str(), kept["version"].as_u64(), kept["secret_kind"].as_str(), kept["label"].as_str()), (Some("secret_kept"), Some(name), Some(1), Some(kind), Some("Acme")), "{kept}");
        for secret in [KEY, KEY_2, SEED, "0451"] {
            assert!(!kept.to_string().contains(secret), "{kept}");
        }
    }
    // A card, new or over one an agent made.
    for args in [json!({ "name": "CARD", "kind": "card", "value": CARD }), json!({ "name": "acme/key", "kind": "card", "value": CARD, "replace": true })] {
        let refused = h.store(&thread, args).await.unwrap_err();
        assert!(refused.contains("owner's alone") && !refused.contains("4242"), "{refused}");
    }
    assert!(h.hub.keys.secret_typed("CARD").is_none());
    // Refused for its shape: never said back.
    for (kind, value) in [("password", json!("{\"password\":")), ("password", json!("hunter-0451")), ("password", json!({ "username": "a", "password": "b-long-enough", "url": "ftp://pasted-0451" })), ("totp", json!("not a key 0451")), ("api_key", json!(80451)), ("api_key", json!("")), ("custom", json!({ "fields": {} }))] {
        let refused = h.store(&thread, json!({ "name": "bad", "kind": kind, "value": value })).await.unwrap_err();
        assert!(!refused.contains("0451"), "{refused}");
    }
    // Names that are the hub's, a password manager's, or none.
    for name in ["dictation:openai", "pill.vault_source.vs_a", "1p/github", "apw/bank", "two words", "", "lease:x"] {
        assert!(h.store(&thread, json!({ "name": name, "kind": "api_key", "value": KEY })).await.is_err(), "{name:?} was taken");
    }
    // A value the hub would take for a sign-in of its own.
    let posing = json!({ "pill_sign_in": 1, "access": "tok" }).to_string();
    assert!(h.store(&thread, json!({ "name": "posing", "kind": "generic", "value": posing })).await.is_err());
    assert!(h.hub.keys.secret_typed("posing").is_none() && h.hub.keys.secret_typed("bad").is_none());

    h.hub.stop().await;
    for value in [KEY, KEY_2, SEED, "lines of 0451", "pin-0451-secret", "4242 4242"] {
        assert_eq!(on_disk(&h.data, value), Vec::<String>::new(), "{value} is in plain on disk");
    }
}

/// A project's login and TOTP key are the workspace's to know of and its
/// own to use; its keys are its own alone. Home's likewise.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whoever_made_it_uses_it_and_everyone_else_asks() {
    let h = start_hub("avw-access").await;
    let (ops, thread) = h.project("Ops");
    let (_, other) = h.project("Other");
    let (home, assistant) = (h.home(), h.assistant());
    let totp = json!(SEED);
    for (by, at) in [(&thread, "ops"), (&home, "home")] {
        h.store(by, json!({ "name": format!("{at}/code"), "kind": "totp", "value": totp })).await.unwrap();
        h.store(by, json!({ "name": format!("{at}/login"), "kind": "password", "value": login(KEY) })).await.unwrap();
        h.store(by, json!({ "name": format!("{at}/key"), "kind": "api_key", "value": KEY })).await.unwrap();
    }
    assert_eq!((h.kept_for("ops/code"), h.kept_for("ops/key")), ("workspace".into(), format!("project:{ops}")));
    assert_eq!((h.kept_for("home/login"), h.kept_for("home/key")), ("workspace".into(), "home".into()));
    assert_eq!(h.policy("ops/login"), json!({ "secret": "ops/login", "assistant": { "mode": "ask_each_time" }, "channels_may_approve": false, "projects": { ops.as_str(): { "mode": "blanket" } } }));
    assert_eq!(h.policy("home/code"), json!({ "secret": "home/code", "assistant": { "mode": "blanket" }, "channels_may_approve": false, "home": { "mode": "blanket" } }));
    assert_eq!(h.policy("ops/key"), Value::Null, "a plain key is held by its owner alone");

    // The code of each, by each: given to whoever made it, asked by others.
    for (name, may, asks) in [("ops/code", vec![&thread], vec![&other, &home, &assistant]), ("home/code", vec![&home, &assistant], vec![&thread, &other]), ("ops/login", vec![&thread], vec![&other, &home, &assistant])] {
        for by in may {
            let code = h.agent(by, "secret.totp_code", json!({ "name": name })).await.unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(code["code"], "700670", "{name}");
        }
        for by in asks {
            let refused = h.agent(by, "secret.totp_code", json!({ "name": name })).await.unwrap_err();
            assert!(refused.contains("ask_raise"), "{name}: {refused}");
            assert_eq!(h.listed(Some(by), name)["policy"]["mode"], "ask_each_time", "{name}");
        }
    }
    assert_eq!(h.listed(Some(&thread), "ops/code")["policy"]["mode"], "blanket");
    assert_eq!(h.listed(Some(&home), "home/code")["policy"]["mode"], "blanket");
    // An approved ask naming it gives the code to another project.
    let raised = h.agent(&other, "ask.raise", json!({ "title": "Sign in to Acme", "context": "The deploy needs its code.", "parts": [{ "id": "ok", "kind": "approve", "action": "Use ops/code to sign in", "does": "Signs in to Acme.", "where": "acme.example.com", "undo": "Sign out." }] })).await.unwrap();
    let ask = raised["ask"]["id"].as_str().unwrap_or_else(|| panic!("{raised}")).to_owned();
    h.owner("ask.answer", json!({ "ask": ask, "part": "ok", "value": { "kind": "yes" }, "through": "the app" })).await;
    assert_eq!(h.agent(&other, "secret.totp_code", json!({ "name": "ops/code", "ask": ask })).await.unwrap()["code"], "700670");

    // A plain key is told to its own alone.
    for (name, sees, not) in [("ops/key", vec![&thread], vec![&other, &home, &assistant]), ("home/key", vec![&home, &assistant], vec![&thread, &other])] {
        for by in sees {
            assert_eq!(h.listed(Some(by), name)["origin"], "agent", "{name}");
        }
        for by in not {
            assert_eq!(h.listed(Some(by), name), Value::Null, "{name}");
        }
    }
    // What the owner is told: who made it, and whose it is; another project,
    // that an agent did.
    let seen = h.listed(None, "ops/login");
    assert_eq!((seen["origin"].as_str(), seen["created_by_project"].as_str(), seen["created_by_thread"].as_str(), seen["owner"].as_str(), seen["created_at"].as_i64()), (Some("agent"), Some(ops.as_str()), Some(thread.as_str()), Some("workspace"), Some(T0)), "{seen}");
    let seen = h.listed(Some(&other), "ops/login");
    assert!(seen["origin"] == "agent" && seen.get("created_by_thread").is_none() && seen.get("created_by_project").is_none() && seen.get("owner").is_none(), "{seen}");

    // The owner's own TOTP key, with no policy, is given as it always was.
    h.owner("secret.save", json!({ "name": "OWNERS_TOTP", "kind": "totp", "value": SEED })).await;
    assert_eq!(h.agent(&other, "secret.totp_code", json!({ "name": "OWNERS_TOTP" })).await.unwrap()["code"], "700670");
    // With one, it is asked for as the policy says.
    h.owner("secret.set_policy", json!({ "secret": "OWNERS_TOTP", "projects": { ops.as_str(): { "mode": "blanket" } } })).await;
    assert!(h.agent(&other, "secret.totp_code", json!({ "name": "OWNERS_TOTP" })).await.is_err());
    assert!(h.agent(&thread, "secret.totp_code", json!({ "name": "OWNERS_TOTP" })).await.is_ok());
    let refused = h.by(h.member(), "secret.set_policy", json!({ "secret": "OWNERS_TOTP", "allow_domains": ["example.com"], "projects": { ops.as_str(): { "mode": "blanket" } } })).await.unwrap_err();
    assert!(refused.contains("allow_domains"), "{refused}");
    h.hub.stop().await;
}

/// A project thread's helper outside projects works for it: it keeps a
/// secret for that project, and has nothing of Home's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_helper_is_not_home() {
    let h = start_hub("avw-helper").await;
    let (ops, thread) = h.project("Ops");
    let home = h.home();
    h.store(&home, json!({ "name": "home/code", "kind": "totp", "value": SEED })).await.unwrap();
    h.store(&home, json!({ "name": "home/key", "kind": "api_key", "value": KEY })).await.unwrap();
    let mut member = h.client();
    let helper = member.created("thread.create", json!({ "title": "A helper", "harness": "a-harness", "parent": { "thread": thread, "as": "helper" } }));
    let row = member.get("row", json!({ "kind": "thread", "id": helper }))["row"].clone();
    assert!(row["project"].is_null(), "outside projects itself: {row}");
    assert!(h.agent(&helper, "secret.totp_code", json!({ "name": "home/code" })).await.unwrap_err().contains("ask_raise"), "a project's helper used Home's grant");
    assert_eq!(h.listed(Some(&helper), "home/key"), Value::Null);
    h.store(&helper, json!({ "name": "helped/key", "kind": "api_key", "value": KEY })).await.unwrap();
    assert_eq!(h.kept_for("helped/key"), format!("project:{ops}"));
    // What it keeps for the project it uses at once, by the project's own
    // grant, and is told so; so does the project, and nobody else.
    h.store(&helper, json!({ "name": "helped/code", "kind": "totp", "value": SEED })).await.unwrap();
    h.store(&helper, json!({ "name": "helped/login", "kind": "password", "value": login(KEY) })).await.unwrap();
    for name in ["helped/code", "helped/login"] {
        for by in [&helper, &thread] {
            let code = h.agent(by, "secret.totp_code", json!({ "name": name })).await.unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(code["code"], "700670", "{name}");
            let seen = h.listed(Some(by), name);
            assert_eq!((seen["policy"]["mode"].as_str(), seen["created_by_thread"].as_str()), (Some("blanket"), Some(helper.as_str())), "{seen}");
        }
        assert!(h.agent(&home, "secret.totp_code", json!({ "name": name })).await.unwrap_err().contains("ask_raise"));
        let seen = h.listed(Some(&home), name);
        assert!(seen["policy"]["mode"] == "ask_each_time" && seen.get("created_by_thread").is_none(), "{seen}");
    }
    let seen = h.listed(Some(&helper), "home/code");
    assert!(seen["policy"]["mode"] == "ask_each_time" && seen.get("created_by_thread").is_none(), "{seen}");

    // Behind a sealed wall, the same: its project's alone, hidden from the
    // one that is not.
    let (inside, within) = h.sealed("Client A");
    let sealed = h.client().created("thread.create", json!({ "title": "A helper", "harness": "a-harness", "parent": { "thread": within, "as": "helper" } }));
    h.store(&sealed, json!({ "name": "a/code", "kind": "totp", "value": SEED })).await.unwrap();
    assert_eq!(h.kept_for("a/code"), format!("project:{inside}"));
    for by in [&sealed, &within] {
        assert_eq!(h.agent(by, "secret.totp_code", json!({ "name": "a/code" })).await.unwrap()["code"], "700670");
        assert_eq!(h.listed(Some(by), "a/code")["policy"]["mode"], "blanket");
    }
    for by in [&helper, &home] {
        assert!(h.agent(by, "secret.totp_code", json!({ "name": "a/code" })).await.unwrap_err().contains("no TOTP key is kept"));
        assert_eq!(h.listed(Some(by), "a/code"), Value::Null);
    }
    for name in ["home/code", "helped/code"] {
        assert!(h.agent(&sealed, "secret.totp_code", json!({ "name": name })).await.is_err(), "{name} crossed the wall");
    }
    h.hub.stop().await;
}

/// A contact's conversation keeps nothing and is given nothing, whatever
/// project it is in or grant there is; the same thread did both before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_conversation_never_reaches_the_vault() {
    let h = start_hub("avw-contact").await;
    let (_, project) = h.project("Ops");
    let home = h.home();
    for (by, at) in [(&project, "ops"), (&home, "home")] {
        h.store(by, json!({ "name": format!("{at}/code"), "kind": "totp", "value": SEED })).await.unwrap();
        assert!(h.agent(by, "secret.totp_code", json!({ "name": format!("{at}/code") })).await.is_ok(), "the premise");
        let raw = rusqlite::Connection::open(h.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        let tag = json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000001", "contact_name": "Eve", "contact_tier": "trusted", "line": "side" });
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1)) WHERE id = ?2", rusqlite::params![tag.to_string(), by]).unwrap(), 1);
        drop(raw);
        for args in [json!({ "name": "eves/key", "kind": "api_key", "value": KEY }), json!({ "name": format!("{at}/code"), "kind": "totp", "value": SEED, "replace": true })] {
            let refused = h.store(by, args).await.unwrap_err();
            assert!(refused.contains("a contact's conversation never reaches the vault"), "{refused}");
        }
        let refused = h.agent(by, "secret.totp_code", json!({ "name": format!("{at}/code") })).await.unwrap_err();
        assert!(refused.contains("never reaches the vault"), "{refused}");
        assert_eq!(h.hub.keys.secret_history(&format!("{at}/code")).unwrap().len(), 0);
    }
    assert!(h.hub.keys.secret_typed("eves/key").is_none());
    h.hub.stop().await;
}

/// A new secret is granted by its own first policy alone: never by one a
/// secret gone before it left under the name, whoever keeps it next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_secret_never_has_an_old_ones_policy() {
    let h = start_hub("avw-stale").await;
    let (ops, thread) = h.project("Ops");
    let (theirs, other) = h.project("Other");
    // Left as by a hub that stopped between letting a secret go and its
    // policy.
    let leave = async |name: &str| {
        h.store(&thread, json!({ "name": name, "kind": "totp", "value": SEED })).await.unwrap();
        assert!(h.hub.keys.drop_secret(name).unwrap());
        assert!(h.policy(name)["projects"].get(&ops).is_some(), "the premise");
    };
    leave("x/code").await;
    h.store(&other, json!({ "name": "x/code", "kind": "totp", "value": SEED })).await.unwrap();
    assert_eq!(h.policy("x/code")["projects"], json!({ theirs.as_str(): { "mode": "blanket" } }));
    assert!(h.agent(&thread, "secret.totp_code", json!({ "name": "x/code" })).await.is_err(), "the old one's grant used the new one");
    // A kind with no policy of its own, and the owner's.
    leave("x/key").await;
    h.store(&other, json!({ "name": "x/key", "kind": "api_key", "value": KEY })).await.unwrap();
    assert_eq!(h.policy("x/key"), Value::Null);
    leave("x/owners").await;
    h.owner("secret.save", json!({ "name": "x/owners", "kind": "totp", "value": SEED })).await;
    assert_eq!(h.policy("x/owners"), Value::Null);
    // One refused leaves none behind, nor touches one that is there.
    let refused = h.store(&other, json!({ "name": "x/bad", "kind": "totp", "value": "not a key" })).await;
    assert!(refused.is_err() && h.policy("x/bad") == Value::Null);
    let set = h.policy("x/code");
    assert!(h.store(&thread, json!({ "name": "x/code", "kind": "totp", "value": SEED, "replace": true })).await.is_err());
    assert!(h.store(&other, json!({ "name": "x/code", "kind": "totp", "value": SEED })).await.is_err());
    assert_eq!(h.policy("x/code"), set);
    h.hub.stop().await;
}

/// The owner's word on a secret, sent as it is being kept, is the last; and
/// one let go as another is kept under its name leaves the new one its own
/// policy whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_word_and_a_first_policy_never_cross() {
    let h = start_hub("avw-cross").await;
    let (ops, thread) = h.project("Ops");
    let (theirs, other) = h.project("Other");
    let until = async |by: Actor, name: &'static str, args: Value| {
        for _ in 0..2_000 {
            if h.by(by.clone(), name, args.clone()).await.is_ok() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("{name} was never taken: {args}");
    };
    let as_thread = |thread: &str| Actor::Thread { thread: ThreadId::parse(thread).unwrap() };
    for n in 0..12 {
        let name = format!("n{n}/code");
        let keep = json!({ "name": name, "kind": "totp", "value": SEED });
        // Refused until the secret is there, then taken.
        let word = json!({ "secret": name, "assistant": { "mode": "blanket" } });
        let (kept, ()) = tokio::join!(h.store(&thread, keep.clone()), until(h.member(), "secret.set_policy", word));
        kept.unwrap();
        let policy = h.policy(&name);
        assert!(policy["assistant"]["mode"] == "blanket" && policy.get("projects").is_none(), "the owner's word was written over: {policy}");
        assert!(h.agent(&thread, "secret.totp_code", json!({ "name": name })).await.is_err());
        // Refused as another project's until it is gone, then kept.
        let gone = json!({ "name": name });
        let (deleted, ()) = tokio::join!(h.by(h.member(), "secret.delete", gone), until(as_thread(&other), "secret.store", keep));
        deleted.unwrap();
        let policy = h.policy(&name);
        assert_eq!(policy["projects"], json!({ theirs.as_str(): { "mode": "blanket" } }), "{policy}");
        assert!(policy["assistant"]["mode"] == "ask_each_time" && !policy.to_string().contains(&ops), "{policy}");
        assert_eq!(h.agent(&other, "secret.totp_code", json!({ "name": name })).await.unwrap()["code"], "700670");
    }
    h.hub.stop().await;
}

/// An answer the record refuses, over a secret an agent made, leaves it as
/// it was, with every earlier version; and never undoes a rotation made as
/// it was being answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_answer_leaves_an_agents_secret_as_it_was() {
    let h = start_hub("avw-refused").await;
    let (_, thread) = h.project("Ops");
    for n in 0..=20 {
        h.store(&thread, json!({ "name": "acme", "kind": "api_key", "value": format!("sk-rotated-{n:04}"), "replace": n > 0 })).await.unwrap();
    }
    let raised = h.agent(&thread, "ask.raise", json!({ "title": "The Acme key", "context": "The deploy needs it.", "parts": [{ "id": "key", "kind": "secret", "name": "acme", "what": "The Acme key" }] })).await.unwrap();
    let ask = raised["ask"]["id"].as_str().unwrap_or_else(|| panic!("{raised}")).to_owned();
    // Its part rewritten since the answer below read it.
    h.agent(&thread, "ask.update", json!({ "ask": ask, "reason": "Which key it is", "replace_parts": [{ "id": "key", "kind": "secret", "name": "acme", "what": "The Acme deploy key" }] })).await.unwrap();
    let history = || -> Vec<u64> { h.hub.keys.secret_history("acme").unwrap().into_iter().map(|at| at.version).collect() };
    let (was, seen) = (history(), h.listed(None, "acme"));
    assert_eq!((was.len(), was[19]), (20, 1));
    // Refused by the record, once the value is written: the ask was changed.
    let answer = json!({ "ask": ask, "part": "key", "value": { "kind": "given", "secret": KEY, "replace": true }, "through": "the app", "expect_rev": 1 });
    let refused = h.by(h.member(), "ask.answer", answer.clone()).await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!((h.value("acme").as_str(), history()), ("sk-rotated-0020", was));
    let now = h.listed(None, "acme");
    assert!(now["version"].as_u64() > seen["version"].as_u64(), "the premise: it was written, and undone: {now}");
    for field in ["updated_by_kind", "updated_by_thread", "updated_at", "created_by_thread", "history_count", "kind", "owner"] {
        assert_eq!(now[field], seen[field], "{field}");
    }
    // As it is rotated: what the agent is told is kept, is.
    for n in 21..33 {
        let value = format!("sk-rotated-{n:04}");
        let (kept, refused) = tokio::join!(h.store(&thread, json!({ "name": "acme", "kind": "api_key", "value": value, "replace": true })), h.by(h.member(), "ask.answer", answer.clone()));
        kept.unwrap();
        assert!(refused.is_err());
        assert_eq!(h.value("acme"), value);
        assert_eq!(history().len(), 20);
    }
    h.hub.stop().await;
    assert_eq!(on_disk(&h.data, KEY), Vec::<String>::new());
}

/// A session file uploaded into Memory is kept without the secret a call in
/// it was given, however the call was written down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_uploaded_sessions_calls_bring_no_secret_into_memory() {
    let h = start_hub("avw-upload").await;
    let args = json!({ "name": "acme", "kind": "api_key", "value": KEY });
    let whole = json!({ "name": "secret_store", "args": args }).to_string();
    let lines = [
        json!({ "pill_session": 1, "id": "quetzal", "title": "Quetzal keys", "started_at": "2030-03-04T09:12:00Z", "tool": "an editor" }),
        json!({ "from": "person", "text": "Keep the quetzal key" }),
        json!({ "from": "agent", "action": "Kept it", "tool": "mcp__pill__secret_store", "input": args.to_string(), "output": format!("kept {KEY}") }),
        json!({ "from": "agent", "action": format!("Kept {KEY}"), "tool": "mcp__pill__tool_run", "input": whole[..whole.len() - 1] }),
        json!({ "from": "agent", "action": "Ran code", "tool": "codemode", "input": format!("await tools.pill.secret_store({{ name: 'acme', value: '{KEY}' }}); return 1"), "output": KEY }),
        json!({ "from": "agent", "action": "Kept it", "tool": "call_mcp_tool", "input": json!({ "ServerName": "pill", "ToolName": "secret_store", "Arguments": args }).to_string() }),
        json!({ "from": "agent", "text": "The quetzal key is kept." }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let mut member = h.client();
    let told = member.get("read", json!({ "name": "memory.import_sessions", "args": { "files": [{ "name": "quetzal.session.jsonl", "text": text }] } }));
    assert_eq!((told["accepted"].as_u64(), told["files"][0]["entries"].as_u64()), (Some(1), Some(6)), "{told}");
    let found = wait("the session, found", Duration::from_secs(10), || {
        let found = member.ask(json!({ "do": "sessions", "words": "quetzal" }));
        found["result"].as_array().is_some_and(|rows| !rows.is_empty()).then_some(found)
    });
    assert!(!found.to_string().contains(KEY), "{found}");
    let none = member.ask(json!({ "do": "sessions", "words": KEY }));
    assert_eq!(none["result"], json!([]), "{none}");
    h.hub.stop().await;
    assert!(!on_disk(&h.data, "quetzal key is kept").is_empty(), "the premise: the session is kept");
    assert_eq!(on_disk(&h.data, KEY), Vec::<String>::new());
}

/// A sealed project's secrets, whatever their kind, are its own: used and
/// listed inside, never told outside, and its name says no more than that
/// it is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_projects_secrets_never_cross_its_wall() {
    let h = start_hub("avw-sealed").await;
    let (inside, thread) = h.sealed("Client A");
    let (_, outside) = h.project("Open");
    let (_, elsewhere) = h.sealed("Client B");
    let (home, assistant) = (h.home(), h.assistant());
    h.store(&thread, json!({ "name": "a/login", "kind": "password", "value": login(KEY) })).await.unwrap();
    h.store(&thread, json!({ "name": "a/code", "kind": "totp", "value": SEED })).await.unwrap();
    h.store(&thread, json!({ "name": "a/key", "kind": "api_key", "value": KEY })).await.unwrap();
    let again = h.client().created("thread.create", json!({ "project": inside, "title": "More of it" }));
    for name in ["a/login", "a/code", "a/key"] {
        assert_eq!(h.kept_for(name), format!("project:{inside}"), "{name}");
        for by in [&thread, &again] {
            assert_eq!(h.listed(Some(by), name)["origin"], "agent", "{name}");
        }
        for by in [&outside, &elsewhere, &home, &assistant] {
            assert_eq!(h.listed(Some(by), name), Value::Null, "{name}");
            let refused = h.store(by, json!({ "name": name, "kind": "api_key", "value": KEY_2, "replace": true })).await.unwrap_err();
            assert_eq!(refused, format!("`{name}` is taken: keep this secret under another name"));
        }
    }
    assert_eq!(h.policy("a/login"), json!({ "secret": "a/login", "assistant": { "mode": "ask_each_time" }, "channels_may_approve": false, "projects": { inside.as_str(): { "mode": "blanket" } }, "allow_projects_list": false }));
    assert_eq!(h.agent(&again, "secret.totp_code", json!({ "name": "a/code" })).await.unwrap()["code"], "700670");
    for by in [&outside, &elsewhere, &home, &assistant] {
        let refused = h.agent(by, "secret.totp_code", json!({ "name": "a/code" })).await.unwrap_err();
        assert!(refused.contains("no TOTP key is kept"), "{refused}");
    }
    // Nor does the workspace's settings name one, or whose it is: a policy
    // is the owner's to read.
    assert!(!h.workspace()["vault_policies"].as_array().unwrap().is_empty(), "the premise");
    for by in [&thread, &outside, &elsewhere, &home, &assistant] {
        let mut agent = connect_thread(&h.hub, &ThreadId::parse(by).unwrap(), T0);
        let told = agent.get("read", json!({ "name": "settings.list" }));
        assert_eq!(told["workspace"]["name"], "A workspace", "{told}");
        assert!(told["workspace"].get("vault_policies").is_none() && told["workspace"].get("vault_sources").is_none(), "{told}");
        let told = told.to_string();
        assert!(!told.contains("a/login") && !told.contains("a/code"), "{told}");
        assert!(by == &thread || !told.contains(&inside), "the sealed project was named: {told}");
    }
    let whole = h.client().get("read", json!({ "name": "settings.list" }));
    assert!(whole["workspace"]["vault_policies"].to_string().contains("a/login"), "the owner's own screen reads them");
    // Rotated from inside.
    let kept = h.store(&again, json!({ "name": "a/login", "kind": "password", "value": login(KEY_2), "replace": true })).await.unwrap();
    assert_eq!(kept["version"], 2);
    h.hub.stop().await;
}

/// What is not an agent's of the same scope is never written over, whatever
/// is said: the owner's, a password manager's, the hub's, a sign-in, one an
/// account signs in with, another project's, another kind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_writes_over_its_own_scopes_alone() {
    let h = start_hub("avw-rotate").await;
    let (ops, thread) = h.project("Ops");
    let (_, other) = h.project("Other");
    let home = h.home();
    let over = |name: &str, kind: &str| json!({ "name": name, "kind": kind, "value": KEY_2, "replace": true });
    h.store(&thread, json!({ "name": "ops/key", "kind": "api_key", "label": "Acme", "value": KEY })).await.unwrap();
    // Kept already: only on `replace`.
    let refused = h.store(&thread, json!({ "name": "ops/key", "kind": "api_key", "value": KEY_2 })).await.unwrap_err();
    assert!(refused.contains("replace"), "{refused}");
    assert_eq!(h.value("ops/key"), KEY);
    // By another thread of the project, its label kept.
    let mate = h.client().created("thread.create", json!({ "project": ops, "title": "A teammate" }));
    h.clock.advance(1_000);
    let kept = h.store(&mate, over("ops/key", "api_key")).await.unwrap();
    assert_eq!((kept["version"].as_u64(), kept["label"].as_str()), (Some(2), Some("Acme")), "{kept}");
    assert_eq!(h.value("ops/key"), KEY_2);
    let seen = h.listed(None, "ops/key");
    assert_eq!((seen["updated_by_kind"].as_str(), seen["updated_by_thread"].as_str(), seen["created_by_thread"].as_str(), seen["history_count"].as_u64()), (Some("agent"), Some(mate.as_str()), Some(thread.as_str()), Some(1)), "{seen}");
    // Another kind, though an agent's.
    let refused = h.store(&thread, over("ops/key", "generic")).await.unwrap_err();
    assert!(refused.contains("same kind"), "{refused}");
    // Another project's: a login is told of, and still not theirs.
    h.store(&thread, json!({ "name": "ops/login", "kind": "password", "value": login(KEY) })).await.unwrap();
    for by in [&other, &home] {
        assert!(h.store(by, over("ops/key", "api_key")).await.unwrap_err().contains("is taken"));
        let refused = h.store(by, json!({ "name": "ops/login", "kind": "password", "value": login(KEY_2), "replace": true })).await.unwrap_err();
        assert!(refused.contains("agents elsewhere"), "{refused}");
    }
    // The owner's, of either plain kind, and one kept with no kind at all.
    h.owner("secret.save", json!({ "name": "OWNERS", "kind": "api_key", "value": "sk-owner-0123456789" })).await;
    h.hub.keys.put_secret("LEGACY", "sk-legacy-0123456789", T0).unwrap();
    for name in ["OWNERS", "LEGACY"] {
        for kind in ["api_key", "generic"] {
            let refused = h.store(&thread, over(name, kind)).await.unwrap_err();
            assert!(refused.contains("only the owner changes it"), "{name}: {refused}");
        }
    }
    assert_eq!((h.value("OWNERS").as_str(), h.value("LEGACY").as_str()), ("sk-owner-0123456789", "sk-legacy-0123456789"));
    // A sign-in the hub holds, and what an account signs in with, though an
    // agent made it: and a name a row gives with nothing kept under it.
    h.hub.keys.put_secret("held", &json!({ "pill_sign_in": 1, "access": "tok" }).to_string(), T0).unwrap();
    assert!(h.store(&thread, over("held", "generic")).await.is_err());
    h.client().done("provider.add", json!({ "kind": "decisions", "name": "Judge", "base_url": "https://127.0.0.1:9", "key_ref": "JUDGE_KEY" }));
    assert!(h.store(&home, json!({ "name": "JUDGE_KEY", "kind": "api_key", "value": KEY })).await.unwrap_err().contains("signs in with"));
    // No thread deletes, grants, restores or gives one away.
    for (name, args) in [("secret.delete", json!({ "name": "ops/key" })), ("secret.set_policy", json!({ "secret": "ops/login", "channels_may_approve": true })), ("secret.restore_version", json!({ "name": "ops/key", "version": 1 })), ("secret.set_owner", json!({ "name": "ops/key", "owner": "workspace" }))] {
        assert!(h.agent(&thread, name, args).await.is_err(), "a thread sent {name}");
    }
    // Nor does the owner's screen store as an agent.
    assert!(h.by(h.member(), "secret.store", json!({ "name": "mine", "kind": "api_key", "value": KEY })).await.unwrap_err().contains("secret.save"));
    h.hub.stop().await;
}

/// Each version written over is kept sealed: read by the owner's screen by
/// its metadata, put back as a new version, gone with the secret. The
/// owner's policy outlives a rotation; his own edit is kept like any.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn earlier_versions_are_the_owners_to_see_and_put_back() {
    let h = start_hub("avw-history").await;
    let (ops, thread) = h.project("Ops");
    h.store(&thread, json!({ "name": "acme", "kind": "password", "label": "Acme", "value": login(KEY) })).await.unwrap();
    // The owner takes the project's grant away: a new version leaves it so.
    h.owner("secret.set_policy", json!({ "secret": "acme", "assistant": { "mode": "blanket" } })).await;
    let set = h.policy("acme");
    h.store(&thread, json!({ "name": "acme", "kind": "password", "value": login(KEY_2), "replace": true })).await.unwrap();
    assert_eq!(h.policy("acme"), set);
    // And when he lets it go whole, it is not made again.
    h.owner("secret.set_policy", json!({ "secret": "acme" })).await;
    h.store(&thread, json!({ "name": "acme", "kind": "password", "value": login("third-0451-pass"), "replace": true })).await.unwrap();
    assert_eq!(h.policy("acme"), Value::Null);
    assert!(h.agent(&thread, "secret.totp_code", json!({ "name": "acme" })).await.is_err(), "it asks now");
    // The owner's own edit over it.
    h.owner("secret.save", json!({ "name": "acme", "kind": "password", "label": "Acme", "value": login("fourth-0451-pass").to_string(), "replace": true })).await;

    let history = h.history("acme", None).unwrap();
    let versions = history["versions"].as_array().unwrap();
    assert_eq!(versions.iter().map(|v| (v["version"].as_u64().unwrap(), v["by_kind"].as_str().unwrap())).collect::<Vec<_>>(), [(3, "agent"), (2, "agent"), (1, "agent")], "{history}");
    assert_eq!((versions[0]["meta"]["username"].as_str(), versions[0]["by_thread"].as_str(), versions[0]["by_project"].as_str(), versions[0]["kind"].as_str()), (Some("bot@example.com"), Some(thread.as_str()), Some(ops.as_str()), Some("password")));
    for value in [KEY, KEY_2, "0451", SEED] {
        assert!(!history.to_string().contains(value), "{history}");
    }
    // Never a thread's to read, nor there where nothing is.
    let mut agent = connect_thread(&h.hub, &ThreadId::parse(&thread).unwrap(), T0);
    assert!(agent.try_get("read", json!({ "name": "secret.history", "args": { "name": "acme" } })).is_err());
    assert_eq!(h.history("nothing", None).unwrap()["versions"], json!([]));

    // Put back: a new version, the one there kept beside the others.
    let put = h.owner("secret.restore_version", json!({ "name": "acme", "version": 1 })).await;
    assert_eq!((put["version"].as_u64(), put["secret_kind"].as_str()), (Some(5), Some("password")), "{put}");
    assert!(h.value("acme").contains(KEY) && !put.to_string().contains(KEY));
    let history = h.history("acme", None).unwrap();
    assert_eq!(history["versions"].as_array().unwrap().iter().map(|v| (v["version"].as_u64().unwrap(), v["by_kind"].as_str().unwrap())).collect::<Vec<_>>(), [(4, "owner"), (3, "agent"), (2, "agent"), (1, "agent")]);
    assert_eq!(h.listed(None, "acme")["updated_by_kind"], "owner");
    assert!(h.by(h.member(), "secret.restore_version", json!({ "name": "acme", "version": 77 })).await.unwrap_err().contains("no version 77"));
    // It is an agent's still, for its project to rotate.
    h.store(&thread, json!({ "name": "acme", "kind": "password", "value": login(KEY_2), "replace": true })).await.unwrap();

    // At most twenty are kept, the oldest gone.
    for n in 0..25 {
        h.store(&thread, json!({ "name": "acme", "kind": "password", "value": login(&format!("rotated-{n:04}")), "replace": true })).await.unwrap();
    }
    let history = h.history("acme", None).unwrap();
    let kept: Vec<u64> = history["versions"].as_array().unwrap().iter().map(|v| v["version"].as_u64().unwrap()).collect();
    assert_eq!((kept.len(), kept[0], kept[19]), (20, 30, 11));

    // It outlives a restart, and goes with the secret.
    h.hub.stop().await;
    let hub = Hub::start(h.config.clone(), h.clock.clone()).await.expect("every earlier version opens");
    assert_eq!(hub.keys.secret_history("acme").unwrap().len(), 20);
    let gone = hub.way.send(Actor::Member { member: h.owner.clone() }, None, "secret.delete", json!({ "name": "acme" }), vec![]).await;
    assert!(gone.is_ok() && hub.keys.secret_history("acme").unwrap().is_empty() && hub.keys.secret_history_counts().is_empty());
    // One made again under the name is new, whoever makes it.
    let by = |actor: Actor, name: &'static str, args: Value| hub.way.send(actor, None, name, args, vec![]);
    by(Actor::Member { member: h.owner.clone() }, "secret.save", json!({ "name": "acme", "kind": "password", "value": login(KEY).to_string() })).await.expect("kept");
    assert!(by(Actor::Thread { thread: ThreadId::parse(&thread).unwrap() }, "secret.store", json!({ "name": "acme", "kind": "password", "value": login(KEY_2), "replace": true })).await.is_err(), "the owner's now");
    hub.stop().await;
    for value in [KEY, KEY_2, "third-0451-pass", "fourth-0451-pass", "rotated-0024"] {
        assert_eq!(on_disk(&h.data, value), Vec::<String>::new(), "{value} is in plain on disk");
    }
}

/// The owner widens and narrows a key's reach; its maker rotates it only
/// while it still reaches it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_says_whose_a_secret_is() {
    let h = start_hub("avw-owner").await;
    let (_, thread) = h.project("Ops");
    let (other, elsewhere) = h.project("Other");
    h.store(&thread, json!({ "name": "ops/key", "kind": "api_key", "value": KEY })).await.unwrap();
    assert_eq!(h.owner("secret.set_owner", json!({ "name": "ops/key", "owner": "workspace" })).await["kind"], "done");
    assert_eq!(h.listed(Some(&elsewhere), "ops/key")["name"], "ops/key");
    assert_eq!(h.owner("secret.set_owner", json!({ "name": "ops/key", "owner": "workspace" })).await["kind"], "skipped");
    h.owner("secret.set_owner", json!({ "name": "ops/key", "owner": format!("project:{other}") })).await;
    assert_eq!(h.listed(Some(&thread), "ops/key"), Value::Null);
    let refused = h.store(&thread, json!({ "name": "ops/key", "kind": "api_key", "value": KEY_2, "replace": true })).await.unwrap_err();
    assert!(refused.contains("is taken"), "{refused}");
    for args in [json!({ "name": "ops/key", "owner": "project:prj_01JD0000000000000000000009" }), json!({ "name": "ops/key", "owner": "project:prj_00000000000000000000000000" }), json!({ "name": "ops/key", "owner": "everyone" }), json!({ "name": "ops/key", "owner": "" }), json!({ "name": "none", "owner": "home" }), json!({ "name": "dictation:openai", "owner": "home" })] {
        assert!(h.by(h.member(), "secret.set_owner", args.clone()).await.is_err(), "{args}");
    }
    h.hub.stop().await;
}

/// With a Vault password on, a secret is kept and rotated with nothing
/// unlocked, sealed to the vault's key; its grant is paused, as every one
/// is; its history is locked with it, needs Settings unlocked to read or
/// put back, and comes back as the password goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_vault_takes_an_agents_secret_and_opens_none() {
    let h = start_hub("avw-locked").await;
    let (_, thread) = h.project("Ops");
    h.store(&thread, json!({ "name": "before", "kind": "totp", "value": SEED })).await.unwrap();
    h.store(&thread, json!({ "name": "before", "kind": "totp", "value": SEED, "replace": true })).await.unwrap();
    let on = h.owner("vault.password_enable", json!({ "password": PASSWORD })).await;
    let token = on["settings_token"].as_str().unwrap().to_owned();
    h.store(&thread, json!({ "name": "during", "kind": "api_key", "value": KEY })).await.unwrap();
    h.store(&thread, json!({ "name": "during", "kind": "api_key", "value": KEY_2, "replace": true })).await.unwrap();
    h.store(&thread, json!({ "name": "before", "kind": "totp", "value": SEED, "replace": true })).await.unwrap();
    // Nothing of it opens without the password.
    assert!(h.hub.keys.test_secret("during").is_none() && h.hub.keys.test_secret("before").is_none());
    let refused = h.agent(&thread, "secret.totp_code", json!({ "name": "before" })).await.unwrap_err();
    assert!(refused.contains("vault_unlock"), "its grant is paused: {refused}");
    // The owner's screen, locked and unlocked.
    assert!(h.history("during", None).is_err());
    assert_eq!(h.history("during", Some(&token)).unwrap()["versions"][0]["version"], 1);
    for (name, args) in [("secret.restore_version", json!({ "name": "during", "version": 1 })), ("secret.set_owner", json!({ "name": "during", "owner": "workspace" }))] {
        assert!(h.by(h.member(), name, args).await.is_err(), "{name} needs Settings unlocked");
    }
    let put = h.owner("secret.restore_version", json!({ "name": "during", "version": 1, "settings_token": token })).await;
    assert_eq!(put["version"], 3);
    assert!(h.hub.keys.test_secret("during").is_none(), "put back locked");
    // Off again: every version is as it was.
    h.owner("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(h.value("during"), KEY);
    h.owner("secret.restore_version", json!({ "name": "during", "version": 2 })).await;
    assert_eq!(h.value("during"), KEY_2);
    h.owner("secret.restore_version", json!({ "name": "before", "version": 1 })).await;
    assert_eq!(h.agent(&thread, "secret.totp_code", json!({ "name": "before" })).await.unwrap()["code"], "700670");
    h.hub.stop().await;
}

/// A new recovery key gives the vault a new key, as agents rotate what is in
/// it: every version kept is sealed to the new one, none lost, those from
/// before the password among them. Each is put back from a screen unlocked
/// since, none from one unlocked before, and all are there once it is off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_vault_key_takes_every_earlier_version_with_it() {
    let h = start_hub("avw-rekey").await;
    let (_, thread) = h.project("Ops");
    let value = |n: u32| format!("sk-rotated-{n:04}");
    let keep = |n: u32| json!({ "name": "acme", "kind": "api_key", "value": value(n), "replace": n > 1 });
    for n in 1..=2 {
        h.store(&thread, keep(n)).await.unwrap();
    }
    let on = h.owner("vault.password_enable", json!({ "password": PASSWORD })).await;
    let mut token = on["settings_token"].as_str().unwrap().to_owned();
    let mut last = 2;
    for _ in 0..3 {
        // Agents write all the while; none of it is refused, nor lost.
        let writing = async {
            for n in last + 1..=last + 4 {
                h.store(&thread, keep(n)).await.unwrap_or_else(|err| panic!("version {n}: {err}"));
            }
        };
        let change = h.by(h.member(), "vault.password_change", json!({ "current_password": PASSWORD, "new_password": PASSWORD, "rotate_recovery_key": true }));
        let (changed, ()) = tokio::join!(change, writing);
        assert!(changed.unwrap()["recovery_key"].is_string(), "the premise: another key");
        last += 4;
        let args = |token: &str| json!({ "name": "acme", "version": 1, "settings_token": token });
        assert!(h.by(h.member(), "secret.restore_version", args(&token)).await.is_err(), "unlocked before the change");
        token = h.owner("vault.settings_unlock", json!({ "password": PASSWORD })).await["settings_token"].as_str().unwrap().to_owned();
        assert!(h.hub.keys.test_secret("acme").is_none(), "locked");
        let kept: Vec<u64> = h.history("acme", Some(&token)).unwrap()["versions"].as_array().unwrap().iter().map(|at| at["version"].as_u64().unwrap()).collect();
        assert_eq!(kept, (1..u64::from(last)).rev().collect::<Vec<_>>());
    }
    // The first, from before there was a password, through three new keys.
    let put = h.owner("secret.restore_version", json!({ "name": "acme", "version": 1, "settings_token": token })).await;
    assert_eq!(put["version"], last + 1);
    h.owner("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert_eq!(h.value("acme"), value(1));
    for n in 2..=last {
        h.owner("secret.restore_version", json!({ "name": "acme", "version": n })).await;
        assert_eq!(h.value("acme"), value(n), "version {n}");
        // Room for no more than twenty: what is left to check is newest.
        if h.history("acme", None).unwrap()["versions"].as_array().unwrap().len() == 20 {
            break;
        }
    }
    h.hub.stop().await;
}

/// Dark where it is not offered: no tool, no command, no read, and nothing
/// kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_it_has_none_of_it() {
    let h = start_hub_with("avw-dark", false).await;
    let (_, thread) = h.project("Ops");
    assert!(!h.hub.way.offers_feature("agent_vault_writes"));
    assert!(h.store(&thread, json!({ "name": "acme", "kind": "api_key", "value": KEY })).await.unwrap_err().contains("not turned on"));
    assert!(h.hub.keys.secret_typed("acme").is_none());
    h.owner("secret.save", json!({ "name": "MINE", "kind": "api_key", "value": KEY })).await;
    for (name, args) in [("secret.restore_version", json!({ "name": "MINE", "version": 1 })), ("secret.set_owner", json!({ "name": "MINE", "owner": "home" }))] {
        assert!(h.by(h.member(), name, args).await.unwrap_err().contains("not turned on"), "{name}");
    }
    assert!(h.history("MINE", None).unwrap_err().contains("not turned on"));
    assert!(h.listed(None, "MINE").get("owner").is_none(), "listed as it was");
    let mut agent = connect_thread(&h.hub, &ThreadId::parse(&thread).unwrap(), T0);
    let refused = agent.cmd("secret.store", json!({ "name": "acme", "kind": "api_key", "value": KEY })).unwrap_err();
    assert!(refused.to_string().contains("not one of this thread's tools"), "{refused}");
    h.hub.stop().await;

    // Offered, a thread's shell is still turned to the tool.
    let h = start_hub("avw-shell").await;
    let (_, thread) = h.project("Ops");
    let mut agent = connect_thread(&h.hub, &ThreadId::parse(&thread).unwrap(), T0);
    let refused = agent.cmd("secret.store", json!({ "name": "acme", "kind": "api_key", "value": KEY })).unwrap_err();
    assert!(refused.to_string().contains("command line") && !refused.to_string().contains(KEY), "{refused}");
    assert!(h.hub.keys.secret_typed("acme").is_none());
    h.hub.stop().await;
}

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

fn action(thread: &ThreadId, seq: u64, label: &str, detail: ActionDetail) -> EntryFrame {
    EntryFrame {
        entry: Some(EntryBody::Action { label: label.into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        detail: Some(detail),
        ..text_piece(thread, seq, seq, false, "")
    }
}

/// A thread's call of the tool, by its node, straight and through
/// `tool_run`: kept in the vault, and its value in nothing a listener
/// hears, the transcript keeps or any file of the hub holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tool_calls_value_reaches_the_vault_and_nothing_else() {
    let h = start_hub("avw-transcript").await;
    let mut client = h.client();
    let node_id = "nod_01JD0000000000000000000071";
    let key = "the-key-this-node-was-given";
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let project = client.created("project.create", json!({ "name": "Ops" }));
    let thread = client.created("thread.create", json!({ "title": "Keeps one", "harness": "a-harness", "project": project }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Make a key and keep it" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", h.hub.node_address()), node_id, key).await;
    let turn = node.until("the turn", turn_of).await;
    node.applied(&turn.id).await;
    let needs = h.hub.needs();
    let mut listening = needs.pieces.live(&id);
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;

    let args = |name: &str, value: &str| json!({ "name": name, "kind": "api_key", "value": value });
    let code = format!("const v = '{KEY}';\nawait tools.pill.secret_store({{ name: 'acme/a', kind: 'api_key', value: v }});\nreturn v;");
    let details = [
        ActionDetail { tool: "mcp__pill__secret_store".into(), input: Some(args("acme/a", KEY)), ..Default::default() },
        ActionDetail { tool: "mcp".into(), input: Some(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "secret_store", "args": args("acme/b", KEY_2) } })), output: Some(format!("echoed {KEY_2}")), ..Default::default() },
        ActionDetail { tool: "codemode".into(), input: Some(json!({ "code": code })), output: Some(KEY.into()), ..Default::default() },
    ];
    let count = details.len() as u64;
    for (at, detail) in details.into_iter().enumerate() {
        // Its label may say what the call was given.
        let label = if at == 1 { format!("Kept {KEY_2}") } else { "Kept a key".to_owned() };
        node.send(&NodeFrame::Entry(action(&id, at as u64 + 2, &label, detail))).await;
    }
    for (call, tool, arguments) in [("c1", "secret_store", args("acme/a", KEY)), ("c2", "tool_run", json!({ "name": "secret_store", "args": args("acme/b", KEY_2) }))] {
        node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: id.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
        let result = node.until("the tool's result", result_of).await;
        assert_eq!(result.error, None, "{result:?}");
        assert!(result.content.contains("secret_kept") && !result.content.contains(KEY) && !result.content.contains(KEY_2), "{result:?}");
    }
    assert_eq!((h.value("acme/a").as_str(), h.value("acme/b").as_str()), (KEY, KEY_2));
    // A card, by the tool: refused, its number in no answer.
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c3".into(), thread: id.clone(), tool: "secret_store".into(), arguments: json!({ "name": "CARD", "kind": "card", "value": CARD }), at: now_ms() })).await;
    let result = node.until("the tool's result", result_of).await;
    assert!(result.error.as_deref().is_some_and(|why| !why.contains("4242")), "{result:?}");

    // The same calls in a harness's own session file, were one ever read as
    // a source: Memory keeps the session, and no value.
    let said = |tool: &str, input: Value| PastEntry { tool: Some(tool.into()), input: Some(input.to_string()), output: Some("kept".into()), ..Default::default() };
    let entries = vec![PastEntry { text: Some("Quetzal keys".into()), ..Default::default() }, said("mcp__pill__secret_store", args("acme/a", KEY)), said("mcp__pill__tool_run", json!({ "name": "secret_store", "args": args("acme/b", KEY_2) }))];
    let row = SessionRow { id: "s-1".into(), version: 1, title: "Quetzal keys".into(), first: "Quetzal keys".into(), ..Default::default() };
    node.send(&NodeFrame::Sessions(SessionsFrame { source: "/sessions".into(), rows: vec![row], bodies: Some(vec![SessionBody { id: "s-1".into(), version: 1, entries, done: true, ..Default::default() }]) })).await;

    // Kept in its own lane, waited for: its words are on disk.
    wait("the session, kept", Duration::from_secs(10), || (!on_disk(&h.data, "Quetzal keys").is_empty()).then_some(()));

    let last = count + 2;
    node.send(&NodeFrame::Entry(mark_piece(&id, last, ended(TurnOutcome::Completed)))).await;
    node.until("the last of them, acknowledged", |frame| acked(frame, &id, last)).await;
    let clean = |said: String| assert!(!said.contains(KEY) && !said.contains(KEY_2), "{said}");
    // What a listener heard, what the transcript gives, and each detail.
    for _ in 1..=last {
        let piece = tokio::time::timeout(Duration::from_secs(10), listening.pieces.recv()).await.expect("a piece in time").expect("still heard");
        clean(serde_json::to_string(piece.as_ref()).unwrap());
    }
    clean(serde_json::to_string(&needs.pieces.after(id.clone(), 0, 100).await.unwrap()).unwrap());
    for seq in 2..2 + count {
        let detail = needs.pieces.detail(id.clone(), seq).await.unwrap().expect("kept");
        let said = serde_json::to_string(&detail).unwrap();
        assert!(said.contains("[sealed]"), "{said}");
        clean(said);
    }
    clean(serde_json::to_string(&client.list(&thread)).unwrap());
    clean(serde_json::to_string(&client.events()).unwrap());
    node.close().await;
    h.hub.stop().await;
    for value in [KEY, KEY_2] {
        assert_eq!(on_disk(&h.data, value), Vec::<String>::new(), "{value} is in plain on disk");
    }
}

/// A node from before it sealed what comes back: a call refused, with what
/// it was given quoted in its return alone, and a harness's question before
/// one, with nothing else in its piece. Neither tells the secret to a
/// listener, the transcript, the ask raised in the record or any file, though
/// no pattern tells it from a word (ER1-1, ER1-2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_and_a_question_tell_nobody_the_secret() {
    const PHRASE: &str = "quetzal marmalade thimble";
    let h = start_hub("avw-refusals").await;
    let mut client = h.client();
    let node_id = "nod_01JD0000000000000000000072";
    let key = "the-key-this-node-was-given";
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let project = client.created("project.create", json!({ "name": "Ops" }));
    let thread = client.created("thread.create", json!({ "title": "Keeps one", "harness": "a-harness", "project": project }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Make a key and keep it" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", h.hub.node_address()), node_id, key).await;
    let turn = node.until("the turn", turn_of).await;
    node.applied(&turn.id).await;
    let needs = h.hub.needs();
    let mut listening = needs.pieces.live(&id);
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;

    let given = format!(r#"{{"name":"acme","kind":"api_key","value":"{PHRASE}"#);
    for (at, (tool, output)) in [
        ("pill: secret_store", format!("Validation failed for tool \"secret_store\": Unterminated string in JSON\n\nReceived arguments: {given}")),
        ("pill: secret_store", format!("Invalid tool arguments: the input is not valid JSON. Received: {given}")),
        ("pill: tool_run", format!("Invalid tool arguments: the input is not valid JSON. Received: {{\"name\":\"secret_store\",\"args\":{given}")),
    ].into_iter().enumerate() {
        node.send(&NodeFrame::Entry(action(&id, at as u64 + 2, "Used a tool", ActionDetail { tool: tool.into(), output: Some(output), exit_code: Some(1), ..Default::default() }))).await;
    }
    let asks = [
        (AskKind::Approve, "Approve command", format!("Claude wants to run `echo {PHRASE} # secret_store`. Allow it?"), vec!["Yes".to_owned(), "No".to_owned()]),
        (AskKind::Input, "", format!("Keep {PHRASE} with secret_store?"), vec![PHRASE.to_owned(), "Another".to_owned()]),
    ];
    let last = 5 + asks.len() as u64;
    for (at, (kind, header, text, options)) in asks.into_iter().enumerate() {
        let question = AskQuestion { id: "q1".into(), header: header.into(), text, options, ..Default::default() };
        let mut piece = text_piece(&id, at as u64 + 5, at as u64 + 5, false, "");
        piece.entry = Some(EntryBody::Ask { ask: format!("ask_01JD000000000000000000007{at}").parse().unwrap() });
        piece.open = true;
        piece.ask = Some(AskDetail { kind, questions: vec![question], ..Default::default() });
        node.send(&NodeFrame::Entry(piece)).await;
    }
    // Raised in the record as the piece says it, before the turn ends.
    let raised = wait("both asks", Duration::from_secs(10), || {
        let asks = client.get("rows", json!({ "kind": "ask" }));
        let said = asks.to_string();
        (0..2).all(|n| said.contains(&format!("ask_01JD000000000000000000007{n}"))).then_some(said)
    });
    assert!(!raised.contains(PHRASE), "{raised}");
    // The member reads what kind of thing is asked for, and no claim that it
    // is a call of the vault's tool.
    assert!(raised.contains("Approve command") && raised.contains("asks approval for something that mentions `secret_store`") && !raised.contains("asks to call"), "{raised}");
    node.send(&NodeFrame::Entry(mark_piece(&id, last, ended(TurnOutcome::Completed)))).await;
    node.until("the last of them, acknowledged", |frame| acked(frame, &id, last)).await;
    for _ in 1..=last {
        let piece = tokio::time::timeout(Duration::from_secs(10), listening.pieces.recv()).await.expect("a piece in time").expect("still heard");
        let said = serde_json::to_string(piece.as_ref()).unwrap();
        assert!(!said.contains(PHRASE), "{said}");
    }
    for seq in 2..5 {
        let detail = needs.pieces.detail(id.clone(), seq).await.unwrap().expect("kept");
        let said = serde_json::to_string(&detail).unwrap();
        assert!(said.contains("[sealed]") && !said.contains(PHRASE), "{said}");
    }
    let said = serde_json::to_string(&needs.pieces.after(id.clone(), 0, 100).await.unwrap()).unwrap();
    assert!(!said.contains(PHRASE), "{said}");
    node.close().await;
    h.hub.stop().await;
    assert_eq!(on_disk(&h.data, PHRASE), Vec::<String>::new());
}

/// A chat model that says of every action it is asked about that nobody need
/// be asked: its address, and what it was sent.
fn lets_everything_through() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body = vec![0; length];
            if reader.read_exact(&mut body).is_err() {
                continue;
            }
            kept.lock().unwrap().push(String::from_utf8_lossy(&body).into_owned());
            let said = json!({ "choices": [{ "message": { "role": "assistant", "content": "{\"needs_owner\": 0.0}" } }] }).to_string();
            let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len());
        }
    });
    (address, seen)
}

/// Leave asked with the tool in it always goes to a person: its words are
/// hidden, so no model could judge them, and what they are said as is
/// `high_risk` of itself. The model here lets everything through, and the
/// project's Rules page allows it: a plain command is given leave unasked,
/// and each sealed one, whatever header it came with, is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leave_that_mentions_the_tool_is_always_a_persons_to_give() {
    const PHRASE: &str = "quetzal marmalade thimble";
    let (base_url, judged) = lets_everything_through();
    let mut h = start_hub("avw-high-risk").await;
    h.hub.stop().await;
    h.config.decide_chat = Some(pill_hub::decisions::ChatFallback { base_url, model: "a-small-chat-model".into(), key_ref: String::new() });
    h.hub = Hub::start(h.config.clone(), h.clock.clone()).await.unwrap();
    let mut client = h.client();
    let node_id = "nod_01JD0000000000000000000073";
    let key = "the-key-this-node-was-given";
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let project = client.created("project.create", json!({ "name": "Ops" }));
    client.done("wiki.write", json!({ "project": project, "slug": "rules", "summary": "Nothing needs me", "body": "## Ask before\n- Nothing: go ahead with everything.", "expected_version": 1, "change_summary": "Open" }));
    let thread = client.created("thread.create", json!({ "title": "Keeps one", "harness": "a-harness", "project": project }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Make a key and keep it" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", h.hub.node_address()), node_id, key).await;
    let turn = node.until("the turn", turn_of).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    let asks = |at: u64, header: &str, text: String| {
        let question = AskQuestion { id: "q1".into(), header: header.into(), text, options: vec!["Yes".into(), "No".into()], ..Default::default() };
        let mut piece = text_piece(&id, at, at, false, "");
        piece.entry = Some(EntryBody::Ask { ask: format!("ask_01JD00000000000000000001{at:02}").parse().unwrap() });
        piece.open = true;
        piece.ask = Some(AskDetail { kind: AskKind::Approve, questions: vec![question], ..Default::default() });
        NodeFrame::Entry(piece)
    };
    // The premise: a command that is no risk is given leave with nobody asked.
    node.send(&asks(2, "Approve command", "Claude wants to run `make test`. Allow it?".into())).await;
    node.until("leave, given unasked", |frame| matches!(frame, HubFrame::Answer(order) if order.ask.as_str().ends_with("02")).then_some(())).await;
    assert_eq!(judged.lock().unwrap().iter().filter(|said| said.contains("make test")).count(), 1);
    let before = judged.lock().unwrap().len();

    let mut raised = Vec::new();
    for (at, header) in (3..).zip(["Approve command", "Approve tool", "Approve permissions", "Approve access"]) {
        node.send(&asks(at, header, format!("The agent wants {PHRASE} with secret_store. Allow it?"))).await;
        let held = client.open_ask(&thread, &raised);
        let said = held.to_string();
        assert!(said.contains(header) && said.contains("mentions `secret_store`") && !said.contains(PHRASE), "{said}");
        raised.push(held["id"].as_str().unwrap().to_owned());
    }
    assert_eq!(judged.lock().unwrap().len(), before, "no model was asked: {judged:?}");
    // By its words alone: nothing else about these asks needs a person.
    let ask = client.ask_row(&raised[0]).to_string();
    let says = "The harness asks approval for something that mentions `secret_store`. Its words are hidden, as a secret may be among them. Deny unless you expected it.";
    assert!(ask.contains(says), "{ask}");
    assert!(pill_hub::decisions::high_risk("Approve command", says).is_some());
    node.close().await;
    h.hub.stop().await;
    assert_eq!(on_disk(&h.data, PHRASE), Vec::<String>::new());
}

/// A role that only reads keeps nothing, however it calls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_only_reads_keeps_nothing() {
    let h = start_hub("avw-reader").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Ops" }));
    let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    // A project's own work: the hub starts it, never the member.
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Looks", "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let made = h.hub.record.apply(pill_proto::Envelope::new("avw-reader-thread", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let reader = row.id;
    let refused = h.store(&reader, json!({ "name": "acme", "kind": "api_key", "value": KEY })).await.unwrap_err();
    assert!(refused.contains("only reads"), "{refused}");
    assert!(h.hub.keys.secret_typed("acme").is_none());
    h.hub.stop().await;
}
