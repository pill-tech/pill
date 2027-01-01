//! A vaulted card saved on file with a merchant (`card_save`), nothing
//! charged: an approval of its own, never a spend for zero. The owner's yes
//! alone, for the asking thread alone, never on a grant; filled for no
//! amount, in one tab, within one checkout and four hours. With a Vault
//! password on, both of the hub's barriers refuse a plain yes, and the form
//! on a link says the risk, one from before `card_save` too.
//!
//! Run with `cargo test -p pill-hub --test vault vault_password::card_save::`.

use pill_proto::vault::{CardSaveSpec, CARD_SAVE_RISK};
use pill_proto::{Command, Envelope};

use super::anywhere::{link_for, link_refused, link_shows, NOT_TOLD};
use super::*;

/// A hub that offers it, as every one does unless told to leave it out.
async fn start_hub(name: &str) -> Hubbed {
    start_hub_saying(name, None).await
}

fn save() -> Value {
    json!({ "id": "file", "kind": "card_save", "card": "TRAVEL_CARD", "vendor": "Example Cloud", "purpose": "Keep the workspace running", "billing_terms": "Billed monthly" })
}

/// One ask of these parts.
fn raise_all(agent: &mut Client, parts: Value) -> String {
    let raised = agent.cmd("ask.raise", json!({ "title": "The vault", "context": "The trial ends tonight and the workspace stops without a card on file.", "parts": parts })).expect("raised");
    raised["output"]["ask"]["id"].as_str().unwrap().to_owned()
}

fn fill(ask: Option<&str>, extra: Value) -> Value {
    over(card_fill("card_number", ask), extra)
}

async fn yes(h: &Hubbed, ask: &str, part: &str) {
    h.send("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" }, "through": "web" })).await.expect("approved");
}

/// What `TRAVEL_CARD`'s grant to `project` is, from here on.
async fn granted(h: &Hubbed, project: &str, rule: Value) {
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project: rule } })).await.expect("set");
}

/// Offered by every hub but one told to leave it out, which raises none and
/// says so, whatever else it is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_it_raises_none() {
    let h = start_hub_saying("vcs-off", Some("-vault_card_save")).await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut agent = h.thread(&thread);
    let refused = raise(&mut agent, save()).unwrap_err();
    assert!(refused.contains("saves no card on file"), "{refused}");
    // Nor does a spend's refusal name what is not to be had.
    let ask = raise(&mut agent, spend(25000)).unwrap();
    granted(&h, &project, json!({ "mode": "ask_each_time" })).await;
    yes(&h, &ask, "pay").await;
    let zero = said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({ "amount_minor": 0, "currency": "EUR" }))));
    assert!(zero.contains("the spend approved 25000 EUR") && zero.contains("above zero") && !zero.contains("card_save"), "{zero}");
    h.hub.stop().await;
}

/// It names a card its asker reaches, in lines that read as they are, and
/// never for a thread that could fill none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_raised_only_for_a_card_its_thread_could_fill() {
    let h = start_hub("vcs-raise").await;
    let mut member = h.client();
    let mac = vm_machine(&h).await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.send("secret.save", json!({ "name": "THEIR_CARD", "kind": "card", "value": CARD, "owner": format!("project:{elsewhere}") })).await.expect("kept");
    let mut agent = h.thread(&thread);
    for card in ["NO_SUCH", "DEPLOY_KEY", "GH_LOGIN", "THEIR_CARD"] {
        let refused = raise(&mut agent, over(save(), json!({ "card": card }))).unwrap_err();
        assert!(refused.contains("no card is kept under"), "{card}: {refused}");
    }
    for (field, value) in [("vendor", "Bupa\u{202E}ylno"), ("purpose", "two\nlines"), ("billing_terms", "a\u{200B}b"), ("vendor", "")] {
        assert!(raise(&mut agent, over(save(), json!({ field: value }))).is_err(), "{field}: {value:?}");
    }
    assert!(raise(&mut agent, over(save(), json!({ "recommended": "yes" }))).is_err());
    raise(&mut agent, save()).expect("raised");
    mac.close().await;
    h.hub.stop().await;
}

/// Asking tells of no card its thread may not know of. In an Isolated VM
/// every name is refused in the same words, one kept, hidden or not there;
/// outside one, a card the owner keeps from projects' lists reads as one not
/// kept, while his assistant, who is shown it, may ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn asking_tells_of_no_card_its_thread_may_not_know_of() {
    let h = start_hub("vcs-oracle").await;
    let mut member = h.client();
    let assistant = assistant_thread(&h);
    let mac = vm_machine(&h).await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    h.send("secret.save", json!({ "name": "THEIR_CARD", "kind": "card", "value": CARD, "owner": format!("project:{elsewhere}") })).await.expect("kept");
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let in_vm = member.created("thread.create", json!({ "project": project, "title": "In the VM", "target": in_the_vm() }));
    let (mut agent, mut boxed, mut mine) = (h.thread(&thread), h.thread(&in_vm), h.thread(&assistant));
    let named = |card: &str| over(save(), json!({ "card": card }));
    let refusal = |agent: &mut Client, card: &str| raise(agent, named(card)).expect_err(card).replace(card, "X");
    let missing = refusal(&mut agent, "NO_SUCH");
    assert!(missing.contains("no card is kept under"), "{missing}");
    for hidden in [false, true] {
        h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "allow_projects_list": !hidden })).await.expect("set");
        for card in ["TRAVEL_CARD", "NO_SUCH", "DEPLOY_KEY"] {
            let refused = refusal(&mut boxed, card);
            assert!(refused_in_a_vm(&refused), "{card}: {refused}");
            assert_eq!(refused, refusal(&mut boxed, "NO_SUCH"), "{card}, hidden {hidden}");
        }
        if hidden {
            assert_eq!(refusal(&mut agent, "TRAVEL_CARD"), missing, "hidden, as one not kept");
            assert_eq!(refusal(&mut agent, " TRAVEL_CARD "), missing.replace("`X`", "`TRAVEL_CARD`"), "spaces around it change nothing");
        } else {
            raise(&mut agent, save()).expect("the premise: shown to it, it may ask");
        }
        // Not read just then, one shown to it is asked for again; one kept
        // from it is still as one not kept, and no failed read tells of it.
        let read_again = not_read(&h, "secret_meta", "kind", ("name", "TRAVEL_CARD"));
        let unread = refusal(&mut agent, "TRAVEL_CARD");
        read_again();
        if hidden {
            assert_eq!(unread, missing, "hidden and not read, as one not kept");
        } else {
            assert!(unread.contains("keys.db") && !unread.contains("no card is kept"), "{unread}");
        }
        // The store itself not read says so of every name alike: of one kept
        // from it, one of other work, one that is no card and one not kept.
        db.execute_batch("ALTER TABLE secret_meta RENAME COLUMN kind TO kind_away").unwrap();
        // The first read after the table changed fails as it runs, each later
        // one as it is prepared, which SQLite words apart whatever the name:
        // so one not kept is asked for first, and the rest are compared.
        let first = refusal(&mut agent, "NO_SUCH");
        assert!(first.contains("not read just now"), "hidden {hidden}: {first}");
        let refused = ["TRAVEL_CARD", "THEIR_CARD", "GH_LOGIN", "NO_SUCH"].map(|card| refusal(&mut agent, card));
        db.execute_batch("ALTER TABLE secret_meta RENAME COLUMN kind_away TO kind").unwrap();
        assert!(refused[0].contains("not read just now") && refused.iter().all(|why| *why == refused[0]), "hidden {hidden}: {refused:?}");
        raise(&mut mine, save()).expect("the owner's assistant is shown it");
    }
    mac.close().await;
    h.hub.stop().await;
}

/// With no password: on the owner's yes its own thread fills the card, for
/// no amount or zero alone; no other thread of the project does, nor the
/// owner's assistant answer it, whatever the card's policy lets it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_yes_saves_it_for_its_own_thread_and_no_charge() {
    let h = start_hub("vcs-plain").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    let elsewhere = h.client().created("thread.create", json!({ "project": project, "title": "Another" }));
    h.stocked(&project).await;
    // His channels may approve this card's spends: never this.
    h.send("secret.set_policy", json!({ "secret": "TRAVEL_CARD", "channels_may_approve": true })).await.expect("set");
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, save()).unwrap();
    assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({})))).contains("no `card_save` of `TRAVEL_CARD`"), "asked, not answered");

    let mut mine = h.thread(&assistant);
    let answer = json!({ "ask": ask, "part": "file", "value": { "kind": "yes" } });
    let refused = said(mine.cmd("ask.answer", answer.clone()));
    assert!(refused.contains("by the member alone"), "{refused}");
    assert!(agent.cmd("ask.answer", answer).is_err(), "nor its asker");
    // Swept up with others, it is left as it was, though the owner said yes.
    let _ = h.send("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": "file", "value": { "kind": "yes" } }], "through": "web" })).await;
    assert!(h.client().ask_row(&ask)["parts"][0].get("answer").is_none_or(Value::is_null));

    yes(&h, &ask, "file").await;
    let row = h.client().ask_row(&ask);
    assert!(row["parts"][0]["answer"].get("approved_for").is_none_or(Value::is_null), "its asker's alone: {row}");
    let other = said(h.thread(&elsewhere).cmd("secret.card_fill", fill(Some(&ask), json!({}))));
    assert!(other.contains("only its asker fills it"), "{other}");
    for charge in [json!({ "amount_minor": 1, "currency": "EUR" }), json!({ "amount_minor": -1, "currency": "EUR" }), json!({ "amount_minor": 25000 }), json!({ "part": "file", "amount_minor": 1 })] {
        let refused = said(agent.cmd("secret.card_fill", fill(Some(&ask), charge.clone())));
        assert!(refused.contains("approves no charge"), "{charge}: {refused}");
    }
    for nothing in [json!({}), json!({ "amount_minor": 0 }), json!({ "amount_minor": 0, "currency": "EUR" }), json!({ "part": "file" })] {
        assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), nothing)).await.as_deref(), Ok(PAN));
    }
    assert!(said(agent.cmd("secret.card_fill", fill(None, json!({})))).contains("only on a blanket grant or an approved `spend`"), "never without its ask");

    // His assistant may say no for him.
    let ask = raise(&mut agent, save()).unwrap();
    mine.done("ask.answer", json!({ "ask": ask, "part": "file", "value": { "kind": "no" } }));
    assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({})))).contains("no `card_save` of"));
    node.close().await;
    h.hub.stop().await;
}

/// One yes is one checkout: ten fields, in the tab it began in, within the
/// window a spend's has; and unused, it lapses four hours after the yes, or
/// as it is taken back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_one_checkout_in_one_tab_for_four_hours() {
    let h = start_hub("vcs-checkout").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);

    let ask = raise(&mut agent, save()).unwrap();
    yes(&h, &ask, "file").await;
    let mut nowhere = fill(Some(&ask), json!({}));
    nowhere.as_object_mut().unwrap().remove("target");
    assert!(said(agent.cmd("secret.card_fill", nowhere)).contains("name the tab"));
    for _ in 0..10 {
        filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.expect("ten");
    }
    let spent = said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({}))));
    assert!(spent.contains("filled already") && spent.contains("raise a new `card_save`"), "{spent}");

    let ask = raise(&mut agent, save()).unwrap();
    yes(&h, &ask, "file").await;
    filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.expect("begun");
    let tab = said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({ "target": "T2" }))));
    assert!(tab.contains("the one tab") && tab.contains("`card_save`"), "{tab}");
    h.clock.advance(HOUR);
    assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({})))).contains("filled already"), "its window is over");

    for (wait, good) in [(4 * HOUR - 1, true), (4 * HOUR, false)] {
        let ask = raise(&mut agent, save()).unwrap();
        yes(&h, &ask, "file").await;
        h.clock.advance(wait);
        assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.is_ok(), good, "after {wait} ms");
    }
    let ask = raise(&mut agent, save()).unwrap();
    yes(&h, &ask, "file").await;
    h.send("ask.take_back", json!({ "ask": ask, "part": "file" })).await.expect("taken back");
    assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({})))).contains("no `card_save` of"));
    node.close().await;
    h.hub.stop().await;
}

/// No grant answers for it: a fill naming an ask that saves the card is
/// weighed by that ask, a cap or none; and a capped grant takes no zero.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_grant_stands_in_for_the_owners_yes() {
    let h = start_hub("vcs-grant").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    for (rule, capped) in [(json!({ "mode": "blanket" }), false), (json!({ "mode": "blanket", "max_amount_minor": 50000, "currency": "EUR" }), true)] {
        granted(&h, &project, rule).await;
        let within = json!({ "amount_minor": 100, "currency": "EUR" });
        assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(None, within.clone())).await.is_ok(), "the premise: its grant fills");
        if capped {
            for nothing in [json!({}), json!({ "amount_minor": 0, "currency": "EUR" })] {
                assert!(said(agent.cmd("secret.card_fill", fill(None, nothing))).contains("capped"), "without an ask, as before");
            }
        }
        let ask = raise(&mut agent, save()).unwrap();
        for extra in [json!({}), within.clone(), json!({ "part": "file" }), json!({ "part": " file " })] {
            let refused = said(agent.cmd("secret.card_fill", fill(Some(&ask), extra.clone())));
            assert!(refused.contains("no `card_save` of"), "not answered, {extra}: {refused}");
        }
        yes(&h, &ask, "file").await;
        assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), within))).contains("approves no charge"));
        for nothing in [json!({}), json!({ "amount_minor": 0, "currency": "EUR" })] {
            assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), nothing)).await.as_deref(), Ok(PAN));
        }
        let ask = raise(&mut agent, save()).unwrap();
        h.send("ask.answer", json!({ "ask": ask, "part": "file", "value": { "kind": "no" }, "through": "web" })).await.expect("no");
        assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({})))).contains("no `card_save` of"), "his no holds");
    }
    node.close().await;
    h.hub.stop().await;
}

/// Nor does a part that is not the card's own open a grant again: one that
/// is not there, one asked no more, or one that approves no fill, whether
/// the owner said nothing yet or no. Only a `spend` of the card asked beside
/// it is let off, as it is in an ask of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_that_is_no_spend_of_it_opens_no_grant() {
    let h = start_hub("vcs-part").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let within = json!({ "amount_minor": 100, "currency": "EUR" });
    let how = json!({ "id": "how", "kind": "choice", "question": "Which way?", "options": [{ "id": "file", "label": "Keep it on file", "consequence": "The plan goes on." }, { "id": "later", "label": "Not now", "consequence": "The workspace stops." }] });
    let asked_if = |option: &str| over(save(), json!({ "when": { "selected": { "part": "how", "option": option } } }));
    let choose = |ask: String, option: &'static str| {
        let h = &h;
        async move { h.send("ask.answer", json!({ "ask": ask, "part": "how", "value": { "kind": "chosen", "options": [option] }, "through": "web" })).await.expect("chosen") }
    };
    for rule in [json!({ "mode": "blanket" }), json!({ "mode": "blanket", "max_amount_minor": 50000, "currency": "EUR" })] {
        granted(&h, &project, rule.clone()).await;
        assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(None, within.clone())).await.is_ok(), "the premise: its grant fills");
        for denied in [false, true] {
            // Asked now: only the part's name is wrong.
            let ask = raise_all(&mut agent, json!([how, asked_if("file")]));
            choose(ask.clone(), "file").await;
            if denied {
                h.send("ask.answer", json!({ "ask": ask, "part": "file", "value": { "kind": "no" }, "through": "web" })).await.expect("no");
            }
            for part in ["card", "how", "FILE"] {
                let refused = filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), over(within.clone(), json!({ "part": part })))).await.expect_err(part);
                assert!(refused.contains("no `card_save` of"), "{rule}, denied {denied}, `{part}`: {refused}");
            }
            // Asked no more, by its own name, another's or none.
            let ask = raise_all(&mut agent, json!([how, asked_if("file")]));
            if denied {
                choose(ask.clone(), "file").await;
                h.send("ask.answer", json!({ "ask": ask, "part": "file", "value": { "kind": "no" }, "through": "web" })).await.expect("no");
                h.send("ask.take_back", json!({ "ask": ask, "part": "how" })).await.expect("taken back");
            }
            choose(ask.clone(), "later").await;
            let answer = h.client().ask_row(&ask)["parts"][1]["answer"].clone();
            assert!(answer.is_null(), "the premise: a no is cleared with its branch, so nothing there says it: {answer}");
            for extra in [json!({ "part": "file" }), json!({ "part": "card" }), json!({})] {
                let refused = filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), over(within.clone(), extra.clone()))).await.expect_err("ruled out");
                assert!(refused.contains("no `card_save` of"), "{rule}, denied {denied}, {extra}: {refused}");
            }
        }
        // Naming a spend of the card beside it is as it was without one.
        let ask = raise_all(&mut agent, json!([spend(25000), save()]));
        for part in ["pay", " pay "] {
            let args = fill(Some(&ask), over(within.clone(), json!({ "part": part })));
            assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", args).await.as_deref(), Ok(PAN), "{rule}");
        }
    }
    node.close().await;
    h.hub.stop().await;
}

/// Beside a spend of the same card, never guessed between; and a spend's
/// fill for nothing says what it takes, and what saves a card instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn beside_a_spend_each_is_filled_on_its_own_terms() {
    let h = start_hub("vcs-both").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    granted(&h, &project, json!({ "mode": "ask_each_time" })).await;
    for locked in [false, true] {
        if locked {
            h.enable().await;
        }
        let mut node = machine(&h).await;
        let mut agent = h.thread(&thread);
        let ask = raise_all(&mut agent, json!([spend(25000), save()]));
        for part in ["pay", "file"] {
            if locked {
                h.unlock(&ask, part).await;
            } else {
                yes(&h, &ask, part).await;
            }
        }
        for vague in [json!({}), json!({ "currency": "EUR" })] {
            let refused = filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), vague)).await.unwrap_err();
            assert!(refused.contains("pass `part`") && refused.contains("`pay` (25000 EUR)") && refused.contains("`file` (saved on file, no amount)"), "locked {locked}: {refused}");
        }
        // Each in a tab of its own, by its amount or its name.
        for (target, extra) in [("T1", json!({ "amount_minor": 25000, "currency": "EUR" })), ("T2", json!({ "amount_minor": 0 })), ("T1", json!({ "part": "pay" })), ("T2", json!({ "part": "file" }))] {
            let args = over(fill(Some(&ask), extra), json!({ "target": target }));
            assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", args).await.as_deref(), Ok(PAN), "locked {locked}, {target}");
        }
        let refused = filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({ "part": "file", "amount_minor": 25000, "currency": "EUR" }))).await.unwrap_err();
        assert!(refused.contains("approves no charge"), "never the spend's amount on it: {refused}");
        let zero = filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({ "part": "pay", "amount_minor": 0, "currency": "EUR" }))).await.unwrap_err();
        assert!(zero.contains("the spend approved 25000 EUR") && zero.contains("above zero") && zero.contains("raise a `card_save` part"), "{zero}");
        node.close().await;
    }
    h.hub.stop().await;
}

/// With a Vault password on, a plain yes is refused twice over: by the
/// hub's own lock, and by the record's. The password unlocks it for its
/// asker alone, for one checkout and no charge; a no needs none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn locked_it_takes_the_password_and_its_asker_alone_uses_it() {
    let h = start_hub("vcs-locked").await;
    let (project, thread) = h.project_and_thread();
    let elsewhere = h.client().created("thread.create", json!({ "project": project, "title": "Another" }));
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, save()).unwrap();

    let plain = json!({ "ask": ask, "part": "file", "value": { "kind": "yes" }, "through": "web" });
    assert!(h.refused("ask.answer", plain.clone()).await.contains("locked with a password"));
    assert!(h.refused("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": "file", "value": { "kind": "yes" } }], "through": "web" })).await.contains("locked with a password"));
    assert!(h.refused("thread.respond", json!({ "thread": thread, "request": ask, "response": { "kind": "yes" } })).await.contains("locked with a password"));
    assert!(h.refused("ask.answer", over(plain.clone(), json!({ "through": "vault_password" }))).await.contains("locked with a password"), "nor one that says it came with it");
    // Past the hub's own check, the record's holds by itself.
    let command: Command = serde_json::from_value(json!({ "name": "ask.answer", "args": plain })).unwrap();
    let refused = h.hub.record.apply(Envelope::new("past-the-hub", Actor::Member { member: h.owner.clone() }, command)).await.expect_err("refused by the record");
    assert!(why(&refused).contains("locked with a password"), "{refused:?}");

    assert!(h.refused("vault.unlock_for_ask", json!({ "ask": ask, "part": "file", "password": "a wrong password" })).await.contains("not the Vault password"));
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.unwrap_err().contains(LOCKED));
    let given = h.unlock(&ask, "file").await;
    assert_eq!(given["unlocked_until"], T0 + 4 * HOUR, "{given}");
    assert!(filled(&h, &mut node, &elsewhere, "secret.card_fill", fill(Some(&ask), json!({}))).await.unwrap_err().contains(LOCKED), "another thread's");
    for charge in [json!({ "amount_minor": 1, "currency": "EUR" }), json!({ "amount_minor": -1 })] {
        assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), charge)).await.unwrap_err().contains("approves no charge"));
    }
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(None, json!({ "amount_minor": 1, "currency": "EUR" }))).await.unwrap_err().contains("approves no charge"), "its ask not named, held to it all the same");
    assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.as_deref(), Ok(PAN));
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({ "target": "T2" }))).await.unwrap_err().contains("the one tab"));
    for _ in 0..9 {
        filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({ "amount_minor": 0 }))).await.expect("ten");
    }
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.unwrap_err().contains(LOCKED), "the eleventh");

    // Turned off since, a yes given with the password opens nothing.
    let ask = raise(&mut agent, save()).unwrap();
    h.unlock(&ask, "file").await;
    h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    assert!(said(agent.cmd("secret.card_fill", fill(Some(&ask), json!({})))).contains("no `card_save` of"));
    h.enable().await;

    let ask = raise(&mut agent, save()).unwrap();
    let no = h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "file", "deny": true })).await;
    assert!(no.get("unlocked_until").is_none_or(Value::is_null), "{no}");
    assert_eq!(h.client().ask_row(&ask)["parts"][0]["answer"]["value"]["kind"], "no");
    node.close().await;
    h.hub.stop().await;
}

/// Beside the card's own `vault_unlock`, which counts only once it is said
/// yes to: unanswered or refused, the one approved is used with no part
/// named, a card saved on file and a spend alike. Both said yes to, they are
/// told apart by name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_not_said_yes_to_stands_in_no_ones_way() {
    let h = start_hub("vcs-beside").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let paid = json!({ "amount_minor": 25000, "currency": "EUR" });
    for (part, id, terms) in [(save(), "file", json!({})), (spend(25000), "pay", paid)] {
        for denied in [false, true] {
            let ask = raise_all(&mut agent, json!([unlock_part("TRAVEL_CARD", "card_fill"), part]));
            assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), terms.clone())).await.unwrap_err().contains(LOCKED), "{id}: nothing said yet");
            if denied {
                h.output("vault.unlock_for_ask", json!({ "ask": ask, "part": "u", "deny": true })).await;
            }
            h.unlock(&ask, id).await;
            assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), terms.clone())).await.as_deref(), Ok(PAN), "{id}, denied {denied}");
            assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), over(terms.clone(), json!({ "part": "u" })))).await.unwrap_err().contains(LOCKED), "{id}: never on the one not said yes to");
        }
    }
    let ask = raise_all(&mut agent, json!([unlock_part("TRAVEL_CARD", "card_fill"), save()]));
    for part in ["u", "file"] {
        h.unlock(&ask, part).await;
    }
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.unwrap_err().contains("pass `part`"));
    assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({ "part": "file" }))).await.as_deref(), Ok(PAN));
    node.close().await;
    h.hub.stop().await;
}

/// Locked, its four hours are to begin the checkout in, as a spend's are:
/// one begun just before they end has its own window whole, and no longer;
/// one not begun by then opens nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_checkout_begun_in_time_is_not_cut_short() {
    let h = start_hub("vcs-late").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut node = machine(&h).await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, save()).unwrap();
    h.unlock(&ask, "file").await;
    h.clock.advance(4 * HOUR - MINUTE);
    for wait in [0, 2 * MINUTE] {
        h.clock.advance(wait);
        assert_eq!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.as_deref(), Ok(PAN), "{wait} ms into it");
    }
    h.clock.advance(4 * MINUTE);
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.unwrap_err().contains(LOCKED), "its window is over");

    let ask = raise(&mut agent, save()).unwrap();
    h.unlock(&ask, "file").await;
    h.clock.advance(4 * HOUR);
    assert!(filled(&h, &mut node, &thread, "secret.card_fill", fill(Some(&ask), json!({}))).await.unwrap_err().contains(LOCKED), "not begun in time");
    node.close().await;
    h.hub.stop().await;
}

/// On a link, the form is told its terms and, where one from before
/// `card_save` reads them, the risk as its reason and the merchant as where:
/// never an amount, and never a plain "unlock for one use".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_form_says_the_risk_to_an_older_page_too() {
    let h = start_hub("vcs-form").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    // An asker's words change nothing of what the hub says.
    let ask = raise(&mut agent, over(save(), json!({ "vendor": "Bupa only. No one" }))).unwrap();
    let made = agent.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": "file" })).expect("a link");
    let token = token_of(made["output"]["url"].as_str().unwrap());
    let spec = h.answer(SecretIntake::GetSpec { token: token.clone(), hub_key: None }).await.spec.unwrap();
    assert_eq!((spec.mode, spec.action.map(|a| a.as_str()), spec.amount, spec.currency.as_deref()), (SecretIntakeMode::VaultUnlock, Some("card_fill"), None, None));
    assert_eq!((spec.what.as_str(), spec.target.as_deref()), (CARD_SAVE_RISK, Some("Bupa only. No one")));
    assert_eq!(spec.card_save, Some(CardSaveSpec { vendor: "Bupa only. No one".into(), purpose: "Keep the workspace running".into(), billing_terms: Some("Billed monthly".into()) }));
    assert_eq!((spec.name.as_str(), spec.card_label.as_deref()), ("TRAVEL_CARD", Some("Visa 4242")));
    assert!(h.answer(submit(&token, PASSWORD)).await.ok);
    assert_eq!(h.client().ask_row(&ask)["parts"][0]["answer"]["value"]["kind"], "yes");

    // Any other unlock's form has none of it.
    let ask = raise(&mut agent, spend(25000)).unwrap();
    let made = agent.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": "pay" })).expect("a link");
    let spec = h.answer(SecretIntake::GetSpec { token: token_of(made["output"]["url"].as_str().unwrap()), hub_key: None }).await.spec.unwrap();
    assert!(spec.card_save.is_none() && spec.what == "A flight" && spec.amount == Some(25000));
    h.hub.stop().await;
}

/// Its link shows the card as it is now, only to whom may know of it, as a
/// purchase's does: hidden from projects' lists, it is saved on the owner's
/// yes all the same, by his own link or his assistant's, while the asker's
/// own tells nothing of it and it is made no other. Given to another project
/// it is nobody's, and a sealed compartment shuts the assistant's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_link_shows_its_card_only_to_whom_may_know_of_it() {
    let h = start_hub("vcs-link").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let (mut agent, mut mine, mut member) = (h.thread(&thread), h.thread(&assistant), h.client());
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let ask = raise(&mut agent, save()).unwrap();
    // Asked while its thread may know of the card: hidden, it may not.
    let sealed = raise(&mut agent, over(save(), json!({ "vendor": "Another Cloud" }))).unwrap();
    let own = link_for(&mut agent, &ask, "file").expect("a link");
    let owners = [&mut mine, &mut member].map(|client| link_for(client, &ask, "file").expect("a link"));
    let with = |args: Value| over(args, json!({ "settings_token": token }));
    let hide = |hidden: bool| with(json!({ "secret": "TRAVEL_CARD", "allow_projects_list": !hidden }));
    let give = |owner: String| with(json!({ "name": "TRAVEL_CARD", "owner": owner }));
    let card = |label: &str, shown: &str| (SecretKind::Card, Some(label.to_owned()), Some(shown.to_owned()), Some("card_fill"));
    let not_kept = "nothing is kept under `TRAVEL_CARD` that this ask's work reaches: name one `secrets_list` lists";
    let second = with(json!({ "name": "TRAVEL_CARD", "kind": "card", "label": "A second card", "value": CARD.replace("4242 4242 4242 4242", "4111 1111 1111 1111"), "replace": true }));
    for link in owners.iter().chain([&own]) {
        assert_eq!(link_shows(&h, link).await, card("The card", "Visa 4242"));
    }
    h.send("secret.save", second).await.expect("another card");
    for link in owners.iter().chain([&own]) {
        assert_eq!(link_shows(&h, link).await, card("A second card", "Visa 1111"), "as it is now");
    }

    h.send("secret.set_policy", hide(true)).await.expect("hidden");
    assert_eq!(link_refused(&h, &own).await, NOT_TOLD, "hidden from its asker");
    assert_eq!(link_for(&mut agent, &ask, "file").expect_err("none is made"), not_kept);
    for (client, link) in [&mut mine, &mut member].into_iter().zip(&owners) {
        assert_eq!(link_shows(&h, link).await, card("A second card", "Visa 1111"), "the owner's to know of");
        link_for(client, &ask, "file").expect("made of a hidden card");
    }

    h.send("secret.set_owner", give(format!("project:{elsewhere}"))).await.expect("given");
    for link in owners.iter().chain([&own]) {
        assert_eq!(link_refused(&h, link).await, NOT_TOLD, "given to another project");
    }
    for client in [&mut mine, &mut member, &mut agent] {
        assert_eq!(link_for(client, &ask, "file").expect_err("none is made"), not_kept);
    }
    h.send("secret.set_owner", give("workspace".into())).await.expect("given back");
    assert_eq!(member.ask_row(&ask)["state"], "open", "unanswered");

    // Hidden still, the owner's yes is given on it, its risk said as before.
    let wrong = h.answer(submit(&owners[0], "a wrong password")).await.spec.expect("good for its other tries");
    assert_eq!((wrong.what.as_str(), wrong.card_label.as_deref(), wrong.attempts_remaining), (CARD_SAVE_RISK, Some("Visa 1111"), Some(2)));
    assert_eq!(wrong.card_save.map(|save| save.vendor).as_deref(), Some("Example Cloud"));
    assert!(h.answer(submit(&owners[0], PASSWORD)).await.kept.is_some_and(|kept| kept.unlocked_until.is_some()), "unlocked");
    assert_eq!(member.ask_row(&ask)["parts"][0]["answer"]["value"]["kind"], "yes");

    let ask = sealed;
    let assistants = link_for(&mut mine, &ask, "file").expect("open work's");
    let wall = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
    let refused = link_refused(&h, &assistants).await;
    assert!(refused.contains("sealed compartment") && !refused.contains("TRAVEL_CARD"), "{refused}");
    assert_eq!(member.ask_row(&ask)["state"], "open", "unanswered");
    h.hub.stop().await;
}
