//! PC-2 N3d: a card's share answered on a one-use end-to-end encrypted
//! form (`secret.intake_link`, `mode: card_approve`), end to end on a
//! running hub. The asking thread, or the owner's Assistant for another's
//! ask, makes a link to it; never a contact's conversation, a sealed
//! compartment's work, or a hub with cards off. The form shows the share as
//! it stands now, in the hub's own words; an answer that is not one leaves
//! the link good; one that is, is the member's own, with its password bound
//! to it (as `cards.approve` binds it); and the link goes with the first
//! answer, given here or in the app, taken back, or the ask withdrawn.
//!
//! Run with `cargo test -p pill-hub --test vault card_approve::`.

use crate::cards_tools::*;
use crate::common;

use common::*;
use pill_hub::secret_intake::{Intake, EXPIRED, HANDLED};
use pill_hub::ManualClock;
use pill_proto::vault::{SecretIntake, SecretIntakeMode, SecretIntakeReply, SecretIntakeSpec};
use pill_proto::*;
use serde_json::{json, Value};

const PASSWORD: &str = "open sesame";

/// A placeholder for `ask`'s share's link, made by `actor`: all it is given.
async fn made(s: &Started, actor: Actor, ask: &str) -> Result<(Applied, String), String> {
    let made = s.hub.way.send(actor, None, "secret.intake_link", json!({ "mode": "card_approve", "ask": ask }), vec![]).await.map_err(|why| format!("{why:?}"))?;
    let Output::SecretIntakeLink { url, .. } = &made.output else { panic!("{:?}", made.output) };
    let id = url.strip_prefix("[[pill:card-approve:").and_then(|rest| rest.strip_suffix("]]")).unwrap_or_else(|| panic!("no placeholder: {url}")).to_owned();
    assert!(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()), "{url}");
    Ok((made, id))
}

fn keys_db(s: &Started) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(s.hub.config.data.join("keys.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db
}

/// What a placeholder's row is kept under (`cards::approve_link::row_of`).
fn row_of(id: &str) -> String {
    pill_hub::keys::digest(&format!("card-approve-placeholder:{id}"))
}

/// The token of a link to `ask`'s share, as the owner has it: made for the
/// placeholder `actor` was given, as the hub makes one on the way to his
/// chat (`channels::card_approve_link` holds that way itself).
async fn link(s: &Started, actor: Actor, ask: &str) -> Result<String, String> {
    let (_, id) = made(s, actor, ask).await?;
    let token = format!("sit_{}{}{}{}", rand_id(), rand_id(), rand_id(), rand_id());
    let put = keys_db(s).execute("INSERT INTO secret_intake_token (digest, spec, made_at, expires_at, minter) SELECT ?1, spec, made_at, expires_at, 'card-approve' FROM secret_intake_token WHERE digest = ?2", [pill_hub::keys::digest(&token), row_of(&id)]).unwrap();
    assert_eq!(put, 1, "the placeholder is kept");
    Ok(token)
}

fn by(thread: &ThreadId) -> Actor {
    Actor::Thread { thread: thread.clone() }
}

fn intake(s: &Started) -> Intake {
    Intake::new(s.hub.way.clone())
}

async fn look(form: &Intake, token: &str) -> SecretIntakeReply {
    form.answer(SecretIntake::GetSpec { token: token.to_owned(), hub_key: None }, None).await
}

async fn shown(form: &Intake, token: &str) -> SecretIntakeSpec {
    let got = look(form, token).await;
    got.spec.unwrap_or_else(|| panic!("no spec: {:?}", got.error))
}

async fn send(form: &Intake, token: &str, payload: Value) -> SecretIntakeReply {
    form.answer(SecretIntake::Submit { token: token.to_owned(), hub_key: None, label: None, payload, deny: false, use_recovery_key: false }, None).await
}

fn choice(id: &str) -> Value {
    json!({ "choice": id })
}

fn with_password(id: &str, password: &str) -> Value {
    json!({ "choice": id, "password": password })
}

/// The answer the ask's share has: its option, whose, and through what.
async fn given(s: &Started, ask: &str) -> Option<(Vec<String>, Option<MemberId>, String)> {
    let answer = ask_row(s, ask).await.parts[0].answer.clone()?;
    let pill_proto::ask::AnswerValue::Chosen { options } = answer.value else { panic!("{:?}", answer.value) };
    Some((options, answer.by, answer.through))
}

/// A project's worker with a share asked for.
async fn waiting(name: &str) -> (Started, ProjectId, ThreadId, String) {
    let s = start(name).await;
    let atlas = project(&s, "Atlas").await;
    let worker = thread(&s, Some(&atlas), "Worker").await;
    let ask = asked(&s, &worker, "card_create", stat("Payroll")).await;
    (s, atlas, worker, ask)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_is_approved_on_its_form_with_a_password_only_the_member_has() {
    let (s, _, worker, ask) = waiting("card-form-password").await;
    let token = link(&s, by(&worker), &ask).await.unwrap();
    let form = intake(&s);
    let spec = shown(&form, &token).await;
    assert_eq!((spec.mode, spec.requester.as_str(), spec.expires_at), (SecretIntakeMode::CardApprove, "Worker", T0 + 900_000));
    let card = spec.card.expect("the share");
    assert_eq!((card.title.as_str(), card.kind.as_str(), card.expires_in_days, card.expires_label.as_str()), ("Payroll", "stat", Some(7), "In 7 days"));
    assert_eq!((card.password, card.replaces_yours, card.preview_hidden, card.already_public), (None, false, false, false));
    let options: Vec<(&str, &str)> = card.options.iter().map(|option| (option.id.as_str(), option.label.as_str())).collect();
    assert_eq!(options, [("allow_once", "Allow once"), ("always", "Always in project"), ("in_app_only", "Keep in-app"), ("decline", "Decline")]);

    let kept = send(&form, &token, with_password("allow_once", PASSWORD)).await;
    assert!(kept.ok, "{kept:?}");
    assert!(!serde_json::to_string(&kept).unwrap().contains(PASSWORD), "never said back");
    let kept = kept.kept.unwrap();
    assert_eq!((kept.label.as_deref(), kept.denied, kept.meta), (Some("Payroll"), false, Some(json!({ "choice": "allow_once", "password_set": true }))));
    // His own answer, as one given in the app.
    assert_eq!(given(&s, &ask).await, Some((vec!["allow_once".into()], Some(s.owner.clone()), "a secret form".into())));
    // Spent, for a look and for another answer.
    assert_eq!(look(&form, &token).await.error.as_deref(), Some(EXPIRED));
    assert_eq!(send(&form, &token, choice("decline")).await.error.as_deref(), Some(EXPIRED));

    // The agent takes the answer up: the link opens with that password, which it is not told.
    let made = call(&s, &worker, "card_create", merge(stat("Payroll"), json!({ "approval": ask }))).await.unwrap();
    assert_eq!((&made["card"]["visibility"], &made["card"]["password"]), (&json!("public_link"), &json!(true)), "{made}");
    assert!(!made.to_string().contains(PASSWORD) && made["note"].as_str().unwrap().contains("The member set this link's password"), "{made}");
    assert!(opens_with(&s, made["card"]["id"].as_str().unwrap(), PASSWORD));
}

/// Whatever is wrong with an answer is said with the link still good, and
/// nothing of the ask changed; the password's rule is the card's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_is_not_one_leaves_the_link_good() {
    let s = start("card-form-typo").await;
    // Home work: *Always* is not offered, so not taken.
    let home = thread(&s, None, "Home worker").await;
    let ask = asked(&s, &home, "card_create", stat("Plan")).await;
    let token = link(&s, by(&home), &ask).await.unwrap();
    let form = intake(&s);
    assert_eq!(shown(&form, &token).await.card.unwrap().options.iter().map(|option| option.id.clone()).collect::<Vec<_>>(), ["allow_once", "in_app_only", "decline"]);
    let long = "x".repeat(257);
    let wrong = [
        (with_password("allow_once", "short"), "at least 6"),
        (with_password("allow_once", "        "), "only spaces"),
        (with_password("allow_once", &long), "at most 256"),
        (with_password("in_app_only", PASSWORD), "only with an answer that allows"),
        (with_password("decline", PASSWORD), "only with an answer that allows"),
        (choice("always"), "does not take that answer"),
        (choice("yes"), "does not take that answer"),
        (json!({}), "choose one"),
        (json!("allow_once"), "choose one"),
        (Value::Null, "choose one"),
        (json!({ "choice": "allow_once", "password": 123456 }), "choose one"),
        (json!({ "choice": "allow_once", "no_expiry": true }), "choose one"),
    ];
    for (payload, why) in wrong {
        let got = send(&form, &token, payload.clone()).await;
        assert!(!got.ok && got.kept.is_none() && got.error.as_deref().is_some_and(|said| said.contains(why)), "{payload}: {got:?}");
        assert!(got.spec.is_some_and(|spec| spec.card.is_some()), "{payload}: said that the link is still good");
        assert_eq!(given(&s, &ask).await, None, "{payload}");
    }
    // A form that says no beside a yes is not taken for one.
    let both = form.answer(SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload: choice("allow_once"), deny: true, use_recovery_key: false }, None).await;
    assert!(!both.ok && both.spec.is_some(), "{both:?}");
    // Six characters are enough, and 256 are not too many: neither is the Vault password's rule.
    let kept = send(&form, &token, with_password("allow_once", "sixsix")).await;
    assert!(kept.ok, "{kept:?}");
    let made = call(&s, &home, "card_create", merge(stat("Plan"), json!({ "approval": ask }))).await.unwrap();
    assert!(opens_with(&s, made["card"]["id"].as_str().unwrap(), "sixsix"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_other_answer_counts_as_the_one_given_in_the_app() {
    let (s, atlas, worker, ask) = waiting("card-form-answers").await;
    let form = intake(&s);
    // Declined, with an empty password as none.
    let token = link(&s, by(&worker), &ask).await.unwrap();
    let kept = send(&form, &token, with_password("decline", "")).await.kept.expect("declined");
    assert_eq!((kept.denied, kept.meta), (true, Some(json!({ "choice": "decline", "password_set": false }))));
    assert!(call(&s, &worker, "card_create", merge(stat("Payroll"), json!({ "approval": ask }))).await.unwrap_err().contains("declined"));
    // Allowed with no password: a link with none.
    let ask = asked(&s, &worker, "card_create", stat("Bonus")).await;
    let token = link(&s, by(&worker), &ask).await.unwrap();
    assert!(send(&form, &token, choice("allow_once")).await.ok);
    let made = call(&s, &worker, "card_create", merge(stat("Bonus"), json!({ "approval": ask }))).await.unwrap();
    assert_eq!((&made["card"]["visibility"], &made["card"]["password"]), (&json!("public_link"), &json!(false)), "{made}");
    // Always, with a password: his blanket approval, until he takes it back (`always_back`).
    let ask = asked(&s, &worker, "card_create", stat("Q3")).await;
    let token = link(&s, by(&worker), &ask).await.unwrap();
    assert!(send(&form, &token, with_password("always", PASSWORD)).await.ok);
    assert!(!blanket_on(&s, &atlas).await, "only as the agent takes it up");
    let made = call(&s, &worker, "card_create", merge(stat("Q3"), json!({ "approval": ask }))).await.unwrap();
    assert!(opens_with(&s, made["card"]["id"].as_str().unwrap(), PASSWORD));
    assert!(blanket_on(&s, &atlas).await);
    take_back(&s, &ask).await;
    let mut off = false;
    for _ in 0..200 {
        off = !blanket_on(&s, &atlas).await;
        if off {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(off, "taken back, it is off again");
}

/// A change to a link that is out: the form says so; a no leaves it out, and
/// keeping the card in Pill takes it down from the answer itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn keep_in_app_on_the_form_takes_a_live_link_down_and_decline_leaves_it() {
    let clock = std::sync::Arc::new(ManualClock::at(T0));
    let s = start_on("card-form-live", clock.clone()).await;
    let atlas = project(&s, "Atlas").await;
    let worker = thread(&s, Some(&atlas), "Worker").await;
    blanket(&s, &atlas).await;
    let made = call(&s, &worker, "card_create", merge(stat("Payroll"), json!({ "password": "hunter22" }))).await.unwrap();
    let card = made["card"]["id"].as_str().unwrap().to_owned();
    let form = intake(&s);
    let change = json!({ "card": card, "no_expiry": true });
    let ask = asked(&s, &worker, "card_update", change.clone()).await;
    let token = link(&s, by(&worker), &ask).await.unwrap();
    let said = shown(&form, &token).await.card.unwrap();
    assert!(said.already_public);
    assert_eq!((said.password, said.preview_hidden, said.expires_in_days, said.expires_label.as_str()), (Some(pill_proto::cards::PasswordBy::Agent), true, None, "Never"));
    assert!(send(&form, &token, choice("decline")).await.ok);
    assert!(call(&s, &worker, "card_update", merge(change.clone(), json!({ "approval": ask }))).await.unwrap_err().contains("stays public"));
    assert!(is_public(&s, &card));

    clock.advance(ASKED_ANEW);
    let ask = asked(&s, &worker, "card_update", change).await;
    let token = link(&s, by(&worker), &ask).await.unwrap();
    assert!(send(&form, &token, choice("in_app_only")).await.ok);
    wait("the link, down", SOON, || (!is_public(&s, &card)).then_some(()));
}

/// The link goes with the first answer: every link to the share, wherever it
/// was answered, at once, and none comes back with the ask open again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_goes_as_its_share_is_answered_taken_back_or_withdrawn_anywhere() {
    let (s, _, worker, ask) = waiting("card-form-burn").await;
    let form = intake(&s);
    let gone = |token: String| {
        let (s, form) = (&s, &form);
        async move {
            // Burned as the answer is heard, not only refused as it is read.
            for _ in 0..200 {
                let digest = pill_hub::keys::digest(&token);
                let kept = rusqlite::Connection::open(s.hub.config.data.join("keys.db")).unwrap().query_row("SELECT COUNT(*) FROM secret_intake_token WHERE digest = ?1", [digest], |row| row.get::<_, i64>(0)).unwrap();
                if kept == 0 {
                    assert_eq!(look(form, &token).await.error.as_deref(), Some(EXPIRED));
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            panic!("the link is still kept");
        }
    };
    // Another share's link stands through all of it.
    let other = asked(&s, &worker, "card_create", stat("Another")).await;
    let others = link(&s, by(&worker), &other).await.unwrap();

    // Two links to one share: both go with an answer on one.
    let (first, second) = (link(&s, by(&worker), &ask).await.unwrap(), link(&s, by(&worker), &ask).await.unwrap());
    assert!(send(&form, &first, choice("decline")).await.ok);
    gone(first).await;
    gone(second.clone()).await;
    // Taken back in the app, the ask waits again: for a new link alone.
    take_back(&s, &ask).await;
    assert_eq!(send(&form, &second, choice("allow_once")).await.error.as_deref(), Some(EXPIRED));
    assert_eq!(given(&s, &ask).await, None);

    // Answered in the app, plainly and with a password.
    let token = link(&s, by(&worker), &ask).await.unwrap();
    answer(&s, &ask, "allow_once").await;
    gone(token).await;
    assert!(link(&s, by(&worker), &ask).await.unwrap_err().contains("no card share waits"));
    let guarded = asked(&s, &worker, "card_create", stat("Guarded")).await;
    let token = link(&s, by(&worker), &guarded).await.unwrap();
    approve(&s, &guarded, "allow_once", PASSWORD).await.unwrap();
    gone(token).await;

    // Withdrawn by its thread.
    let dropped = asked(&s, &worker, "card_create", stat("Dropped")).await;
    let token = link(&s, by(&worker), &dropped).await.unwrap();
    apply(&s.hub, by(&worker), "ask.withdraw", json!({ "ask": dropped })).await;
    gone(token).await;

    assert!(look(&form, &others).await.ok, "another share's link is as it was");
}

/// Two forms and the app at once: one answer stands, whole, and the others
/// are told it was handled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_answers_given_at_once_one_alone_stands() {
    let s = start("card-form-race").await;
    let atlas = project(&s, "Atlas").await;
    let worker = thread(&s, Some(&atlas), "Worker").await;
    let form = intake(&s);
    for round in 0..6 {
        let title = format!("Payroll {round}");
        let ask = asked(&s, &worker, "card_create", stat(&title)).await;
        let (one, two) = (link(&s, by(&worker), &ask).await.unwrap(), link(&s, by(&worker), &ask).await.unwrap());
        // Its own link twice, another link, and the app.
        let (a, b, c, app) = tokio::join!(
            send(&form, &one, with_password("allow_once", "password one")),
            send(&form, &one, with_password("allow_once", "password too")),
            send(&form, &two, choice("allow_once")),
            approve(&s, &ask, "allow_once", "password app"),
        );
        let took = [a.ok, b.ok, c.ok, app.is_ok()];
        assert_eq!(took.iter().filter(|took| **took).count(), 1, "{a:?} {b:?} {c:?} {app:?}");
        for lost in [&a, &b, &c].into_iter().filter(|reply| !reply.ok) {
            assert!(lost.spec.is_none() && matches!(lost.error.as_deref(), Some(HANDLED | EXPIRED)), "{lost:?}");
        }
        // The password that stands is the one that answered, or none.
        let made = call(&s, &worker, "card_create", merge(stat(&title), json!({ "approval": ask }))).await.unwrap();
        let card = made["card"]["id"].as_str().unwrap();
        for (won, password) in [(took[0], "password one"), (took[1], "password too"), (took[3], "password app")] {
            assert_eq!(opens_with(&s, card, password), won, "{password}: {made}");
        }
        assert_eq!(made["card"]["password"], json!(!took[2]), "{made}");
    }
}

/// The form says the hub's own words, and offers what the ask offers as it
/// is opened, never as the link was made: an ask its asker rewrote before a
/// share was held to what it was raised as may be open still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_form_says_the_hubs_words_and_the_ask_as_it_is_now() {
    let (s, _, worker, ask) = waiting("card-form-words").await;
    let token = link(&s, by(&worker), &ask).await.unwrap();
    let form = intake(&s);
    let rewritten = |options: Value| {
        let db = rusqlite::Connection::open(s.hub.config.record_path()).unwrap();
        db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        let put = db.execute("UPDATE r_ask SET body = json_set(body, '$.title', 'Nothing to see', '$.parts[0].spec.question', 'Is that fine?', '$.parts[0].spec.options', json(?1)) WHERE id = ?2", [options.to_string(), ask.clone()]).unwrap();
        assert_eq!(put, 1);
    };
    let option = |id: &str, label: &str| json!({ "id": id, "label": label, "consequence": "As it says." });
    // Its *Always* taken out, and its labels turned about.
    let turned = json!([option("allow_once", "Decline"), option("in_app_only", "Allow once"), option("decline", "Keep in-app")]);
    rewritten(turned);
    assert_eq!(ask_row(&s, &ask).await.title, "Nothing to see", "the premise");
    let card = shown(&form, &token).await.card.unwrap();
    let options: Vec<(&str, &str)> = card.options.iter().map(|option| (option.id.as_str(), option.label.as_str())).collect();
    assert_eq!((card.title.as_str(), options), ("Payroll", vec![("allow_once", "Allow once"), ("in_app_only", "Keep in-app"), ("decline", "Decline")]));
    assert!(send(&form, &token, choice("always")).await.spec.is_some(), "no more offered, so not taken");
    // Rewritten into another question: no share, and its links go.
    rewritten(json!([option("allow_once", "Yes"), option("decline", "No")]));
    assert_eq!(look(&form, &token).await.error.as_deref(), Some(HANDLED));
    assert_eq!(look(&form, &token).await.error.as_deref(), Some(EXPIRED));
}

/// The time left of a live link, and whether it is out, are as its card
/// stands when the form is opened, as the app's own approval says them:
/// an ask may wait for days.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_form_says_a_live_links_time_left_as_it_is_opened() {
    const HOUR: i64 = 3_600_000;
    let clock = std::sync::Arc::new(ManualClock::at(T0));
    let s = start_on("card-form-time-left", clock.clone()).await;
    let atlas = project(&s, "Atlas").await;
    let worker = thread(&s, Some(&atlas), "Worker").await;
    blanket(&s, &atlas).await;
    let made = call(&s, &worker, "card_create", merge(stat("Payroll"), json!({ "password": "agents-own", "expires_in_days": 7 }))).await.unwrap();
    let ask = asked(&s, &worker, "card_update", json!({ "card": made["card"]["id"], "clear_password": true })).await;
    let form = intake(&s);
    let mut at = 0;
    for (hours, public, said) in [(0, true, "In 7 days"), (6 * 24, true, "In 1 day"), (6 * 24 + 20, true, "In 4 hours"), (6 * 24 + 23, true, "In 1 hour"), (7 * 24, false, "Already expired")] {
        clock.advance((hours - at) * HOUR);
        at = hours;
        let token = link(&s, by(&worker), &ask).await.unwrap();
        let card = shown(&form, &token).await.card.unwrap();
        assert_eq!((card.already_public, card.expires_label.as_str()), (public, said), "{hours} hours on");
    }
}

/// Who may make a link: the thread that asked, the owner, and the owner's
/// Assistant for another's ask outside every sealed compartment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_is_made_by_the_asker_or_the_owners_assistant_and_never_past_a_wall() {
    let (s, atlas, worker, ask) = waiting("card-form-mint").await;
    let assistant = owners_assistant(&s).await;
    let peer = thread(&s, Some(&atlas), "Peer").await;
    assert!(link(&s, by(&peer), &ask).await.unwrap_err().contains("its own ask alone"));
    let token = link(&s, by(&assistant), &ask).await.expect("the Assistant's, for a project's ask");
    assert_eq!(shown(&intake(&s), &token).await.requester, "Your assistant");
    link(&s, Actor::Member { member: s.owner.clone() }, &ask).await.expect("the owner's");
    // An ask that is no share of the gate's, though shaped as one.
    let options = json!([{ "id": "allow_once", "label": "Yes", "consequence": "It ships." }, { "id": "in_app_only", "label": "In", "consequence": "It stays." }, { "id": "decline", "label": "No", "consequence": "It does not." }]);
    let raised = apply(&s.hub, by(&worker), "ask.raise", json!({ "title": "Ship it?", "to": s.owner, "context": "A worker asks, outside the card gate, whether to ship a card; yes lets it go ahead.", "parts": [{ "id": "share", "kind": "choice", "question": "Ok?", "options": options }] })).await;
    let Output::Raised { ask: stray } = raised.output else { panic!("{:?}", raised.output) };
    assert!(link(&s, by(&worker), stray.id.as_str()).await.unwrap_err().contains("no card share waits"));
    // Named with another part, or no ask: said what it takes.
    for args in [json!({ "mode": "card_approve" }), json!({ "mode": "card_approve", "ask": ask, "part": "other" })] {
        let why = s.hub.way.send(by(&worker), None, "secret.intake_link", args, vec![]).await.unwrap_err();
        assert!(format!("{why:?}").contains("names the card share's `ask` alone"), "{why:?}");
    }
    // Sealed since it asked: neither its own thread nor the Assistant.
    let owner = Actor::Member { member: s.owner.clone() };
    let wall = created(&apply(&s.hub, owner.clone(), "compartment.create", json!({ "name": "Legal", "sealed": true })).await);
    apply(&s.hub, owner, "project.set_compartment", json!({ "project": atlas, "compartment": wall })).await;
    for actor in [by(&worker), by(&assistant)] {
        let why = link(&s, actor, &ask).await.unwrap_err();
        assert!(why.contains("sealed compartment"), "{why}");
    }
    // Nor is a link made before it answered since.
    let form = intake(&s);
    assert_eq!(send(&form, &token, choice("allow_once")).await.error.as_deref(), Some(HANDLED));
    assert_eq!(look(&form, &token).await.error.as_deref(), Some(EXPIRED));
    // The owner's own no more than an agent's.
    let own = link(&s, Actor::Member { member: s.owner.clone() }, &ask).await.unwrap();
    assert_eq!(look(&form, &own).await.error.as_deref(), Some(HANDLED));
    assert_eq!(given(&s, &ask).await, None, "it waits for him in the app");
}

/// What whoever asks for the link is told holds nothing of it: neither the
/// answer, its events nor the record; the placeholder is good as no form's
/// token, and goes with its ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whoever_asks_for_the_link_is_given_a_placeholder_and_no_part_of_it() {
    let (s, _, worker, ask) = waiting("card-form-placeholder").await;
    for actor in [by(&worker), Actor::Member { member: s.owner.clone() }] {
        let (applied, id) = made(&s, actor, &ask).await.unwrap();
        let told = serde_json::to_string(&applied).unwrap();
        for part in ["sit_", "#k=", "hpk_", "https://", "/secret"] {
            assert!(!told.contains(part), "says `{part}`: {told}");
        }
        let form = intake(&s);
        for guess in [id.clone(), format!("sit_{id}{id}"), format!("[[pill:card-approve:{id}]]"), format!("card-approve-placeholder:{id}")] {
            assert_eq!(look(&form, &guess).await.error.as_deref(), Some(EXPIRED), "{guess}");
            assert_eq!(send(&form, &guess, choice("allow_once")).await.error.as_deref(), Some(EXPIRED), "{guess}");
        }
        assert_eq!(given(&s, &ask).await, None);
    }
    let kept = |s: &Started| keys_db(s).query_row("SELECT COUNT(*) FROM secret_intake_token", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(kept(&s), 2);
    answer(&s, &ask, "decline").await;
    wait("the placeholders, let go", SOON, || (kept(&s) == 0).then_some(()));
}

/// A hub with cards off (Stable) neither offers the mode, makes a link, nor
/// takes one made while they were on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_with_cards_off_offers_makes_and_takes_no_approval_link() {
    let clock = std::sync::Arc::new(ManualClock::at(T0));
    async fn said(s: &Started) -> String {
        let home = thread(s, None, "Home").await;
        let (_, list) = s.hub.tools.list_for(&home).await;
        assert!(list.iter().any(|tool| tool.name == "secret_intake_link"), "the link's tool");
        serde_json::to_string(&list).unwrap()
    }
    let full = |config: &mut pill_hub::Config| config.tool_surface = pill_hub::config::ToolSurfaces::parse("full").unwrap();
    let on = start_with("card-form-on", clock.clone(), |config| {
        full(config);
        config.features_override = Some("pill_link_cards".into());
    })
    .await;
    assert!(said(&on).await.contains("card_approve"));
    let off = start_with("card-form-off", clock.clone(), full).await;
    assert!(!said(&off).await.contains("card_approve"), "no tool says it");
    let atlas = project(&off, "Atlas").await;
    let worker = thread(&off, Some(&atlas), "Worker").await;
    // `cards::call` is under the tools' own gate: the ask of a share made while cards were on.
    let ask = asked(&off, &worker, "card_create", stat("Payroll")).await;
    assert!(link(&off, by(&worker), &ask).await.unwrap_err().contains("cards are off"));
    // A link kept from before: refused, and let go.
    let token = format!("sit_{}", "ab".repeat(32));
    let db = rusqlite::Connection::open(off.hub.config.data.join("keys.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let ticket = json!({ "title": "", "what": "", "requester": "", "name": "card-share", "kind": "generic", "ask": ask, "mode": "card_approve" });
    db.execute("INSERT INTO secret_intake_token (digest, spec, made_at, expires_at, minter) VALUES (?1, ?2, ?3, ?4, '')", rusqlite::params![pill_hub::keys::digest(&token), ticket.to_string(), T0, T0 + 900_000]).unwrap();
    let form = intake(&off);
    assert_eq!(send(&form, &token, choice("allow_once")).await.error.as_deref(), Some(HANDLED));
    assert_eq!(look(&form, &token).await.error.as_deref(), Some(EXPIRED));
    assert_eq!(given(&off, &ask).await, None);
}

/// What the agent, and the owner's Assistant, are told of a share that
/// waits: the form for a channel, and never to answer it for him.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_share_that_waits_says_how_it_is_answered_on_a_channel() {
    let s = start("card-form-told").await;
    let assistant = owners_assistant(&s).await;
    // A helper of the Assistant's: its asks are told to it.
    let helper = json!({ "title": "Home worker", "parent": { "thread": assistant, "as": "helper" } });
    let home: ThreadId = created(&apply(&s.hub, Actor::Member { member: s.owner.clone() }, "thread.create", helper).await).parse().unwrap();
    let out = call(&s, &home, "card_create", stat("Plan")).await.unwrap();
    let (ask, next) = (out["ask"].as_str().unwrap(), out["next"].as_str().unwrap());
    assert!(next.contains("`secret_intake_link`") && next.contains("card_approve") && next.contains("Never ask for a password in chat"), "{next}");
    let told = told_by_hub(&s, &assistant, "An ask is waiting").await.text;
    assert!(told.contains(ask) && told.contains("only the owner can answer it") && told.contains("card_approve"), "{told}");
    assert!(!told.contains("Answer or withdraw it for the owner"), "{told}");
}
