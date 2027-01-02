//! VC-1: typed vault secrets end to end on the hub. The owner keeps a card,
//! a TOTP key or a password (`secret.save`, `pill-hub vault-import`); the
//! hub checks it for its kind (a card's number by Luhn), seals it in
//! `keys.db` and tells only its safe metadata (`secrets.list`: brand, last
//! four, expiry). A thread uses a card only on a blanket grant
//! (`secret.set_policy`, the owner's alone) or an approved `spend` naming
//! it (`secret.card_fill`); a TOTP key gives its code, never its seed
//! (`secret.totp_code`); and a one-use E2EE form link
//! (`secret.intake_link`) takes a secret once, its token kept as a digest
//! alone, spent on submit, and tried at most ten times a minute when bad.
//!
//! Run with `cargo test -p pill-hub --test vault vault_cards::`.

use crate::common;

use std::sync::Arc;

use crate::vault_password::{begun, FillOn, MAYBE_READ, NO_FIELD};
use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::vault::{SecretIntake, SecretKind, VAULT_CARD_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE, VAULT_LOGIN_FILL_FEATURE};
use pill_proto::{Actor, Applied, Command, Envelope, MemberId, Rejected, ThreadId};
use serde_json::{json, Value};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const T0: i64 = 1_900_000_000_000;
const PAN: &str = "4242424242424242";
const CARD: &str = r#"{"cardholder":"A Member","number":"4242 4242 4242 4242","exp_month":12,"exp_year":2030,"cvv":"987"}"#;
/// "12345678901234567890" in base32 (RFC 6238's SHA-1 seed).
const SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

struct Hubbed {
    hub: Hub,
    owner: MemberId,
    clock: Arc<ManualClock>,
    data: std::path::PathBuf,
    _scratch: Scratch,
}

async fn start_hub(name: &str) -> Hubbed {
    start_hub_on(name, |_| {}).await
}

/// A hub started on a new record `seed` was given to change first.
async fn start_hub_on(name: &str, seed: impl FnOnce(&std::path::Path)) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    seed(&config.record_path());
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    Hubbed { hub, owner, clock, data, _scratch: scratch }
}

/// A hub with a second member, Bea, who is not its owner.
async fn start_hub_with_bea(name: &str) -> (Hubbed, MemberId) {
    use pill_proto::{IdGen, Member, MemberRole, Revision};
    let bea: MemberId = IdGen::new().id(2);
    let row = Member { id: bea.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
    let h = start_hub_on(name, |record| {
        let db = rusqlite::Connection::open(record).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![row.id.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    })
    .await;
    (h, bea)
}

impl Hubbed {
    /// The hub stopped, `between` done to its folder, and started on it again.
    async fn again(self, between: impl FnOnce(&std::path::Path)) -> Hubbed {
        let Hubbed { hub, owner, clock, data, _scratch } = self;
        hub.stop().await;
        between(&data);
        let mut config = Config::at(&data);
        config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        Hubbed { hub, owner, clock, data, _scratch }
    }

    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), self.member(), command)).await
    }

    async fn send(&self, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(self.member(), None, name, args, vec![]).await
    }

    fn client(&self) -> Client {
        Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": self.owner.to_string(), "key": self.hub.keys.local_key() }))
    }

    fn thread(&self, thread: &str) -> Client {
        connect_thread(&self.hub, &ThreadId::parse(thread).unwrap(), T0)
    }

    /// The owner's machine `NODE`, paired and never connected: a fill let
    /// through gets as far as finding it away.
    fn paired_away(&self) -> &'static str {
        self.client().done("node.pair", json!({ "id": NODE, "name": "A MacBook", "public_key": pill_hub::keys::digest(&format!("key-of-{NODE}")) }));
        NODE
    }

    async fn save_card(&self, name: &str) -> Value {
        let applied = self.feed(&format!("save-{name}"), "secret.save", json!({ "name": name, "kind": "card", "label": "Travel card", "value": CARD })).await.expect("kept");
        serde_json::to_value(&applied.output).unwrap()
    }

    fn intake(&self) -> pill_hub::secret_intake::Intake {
        pill_hub::secret_intake::Intake::new(self.hub.way.clone())
    }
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

fn listed(list: &Value, name: &str) -> Value {
    list["secrets"].as_array().unwrap().iter().find(|s| s["name"] == name).cloned().unwrap_or(Value::Null)
}

/// The token a link's URL carries after `#...&t=`.
fn token_of(url: &str) -> String {
    url.split("&t=").nth(1).expect("a token in the link").to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_is_kept_sealed_and_told_by_its_metadata_alone() {
    let h = start_hub("vault-card-save").await;
    let kept = h.save_card("TRAVEL_CARD").await;
    assert_eq!(kept["kind"], "secret_kept", "{kept}");
    assert_eq!(kept["secret_kind"], "card");
    assert_eq!(kept["meta"], json!({ "brand": "visa", "last4": "4242", "exp_month": 12, "exp_year": 2030, "cardholder": "A Member" }));
    assert!(!kept.to_string().contains(PAN) && !kept.to_string().contains("987"), "{kept}");

    // Listed with its kind, label and metadata, never a value; a plain
    // secret beside it is listed as it always was.
    h.hub.keys.put_secret("PLAIN", "plain-value-0123456789", T0).unwrap();
    let list = h.client().get("read", json!({ "name": "secrets.list" }));
    let card = listed(&list, "TRAVEL_CARD");
    assert_eq!((card["kind"].as_str(), card["label"].as_str(), card["meta"]["last4"].as_str()), (Some("card"), Some("Travel card"), Some("4242")), "{list}");
    assert_eq!(listed(&list, "PLAIN").as_object().unwrap().keys().cloned().collect::<Vec<_>>(), ["name", "version"], "{list}");
    assert!(!list.to_string().contains(PAN), "{list}");

    // Kept again only when the owner says `replace`; a bad number never.
    let again = h.feed("save-again", "secret.save", json!({ "name": "TRAVEL_CARD", "kind": "card", "value": CARD })).await;
    assert!(matches!(again, Err(Rejected::SecretExists { .. })), "{again:?}");
    let bad = h.feed("save-bad", "secret.save", json!({ "name": "BAD_CARD", "kind": "card", "value": CARD.replace("4242 4242 4242 4242", "4242 4242 4242 4241") })).await;
    let bad = format!("{bad:?}");
    assert!(bad.contains("Luhn") && !bad.contains("424242424242424"), "{bad}");
    let replaced = h.feed("save-replace", "secret.save", json!({ "name": "TRAVEL_CARD", "kind": "card", "value": CARD, "replace": true })).await.expect("replaced");
    assert!(matches!(replaced.output, pill_proto::Output::SecretKept { version: 2, .. }), "{:?}", replaced.output);

    h.hub.stop().await;
    for value in [PAN, "4242 4242 4242 4242", "\"987\""] {
        assert_eq!(on_disk(&h.data, value), Vec::<String>::new(), "{value} is in plain on disk");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_vault_is_the_owners_alone() {
    let h = start_hub("vault-owner-only").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    let mut agent = h.thread(&thread);
    for (name, args) in [
        ("secret.save", json!({ "name": "MINE", "kind": "api_key", "value": "sk-0123456789" })),
        ("secret.delete", json!({ "name": "TRAVEL_CARD" })),
        ("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket" } } })),
    ] {
        assert!(agent.cmd(name, args).is_err(), "a thread sent {name}");
    }
    let thread_actor = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
    let refused = h.hub.way.apply(Envelope::new("t-save", thread_actor, Command::SecretDelete(pill_proto::vault::SecretDelete { name: "TRAVEL_CARD".into(), settings_token: None }))).await;
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{refused:?}");
    assert!(h.hub.keys.secret_typed("TRAVEL_CARD").is_some(), "still kept");

    // The owner grants and lets go; the policy goes with the secret.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "channels_may_approve": true, "projects": { project.as_str(): { "mode": "blanket", "max_amount_minor": 50000, "currency": "EUR" } } }))
        .await
        .expect("granted");
    let ws = h.client().get("row", json!({ "kind": "workspace", "id": "workspace" }));
    assert_eq!(ws["row"]["vault_policies"][0]["secret"], "TRAVEL_CARD", "{ws}");
    let deleted = h.send("secret.delete", json!({ "name": "TRAVEL_CARD" })).await.expect("deleted");
    assert!(matches!(deleted.output, pill_proto::Output::SecretDeleted { gone: true, .. }));
    let ws = h.client().get("row", json!({ "kind": "workspace", "id": "workspace" }));
    assert!(ws["row"].get("vault_policies").is_none(), "{ws}");
    assert!(h.hub.keys.secret_typed("TRAVEL_CARD").is_none());
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_totp_key_gives_its_code_never_its_seed() {
    let h = start_hub("vault-totp").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Ops" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Sign in" }));
    let uri = format!("otpauth://totp/Example:ops%40example.com?secret={SEED}&issuer=Example");
    h.send("secret.save", json!({ "name": "OPS_TOTP", "kind": "totp", "value": uri })).await.expect("kept");
    let mut agent = h.thread(&thread);
    let code = agent.cmd("secret.totp_code", json!({ "name": "OPS_TOTP" })).expect("a code");
    // RFC 6238 with the SHA-1 seed at 1_900_000_000 s.
    assert_eq!((code["output"]["code"].as_str(), code["output"]["valid_for_secs"].as_u64()), (Some("700670"), Some(20)), "{code}");
    assert!(!code.to_string().contains(SEED), "{code}");
    // Asked of a card, refused.
    h.save_card("TRAVEL_CARD").await;
    assert!(agent.cmd("secret.totp_code", json!({ "name": "TRAVEL_CARD" })).is_err());
    h.hub.stop().await;
    assert_eq!(on_disk(&h.data, SEED), Vec::<String>::new(), "the seed is in plain on disk");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_is_filled_only_on_a_grant_or_an_approved_spend_naming_it() {
    let h = start_hub("vault-card-fill").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    let mut agent = h.thread(&thread);
    let node = h.paired_away();
    let fill = json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1" });

    // No grant, no ask: refused, and told how to ask.
    let refused = agent.cmd("secret.card_fill", fill.clone()).expect_err("refused");
    assert!(refused.to_string().contains("spend"), "{refused}");

    // An approved spend naming the card, raised by the thread: the hub
    // goes on to the machine (away here, so it says so), never a value.
    let raised = agent
        .cmd(
            "ask.raise",
            json!({
                "title": "Pay for the flight",
                "context": "The flight is held for 20 minutes.",
                "parts": [{ "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 25000, "currency": "EUR", "how_often": "once", "card": "TRAVEL_CARD" }]
            }),
        )
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    let unanswered = agent.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1", "ask": ask })).expect_err("not approved yet");
    assert!(unanswered.to_string().contains("spend"), "{unanswered}");
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "the app" })).await.expect("approved");
    let approved = agent.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1", "ask": ask })).expect_err("the machine is away");
    assert!(approved.to_string().contains("that machine is away") && !approved.to_string().contains(PAN), "{approved}");

    // A blanket grant to the project: the same, with no ask.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket" } } })).await.expect("granted");
    let granted = agent.cmd("secret.card_fill", fill.clone()).expect_err("the machine is away");
    assert!(granted.to_string().contains("that machine is away"), "{granted}");

    // A thread of another project has neither.
    let other = member.created("project.create", json!({ "name": "Other" }));
    let elsewhere = member.created("thread.create", json!({ "project": other, "title": "Elsewhere" }));
    let refused = h.thread(&elsewhere).cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_cvv", "node": node, "target": "T1", "ask": ask })).expect_err("refused");
    assert!(refused.to_string().contains("spend"), "{refused}");
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_intake_link_takes_one_secret_once() {
    let h = start_hub("vault-intake").await;
    let link = h.send("secret.intake_link", json!({ "name": "TRAVEL_CARD", "secret_kind": "card", "label": "Travel card", "what": "The card for travel bookings" })).await.expect("a link");
    let pill_proto::Output::SecretIntakeLink { url, name, expires_at } = link.output else { panic!("{:?}", link.output) };
    assert_eq!(name, "TRAVEL_CARD");
    assert_eq!(expires_at, T0 + 15 * 60 * 1000, "15 minutes by default");
    let token = token_of(&url);
    assert!(token.starts_with("sit_") && token.len() == 4 + 64, "{url}");
    // Its token is kept as a digest alone.
    assert_eq!(on_disk(&h.data, &token), Vec::<String>::new());

    let intake = h.intake();
    let spec = intake.answer(SecretIntake::GetSpec { token: token.clone(), hub_key: None }, None).await;
    assert!(spec.ok, "{spec:?}");
    let spec = spec.spec.unwrap();
    assert_eq!((spec.name.as_str(), spec.secret_kind, spec.label.as_deref()), ("TRAVEL_CARD", SecretKind::Card, Some("Travel card")));

    // A typo leaves the link good; a link of another hub is refused.
    let typo = intake.answer(SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload: json!({ "number": "4242424242424241", "exp_month": 12, "exp_year": 2030, "cvv": "987" }), deny: false, use_recovery_key: false }, None).await;
    assert!(!typo.ok && typo.error.as_deref().is_some_and(|e| e.contains("Luhn")), "{typo:?}");
    let elsewhere = intake.answer(SecretIntake::GetSpec { token: token.clone(), hub_key: Some("hpk_another".into()) }, None).await;
    assert!(!elsewhere.ok, "{elsewhere:?}");

    let payload: Value = serde_json::from_str(CARD).unwrap();
    let kept = intake.answer(SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload: payload.clone(), deny: false, use_recovery_key: false }, None).await;
    assert!(kept.ok, "{kept:?}");
    let kept = kept.kept.unwrap();
    assert_eq!((kept.name.as_str(), kept.kind, kept.meta.as_ref().map(|m| m["last4"].clone())), ("TRAVEL_CARD", SecretKind::Card, Some(json!("4242"))));
    assert_eq!(h.hub.keys.secret_owner("TRAVEL_CARD").map(|o| o.said()).as_deref(), Some("workspace"));

    // Spent: the same token is good for nothing more.
    let again = intake.answer(SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload, deny: false, use_recovery_key: false }, None).await;
    assert_eq!(again.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED));
    let spec_again = intake.answer(SecretIntake::GetSpec { token, hub_key: None }, None).await;
    assert!(!spec_again.ok);
    h.hub.stop().await;
    assert_eq!(on_disk(&h.data, PAN), Vec::<String>::new(), "the number is in plain on disk");
}

/// The form says whom the secret goes to: the assistant, by the name and
/// picture the workspace gives it, read as the link is opened.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_form_names_the_assistant_and_shows_its_picture() {
    use pill_hub::pictures::{base64_decode, base64_encode, Pictures};
    use pill_proto::vault::SECRET_INTAKE_PICTURE_MOST;
    let h = start_hub("vault-intake-assistant").await;
    let mut member = h.client();
    let link = h.send("secret.intake_link", json!({ "name": "AN_API_KEY", "secret_kind": "api_key" })).await.expect("a link");
    let pill_proto::Output::SecretIntakeLink { url, .. } = link.output else { unreachable!() };
    let token = token_of(&url);
    let intake = h.intake();
    let shown = || async {
        let got = intake.answer(SecretIntake::GetSpec { token: token.clone(), hub_key: None }, None).await;
        let spec = got.spec.unwrap_or_else(|| panic!("no spec: {:?}", got.error));
        (spec.assistant_name, spec.assistant_picture)
    };

    // Named by the member or not, it has a name; no picture until one is set.
    assert_eq!(shown().await, (Some(pill_proto::settings::DEFAULT_ASSISTANT_NAME.to_owned()), None));
    member.done("workspace.name_assistant", json!({ "name": "Atlas" }));
    assert_eq!(shown().await, (Some("Atlas".to_owned()), None));

    // A picture as large as is sent, whole; one byte more is left out.
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize(SECRET_INTAKE_PICTURE_MOST, 7);
    let set = |member: &mut Client, bytes: &[u8]| {
        member.done("picture.upload", json!({ "data": base64_encode(bytes) }));
        member.done("workspace.set_assistant_picture", json!({ "picture": Pictures::at_of(bytes) }));
    };
    set(&mut member, &png);
    let (name, picture) = shown().await;
    assert_eq!(name.as_deref(), Some("Atlas"));
    let picture = picture.expect("a picture");
    assert!(base64_decode(picture.strip_prefix("data:image/png;base64,").expect("a PNG")).unwrap() == png, "the picture's own bytes");
    png.push(7);
    set(&mut member, &png);
    assert_eq!(shown().await, (Some("Atlas".to_owned()), None), "too large for the line");

    // A small one again, of another type; then gone from the disk.
    let gif = b"GIF89a a picture";
    set(&mut member, gif);
    assert_eq!(shown().await.1, Some(format!("data:image/gif;base64,{}", base64_encode(gif))));
    std::fs::remove_file(h.data.join("pictures").join(&Pictures::at_of(gif)["sha256:".len()..])).unwrap();
    assert_eq!(shown().await, (Some("Atlas".to_owned()), None), "not kept any more");
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_intake_link_answers_its_asks_secret_part() {
    let h = start_hub("vault-intake-ask").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    let mut agent = h.thread(&thread);
    let raised = agent
        .cmd(
            "ask.raise",
            json!({
                "title": "A card for bookings",
                "context": "Bookings need a card and none is kept.",
                "parts": [{ "id": "card", "kind": "secret", "name": "BOOKING_CARD", "what": "The card bookings are paid with", "secret_kind": "card", "label": "Booking card" }]
            }),
        )
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    // The thread makes the link for its own ask, as it would to send it
    // to the owner on a channel.
    let link = agent.cmd("secret.intake_link", json!({ "ask": ask, "part": "card" })).expect("a link");
    let token = token_of(link["output"]["url"].as_str().unwrap());
    let kept = h.intake().answer(SecretIntake::Submit { token, hub_key: None, label: None, payload: serde_json::from_str(CARD).unwrap(), deny: false, use_recovery_key: false }, None).await;
    assert!(kept.ok, "{kept:?}");
    let row = member.get("row", json!({ "kind": "ask", "id": ask }));
    assert_eq!(row["row"]["parts"][0]["answer"]["value"]["kept"], "BOOKING_CARD", "{row}");
    assert!(!row.to_string().contains(PAN), "{row}");
    let typed = h.hub.keys.secret_typed("BOOKING_CARD").expect("kept");
    assert_eq!((typed.kind, typed.label.as_deref()), (SecretKind::Card, Some("Booking card")));
    assert_eq!(h.hub.keys.secret_owner("BOOKING_CARD").map(|o| o.said()), Some(format!("project:{project}")));
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_part_takes_a_saved_secret_only_of_its_own_kind() {
    let h = start_hub("vault-saved-kind").await;
    h.send("secret.save", json!({ "name": "A_PASSWORD", "kind": "password", "value": r#"{"username":"me","password":"hunter2-0123456789"}"# })).await.expect("kept");
    h.save_card("TRAVEL_CARD").await;
    let raised = h
        .send("ask.raise", json!({ "title": "A card", "parts": [{ "id": "card", "kind": "secret", "name": "BOOKING_CARD", "what": "The card bookings are paid with", "secret_kind": "card" }] }))
        .await
        .expect("raised");
    let pill_proto::Output::Raised { ask } = raised.output else { unreachable!() };
    let saved = |name: &str| json!({ "ask": ask.id, "part": "card", "value": { "kind": "given", "saved": name }, "through": "the app" });
    let wrong = h.feed("pick-wrong", "ask.answer", saved("A_PASSWORD")).await;
    assert!(format!("{wrong:?}").contains("card"), "{wrong:?}");
    // Its kind, or its value, not read just then is not another kind, nor a
    // secret that never opens: the same answer is taken once it reads.
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    for (n, (table, column)) in [("secret_meta", "kind"), ("secret", "version")].into_iter().enumerate() {
        let was: rusqlite::types::Value = db.query_row(&format!("SELECT {column} FROM {table} WHERE name = 'TRAVEL_CARD'"), [], |row| row.get(0)).unwrap();
        let put = |value: &rusqlite::types::Value| assert_eq!(db.execute(&format!("UPDATE {table} SET {column} = ?1 WHERE name = 'TRAVEL_CARD'"), [value]).unwrap(), 1);
        put(&rusqlite::types::Value::Blob(vec![0xff]));
        let unread = h.feed(&format!("pick-unread-{n}"), "ask.answer", saved("TRAVEL_CARD")).await;
        assert!(matches!(&unread, Err(Rejected::Failed { error }) if error.contains("keys.db")), "{column}: {unread:?}");
        put(&was);
    }
    h.feed("pick-card", "ask.answer", saved("TRAVEL_CARD")).await.expect("a card picks a card");
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_tokens_are_tried_ten_times_a_minute_per_peer_and_never_keep_a_good_one_out() {
    let h = start_hub("vault-intake-tries").await;
    let link = h.send("secret.intake_link", json!({ "name": "AN_API_KEY", "secret_kind": "api_key" })).await.expect("a link");
    let pill_proto::Output::SecretIntakeLink { url, .. } = link.output else { unreachable!() };
    let good = token_of(&url);
    let intake = h.intake();
    let noisy = || Some("203.0.113.9".to_owned());
    for n in 0..10 {
        let made_up = format!("sit_{n:064x}");
        let refused = intake.answer(SecretIntake::GetSpec { token: made_up, hub_key: None }, noisy()).await;
        assert_eq!(refused.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED), "{n}");
    }
    // Told to wait for the minute, that peer's next made-up one...
    let made_up = |n: usize| SecretIntake::GetSpec { token: format!("sit_{n:064x}"), hub_key: None };
    let shut = intake.answer(made_up(10), noisy()).await;
    assert_eq!(shut.error.as_deref(), Some(pill_hub::secret_intake::TOO_MANY));
    // ...while a good link opens, from there (one address may be many screens,
    // behind a proxy) as from anywhere else.
    for from in [noisy(), Some("198.51.100.7".to_owned()), None] {
        let own = intake.answer(SecretIntake::GetSpec { token: good.clone(), hub_key: None }, from).await;
        assert!(own.ok, "{own:?}");
    }
    h.hub.stop().await;
}

/// SEC-3A M-1: every form through the relay was one peer, so ten made-up
/// tokens a minute kept every real form and vault unlock out; and a hundred
/// from anywhere did the same to every address.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_of_made_up_tokens_never_locks_a_real_form_out() {
    let h = start_hub("vault-intake-flood").await;
    let link = h.send("secret.intake_link", json!({ "name": "AN_API_KEY", "secret_kind": "api_key" })).await.expect("a link");
    let pill_proto::Output::SecretIntakeLink { url, .. } = link.output else { unreachable!() };
    let good = token_of(&url);
    let intake = h.intake();
    let spec = |token: String| SecretIntake::GetSpec { token, hub_key: None };
    let mut told_to_wait = 0;
    for n in 0..250 {
        let refused = intake.answer(spec(format!("sit_{n:064x}")), None).await;
        told_to_wait += usize::from(refused.error.as_deref() == Some(pill_hub::secret_intake::TOO_MANY));
        assert!(!refused.ok);
        if n == 50 {
            let own = intake.answer(spec(good.clone()), None).await;
            assert!(own.ok, "past ten through the relay: {own:?}");
        }
    }
    assert_eq!(told_to_wait, 150, "past a hundred in all, the made-up ones alone wait");
    let own = intake.answer(spec(good.clone()), None).await;
    assert!(own.ok, "past everyone's hundred: {own:?}");
    let kept = intake.answer(SecretIntake::Submit { token: good, hub_key: None, label: None, payload: json!("sk-flooded-0123456789"), deny: false, use_recovery_key: false }, None).await;
    assert!(kept.ok, "{kept:?}");
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_secret_parts_are_checked_when_raised() {
    let h = start_hub("vault-typed-parts").await;
    for (part, why) in [
        (json!({ "kind": "secret", "name": "X", "what": "x", "secret_kind": "custom" }), "fields"),
        (json!({ "kind": "secret", "name": "X", "what": "x", "fields": [{ "key": "pin", "label": "PIN" }] }), "custom"),
        (json!({ "kind": "secret", "name": "X", "what": "x", "label": "two\nlines" }), "label"),
        (json!({ "kind": "spend", "vendor": "v", "item": "i", "amount": 1, "currency": "EUR", "how_often": "once", "card": "has space" }), "card"),
    ] {
        let refused = h.send("ask.raise", json!({ "title": "A test", "parts": [part] })).await.expect_err(why);
        assert!(format!("{refused:?}").contains(why), "{refused:?}");
    }
    let custom = json!({ "kind": "secret", "name": "BANK", "what": "The bank's sign-in", "secret_kind": "custom", "fields": [{ "key": "user", "label": "User", "input": "text" }, { "key": "pin", "label": "PIN" }] });
    h.send("ask.raise", json!({ "title": "A test", "parts": [custom] })).await.expect("raised");
    h.hub.stop().await;
}

#[test]
fn the_local_import_never_names_its_value_but_on_the_socket() {
    let caller = json!({ "kind": "member", "member": "mem_01JD0000000000000000000003" });
    let request = pill_hub::vault::import_request(&caller, "TRAVEL_CARD", "card", Some("Travel card"), Some("workspace"), false, CARD.as_bytes()).unwrap();
    let parsed: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(parsed["name"], "secret.save");
    assert_eq!(parsed["args"]["owner"], "workspace");
    let refused = pill_hub::vault::import_request(&caller, "TRAVEL_CARD", "card", None, None, false, "".as_bytes()).unwrap_err();
    assert!(refused.contains("standard input"), "{refused}");
}

// ------------------------------------------------- Step 4 (Review 1 fixes)

/// The owner's assistant thread, made by an assistant line.
fn assistant_thread(h: &Hubbed) -> String {
    let mut member = h.client();
    member.harness("a-harness");
    member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let workspace = member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }));
    workspace["row"]["assistant_thread"].as_str().unwrap_or_else(|| panic!("no assistant thread: {workspace}")).to_owned()
}

fn spend(card: &str, amount: i64) -> Value {
    json!({ "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": amount, "currency": "EUR", "how_often": "once", "card": card })
}

/// P1-2: the owner's assistant approves a spend paid with a vaulted card
/// only while the card's policy lets his channels approve it, and a fill
/// on its yes holds only while it still does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_assistant_approves_a_card_spend_only_when_its_channels_may() {
    let h = start_hub("vault-assistant-spend").await;
    let assistant = assistant_thread(&h);
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    let mut worker = h.thread(&thread);
    let raise = |worker: &mut Client| {
        let raised = worker.cmd("ask.raise", json!({ "title": "Pay for the flight", "context": "Held for 20 minutes.", "parts": [spend("TRAVEL_CARD", 25000)] })).expect("raised");
        raised["output"]["ask"]["id"].as_str().unwrap().to_owned()
    };
    let yes = |ask: &str| json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" } });
    let node = h.paired_away();
    let fill = |ask: &str| json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1", "ask": ask, "amount_minor": 25000, "currency": "EUR" });

    // By default (no policy) his assistant may not say yes to it.
    let ask = raise(&mut worker);
    let mut mine = h.thread(&assistant);
    let refused = mine.cmd("ask.answer", yes(&ask)).expect_err("the assistant may not approve it");
    assert!(refused.to_string().contains("policy"), "{refused}");
    // With the card letting his channels approve, it may: and the fill goes
    // on to the machine (away here).
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "channels_may_approve": true })).await.expect("set");
    let ask = raise(&mut worker);
    mine.done("ask.answer", yes(&ask));
    let through = worker.cmd("secret.card_fill", fill(&ask)).expect_err("the machine is away");
    assert!(through.to_string().contains("that machine is away"), "{through}");
    // Taken back, the yes it gave no longer fills.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD" })).await.expect("cleared");
    let stale = worker.cmd("secret.card_fill", fill(&ask)).expect_err("refused");
    assert!(stale.to_string().contains("spend"), "{stale}");
    // The owner's own yes in the app always does.
    let ask = raise(&mut worker);
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "the app" })).await.expect("approved");
    let own = worker.cmd("secret.card_fill", fill(&ask)).expect_err("the machine is away");
    assert!(own.to_string().contains("that machine is away"), "{own}");
    h.hub.stop().await;
}

/// P1-3: a member who is not the owner (a reviewer link's screen) never
/// fills a card or reads a TOTP code.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_who_is_not_the_owner_never_fills_a_card_or_reads_a_code() {
    let (h, bea) = start_hub_with_bea("vault-not-owner").await;
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.save", json!({ "name": "OPS_TOTP", "kind": "totp", "value": SEED })).await.expect("kept");
    let bea = Actor::Member { member: bea };
    let fill = Command::SecretCardFill(serde_json::from_value(json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": NODE })).unwrap());
    let code = Command::SecretTotpCode(pill_proto::vault::SecretTotpCode { name: "OPS_TOTP".into(), ask: None });
    let link = Command::SecretIntakeLink(serde_json::from_value(json!({ "name": "BEAS_KEY" })).unwrap());
    for (n, command) in [fill, code, link].into_iter().enumerate() {
        let refused = h.hub.way.apply(Envelope::new(format!("bea-{n}"), bea.clone(), command)).await;
        assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{refused:?}");
    }
    h.hub.stop().await;
}

/// P2-1: a capped blanket grant fills only for an amount and currency
/// given within its cap; P2-2: an approved spend fills within its amount,
/// at most ten times, and never once withdrawn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fill_keeps_to_its_grants_cap_and_its_spends_amount_and_uses() {
    let h = start_hub("vault-fill-caps").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    let mut worker = h.thread(&thread);
    let node = h.paired_away();
    let fill = |extra: Value| {
        let mut args = json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1" });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        args
    };
    let passes = |answer: Result<Value, Value>| answer.expect_err("the machine is away").to_string().contains("that machine is away");

    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket", "max_amount_minor": 50000, "currency": "EUR" } } }))
        .await
        .expect("granted");
    for (extra, why) in [
        (json!({}), "no amount"),
        (json!({ "amount_minor": 60000, "currency": "EUR" }), "over the cap"),
        (json!({ "amount_minor": 40000, "currency": "USD" }), "another currency"),
        (json!({ "amount_minor": 0, "currency": "EUR" }), "nothing"),
    ] {
        let refused = worker.cmd("secret.card_fill", fill(extra)).expect_err(why).to_string();
        assert!(refused.contains("capped"), "{why}: {refused}");
    }
    assert!(passes(worker.cmd("secret.card_fill", fill(json!({ "amount_minor": 40000, "currency": "eur" })))), "within the cap");

    // Without a grant, an approved spend: within its amount, ten fills.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD" })).await.expect("cleared");
    let raised = worker.cmd("ask.raise", json!({ "title": "Pay", "context": "The flight to the conference is held for twenty minutes.", "parts": [spend("TRAVEL_CARD", 25000)] })).expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "the app" })).await.expect("approved");
    let over = worker.cmd("secret.card_fill", fill(json!({ "ask": ask, "amount_minor": 30000, "currency": "EUR" }))).expect_err("over").to_string();
    assert!(over.contains("approved"), "{over}");
    fills_all(&h).await;
    for _ in 0..10 {
        made(&mut worker, &ask, json!({}));
    }
    let spent = worker.cmd("secret.card_fill", fill(json!({ "ask": ask }))).expect_err("used up").to_string();
    assert!(spent.contains("filled already"), "{spent}");

    // A yes to a spend whose ask was withdrawn fills nothing.
    let raised = worker
        .cmd("ask.raise", json!({ "title": "Pay", "context": "The hotel for the conference is held until tonight.", "parts": [spend("TRAVEL_CARD", 9000), { "id": "why", "kind": "text", "question": "Which room?" }] }))
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "the app" })).await.expect("approved");
    worker.cmd("ask.withdraw", json!({ "ask": ask })).expect("withdrawn");
    let withdrawn = worker.cmd("secret.card_fill", fill(json!({ "ask": ask }))).expect_err("withdrawn").to_string();
    assert!(withdrawn.contains("spend"), "{withdrawn}");
    h.hub.stop().await;
}

/// M6: a policy grants only a kept card; a spend names only a kept card its
/// asker reaches. M7: a card kept from projects' lists is, to a project's
/// thread, as one not kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn names_are_checked_against_the_vault_and_a_hidden_card_is_as_none() {
    let h = start_hub("vault-names").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.save", json!({ "name": "AN_API_KEY", "kind": "api_key", "value": "sk-0123456789" })).await.expect("kept");
    for name in ["NO_SUCH_CARD", "AN_API_KEY"] {
        let refused = h.send("secret.set_policy", json!({ "secret": name, "channels_may_approve": true })).await;
        assert!(refused.is_err(), "{name}: {refused:?}");
    }
    let mut worker = h.thread(&thread);
    let refused = worker.cmd("ask.raise", json!({ "title": "Pay", "context": "A test spend that names a card the vault never kept.", "parts": [spend("NO_SUCH_CARD", 100)] })).expect_err("no such card");
    assert!(refused.to_string().contains("no card is kept"), "{refused}");

    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false })).await.expect("hidden");
    let hidden = worker.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_cvv" })).expect_err("hidden").to_string();
    let missing = worker.cmd("secret.card_fill", json!({ "card": "NO_SUCH_CARD", "field": "card_cvv" })).expect_err("missing").to_string();
    assert_eq!(hidden.replace("TRAVEL_CARD", "X"), missing.replace("NO_SUCH_CARD", "X"), "the same words either way");
    h.hub.stop().await;
}

/// M5: an `api_key` part takes a key saved before kinds were (`generic`).
/// M1: a link whose secret would be refused is not spent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_kinds_are_one_and_a_refused_form_keeps_its_link() {
    let h = start_hub("vault-plain-saved").await;
    h.hub.keys.put_secret("OLD_KEY", "old-plain-0123456789", T0).unwrap();
    let raised = h
        .send("ask.raise", json!({ "title": "A key", "parts": [{ "id": "key", "kind": "secret", "name": "NEW_KEY", "what": "The API key", "secret_kind": "api_key" }] }))
        .await
        .expect("raised");
    let pill_proto::Output::Raised { ask } = raised.output else { unreachable!() };
    h.feed("pick-old", "ask.answer", json!({ "ask": ask.id, "part": "key", "value": { "kind": "given", "saved": "OLD_KEY" }, "through": "the app" })).await.expect("a plain key picks a plain key");

    // A form for a new secret under a name kept since: refused, and the
    // link stays good.
    let link = h.send("secret.intake_link", json!({ "name": "LATE_KEY", "secret_kind": "api_key" })).await.expect("a link");
    let pill_proto::Output::SecretIntakeLink { url, .. } = link.output else { unreachable!() };
    let token = token_of(&url);
    h.hub.keys.put_secret("LATE_KEY", "kept-meanwhile-0123456789", T0).unwrap();
    let refused = h.intake().answer(SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload: json!("sk-new-0123456789"), deny: false, use_recovery_key: false }, None).await;
    assert!(!refused.ok && refused.error.as_deref().is_some_and(|e| e.contains("kept under")), "{refused:?}");
    let still = h.intake().answer(SecretIntake::GetSpec { token, hub_key: None }, None).await;
    assert!(still.ok, "the link was not spent: {still:?}");
    h.hub.stop().await;
}

// ------------------------------------------------ Step 4b (Review 2 fixes)

/// Review 2 P2-1: a capped grant never shadows an approved spend for a
/// larger purchase. P2-2: a card kept from projects' lists still fills on a
/// grant or an approved spend. A fill names its tab and a field this hub
/// knows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capped_or_hidden_card_still_fills_on_its_owners_yes_and_names_its_tab() {
    let h = start_hub("vault-capped-hidden").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    let mut worker = h.thread(&thread);
    let node = h.paired_away();
    let machine = |answer: Result<Value, Value>| answer.expect_err("the machine is away").to_string().contains("that machine is away");

    // A capped grant, hidden from projects' lists.
    h.send(
        "secret.set_policy",
        json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false, "projects": { project.as_str(): { "mode": "blanket", "max_amount_minor": 10000, "currency": "EUR" } } }),
    )
    .await
    .expect("granted");
    // Within the cap, hidden or not, it fills.
    assert!(machine(worker.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1", "amount_minor": 9000, "currency": "EUR" }))));
    // Over the cap with the owner's yes to the larger spend, it fills too.
    let raised = worker
        .cmd("ask.raise", json!({ "title": "Pay", "context": "The flight to the conference is held for twenty minutes.", "parts": [spend("TRAVEL_CARD", 25000)] }))
        .expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    h.send("ask.answer", json!({ "ask": ask, "part": "pay", "value": { "kind": "yes" }, "through": "the app" })).await.expect("approved");
    let over = json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1", "ask": ask, "amount_minor": 25000, "currency": "EUR" });
    assert!(machine(worker.cmd("secret.card_fill", over.clone())), "the spend's yes counts beside a capped grant");
    // Without a target, refused by the hub before any machine is asked.
    let mut untargeted = over.clone();
    untargeted.as_object_mut().unwrap().remove("target");
    let refused = worker.cmd("secret.card_fill", untargeted).expect_err("no target").to_string();
    assert!(refused.contains("target"), "{refused}");
    // A field this hub does not know is refused before anything is read.
    let mut unknown = over;
    unknown["field"] = json!("card_pin");
    let refused = worker.cmd("secret.card_fill", unknown).expect_err("unknown field").to_string();
    assert!(refused.contains("`field` is one of"), "{refused}");
    h.hub.stop().await;
}

/// A card's fill as the machine it is sent to reads it: its value, its tab
/// and its id.
fn fill_of(frame: &pill_proto::wire::HubFrame) -> Option<(String, Option<String>, String)> {
    match frame {
        pill_proto::wire::HubFrame::VaultCardFill(order) => Some((order.value.clone(), order.target.clone(), order.id.clone())),
        _ => None,
    }
}

/// A card's value goes to a machine of the owner's alone, never into a
/// cloud sandbox (VC-4, Review #41679 P2). A node whose hello names the
/// sandbox provider it runs in is refused even when it says it fills, on a
/// card granted to the thread's project, and is sent nothing; the owner's
/// machine saying the same, on the same grant, is sent the fill, answers
/// it, and the thread hears it was filled, never the value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_is_never_filled_in_a_cloud_sandbox_and_is_on_the_owners_machine() {
    const MACHINE: &str = "nod_01JD0000000000000000000011";
    const SANDBOX: &str = "nod_01JD0000000000000000000012";
    let h = start_hub("vault-no-sandbox").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket" } } })).await.expect("granted");
    for (id, name) in [(MACHINE, "MacBook Pro"), (SANDBOX, "A sandbox")] {
        member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
    }
    let address = format!("ws://{}", h.hub.node_address());
    let fills = ["durable_steer", pill_proto::vault::VAULT_CARD_FILL_FEATURE];
    let mut sandbox = StandIn::welcomed_in_sandbox(&address, SANDBOX, &format!("key-of-{SANDBOX}"), &fills, "sbx_01JD0000000000000000000001").await;
    let mut machine = match StandIn::hello_full(&address, MACHINE, &format!("key-of-{MACHINE}"), None, false, &fills).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    for id in [SANDBOX, MACHINE] {
        said_connected(&h.hub, &pill_proto::NodeId::parse(id).unwrap()).await;
    }
    assert!(h.hub.nodes.in_sandbox(&pill_proto::NodeId::parse(SANDBOX).unwrap()) && h.hub.nodes.says(&pill_proto::NodeId::parse(SANDBOX).unwrap(), pill_proto::vault::VAULT_CARD_FILL_FEATURE), "a sandbox that says it fills");
    let fill = |node: &str| json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": node, "target": "T1", "selector": "#cc" });

    // Named, the sandbox is refused at once, and sent nothing.
    let mut agent = h.thread(&thread);
    let refused = agent.cmd("secret.card_fill", fill(SANDBOX)).expect_err("never in a sandbox").to_string();
    assert!(refused.contains(pill_hub::vault::NOT_A_MACHINE) && !refused.contains(PAN), "{refused}");
    let sent = tokio::time::timeout(std::time::Duration::from_millis(500), sandbox.until("no fill", fill_of)).await;
    assert!(sent.is_err(), "a sandbox is sent no fill");

    // The owner's machine is sent it, and its answer is the thread's.
    let asked = tokio::task::spawn_blocking(move || agent.cmd("secret.card_fill", fill(MACHINE)));
    let (value, target, id) = machine.until("the fill", fill_of).await;
    assert_eq!((value.as_str(), target.as_deref()), (PAN, Some("T1")));
    machine.send(&pill_proto::wire::NodeFrame::VaultCardFilled(pill_proto::wire::VaultCardFilled { id, ok: true, error: None })).await;
    let filled = asked.await.unwrap().expect("filled").to_string();
    assert!(filled.contains("4242") && !filled.contains(PAN), "{filled}");
    let sent = tokio::time::timeout(std::time::Duration::from_millis(300), sandbox.until("no fill", fill_of)).await;
    assert!(sent.is_err(), "the sandbox is still sent nothing");
    sandbox.close().await;
    machine.close().await;
    h.hub.stop().await;
}

/// An Agent-Managed server (attached by a thread through its cloud
/// integration, and run by an agent) is no machine of the owner's: one that
/// says it fills, on a card granted to that very thread's project, is
/// refused before what it says is asked, and is sent nothing (VC-4, Review
/// #42065 P2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_is_never_filled_on_an_agent_managed_server() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    const CLOUD: &str = "hetzner-cloud";
    let h = start_hub("vault-agent-managed").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Shop" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Run the shop" }));
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket" } } })).await.expect("granted");

    // The thread attaches a server; on the owner's yes it joins.
    member.done("integration.connect", json!({ "integration_id": CLOUD }));
    member.created("integration.profile_add", json!({ "integration_id": CLOUD, "name": "Work" }));
    let mut agent = h.thread(&thread);
    let sent = agent.cmd("agent_node.attach", json!({ "integration_id": CLOUD, "profile": "work", "label": "Shop box", "transport": "outbound_join", "host_display": "shop-1.lan", "purpose": "Serve the shop" })).expect("asked");
    let ask = sent["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {sent}")).to_owned();
    let part = sent["output"]["ask"]["parts"][0]["id"].as_str().unwrap().to_owned();
    let answered = member.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }));
    let token = answered["output"]["token"].as_str().unwrap_or_else(|| panic!("no token: {answered}")).to_owned();
    let address = format!("ws://{}", h.hub.node_address());
    let server = pill_proto::NodeId::parse("nod_01JD0000000000000000000021").unwrap();
    let key = format!("{}0123456789abcdef", "k".repeat(24));
    {
        let (mut socket, _) = tokio_tungstenite::connect_async(&address).await.expect("the hub's port");
        let hello = json!({ "frame": "hello", "wire": pill_proto::wire::WIRE_VERSION, "node": server, "key": key, "engine": "stand-in", "version": "0", "join": token, "machine": "shop-1", "os": "Ubuntu 24.04" });
        socket.send(Message::Text(hello.to_string())).await.unwrap();
        loop {
            match tokio::time::timeout(std::time::Duration::from_secs(15), socket.next()).await.expect("an answer to the join") {
                Some(Ok(Message::Text(text))) => {
                    assert!(matches!(serde_json::from_str::<pill_proto::wire::HubFrame>(&text), Ok(pill_proto::wire::HubFrame::Welcome(_))), "not joined: {text}");
                    break;
                }
                Some(Ok(_)) => continue,
                other => panic!("not joined: {other:?}"),
            }
        }
    }
    let row = member.get("row", json!({ "kind": "node", "id": server }))["row"].clone();
    assert_eq!(row["agent_managed"]["owner_project"], project.as_str(), "an Agent-Managed server of the thread's project: {row}");

    // Back as itself, saying it fills.
    let fills = ["durable_steer", pill_proto::vault::VAULT_CARD_FILL_FEATURE];
    let mut node = match StandIn::hello_full(&address, server.as_str(), &key, None, false, &fills).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected_when(&h.hub, &server, pill_proto::vault::VAULT_CARD_FILL_FEATURE, |nodes| nodes.says(&server, pill_proto::vault::VAULT_CARD_FILL_FEATURE)).await;
    assert!(!h.hub.nodes.in_sandbox(&server) && !h.hub.nodes.is_sandbox_link(&server), "no sandbox: the record's word alone tells it");

    let refused = agent.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": server, "target": "T1", "selector": "#cc" })).expect_err("never on an Agent-Managed server").to_string();
    assert!(refused.contains(pill_hub::vault::NOT_A_MACHINE) && !refused.contains(PAN), "{refused}");
    let sent = tokio::time::timeout(std::time::Duration::from_millis(500), node.until("no fill", fill_of)).await;
    assert!(sent.is_err(), "an Agent-Managed server is sent no fill");
    node.close().await;
    h.hub.stop().await;
}

/// A node the record keeps as a provider's sandbox (its first hello named a
/// provider the workspace has) is refused on the record's word alone: back
/// with a hello that leaves its provider out and says it fills, it is not
/// one now by what it says, and is still refused and sent nothing (VC-4,
/// Review #42065).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_the_record_keeps_as_a_sandbox_is_refused_whatever_its_hello_says_now() {
    const BOX: &str = "nod_01JD0000000000000000000022";
    let h = start_hub("vault-sandbox-row").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Trips" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Book a flight" }));
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket" } } })).await.expect("granted");
    // A provider that runs nothing (`describe` alone): enough for a node's
    // hello to name one the workspace has.
    let program = h._scratch.dir.join("pill-sandbox-lab");
    std::fs::write(&program, "#!/bin/sh\necho '{\"api\":1,\"name\":\"Lab\",\"fields\":{}}'\n").unwrap();
    std::fs::set_permissions(&program, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Lab" }));
    let provider = h.hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.expect("the workspace").sandbox_providers)).await.unwrap().into_iter().find(|p| p.name == "Lab").expect("the provider").id;
    member.done("node.pair", json!({ "id": BOX, "name": "A box", "public_key": pill_hub::keys::digest(&format!("key-of-{BOX}")) }));
    let id = pill_proto::NodeId::parse(BOX).unwrap();
    let address = format!("ws://{}", h.hub.node_address());
    let fills = ["durable_steer", pill_proto::vault::VAULT_CARD_FILL_FEATURE];

    // First as the provider's sandbox: the record keeps it as one.
    let first = StandIn::welcomed_in_sandbox(&address, BOX, &format!("key-of-{BOX}"), &fills, provider.as_str()).await;
    let began = std::time::Instant::now();
    loop {
        let row = h.hub.record.read(move |store| store.find::<pill_proto::Node>(BOX)).await.unwrap();
        if row.is_some_and(|row| row.sandbox.is_some()) {
            break;
        }
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "the record never kept it as a sandbox");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    first.close().await;

    // Back with no provider named, saying it fills.
    let mut node = match StandIn::hello_full(&address, BOX, &format!("key-of-{BOX}"), None, false, &fills).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected_when(&h.hub, &id, "no sandbox, and vault_card_fill", |nodes| !nodes.in_sandbox(&id) && nodes.says(&id, pill_proto::vault::VAULT_CARD_FILL_FEATURE)).await;
    assert!(!h.hub.nodes.is_sandbox_link(&id));

    let mut agent = h.thread(&thread);
    let refused = agent.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": BOX, "target": "T1", "selector": "#cc" })).expect_err("never in a sandbox").to_string();
    assert!(refused.contains(pill_hub::vault::NOT_A_MACHINE) && !refused.contains(PAN), "{refused}");
    let sent = tokio::time::timeout(std::time::Duration::from_millis(500), node.until("no fill", fill_of)).await;
    assert!(sent.is_err(), "a sandbox the record keeps is sent no fill");
    node.close().await;
    h.hub.stop().await;
}

// ------------------------------------- one ask, several spends of a card

const NODE: &str = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV";

fn bill(id: &str, card: &str, amount: i64, currency: &str) -> Value {
    json!({ "id": id, "kind": "spend", "vendor": format!("The {id} company"), "item": "This month's bill", "amount": amount, "currency": currency, "how_often": "once", "card": card })
}

/// Fills `TRAVEL_CARD`'s number on `ask`, with what else is given.
fn try_fill(worker: &mut Client, ask: &str, extra: Value) -> Result<Value, Value> {
    let mut args = json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": NODE, "target": "T1", "ask": ask });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    worker.cmd("secret.card_fill", args)
}

/// The fill was allowed: it went on to the machine, away here, so it is not
/// counted.
#[track_caller]
fn allowed(worker: &mut Client, ask: &str, extra: Value) {
    let said = try_fill(worker, ask, extra.clone()).expect_err("the machine is away").to_string();
    assert!(said.contains("that machine is away"), "{extra}: {said}");
}

/// The fill was made, and counted: `FILLS` ([`fills_all`]) filled it.
#[track_caller]
fn made(worker: &mut Client, ask: &str, extra: Value) {
    let mut args = json!({ "node": FILLS });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let filled = try_fill(worker, ask, args).unwrap_or_else(|refused| panic!("{extra}: {refused}"));
    assert_eq!(filled["output"]["ok"], true, "{filled}");
}

/// The fill was refused before any machine was asked: the words of it.
#[track_caller]
fn refused(worker: &mut Client, ask: &str, extra: Value) -> String {
    let said = try_fill(worker, ask, extra.clone()).expect_err("refused").to_string();
    assert!(!said.contains("that machine is away"), "{extra}: {said}");
    said
}

#[track_caller]
fn raise_bills(worker: &mut Client, parts: Vec<Value>) -> String {
    raise_parts(worker, parts, false)
}

/// An ask of these parts, which go `together` or each on its own.
#[track_caller]
fn raise_parts(worker: &mut Client, parts: Vec<Value>, together: bool) -> String {
    let raised = worker.cmd("ask.raise", json!({ "title": "Pay this month's bills", "context": "The household bills are due tonight, each paid on its own page.", "parts": parts, "together": together })).expect("raised");
    raised["output"]["ask"]["id"].as_str().unwrap().to_owned()
}

async fn answer(h: &Hubbed, ask: &str, part: &str, kind: &str) {
    h.send("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": kind }, "through": "the app" })).await.expect("answered");
}

/// A project's thread, with `TRAVEL_CARD` kept and `NODE` paired.
async fn worker_of(h: &Hubbed) -> Client {
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Home" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Pay the bills" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    h.thread(&thread)
}

/// Three bills approved and a fourth left unanswered, in one ask.
async fn bills(h: &Hubbed, worker: &mut Client) -> String {
    let ask = raise_bills(
        worker,
        vec![bill("eand_mobile", "TRAVEL_CARD", 52519, "AED"), bill("eand_neo", "TRAVEL_CARD", 54495, "AED"), bill("logic_utilities", "TRAVEL_CARD", 57107, "AED"), bill("dewa", "TRAVEL_CARD", 90000, "AED")],
    );
    for part in ["eand_mobile", "eand_neo", "logic_utilities"] {
        answer(h, &ask, part, "yes").await;
    }
    ask
}

/// Each approved spend of an ask fills on its own terms: by its `part`, or
/// by the only one the amount and currency fit. Never a guess between two.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_spend_of_an_ask_fills_on_its_own_terms() {
    let h = start_hub("vault-multi-spend").await;
    let mut worker = worker_of(&h).await;
    let ask = bills(&h, &mut worker).await;

    for (part, amount) in [("eand_mobile", 52519), ("eand_neo", 54495), ("logic_utilities", 57107)] {
        allowed(&mut worker, &ask, json!({ "part": part, "amount_minor": amount, "currency": "AED" }));
        allowed(&mut worker, &ask, json!({ "part": format!(" {part} "), "amount_minor": amount, "currency": "aed" }));
        // The form's next fields, with the part alone.
        allowed(&mut worker, &ask, json!({ "part": part }));
        // Held to that part's terms, though a larger one was approved too.
        for bad in [
            json!({ "part": part, "amount_minor": amount + 1, "currency": "AED" }),
            json!({ "part": part, "amount_minor": amount, "currency": "USD" }),
            json!({ "part": part, "amount_minor": amount }),
            json!({ "part": part, "amount_minor": 0, "currency": "AED" }),
            json!({ "part": part, "currency": "USD" }),
        ] {
            let said = refused(&mut worker, &ask, bad);
            assert!(said.contains(&format!("the spend approved {amount} AED")), "{said}");
        }
    }

    // A part unanswered, or none of the ask's: as no approved spend.
    for part in ["dewa", "no_such_part", "EAND_MOBILE"] {
        let said = refused(&mut worker, &ask, json!({ "part": part, "amount_minor": 100, "currency": "AED" }));
        assert!(said.contains("an approved `spend` naming it"), "{part}: {said}");
    }
    for part in ["", "  "] {
        let said = refused(&mut worker, &ask, json!({ "part": part, "amount_minor": 57107, "currency": "AED" }));
        assert!(said.contains("`part` must name a part id of `ask`"), "{part:?}: {said}");
    }

    // No part named: only the one part an amount fits.
    allowed(&mut worker, &ask, json!({ "amount_minor": 57107, "currency": "AED" }));
    // Two or three it fits: refused, naming those alone.
    let said = refused(&mut worker, &ask, json!({ "amount_minor": 52519, "currency": "AED" }));
    assert!(said.contains("pass `part`") && ["eand_mobile", "eand_neo", "logic_utilities"].iter().all(|part| said.contains(part)) && !said.contains("dewa"), "{said}");
    let said = refused(&mut worker, &ask, json!({ "amount_minor": 54000, "currency": "AED" }));
    assert!(said.contains("pass `part`") && said.contains("eand_neo") && said.contains("logic_utilities") && !said.contains("eand_mobile"), "{said}");
    // None it fits: refused, saying what was approved.
    for bad in [json!({ "amount_minor": 57108, "currency": "AED" }), json!({ "amount_minor": 57107, "currency": "USD" }), json!({ "amount_minor": 57107 }), json!({ "amount_minor": -1, "currency": "AED" }), json!({ "currency": "USD" })] {
        let said = refused(&mut worker, &ask, bad);
        assert!(said.contains("no approved spend part") && said.contains("`eand_mobile` (52519 AED)") && said.contains("`logic_utilities` (57107 AED)") && !said.contains("dewa"), "{said}");
    }
    // Nothing to tell them apart by: refused, naming every approved one.
    for vague in [json!({}), json!({ "currency": "AED" })] {
        let said = refused(&mut worker, &ask, vague);
        assert!(said.contains("pass `part`") && ["eand_mobile", "eand_neo", "logic_utilities"].iter().all(|part| said.contains(part)) && !said.contains("dewa"), "{said}");
    }
    h.hub.stop().await;
}

/// Each approved spend has its own ten fills: one used up takes none of
/// another's, and is never passed over for one that has some left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_spend_of_an_ask_has_its_own_fills() {
    let h = start_hub("vault-multi-fills").await;
    let mut worker = worker_of(&h).await;
    fills_all(&h).await;
    let ask = bills(&h, &mut worker).await;
    // A refused fill is not counted, nor one whose machine is away.
    refused(&mut worker, &ask, json!({ "part": "logic_utilities", "amount_minor": 57108, "currency": "AED" }));
    allowed(&mut worker, &ask, json!({ "part": "logic_utilities" }));
    refused(&mut worker, &ask, json!({ "amount_minor": 54000, "currency": "AED" }));
    // Counted alike with the part named or singled out by its amount.
    let bill = json!({ "amount_minor": 57107, "currency": "AED" });
    for n in 0..10 {
        made(&mut worker, &ask, if n % 2 == 0 { json!({ "part": "logic_utilities" }) } else { bill.clone() });
    }
    assert!(refused(&mut worker, &ask, json!({ "part": "logic_utilities" })).contains("filled already"));
    // Spent, it is still the one its amount singles out, and still one of
    // the two a smaller amount fits: neither goes to a part with fills left.
    assert!(refused(&mut worker, &ask, bill).contains("filled already"));
    assert!(refused(&mut worker, &ask, json!({ "amount_minor": 54000, "currency": "AED" })).contains("pass `part`"));

    // The others have all ten of theirs.
    for part in ["eand_mobile", "eand_neo"] {
        for _ in 0..10 {
            made(&mut worker, &ask, json!({ "part": part }));
        }
        assert!(refused(&mut worker, &ask, json!({ "part": part })).contains("filled already"), "{part}");
    }
    h.hub.stop().await;
}

/// A move copies what each approval was used for, so while it does no fill is
/// counted, nor sent: one counted here alone would let the same yes pay again
/// at the hub that moved. Good again once the copy is called off, and never
/// on the copy left behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_is_not_filled_as_a_move_copies_the_hub() {
    let h = start_hub("vault-fill-moving").await;
    let mut member = h.client();
    // Home's: a project's setup turn never ends here, and a move waits for it.
    member.done("harness.add", json!({ "name": "a-harness", "version": "1" }));
    let thread = member.created("thread.create", json!({ "title": "Pay the bills", "harness": "a-harness" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    fills_all(&h).await;
    let mut worker = h.thread(&thread);
    let ask = raise_bills(&mut worker, vec![bill("dewa", "TRAVEL_CARD", 90000, "AED")]);
    answer(&h, &ask, "dewa", "yes").await;
    let used = |data: &std::path::Path| -> Vec<u32> {
        let db = rusqlite::Connection::open(data.join("keys.db")).unwrap();
        let mut rows = db.prepare("SELECT count FROM vault_approved_use WHERE kind = 'spend'").unwrap();
        rows.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    // A machine that fills whatever it is sent: a fill sent is a fill made.
    let on = json!({ "node": FILLS, "part": "dewa" });
    made(&mut worker, &ask, json!({ "part": "dewa" }));
    assert_eq!(used(&h.data), [1]);

    h.hub.record.freeze(true).await;
    let said = refused(&mut worker, &ask, on.clone());
    assert!(said.contains("being copied for its move"), "{said}");
    assert_eq!(used(&h.data), [1], "nothing is counted");
    h.hub.record.freeze(false).await;
    made(&mut worker, &ask, json!({ "part": "dewa" }));
    assert_eq!(used(&h.data), [2]);

    h.send("workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } })).await.unwrap();
    let to = h.data.parent().unwrap().join("snapshot");
    pill_hub::mobility::export(&h.hub.record, &h.hub.keys, None, &h.data, &to, &h.member(), std::time::Duration::from_secs(5)).await.unwrap();
    // The copy left behind serves no thread's token: the socket refuses the
    // call before any tool runs, so no fill is looked at.
    let said = refused(&mut worker, &ask, on);
    assert!(said.contains("that token is no running thread's"), "{said}");
    assert_eq!((used(&h.data), used(&to)), (vec![2], vec![2]), "as many here as there");
    h.hub.stop().await;
}

/// Each approved spend's five minutes run from its own first fill.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_spend_of_an_ask_has_its_own_checkout_window() {
    const MINUTE: i64 = 60 * 1000;
    let h = start_hub("vault-multi-window").await;
    let mut worker = worker_of(&h).await;
    fills_all(&h).await;
    let ask = bills(&h, &mut worker).await;
    let unused = raise_bills(&mut worker, vec![bill("water", "TRAVEL_CARD", 1000, "AED")]);
    answer(&h, &unused, "water", "yes").await;
    made(&mut worker, &ask, json!({ "part": "eand_mobile" }));
    h.clock.advance(4 * MINUTE);
    made(&mut worker, &ask, json!({ "part": "eand_mobile" }));
    made(&mut worker, &ask, json!({ "part": "eand_neo" }));
    h.clock.advance(2 * MINUTE);
    assert!(refused(&mut worker, &ask, json!({ "part": "eand_mobile" })).contains("filled already"));
    made(&mut worker, &ask, json!({ "part": "eand_neo" }));
    h.clock.advance(4 * MINUTE);
    assert!(refused(&mut worker, &ask, json!({ "part": "eand_neo" })).contains("filled already"));
    // One not used yet holds past half an hour, and to its fourth.
    h.clock.advance(21 * MINUTE);
    allowed(&mut worker, &unused, json!({}));
    h.clock.advance(208 * MINUTE);
    allowed(&mut worker, &ask, json!({ "part": "logic_utilities" }));
    // Its yes lapses all the same, four hours on, its checkout begun or not.
    h.clock.advance(MINUTE);
    assert!(refused(&mut worker, &ask, json!({ "part": "logic_utilities" })).contains("an approved `spend` naming it"));
    h.hub.stop().await;
}

/// One yes pays for one checkout, whatever the hub does meanwhile: stopped
/// and started again, it still has the spend used, for all the four hours
/// its yes holds. One not used yet is as good as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spend_paid_with_stays_so_when_the_hub_restarts() {
    const MINUTE: i64 = 60 * 1000;
    let h = start_hub("vault-spend-restart").await;
    let project = h.client().created("project.create", json!({ "name": "Home" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    fills_all(&h).await;
    let (thread, mut worker) = thread_in(&h, Some(&project), "Pay the bills");
    let ask = raise_bills(&mut worker, vec![bill("paid", "TRAVEL_CARD", 25000, "EUR"), bill("spent", "TRAVEL_CARD", 1000, "EUR"), bill("unpaid", "TRAVEL_CARD", 90000, "EUR")]);
    for part in ["paid", "spent", "unpaid"] {
        answer(&h, &ask, part, "yes").await;
    }
    made(&mut worker, &ask, json!({ "part": "paid" }));
    for _ in 0..10 {
        made(&mut worker, &ask, json!({ "part": "spent" }));
    }
    drop(worker);

    // At once, all its fills used, or in its window with nine left.
    let h = h.again(|_| {}).await;
    fills_all(&h).await;
    let mut worker = h.thread(&thread);
    assert!(refused(&mut worker, &ask, json!({ "part": "spent" })).contains("filled already"));
    made(&mut worker, &ask, json!({ "part": "paid" }));
    drop(worker);

    h.clock.advance(60 * MINUTE);
    let h = h.again(|_| {}).await;
    let mut worker = h.thread(&thread);
    for part in ["paid", "spent"] {
        assert!(refused(&mut worker, &ask, json!({ "part": part })).contains("filled already"), "{part}, an hour on");
    }
    drop(worker);

    h.clock.advance(179 * MINUTE);
    let h = h.again(|_| {}).await;
    let mut worker = h.thread(&thread);
    for part in ["paid", "spent"] {
        assert!(refused(&mut worker, &ask, json!({ "part": part })).contains("filled already"), "{part}, a minute before its lapse");
    }
    allowed(&mut worker, &ask, json!({ "part": "unpaid" }));
    h.clock.advance(MINUTE);
    for part in ["paid", "spent", "unpaid"] {
        assert!(refused(&mut worker, &ask, json!({ "part": part })).contains("an approved `spend` naming it"), "{part}, lapsed");
    }
    h.hub.stop().await;
}

/// A hub updated from one that kept no uses on disk: a yes given to it an
/// hour before, which may have paid already, is not good again for the rest
/// of four hours. One given since is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spend_lapsed_before_an_update_is_not_good_again_after_it() {
    const MINUTE: i64 = 60 * 1000;
    let h = start_hub("vault-spend-update").await;
    let project = h.client().created("project.create", json!({ "name": "Home" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (thread, mut worker) = thread_in(&h, Some(&project), "Pay the bills");
    let ask = raise_bills(&mut worker, vec![bill("hosting", "TRAVEL_CARD", 25000, "EUR")]);
    answer(&h, &ask, "hosting", "yes").await;
    allowed(&mut worker, &ask, json!({}));
    drop(worker);
    h.clock.advance(60 * MINUTE);
    let h = h
        .again(|data| {
            let keys = rusqlite::Connection::open(data.join("keys.db")).unwrap();
            keys.execute_batch("DROP TABLE vault_approved_use; DELETE FROM meta WHERE name = 'vault_approved_use_since';").unwrap();
        })
        .await;
    let mut worker = h.thread(&thread);
    assert!(refused(&mut worker, &ask, json!({})).contains("an approved `spend` naming it"));
    let ask = raise_bills(&mut worker, vec![bill("hosting", "TRAVEL_CARD", 25000, "EUR")]);
    answer(&h, &ask, "hosting", "yes").await;
    h.clock.advance(60 * MINUTE);
    allowed(&mut worker, &ask, json!({}));
    h.hub.stop().await;
}

/// Only this card's approved spends are chosen between: a no, a part left
/// unanswered and another card's are none of them. Two currencies tell two
/// parts apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_cards_own_approved_spends_are_chosen_between() {
    let h = start_hub("vault-multi-partial").await;
    let mut worker = worker_of(&h).await;
    h.save_card("OTHER_CARD").await;
    let ask = raise_bills(
        &mut worker,
        vec![bill("said_no", "TRAVEL_CARD", 90000, "EUR"), bill("others", "OTHER_CARD", 80000, "EUR"), bill("mine", "TRAVEL_CARD", 25000, "EUR"), bill("waiting", "TRAVEL_CARD", 70000, "EUR")],
    );
    answer(&h, &ask, "said_no", "no").await;
    answer(&h, &ask, "others", "yes").await;
    answer(&h, &ask, "mine", "yes").await;
    allowed(&mut worker, &ask, json!({}));
    allowed(&mut worker, &ask, json!({ "currency": "eur" }));
    allowed(&mut worker, &ask, json!({ "amount_minor": 25000, "currency": "EUR" }));
    for bad in [json!({ "amount_minor": 25001, "currency": "EUR" }), json!({ "currency": "USD" })] {
        let said = refused(&mut worker, &ask, bad);
        assert!(said.contains("the spend approved 25000 EUR: a fill names that currency and at most that amount"), "{said}");
    }
    for part in ["said_no", "others", "waiting"] {
        let said = refused(&mut worker, &ask, json!({ "part": part, "amount_minor": 100, "currency": "EUR" }));
        assert!(said.contains("an approved `spend` naming it"), "{part}: {said}");
    }

    let ask = raise_bills(&mut worker, vec![bill("euros", "TRAVEL_CARD", 25000, "EUR"), bill("dollars", "TRAVEL_CARD", 90000, "USD")]);
    answer(&h, &ask, "euros", "yes").await;
    answer(&h, &ask, "dollars", "yes").await;
    allowed(&mut worker, &ask, json!({ "amount_minor": 25000, "currency": "EUR" }));
    allowed(&mut worker, &ask, json!({ "amount_minor": 25000, "currency": "USD" }));
    allowed(&mut worker, &ask, json!({ "currency": "EUR" }));
    let said = refused(&mut worker, &ask, json!({ "amount_minor": 90000, "currency": "EUR" }));
    assert!(said.contains("no approved spend part"), "a dollar part's amount in euros: {said}");
    let said = refused(&mut worker, &ask, json!({ "part": "dollars", "currency": "EUR" }));
    assert!(said.contains("the spend approved 90000 USD"), "{said}");
    h.hub.stop().await;
}

/// A yes of a member who is not the owner approves no part, named or not,
/// and leaves the owner's own the only one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_owners_yes_approves_a_part() {
    let (h, bea) = start_hub_with_bea("vault-multi-not-owner").await;
    let mut worker = worker_of(&h).await;
    let ask = raise_bills(&mut worker, vec![bill("beas", "TRAVEL_CARD", 90000, "EUR"), bill("owners", "TRAVEL_CARD", 25000, "EUR")]);
    let yes: Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": "beas", "value": { "kind": "yes" }, "through": "the app" } })).unwrap();
    h.hub.way.apply(Envelope::new("bea-yes", Actor::Member { member: bea }, yes)).await.expect("the record takes a member's yes");
    for extra in [json!({}), json!({ "part": "beas" }), json!({ "amount_minor": 90000, "currency": "EUR" })] {
        let said = refused(&mut worker, &ask, extra);
        assert!(said.contains("an approved `spend` naming it"), "{said}");
    }
    answer(&h, &ask, "owners", "yes").await;
    allowed(&mut worker, &ask, json!({}));
    refused(&mut worker, &ask, json!({ "part": "beas" }));
    let said = refused(&mut worker, &ask, json!({ "amount_minor": 90000, "currency": "EUR" }));
    assert!(said.contains("the spend approved 25000 EUR"), "{said}");
    h.hub.stop().await;
}

/// A card kept from projects' lists tells nothing of an ask's parts: every
/// refusal of a fill is the very words of a card not kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hidden_cards_part_refusals_say_nothing_of_it() {
    let h = start_hub("vault-multi-hidden").await;
    let mut worker = worker_of(&h).await;
    let ask = bills(&h, &mut worker).await;
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false })).await.expect("hidden");
    for extra in [
        json!({}),
        json!({ "amount_minor": 52519, "currency": "AED" }),
        json!({ "amount_minor": 99999, "currency": "AED" }),
        json!({ "currency": "USD" }),
        json!({ "part": "dewa" }),
        json!({ "part": "no_such_part" }),
        json!({ "part": " " }),
        json!({ "part": "eand_mobile", "amount_minor": 52520, "currency": "AED" }),
    ] {
        let hidden = refused(&mut worker, &ask, extra.clone());
        let mut missing = json!({ "card": "NO_SUCH_CARD" });
        missing.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let missing = refused(&mut worker, &ask, missing);
        assert_eq!(hidden.replace("TRAVEL_CARD", "X"), missing.replace("NO_SUCH_CARD", "X"), "{extra}");
    }
    // The owner's yes still fills it, and a part used up is as hidden.
    fills_all(&h).await;
    for _ in 0..10 {
        made(&mut worker, &ask, json!({ "part": "eand_mobile" }));
    }
    let spent = refused(&mut worker, &ask, json!({ "part": "eand_mobile" }));
    let missing = refused(&mut worker, &ask, json!({ "card": "NO_SUCH_CARD", "part": "eand_mobile" }));
    assert_eq!(spent.replace("TRAVEL_CARD", "X"), missing.replace("NO_SUCH_CARD", "X"));
    h.hub.stop().await;
}

/// Of an ask whose parts go together, no approved spend fills until every
/// required part is answered, named or not; then each fills on its own yes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spends_that_go_together_wait_for_every_required_answer() {
    let h = start_hub("vault-multi-together").await;
    let mut worker = worker_of(&h).await;
    let trip = || {
        let mut extra = bill("lounge", "TRAVEL_CARD", 4000, "EUR");
        extra["required"] = json!(false);
        vec![bill("flight", "TRAVEL_CARD", 30000, "EUR"), bill("hotel", "TRAVEL_CARD", 20000, "EUR"), extra]
    };
    let fills = [json!({}), json!({ "part": "flight" }), json!({ "part": "flight", "amount_minor": 30000, "currency": "EUR" }), json!({ "amount_minor": 30000, "currency": "EUR" })];

    let ask = raise_parts(&mut worker, trip(), true);
    answer(&h, &ask, "flight", "yes").await;
    for extra in &fills {
        let said = refused(&mut worker, &ask, extra.clone());
        assert!(said.contains("an approved `spend` naming it"), "{extra}: {said}");
    }
    // Both required ones answered: the optional one holds nothing back.
    answer(&h, &ask, "hotel", "yes").await;
    allowed(&mut worker, &ask, json!({ "part": "flight", "amount_minor": 30000, "currency": "EUR" }));
    allowed(&mut worker, &ask, json!({ "part": "hotel", "amount_minor": 20000, "currency": "EUR" }));
    allowed(&mut worker, &ask, json!({ "amount_minor": 30000, "currency": "EUR" }));
    refused(&mut worker, &ask, json!({ "part": "lounge" }));

    // A no is an answer too, and approves nothing of its own.
    let ask = raise_parts(&mut worker, trip(), true);
    answer(&h, &ask, "flight", "yes").await;
    refused(&mut worker, &ask, json!({ "part": "flight" }));
    answer(&h, &ask, "hotel", "no").await;
    allowed(&mut worker, &ask, json!({ "part": "flight" }));
    refused(&mut worker, &ask, json!({ "part": "hotel" }));

    // Parts that do not go together fill as each is approved.
    let ask = raise_parts(&mut worker, trip(), false);
    answer(&h, &ask, "flight", "yes").await;
    for extra in fills {
        allowed(&mut worker, &ask, extra);
    }

    // A hidden card's wait reads as a card not kept.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false })).await.expect("hidden");
    let ask = raise_parts(&mut worker, trip(), true);
    answer(&h, &ask, "flight", "yes").await;
    for extra in [json!({}), json!({ "part": "flight" })] {
        let hidden = refused(&mut worker, &ask, extra.clone());
        let mut missing = json!({ "card": "NO_SUCH_CARD" });
        missing.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let missing = refused(&mut worker, &ask, missing);
        assert_eq!(hidden.replace("TRAVEL_CARD", "X"), missing.replace("NO_SUCH_CARD", "X"), "{extra}");
    }
    answer(&h, &ask, "hotel", "yes").await;
    allowed(&mut worker, &ask, json!({ "part": "flight" }));
    h.hub.stop().await;
}

/// A part id raised with spaces around it is named with or without them,
/// and never stands in for one that differs from it by spaces alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_padded_part_id_names_its_own_part_alone() {
    let h = start_hub("vault-multi-padded").await;
    let mut worker = worker_of(&h).await;
    let ask = raise_bills(
        &mut worker,
        vec![bill(" lone ", "TRAVEL_CARD", 10000, "EUR"), bill("twin", "TRAVEL_CARD", 20000, "EUR"), bill(" twin", "TRAVEL_CARD", 30000, "EUR"), bill(" pair", "TRAVEL_CARD", 40000, "EUR"), bill("pair ", "TRAVEL_CARD", 40000, "EUR")],
    );
    for part in [" lone ", " twin", " pair", "pair "] {
        answer(&h, &ask, part, "yes").await;
    }
    for part in ["lone", " lone ", "lone "] {
        allowed(&mut worker, &ask, json!({ "part": part, "amount_minor": 10000, "currency": "EUR" }));
        assert!(refused(&mut worker, &ask, json!({ "part": part, "amount_minor": 10001, "currency": "EUR" })).contains("the spend approved 10000 EUR"), "{part:?}");
    }
    // The unanswered twin's own id never borrows the other's yes.
    assert!(refused(&mut worker, &ask, json!({ "part": "twin" })).contains("an approved `spend` naming it"));
    allowed(&mut worker, &ask, json!({ "part": " twin", "amount_minor": 30000, "currency": "EUR" }));
    // Both approved, each is held to its own terms.
    answer(&h, &ask, "twin", "yes").await;
    assert!(refused(&mut worker, &ask, json!({ "part": "twin", "amount_minor": 30000, "currency": "EUR" })).contains("the spend approved 20000 EUR"));
    assert!(refused(&mut worker, &ask, json!({ "part": " twin", "amount_minor": 30001, "currency": "EUR" })).contains("the spend approved 30000 EUR"));
    // An id that is neither of two padded ones is not guessed between them.
    let said = refused(&mut worker, &ask, json!({ "part": "pair", "amount_minor": 40000, "currency": "EUR" }));
    assert!(said.contains("pass `part`") && said.contains("` pair`") && said.contains("`pair `") && !said.contains("twin"), "{said}");
    allowed(&mut worker, &ask, json!({ "part": " pair" }));
    h.hub.stop().await;
}

// ---------------------------------- a spend its project's threads may use

/// An ask id no ask has.
const NO_ASK: &str = "ask_01JD0000000000000000000099";

/// A thread of `project`'s, or outside projects, where one names what it
/// runs on (`a-harness`, added by then).
fn thread_in(h: &Hubbed, project: Option<&str>, title: &str) -> (String, Client) {
    let args = match project {
        Some(project) => json!({ "title": title, "project": project }),
        None => json!({ "title": title, "harness": "a-harness" }),
    };
    let thread = h.client().created("thread.create", args);
    let client = h.thread(&thread);
    (thread, client)
}

/// A purchase asked with what it hangs on: the spend is asked only once
/// `buy` is chosen, and the two go together.
#[track_caller]
fn raise_choice_and_spend(worker: &mut Client) -> String {
    let choice = json!({ "id": "plan", "kind": "choice", "question": "Which plan do we take?", "options": [{ "id": "buy", "label": "Buy it", "consequence": "Paid now, once." }, { "id": "skip", "label": "Skip it", "consequence": "Nothing is paid." }] });
    let mut pay = spend("TRAVEL_CARD", 25000);
    pay["when"] = json!({ "selected": { "part": "plan", "option": "buy" } });
    raise_parts(worker, vec![choice, pay], true)
}

async fn choose(h: &Hubbed, ask: &str, option: &str) {
    h.send("ask.answer", json!({ "ask": ask, "part": "plan", "value": { "kind": "chosen", "options": [option] }, "through": "the app" })).await.expect("chosen");
}

/// A project's approved spend is paid by whichever of its threads names it,
/// on the same terms and one count for them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projects_threads_pay_with_a_spend_one_of_them_raised_by_naming_it() {
    let h = start_hub("vault-project-spend").await;
    let project = h.client().created("project.create", json!({ "name": "Launch" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    fills_all(&h).await;
    let (_, mut asker) = thread_in(&h, Some(&project), "Raise the purchase");
    let (_, mut buyer) = thread_in(&h, Some(&project), "Make the purchase");
    let terms = json!({ "amount_minor": 25000, "currency": "EUR" });

    // Nothing until every part that goes together is answered.
    let ask = raise_choice_and_spend(&mut asker);
    assert!(refused(&mut buyer, &ask, json!({})).contains("an approved `spend` naming it"));
    choose(&h, &ask, "buy").await;
    assert!(refused(&mut buyer, &ask, json!({ "part": "pay" })).contains("an approved `spend` naming it"));
    answer(&h, &ask, "pay", "yes").await;

    // Its ask is named, always; its terms hold for each of them.
    let unnamed = buyer.cmd("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": NODE, "target": "T1" })).expect_err("no ask named").to_string();
    assert!(unnamed.contains("an approved `spend` naming it"), "{unnamed}");
    for bad in [json!({ "amount_minor": 25001, "currency": "EUR" }), json!({ "part": "pay", "amount_minor": 25000, "currency": "USD" })] {
        assert!(refused(&mut buyer, &ask, bad).contains("the spend approved 25000 EUR"));
    }
    assert!(refused(&mut buyer, &ask, json!({ "part": "plan" })).contains("an approved `spend` naming it"));

    // Ten fills in all, with the part named or not, whoever makes them.
    for n in 0..5 {
        made(&mut buyer, &ask, if n % 2 == 0 { json!({}) } else { json!({ "part": "pay" }) });
        made(&mut asker, &ask, terms.clone());
    }
    assert!(refused(&mut buyer, &ask, terms.clone()).contains("filled already"));
    assert!(refused(&mut asker, &ask, terms.clone()).contains("filled already"));

    // Five minutes from the first fill, whoever made it.
    let ask = raise_choice_and_spend(&mut asker);
    choose(&h, &ask, "buy").await;
    answer(&h, &ask, "pay", "yes").await;
    made(&mut asker, &ask, json!({}));
    h.clock.advance(6 * 60_000);
    assert!(refused(&mut buyer, &ask, json!({})).contains("filled already"));

    // Four hours from the yes.
    let ask = raise_choice_and_spend(&mut asker);
    choose(&h, &ask, "buy").await;
    answer(&h, &ask, "pay", "yes").await;
    h.clock.advance(4 * 60 * 60_000 - 1);
    allowed(&mut buyer, &ask, json!({}));
    h.clock.advance(1);
    assert!(refused(&mut buyer, &ask, json!({})).contains("an approved `spend` naming it"));

    // The other choice: the spend was never asked.
    let ask = raise_choice_and_spend(&mut asker);
    choose(&h, &ask, "skip").await;
    for extra in [json!({}), json!({ "part": "pay" })] {
        assert!(refused(&mut buyer, &ask, extra).contains("an approved `spend` naming it"));
    }

    // Taken back, it is nobody's.
    let ask = raise_bills(&mut asker, vec![spend("TRAVEL_CARD", 25000), json!({ "id": "why", "kind": "text", "question": "Which seat?" })]);
    answer(&h, &ask, "pay", "yes").await;
    allowed(&mut buyer, &ask, json!({}));
    asker.cmd("ask.withdraw", json!({ "ask": ask })).expect("withdrawn");
    assert!(refused(&mut buyer, &ask, json!({})).contains("an approved `spend` naming it"));
    h.hub.stop().await;
}

/// Across projects, and in or out of one, an approved spend is as no ask at
/// all, whatever is named of it. Between two threads outside projects, the
/// other is told whose it is; and of a hidden card, nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spend_is_no_other_projects_nor_another_home_threads() {
    let h = start_hub("vault-spend-walls").await;
    let mut member = h.client();
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Launch" }));
    let other = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (_, mut asker) = thread_in(&h, Some(&project), "Raise the purchase");
    let (_, mut outsider) = thread_in(&h, Some(&other), "Another project's");
    let (_, mut home) = thread_in(&h, None, "Plan the week");
    let (home_thread, mut other_home) = thread_in(&h, None, "Plan the month");
    assert!(member.get("row", json!({ "kind": "thread", "id": home_thread }))["row"].get("project").is_none_or(Value::is_null), "the premise");

    let of_project = raise_bills(&mut asker, vec![spend("TRAVEL_CARD", 25000)]);
    let of_home = raise_bills(&mut home, vec![spend("TRAVEL_CARD", 25000)]);
    for ask in [&of_project, &of_home] {
        answer(&h, ask, "pay", "yes").await;
    }
    let extras = [json!({}), json!({ "part": "pay" }), json!({ "part": "no_such_part" }), json!({ "part": " " }), json!({ "amount_minor": 99999, "currency": "USD" })];
    for (who, client, ask) in [("another project's", &mut outsider, &of_project), ("a Home thread", &mut other_home, &of_project), ("a project's, of a Home ask", &mut asker, &of_home)] {
        for extra in &extras {
            let said = refused(client, ask, extra.clone());
            assert!(said.contains("an approved `spend` naming it"), "{who} {extra}: {said}");
            assert_eq!(said, refused(client, NO_ASK, extra.clone()), "{who} {extra}: as no ask");
        }
    }

    // Outside projects, told plainly, and nothing of what it approved.
    for extra in &extras {
        let said = refused(&mut other_home, &of_home, extra.clone());
        assert!(said.contains("belongs to another conversation outside a project") && said.contains("raise a `spend`") && said.contains(&of_home) && !said.contains("25000"), "{said}");
    }
    allowed(&mut home, &of_home, json!({}));
    allowed(&mut asker, &of_project, json!({}));

    // Hidden, each refusal is that of a card not kept.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false })).await.expect("hidden");
    for (client, asks) in [(&mut other_home, vec![&of_home, &of_project]), (&mut outsider, vec![&of_project]), (&mut asker, vec![&of_home])] {
        for ask in asks {
            let hidden = refused(client, ask, json!({}));
            let missing = refused(client, ask, json!({ "card": "NO_SUCH_CARD" }));
            assert_eq!(hidden.replace("TRAVEL_CARD", "X"), missing.replace("NO_SUCH_CARD", "X"));
        }
    }
    allowed(&mut home, &of_home, json!({}));
    h.hub.stop().await;
}

/// A thread of the ask's own project is still held to what holds every
/// fill: never a contact's conversation, nor one in an Isolated VM, nor a
/// card out of its project's reach.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projects_spend_opens_no_other_wall() {
    let h = start_hub("vault-spend-guards").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Launch" }));
    let other = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.save", json!({ "name": "OWN_CARD", "kind": "card", "value": CARD, "owner": format!("project:{project}") })).await.expect("kept");
    h.paired_away();
    let (_, mut asker) = thread_in(&h, Some(&project), "Raise the purchase");
    let (_, mut buyer) = thread_in(&h, Some(&project), "Make the purchase");
    let (contacts, mut contact) = thread_in(&h, Some(&project), "Eve");
    let (boxed, mut in_vm) = thread_in(&h, Some(&project), "In a VM");
    let (_, mut outsider) = thread_in(&h, Some(&other), "Another project's");
    let ask = raise_bills(&mut asker, vec![spend("TRAVEL_CARD", 25000)]);
    let own = raise_bills(&mut asker, vec![spend("OWN_CARD", 25000)]);
    for ask in [&ask, &own] {
        answer(&h, ask, "pay", "yes").await;
    }
    for client in [&mut contact, &mut in_vm] {
        allowed(client, &ask, json!({}));
    }

    let raw = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
    raw.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let tag = json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000001", "contact_name": "Eve", "contact_tier": "trusted", "line": "side" });
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1)) WHERE id = ?2", rusqlite::params![tag.to_string(), contacts]).unwrap(), 1);
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.target', ?1) WHERE id = ?2", rusqlite::params![format!("vm:{NODE}"), boxed]).unwrap(), 1);
    drop(raw);
    // Refused as they call it, and by the vault itself were they let past.
    for (client, thread, why) in [(&mut contact, &contacts, "a contact's conversation never reaches the vault"), (&mut in_vm, &boxed, "a thread in an isolated VM fills no card")] {
        refused(client, &ask, json!({}));
        let fill = Command::SecretCardFill(serde_json::from_value(json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": NODE, "target": "T1", "ask": ask })).unwrap());
        let said = h.hub.way.apply(Envelope::new(format!("past-{thread}"), Actor::Thread { thread: ThreadId::parse(thread).unwrap() }, fill)).await;
        assert!(matches!(&said, Err(Rejected::NotAllowed { reason }) if reason.contains(why)), "{said:?}");
    }

    // The project's own card, by its own threads alone.
    allowed(&mut buyer, &own, json!({ "card": "OWN_CARD" }));
    assert!(refused(&mut outsider, &own, json!({ "card": "OWN_CARD" })).contains("no card is kept"));

    // Its project sealed since, the workspace's card is behind the wall.
    let sealed = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": sealed }));
    for client in [&mut asker, &mut buyer] {
        assert!(refused(client, &ask, json!({})).contains("no card is kept"));
        allowed(client, &own, json!({ "card": "OWN_CARD" }));
    }
    h.hub.stop().await;
}

/// Under `parent`, as its helper.
fn helper_of(parent: &str) -> Value {
    json!({ "thread": parent, "as": "helper" })
}

/// Refused in the very words of an ask that is not there.
#[track_caller]
fn as_no_ask(client: &mut Client, ask: &str, extra: Value) {
    let said = refused(client, ask, extra.clone());
    assert!(said.contains("an approved `spend` naming it") && !said.contains(ask), "{extra}: {said}");
    assert_eq!(said, refused(client, NO_ASK, extra));
}

/// The owner's machine that fills, unlike `NODE`, which is away.
const FILLS: &str = "nod_01JD0000000000000000000041";

async fn machine_that_fills(h: &Hubbed) -> StandIn {
    machine_saying(h, FILLS, &[VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE]).await
}

/// One that fills every field it is sent, in a task of its own.
async fn fills_all(h: &Hubbed) {
    use pill_proto::wire::{HubFrame, NodeFrame, VaultCardFilled};
    let mut machine = machine_that_fills(h).await;
    tokio::spawn(async move {
        while let Ok(frame) = machine.next(std::time::Duration::from_secs(24 * 3600)).await {
            match frame {
                HubFrame::VaultCardFill(order) => machine.send(&NodeFrame::VaultCardFilled(VaultCardFilled { id: order.id.clone(), ok: true, error: None })).await,
                HubFrame::CreateThread(create) => machine.applied(&create.id).await,
                HubFrame::Settings(settings) => machine.applied(&settings.id).await,
                HubFrame::Tools(tools) => machine.applied(&tools.id).await,
                _ => {}
            }
        }
    });
}

/// The owner's machine `id`, connected, whose node says these of its own.
async fn machine_saying(h: &Hubbed, id: &str, says: &[&str]) -> StandIn {
    let key = format!("key-of-{id}");
    let mut member = h.client();
    if member.get("row", json!({ "kind": "node", "id": id }))["row"].is_null() {
        member.done("node.pair", json!({ "id": id, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(&key) }));
    }
    let address = format!("ws://{}", h.hub.node_address());
    let node = match StandIn::hello_full(&address, id, &key, None, false, &[&["durable_steer"][..], says].concat()).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let id = pill_proto::NodeId::parse(id).unwrap();
    said_connected_when(&h.hub, &id, pill_proto::vault::VAULT_CARD_FILL_FEATURE, |nodes| nodes.says(&id, pill_proto::vault::VAULT_CARD_FILL_FEATURE)).await;
    node
}

/// `TRAVEL_CARD`'s number typed on that machine for `thread`, on `ask`.
async fn typed_in(h: &Hubbed, machine: &mut StandIn, thread: &str, ask: &str, extra: Value) {
    let mut client = h.thread(thread);
    let mut args = json!({ "node": FILLS });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let ask = ask.to_owned();
    let mut asked = tokio::task::spawn_blocking(move || try_fill(&mut client, &ask, args));
    let (value, _, id) = tokio::select! {
        order = machine.until("the fill", fill_of) => order,
        said = &mut asked => panic!("sent no machine: {said:?}"),
    };
    assert_eq!(value, PAN);
    machine.send(&pill_proto::wire::NodeFrame::VaultCardFilled(pill_proto::wire::VaultCardFilled { id, ok: true, error: None })).await;
    asked.await.unwrap().expect("filled");
}

/// One yes pays for one checkout: the tab first filled, by whichever of the
/// project's threads, is the one tab. A call that fills nothing pins none:
/// one that names no tab, or a machine that is away or none of the owner's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spend_is_one_tabs_whichever_thread_fills_it() {
    let h = start_hub("vault-spend-tab").await;
    let project = h.client().created("project.create", json!({ "name": "Launch" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let mut machine = machine_that_fills(&h).await;
    let (asking, mut asker) = thread_in(&h, Some(&project), "Raise the purchase");
    let (buying, mut buyer) = thread_in(&h, Some(&project), "Make the purchase");
    let ask = raise_bills(&mut asker, vec![bill("hosting", "TRAVEL_CARD", 25000, "EUR"), bill("domain", "TRAVEL_CARD", 1000, "EUR")]);
    for part in ["hosting", "domain"] {
        answer(&h, &ask, part, "yes").await;
    }
    let on = |node: &str, target: Value| json!({ "part": "hosting", "node": node, "target": target });
    // Naming no tab, none is counted, however many.
    for target in [Value::Null, json!(""), json!("  ")] {
        for _ in 0..4 {
            assert!(refused(&mut buyer, &ask, on(FILLS, target.clone())).contains("name the tab it fills"));
        }
    }
    // Two on machines that fill nothing: neither counted, nor their tab
    // pinned.
    allowed(&mut buyer, &ask, on(NODE, json!("T9")));
    assert!(refused(&mut buyer, &ask, on("nod_01JD0000000000000000000031", json!("T8"))).contains(pill_hub::vault::NOT_A_MACHINE));

    typed_in(&h, &mut machine, &buying, &ask, on(FILLS, json!("T1"))).await;
    for client in [&mut asker, &mut buyer] {
        assert!(refused(client, &ask, on(FILLS, json!("T2"))).contains("the one tab"));
        assert!(refused(client, &ask, on(NODE, json!("T1"))).contains("the one tab"), "the same tab id on another machine");
    }
    // None of those counted: nine of the ten are left, for either thread.
    for n in 0..9 {
        typed_in(&h, &mut machine, if n % 2 == 0 { &asking } else { &buying }, &ask, on(FILLS, json!(" T1 "))).await;
    }
    for target in [json!("T1"), json!("T2"), Value::Null] {
        assert!(refused(&mut asker, &ask, on(FILLS, target)).contains("filled already"));
    }
    // Another part is another checkout.
    typed_in(&h, &mut machine, &asking, &ask, json!({ "part": "domain", "target": "T2" })).await;

    // Hidden, another tab's refusal is a card's not kept.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": false })).await.expect("hidden");
    let other = json!({ "part": "domain", "node": FILLS, "target": "T3" });
    assert!(refused(&mut buyer, &ask, other).contains("no card is kept"));
    machine.close().await;
    h.hub.stop().await;
}

/// A thread that asked and was archived since still handed its purchase on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_archived_askers_spend_is_still_its_projects() {
    let h = start_hub("vault-spend-archived").await;
    let mut member = h.client();
    let project = member.created("project.create", json!({ "name": "Launch" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (asked, mut asker) = thread_in(&h, Some(&project), "Raise the purchase");
    let ask = raise_choice_and_spend(&mut asker);
    choose(&h, &ask, "buy").await;
    answer(&h, &ask, "pay", "yes").await;
    drop(asker);
    member.done("thread.archive", json!({ "thread": asked }));
    let (_, mut buyer) = thread_in(&h, Some(&project), "Make the purchase");
    allowed(&mut buyer, &ask, json!({ "part": "pay", "amount_minor": 25000, "currency": "EUR" }));
    h.hub.stop().await;
}

/// An ask about another project's item is shown there, and one still open
/// moves with its item. What it approved goes to neither project's threads:
/// it is its asker's alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spend_never_follows_its_item_to_another_project() {
    let h = start_hub("vault-spend-item").await;
    let mut member = h.client();
    member.harness("a-harness");
    let p = member.created("project.create", json!({ "name": "Launch" }));
    let q = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (in_p, mut asker) = thread_in(&h, Some(&p), "Raise the purchase");
    let (_, mut sibling) = thread_in(&h, Some(&p), "Make the purchase");
    let (in_q, mut others) = thread_in(&h, Some(&q), "Another project's");
    let (at_home, mut home) = thread_in(&h, None, "Plan the week");
    let mut raised = |thread: &str| {
        let item = member.done("item.file", json!({ "project": p, "title": "Buy the plan" }))["output"]["item"].as_str().unwrap().to_owned();
        let parts = [spend("TRAVEL_CARD", 25000), json!({ "id": "why", "kind": "text", "question": "Which seat?" })];
        let raised = member.done("ask.raise", json!({ "title": "Pay for the plan", "context": "The plan is needed for the launch and is paid once.", "thread": thread, "item": item, "parts": parts }));
        let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
        assert_eq!(member.ask_row(&ask)["project"], p.as_str(), "the premise: in its item's project");
        (ask, item)
    };

    // Raised in it, then moved with its item while still open.
    let (ask, item) = raised(&in_p);
    answer(&h, &ask, "pay", "yes").await;
    allowed(&mut sibling, &ask, json!({}));
    h.client().done("item.move", json!({ "item": item, "project": q }));
    assert_eq!(h.client().ask_row(&ask)["project"], q.as_str(), "the premise: moved with it");
    for client in [&mut others, &mut sibling] {
        as_no_ask(client, &ask, json!({}));
    }
    allowed(&mut asker, &ask, json!({}));

    // Raised from elsewhere about its item.
    for (thread, client) in [(&in_q, &mut others), (&at_home, &mut home)] {
        let (ask, _) = raised(thread);
        answer(&h, &ask, "pay", "yes").await;
        as_no_ask(&mut sibling, &ask, json!({}));
        allowed(client, &ask, json!({}));
    }
    h.hub.stop().await;
}

/// An ask a thread may not see is none it may pay with, nor be told of: one
/// of its own sealed project's when it straddles the wall, one raised
/// outside projects under a sealed thread or by one that straddles, and one
/// of the owner's assistant.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ask_a_thread_does_not_see_is_no_ask_to_it() {
    let h = start_hub("vault-spend-unseen").await;
    let assistant = assistant_thread(&h);
    let mut member = h.client();
    let open = member.created("project.create", json!({ "name": "Launch" }));
    let sealed_project = member.created("project.create", json!({ "name": "A case" }));
    let sealed = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": sealed_project, "compartment": sealed }));
    h.save_card("TRAVEL_CARD").await;
    h.send("secret.save", json!({ "name": "OWN_CARD", "kind": "card", "value": CARD, "owner": format!("project:{sealed_project}") })).await.expect("kept");
    h.paired_away();
    let (outside, _) = thread_in(&h, Some(&open), "Plan the launch");
    let (inside, mut asker) = thread_in(&h, Some(&sealed_project), "Raise the purchase");
    let (_, mut sibling) = thread_in(&h, Some(&sealed_project), "Make the purchase");
    let (_, mut home) = thread_in(&h, None, "Plan the week");
    let straddler = member.created("thread.create", json!({ "project": sealed_project, "title": "Straddles", "parent": helper_of(&outside) }));
    let mut straddles = h.thread(&straddler);
    let helper = member.created("thread.create", json!({ "title": "Looks a thing up", "parent": helper_of(&inside) }));

    // The sealed project's own card, which the straddler's work reaches.
    let own = |extra: Value| {
        let mut args = json!({ "card": "OWN_CARD" });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        args
    };
    let ask = raise_bills(&mut asker, vec![spend("OWN_CARD", 25000)]);
    answer(&h, &ask, "pay", "yes").await;
    for extra in [json!({}), json!({ "part": "pay" }), json!({ "part": " " })] {
        as_no_ask(&mut straddles, &ask, own(extra));
    }
    allowed(&mut sibling, &ask, own(json!({})));

    // Outside projects by their rows alone, and not to be seen from Home.
    for thread in [&helper, &straddler, &assistant] {
        let raised = member.done("ask.raise", json!({ "title": "A question", "context": "Something to settle before the work goes on.", "thread": thread, "parts": [{ "id": "q", "kind": "text", "question": "Which one?" }] }));
        let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
        assert!(member.ask_row(&ask).get("project").is_none_or(Value::is_null), "the premise: in no project");
        as_no_ask(&mut home, &ask, json!({}));
    }
    h.hub.stop().await;
}

/// `thread` moved to `project`, or outside any.
fn moved(h: &Hubbed, thread: &str, project: Option<&str>) -> Client {
    let args = project.map_or_else(|| json!({ "thread": thread }), |project| json!({ "thread": thread, "project": project }));
    h.client().done("thread.move", args);
    h.thread(thread)
}

/// The owner's yes is to the project the spend was asked in, wherever its
/// asker goes after: moved to another project, or in from outside, the
/// asker keeps it and hands it to none of the threads it comes to. Moved
/// back, it is its project's again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spends_yes_never_moves_with_its_asker() {
    let h = start_hub("vault-spend-moved").await;
    let mut member = h.client();
    member.harness("a-harness");
    let p = member.created("project.create", json!({ "name": "Launch" }));
    let q = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (_, mut in_p) = thread_in(&h, Some(&p), "Launch work");
    let (_, mut in_q) = thread_in(&h, Some(&q), "Other work");
    // Open still, by its other part.
    let open = || vec![spend("TRAVEL_CARD", 25000), json!({ "id": "why", "kind": "text", "question": "Which seat?" })];
    let moved = |thread: &str, project: Option<&str>| moved(&h, thread, project);

    // From one project to another.
    let (asking, mut asker) = thread_in(&h, Some(&p), "Raise the purchase");
    let ask = raise_bills(&mut asker, open());
    answer(&h, &ask, "pay", "yes").await;
    allowed(&mut in_p, &ask, json!({}));
    let mut asker = moved(&asking, Some(&q));
    assert_eq!(member.ask_row(&ask)["project"], q.as_str(), "the premise: its ask went with it");
    for client in [&mut in_q, &mut in_p] {
        as_no_ask(client, &ask, json!({}));
        as_no_ask(client, &ask, json!({ "part": "pay", "amount_minor": 99999, "currency": "USD" }));
    }
    allowed(&mut asker, &ask, json!({}));
    moved(&asking, Some(&p));
    allowed(&mut in_p, &ask, json!({}));
    as_no_ask(&mut in_q, &ask, json!({}));

    // In from outside projects.
    let (asking, mut asker) = thread_in(&h, None, "Plan the week");
    let ask = raise_bills(&mut asker, open());
    answer(&h, &ask, "pay", "yes").await;
    let mut asker = moved(&asking, Some(&p));
    assert_eq!(member.ask_row(&ask)["project"], p.as_str(), "the premise: its ask went with it");
    as_no_ask(&mut in_p, &ask, json!({}));
    allowed(&mut asker, &ask, json!({}));

    // In from outside, to the project whose item it had asked about.
    let (asking, _) = thread_in(&h, None, "Plan the month");
    let item = member.done("item.file", json!({ "project": p, "title": "Buy the plan" }))["output"]["item"].as_str().unwrap().to_owned();
    let raised = member.done("ask.raise", json!({ "title": "Pay for the plan", "context": "The plan is needed for the launch and is paid once.", "thread": asking, "item": item, "parts": [spend("TRAVEL_CARD", 25000)] }));
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    answer(&h, &ask, "pay", "yes").await;
    assert_eq!(member.ask_row(&ask)["project"], p.as_str(), "the premise: in its item's project all along");
    as_no_ask(&mut in_p, &ask, json!({}));
    let mut asker = moved(&asking, Some(&p));
    as_no_ask(&mut in_p, &ask, json!({}));
    allowed(&mut asker, &ask, json!({}));
    h.hub.stop().await;
}

/// A spend no thread asked for is its project's, and is nobody's once its
/// item takes the ask to another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projects_own_spend_is_not_the_next_projects() {
    let h = start_hub("vault-spend-threadless").await;
    let mut member = h.client();
    let p = member.created("project.create", json!({ "name": "Launch" }));
    let q = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (_, mut in_p) = thread_in(&h, Some(&p), "Launch work");
    let (_, mut in_q) = thread_in(&h, Some(&q), "Other work");
    let item = member.done("item.file", json!({ "project": p, "title": "Buy the plan" }))["output"]["item"].as_str().unwrap().to_owned();
    let parts = [spend("TRAVEL_CARD", 25000), json!({ "id": "why", "kind": "text", "question": "Which seat?" })];
    let raised = member.done("ask.raise", json!({ "title": "Pay for the plan", "context": "The plan is needed for the launch and is paid once.", "item": item, "parts": parts }));
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    assert!(member.ask_row(&ask).get("thread").is_none_or(Value::is_null), "the premise: no thread asked");
    answer(&h, &ask, "pay", "yes").await;
    allowed(&mut in_p, &ask, json!({}));
    as_no_ask(&mut in_q, &ask, json!({}));
    member.done("item.move", json!({ "item": item, "project": q }));
    assert_eq!(member.ask_row(&ask)["project"], q.as_str(), "the premise: moved with it");
    for client in [&mut in_q, &mut in_p] {
        as_no_ask(client, &ask, json!({}));
    }
    h.hub.stop().await;
}

/// The yes to `ask`'s first part as a hub from before `approved_for` kept it:
/// it does not say whose it is. `until`: when the spend itself ends, in place
/// of four hours from the yes.
fn as_kept_before(h: &Hubbed, ask: &str, until: Option<i64>) {
    let raw = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
    raw.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(raw.execute("UPDATE r_ask SET body = json_remove(body, '$.parts[0].answer.approved_for') WHERE id = ?1 AND json_extract(body, '$.parts[0].answer.approved_for') IS NOT NULL", [ask]).unwrap(), 1, "the premise: it said");
    if let Some(until) = until {
        assert_eq!(raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec.expires_at', ?1) WHERE id = ?2", rusqlite::params![until, ask]).unwrap(), 1);
    }
}

/// A yes that does not say whose threads it is for is its asker's alone:
/// neither its project's own threads nor those its asker comes to pay on it,
/// open or answered, however long it holds. With no asker, it is nobody's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_from_before_it_said_whose_is_its_askers_alone() {
    let h = start_hub("vault-spend-unsaid").await;
    let mut member = h.client();
    member.harness("a-harness");
    let p = member.created("project.create", json!({ "name": "Launch" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (_, mut in_p) = thread_in(&h, Some(&p), "Launch work");
    let mut raised = |thread: Option<&str>, open: bool| {
        let item = member.done("item.file", json!({ "project": p, "title": "Buy the plan" }))["output"]["item"].as_str().unwrap().to_owned();
        let mut parts = vec![spend("TRAVEL_CARD", 25000)];
        if open {
            parts.push(json!({ "id": "why", "kind": "text", "question": "Which seat?" }));
        }
        let mut args = json!({ "title": "Pay for the plan", "context": "The plan is needed for the launch and is paid once.", "item": item, "parts": parts });
        if let Some(thread) = thread {
            args["thread"] = json!(thread);
        }
        let raised = member.done("ask.raise", args);
        raised["output"]["ask"]["id"].as_str().unwrap().to_owned()
    };

    // Its own project's thread asked.
    let (asking, mut asker) = thread_in(&h, Some(&p), "Raise the purchase");
    let ask = raised(Some(&asking), false);
    answer(&h, &ask, "pay", "yes").await;
    allowed(&mut in_p, &ask, json!({}));
    as_kept_before(&h, &ask, None);
    as_no_ask(&mut in_p, &ask, json!({}));
    allowed(&mut asker, &ask, json!({}));

    // No thread did.
    let ask = raised(None, false);
    answer(&h, &ask, "pay", "yes").await;
    as_kept_before(&h, &ask, None);
    as_no_ask(&mut in_p, &ask, json!({}));

    // One outside projects did, about the project's item, and moved in: its
    // ask was there all along, so nothing places it again.
    for (open, until) in [(true, None), (false, None), (false, Some(T0 + 24 * 60 * 60_000))] {
        let (asking, _) = thread_in(&h, None, "Plan the week");
        let ask = raised(Some(&asking), open);
        answer(&h, &ask, "pay", "yes").await;
        as_kept_before(&h, &ask, until);
        assert_eq!(h.client().ask_row(&ask)["state"], if open { "open" } else { "answered" }, "the premise");
        let mut asker = moved(&h, &asking, Some(&p));
        assert_eq!(h.client().ask_row(&ask)["project"], p.as_str(), "the premise: where it was");
        if until.is_some() {
            h.clock.advance(5 * 60 * 60_000);
        }
        as_no_ask(&mut in_p, &ask, json!({}));
        as_no_ask(&mut in_p, &ask, json!({ "part": "pay", "amount_minor": 25000, "currency": "EUR" }));
        allowed(&mut asker, &ask, json!({}));
    }
    h.hub.stop().await;
}

/// An answered ask stays in its project when its asker leaves it: what it
/// approved is then its asker's alone, there and where the asker went.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answered_spend_is_not_its_projects_once_its_asker_left() {
    let h = start_hub("vault-spend-left").await;
    let mut member = h.client();
    let p = member.created("project.create", json!({ "name": "Launch" }));
    let q = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    let (_, mut in_p) = thread_in(&h, Some(&p), "Launch work");
    let (_, mut in_q) = thread_in(&h, Some(&q), "Other work");
    let (asking, mut asker) = thread_in(&h, Some(&p), "Raise the purchase");
    let ask = raise_bills(&mut asker, vec![spend("TRAVEL_CARD", 25000)]);
    answer(&h, &ask, "pay", "yes").await;
    allowed(&mut in_p, &ask, json!({}));
    let mut asker = moved(&h, &asking, Some(&q));
    let row = member.ask_row(&ask);
    assert_eq!((row["state"].as_str(), row["project"].as_str()), (Some("answered"), Some(p.as_str())), "the premise: it stayed");
    assert_eq!(row["parts"][0]["answer"]["approved_for"], json!({ "kind": "project", "project": p }), "the premise: given for its first project");
    for client in [&mut in_p, &mut in_q] {
        as_no_ask(client, &ask, json!({}));
    }
    allowed(&mut asker, &ask, json!({}));
    h.hub.stop().await;
}

/// Two hubs in one process, the second's clock five hours on: past the lapse
/// of all the first one's approvals were used for.
async fn hubs_hours_apart(name: &str) -> (Hubbed, Hubbed) {
    let (still, ahead) = (start_hub(&format!("{name}-still")).await, start_hub(&format!("{name}-ahead")).await);
    ahead.clock.advance(5 * 60 * 60_000);
    (still, ahead)
}

/// A spend filled ten times stays used up, whatever another hub's clock
/// lets go of; and that hub's own spends have all their fills.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_hubs_clock_never_gives_a_spend_back_its_fills() {
    async fn approved(h: &Hubbed) -> (Client, String) {
        let mut worker = worker_of(h).await;
        fills_all(h).await;
        let ask = raise_bills(&mut worker, vec![bill("hosting", "TRAVEL_CARD", 25000, "EUR")]);
        answer(h, &ask, "hosting", "yes").await;
        (worker, ask)
    }
    let (still, ahead) = hubs_hours_apart("vault-fills").await;
    let (mut worker, ask) = approved(&still).await;
    let (mut other, other_ask) = approved(&ahead).await;
    for _ in 0..10 {
        made(&mut worker, &ask, json!({}));
    }
    assert!(refused(&mut worker, &ask, json!({})).contains("filled already"));
    for _ in 0..10 {
        made(&mut other, &other_ask, json!({}));
        assert!(refused(&mut worker, &ask, json!({})).contains("filled already"));
    }
    assert!(refused(&mut other, &other_ask, json!({})).contains("filled already"));
    still.hub.stop().await;
    ahead.hub.stop().await;
}

/// So does a login used ten times on one yes: its code is given no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_hubs_clock_never_gives_a_login_back_its_uses() {
    /// A login with a TOTP key of its own, whose code is a use of it.
    async fn approved(h: &Hubbed) -> (Client, String) {
        let login = json!({ "username": "me", "password": "hunter2-correct", "urls": ["https://example.com"], "totp_uri": format!("otpauth://totp/Example:me?secret={SEED}&issuer=Example") });
        h.send("secret.save", json!({ "name": "SITE_LOGIN", "kind": "password", "value": login.to_string() })).await.expect("kept");
        let mut worker = worker_of(h).await;
        let ask = raise_parts(&mut worker, vec![json!({ "id": "go", "kind": "approve", "action": "Use `SITE_LOGIN`.", "does": "Signs in once.", "where": "example.com", "undo": "Sign out." })], false);
        answer(h, &ask, "go", "yes").await;
        (worker, ask)
    }
    fn code(worker: &mut Client, ask: &str) -> Result<Value, Value> {
        worker.cmd("secret.totp_code", json!({ "name": "SITE_LOGIN", "ask": ask }))
    }
    #[track_caller]
    fn used_up(worker: &mut Client, ask: &str) {
        let said = code(worker, ask).expect_err("used up").to_string();
        assert!(said.contains("used already"), "{said}");
    }
    let (still, ahead) = hubs_hours_apart("vault-uses").await;
    let (mut worker, ask) = approved(&still).await;
    let (mut other, other_ask) = approved(&ahead).await;
    for _ in 0..10 {
        code(&mut worker, &ask).expect("a code");
    }
    used_up(&mut worker, &ask);
    for _ in 0..10 {
        code(&mut other, &other_ask).expect("a code");
        used_up(&mut worker, &ask);
    }
    used_up(&mut other, &other_ask);
    still.hub.stop().await;
    ahead.hub.stop().await;
}

// ------------------------- a fill counted only once a machine filled it

/// A card and a login, each approved for `thread` on its own ask, for fills
/// with no Vault password on: the command, its fill on `node`'s tab
/// `target`, and what an eleventh is refused with. `n` tells one call's asks
/// from another's: the same ask raised twice is one ask.
async fn approved_fills(h: &Hubbed, thread: &str, n: i64) -> Vec<(&'static str, FillOn, &'static str)> {
    let login = json!({ "username": "me", "password": "hunter2-correct", "urls": ["https://example.com"] });
    h.send("secret.save", json!({ "name": "SITE_LOGIN", "kind": "password", "value": login.to_string(), "replace": true })).await.expect("kept");
    let mut worker = h.thread(thread);
    let paid = raise_bills(&mut worker, vec![spend("TRAVEL_CARD", 25000 + n)]);
    answer(h, &paid, "pay", "yes").await;
    let signed_in = raise_parts(&mut worker, vec![json!({ "id": "go", "kind": "approve", "action": "Use `SITE_LOGIN`.", "does": format!("Signs in, number {n}."), "where": "example.com", "undo": "Sign out." })], false);
    answer(h, &signed_in, "go", "yes").await;
    vec![
        ("secret.card_fill", Box::new(move |node: &str, target: &str| json!({ "card": "TRAVEL_CARD", "field": "card_number", "ask": paid, "node": node, "target": target })), "filled already"),
        ("secret.login_fill", Box::new(move |node: &str, target: &str| json!({ "login": "SITE_LOGIN", "field": "password", "ask": signed_in, "node": node, "target": target })), "used already"),
    ]
}

/// A project's thread, with `TRAVEL_CARD` kept and `NODE` paired.
async fn buyer(h: &Hubbed) -> String {
    let project = h.client().created("project.create", json!({ "name": "Launch" }));
    h.save_card("TRAVEL_CARD").await;
    h.paired_away();
    thread_in(h, Some(&project), "Make the purchase").0
}

/// The host of the frame a fill is for reaches the machine under its own
/// name, a card's fill and a login's, and is answered. A machine whose node
/// would pass it over, and might fill another frame, is sent no such fill,
/// and none is counted; one that names no frame goes to it as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fill_names_its_frame_only_to_a_machine_that_reads_it() {
    const OLDER: &str = "nod_01JD0000000000000000000042";
    let h = start_hub("vault-frame-host").await;
    let thread = buyer(&h).await;
    let mut machine = machine_that_fills(&h).await;
    let mut older = machine_saying(&h, OLDER, &[VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE]).await;
    let framed = |mut args: Value, frame: &str| {
        args["frame"] = json!(frame);
        args
    };
    for (name, fill, _) in approved_fills(&h, &thread, 1).await {
        // Refused by the older, however often: nothing is taken by it.
        for n in 0..12 {
            let refused = begun(h.thread(&thread), &mut older, name, framed(fill(OLDER, &format!("T{n}")), "js.chargebee.com")).await.err().expect("never sent");
            assert!(refused.contains("cannot target a cross-origin frame yet: update it"), "{name}: {refused}");
        }
        let one = begun(h.thread(&thread), &mut machine, name, framed(fill(FILLS, "T1"), "js.chargebee.com")).await.expect("sent");
        assert_eq!(one.frame_host.as_deref(), Some("js.chargebee.com"), "{name}");
        one.settled(&mut machine, None).await.expect("filled");
    }
    // Naming none, or nothing, the older fills it.
    for (name, fill, _) in approved_fills(&h, &thread, 2).await {
        for args in [fill(OLDER, "T1"), framed(fill(OLDER, "T1"), "  ")] {
            let one = begun(h.thread(&thread), &mut older, name, args).await.expect("sent");
            assert_eq!(one.frame_host, None, "{name}");
            one.settled(&mut older, None).await.expect("filled");
        }
    }
    older.close().await;
    machine.close().await;
    h.hub.stop().await;
}

/// A fill known to have put nothing in a page (no tab named, its machine
/// away, or none of the owner's, or one that refused it first) takes nothing
/// of its approval: none of its ten, none of its five minutes, no tab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fill_that_fills_nothing_leaves_its_approval_whole() {
    let h = start_hub("vault-unfilled").await;
    let thread = buyer(&h).await;
    let mut machine = machine_that_fills(&h).await;
    let fills = approved_fills(&h, &thread, 1).await;
    for &(name, ref fill, _) in &fills {
        for n in 0..4 {
            for (to, target, why) in [(NODE, format!("T{n}"), "is away"), ("nod_01JD0000000000000000000031", format!("T{n}"), "only on a machine of the owner's"), (FILLS, " ".into(), "name the tab it fills")] {
                let refused = begun(h.thread(&thread), &mut machine, name, fill(to, &target)).await.err().expect("sent nowhere");
                assert!(refused.contains(why), "{name}: {refused}");
            }
            let one = begun(h.thread(&thread), &mut machine, name, fill(FILLS, &format!("T{n}"))).await.expect("sent, in whichever tab");
            assert!(one.settled(&mut machine, Some(NO_FIELD)).await.unwrap_err().contains("no_field"));
        }
    }
    // Past the five minutes any of those would have begun.
    h.clock.advance(6 * 60_000);
    for &(name, ref fill, used_up) in &fills {
        for n in 0..10 {
            let one = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.unwrap_or_else(|why| panic!("{name} {n}: {why}"));
            one.settled(&mut machine, None).await.expect("filled");
        }
        let refused = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.err().expect("the eleventh");
        assert!(refused.contains(used_up), "{name}: {refused}");
    }
    machine.close().await;
    h.hub.stop().await;
}

/// One use of an approval is counted, in `T1`: a spend's in no other tab (a
/// login's approval is held to none), and nine more are all it gives.
async fn counted_once(h: &Hubbed, machine: &mut StandIn, thread: &str, (name, fill, used_up): &(&'static str, FillOn, &'static str)) {
    if *name == "secret.card_fill" {
        let elsewhere = begun(h.thread(thread), machine, name, fill(FILLS, "T2")).await.err().expect("T1's");
        assert!(elsewhere.contains("the one tab"), "{elsewhere}");
    }
    for n in 0..9 {
        // The same tab, however its id is written.
        let one = begun(h.thread(thread), machine, name, fill(FILLS, if n % 2 == 0 { "t1" } else { "T1" })).await.unwrap_or_else(|why| panic!("{name} {n}: {why}"));
        one.settled(machine, None).await.expect("filled");
    }
    let refused = begun(h.thread(thread), machine, name, fill(FILLS, "T1")).await.err().expect("ten in all");
    assert!(refused.contains(used_up), "{name}: {refused}");
}

/// A fill a page may have read counts as one made, whatever the machine says
/// of it, and when it says nothing: one of its approval's ten, its five
/// minutes begun, a spend's tab the one tab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fill_a_page_may_have_read_counts_against_its_approval() {
    let h = start_hub("vault-maybe-read").await;
    let thread = buyer(&h).await;
    let mut machine = machine_that_fills(&h).await;
    let mut unanswered = Vec::new();
    for approved in approved_fills(&h, &thread, 100).await {
        unanswered.push((begun(h.thread(&thread), &mut machine, approved.0, (approved.1)(FILLS, "T1")).await.expect("sent"), approved));
    }
    for (n, error) in MAYBE_READ.into_iter().enumerate() {
        for approved in approved_fills(&h, &thread, n as i64).await {
            let one = begun(h.thread(&thread), &mut machine, approved.0, (approved.1)(FILLS, "T1")).await.expect("sent");
            assert!(one.answered(&mut machine, false, error).await.unwrap_err().contains("the field was not filled"), "{error:?}");
            counted_once(&h, &mut machine, &thread, &approved).await;
        }
    }
    for (one, approved) in unanswered {
        let told = one.unanswered().await;
        assert!(told.contains("the machine did not answer"), "{told}");
        counted_once(&h, &mut machine, &thread, &approved).await;
    }
    // Its five minutes are over, though none of it was filled.
    for (name, fill, used_up) in approved_fills(&h, &thread, 101).await {
        let one = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.expect("sent");
        assert!(one.answered(&mut machine, false, MAYBE_READ[0]).await.is_err());
        h.clock.advance(5 * 60_000 + 1);
        let refused = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.err().expect("over");
        assert!(refused.contains(used_up), "{name}: {refused}");
    }
    machine.close().await;
    h.hub.stop().await;
}

/// A machine's refusals before anything is typed are given back thirty times,
/// in whichever tab; the next is counted, so no page is probed without end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refusals_before_anything_is_typed_are_given_back_thirty_times() {
    let h = start_hub("vault-refusals").await;
    let thread = buyer(&h).await;
    let mut machine = machine_that_fills(&h).await;
    for approved in approved_fills(&h, &thread, 1).await {
        for n in 0..=30 {
            let target = if n == 30 { "T1".to_owned() } else { format!("P{n}") };
            let one = begun(h.thread(&thread), &mut machine, approved.0, (approved.1)(FILLS, &target)).await.unwrap_or_else(|why| panic!("{n}: {why}"));
            assert!(one.settled(&mut machine, Some(NO_FIELD)).await.is_err());
        }
        counted_once(&h, &mut machine, &thread, &approved).await;
    }
    machine.close().await;
    h.hub.stop().await;
}

/// What a fill took of its approval, and what it was given back, are the same
/// after the hub starts again: thirty refusals in all, and a page that may
/// have read the value still the one tab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_gives_no_refusal_or_tab_back() {
    let h = start_hub("vault-refusals-restart").await;
    let thread = buyer(&h).await;
    let fills = approved_fills(&h, &thread, 1).await;
    let mut h = h;
    for tried in [0..18, 18..30] {
        let mut machine = machine_that_fills(&h).await;
        for &(name, ref fill, _) in &fills {
            for n in tried.clone() {
                let one = begun(h.thread(&thread), &mut machine, name, fill(FILLS, &format!("P{n}"))).await.unwrap_or_else(|why| panic!("{name} {n}: {why}"));
                assert!(one.settled(&mut machine, Some(NO_FIELD)).await.is_err());
            }
        }
        machine.close().await;
        h = h.again(|_| {}).await;
    }
    let mut machine = machine_that_fills(&h).await;
    for (name, fill, _) in &fills {
        let one = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.expect("none counted yet");
        assert!(one.settled(&mut machine, Some(NO_FIELD)).await.is_err());
    }
    machine.close().await;
    let h = h.again(|_| {}).await;
    let mut machine = machine_that_fills(&h).await;
    for approved in &fills {
        counted_once(&h, &mut machine, &thread, approved).await;
    }
    machine.close().await;
    h.hub.stop().await;
}

/// Fills under way count with those made, and a spend's hold its tab: never
/// two tabs at once, nor an eleventh; each that fills nothing gives its
/// place back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fills_under_way_hold_their_approvals_tab_and_count() {
    let h = start_hub("vault-under-way").await;
    let thread = buyer(&h).await;
    let mut machine = machine_that_fills(&h).await;
    for (name, fill, _) in approved_fills(&h, &thread, 1).await {
        let card = name == "secret.card_fill";
        let first = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.expect("sent");
        if card {
            assert!(begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T2")).await.err().expect("T1's now").contains("the one tab"));
        }
        assert!(first.settled(&mut machine, Some(NO_FIELD)).await.is_err());
        begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T2")).await.expect("T1 filled nothing").settled(&mut machine, None).await.expect("filled");
        if card {
            assert!(begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T1")).await.err().expect("T2's for good").contains("the one tab"));
        }

        let mut under_way = Vec::new();
        for _ in 0..9 {
            under_way.push(begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T2")).await.expect("ten in all"));
        }
        let refused = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T2")).await.err().expect("an eleventh");
        assert!(refused.contains("being filled now, try again"), "{name}: {refused}");
        assert!(under_way.remove(0).settled(&mut machine, Some(NO_FIELD)).await.is_err());
        under_way.push(begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T2")).await.expect("one filled nothing"));
        // Hidden, another tab's refusal, and one too many's, is that of one
        // not kept.
        let secret = if card { "TRAVEL_CARD" } else { "SITE_LOGIN" };
        h.send("secret.set_policy", json!({ "secret": secret, "allow_projects_list": false })).await.expect("hidden");
        for target in ["T1", "T2"] {
            let refused = begun(h.thread(&thread), &mut machine, name, fill(FILLS, target)).await.err().expect("refused");
            assert!(refused.contains("is kept under") && !refused.contains("being filled") && !refused.contains("the one tab"), "{name} {target}: {refused}");
        }
        for one in under_way {
            one.settled(&mut machine, None).await.expect("filled, though another was refused meanwhile");
        }
        let refused = begun(h.thread(&thread), &mut machine, name, fill(FILLS, "T2")).await.err().expect("ten were filled");
        assert!(refused.contains("is kept under"), "{name}: {refused}");
    }
    machine.close().await;
    h.hub.stop().await;
}
